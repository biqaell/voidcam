//! Cleans up boolean results: closes cracks, merges pieces, drops surplus points.

use crate::caster::Tree;
use crate::mesh::{Corner, EditMesh, Face, Union, key, newell};
use crate::select::trace;
use crate::tri;
use panggung_core::glam::Vec3;
use std::collections::{BTreeMap, HashMap};

impl EditMesh {
    /// Close T-junctions: a point lying in the middle of a neighbor's edge is inserted into that
    /// edge.
    pub(crate) fn stitch(&mut self, near: f32) -> bool {
        for f in &mut self.faces {
            crate::mesh::tidy(&mut f.corners, |c| c.point);
        }
        let map = self.edges_map();
        let torn: Vec<[u32; 2]> = map
            .groups()
            .filter(|g| {
                let ahead = g
                    .iter()
                    .filter(|s| {
                        self.faces[s.face as usize].corners[s.corner as usize].point == s.key[0]
                    })
                    .count();
                ahead * 2 != g.len()
            })
            .map(|g| g[0].key)
            .collect();
        if torn.is_empty() {
            return false;
        }
        let slack = Vec3::splat(near);
        let tree = Tree::new(
            torn.iter()
                .map(|[a, b]| {
                    let (p, q) = (self.at(*a), self.at(*b));
                    ((p.min(q) - slack).as_dvec3(), (p.max(q) + slack).as_dvec3())
                })
                .collect(),
        );
        let mut points: Vec<u32> = torn.iter().flatten().copied().collect();
        points.sort_unstable();
        points.dedup();
        let mut on: HashMap<[u32; 2], Vec<(u32, f32)>> = HashMap::new();
        for p in points {
            let at = self.at(p);
            let d = at.as_dvec3();
            tree.visit(
                |lo, hi| d.cmpge(lo).all() && d.cmple(hi).all(),
                |i| {
                    let [a, b] = torn[i as usize];
                    let (u, v) = (self.at(a), self.at(b) - self.at(a));
                    let t = (at - u).dot(v) / v.length_squared().max(1e-30);
                    if p != a && p != b && t > 0.0 && t < 1.0 && (u + v * t).distance(at) <= near {
                        on.entry([a, b]).or_default().push((p, t));
                    }
                },
            );
        }
        if on.is_empty() {
            return false;
        }
        for (k, list) in &mut on {
            list.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
            let ids: Vec<u32> = list.iter().map(|x| x.0).collect();
            self.split_edge(k[0], k[1], &ids);
        }
        for f in &mut self.faces {
            crate::subdivide::insert(f, |k| on.get(&k).cloned());
        }
        true
    }

    /// Merge pieces from the same original face into one polygon. One with holes temporarily
    /// becomes one face per loop; its group is returned to be filled by `refill` after surplus
    /// points are dropped.
    pub(crate) fn melt(&mut self, origin: &mut Vec<u32>, whole: &[bool]) -> Vec<Vec<usize>> {
        let mut holed = vec![];
        let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, o) in origin.iter().enumerate() {
            if !whole[*o as usize] && self.faces[i].corners.len() > 2 {
                groups.entry(*o).or_default().push(i);
            }
        }
        for (source, list) in groups.into_iter().filter(|(_, l)| l.len() > 1) {
            let mut set = Union::new(list.len());
            let mut open: HashMap<(u32, u32), usize> = HashMap::new();
            let mut order = vec![];
            let mut messy = false;
            for (i, f) in list.iter().enumerate() {
                let c = &self.faces[*f].corners;
                for k in 0..c.len() {
                    let (a, b) = (c[k].point, c[(k + 1) % c.len()].point);
                    if let Some(j) = open.remove(&(b, a)) {
                        set.join(i as u32, j as u32);
                    } else {
                        messy |= open.insert((a, b), i).is_some();
                        order.push((a, b));
                    }
                }
            }
            if messy {
                continue;
            }
            let mut rims: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
            for e in order {
                if let Some(i) = open.get(&e) {
                    rims.entry(set.root(*i as u32)).or_default().push(e);
                }
            }
            for (root, edges) in rims {
                let total = edges.len();
                let loops = trace(edges);
                // shortcut: very long loops are left cut up because filling them is quadratic,
                // switch to sweep triangulation if the result turns out to have too many faces.
                if loops.iter().map(Vec::len).sum::<usize>() != total
                    || (loops.len() > 1 && total > 4000)
                {
                    continue;
                }
                let members: Vec<usize> = (0..list.len())
                    .filter(|i| set.root(*i as u32) == root)
                    .map(|i| list[i])
                    .collect();
                let mut known: HashMap<u32, Corner> = HashMap::new();
                for f in &members {
                    for c in &self.faces[*f].corners {
                        known.entry(c.point).or_insert(*c);
                    }
                }
                let tags = self.faces[members[0]].tags;
                for f in &members {
                    self.faces[*f].corners.clear();
                }
                let mut slots = members.into_iter();
                let mut rings = vec![];
                for l in loops {
                    let face = Face {
                        corners: l.iter().map(|p| known[p]).collect(),
                        tags,
                    };
                    rings.push(self.place(slots.next(), face, source, origin));
                }
                if rings.len() > 1 {
                    holed.push(rings);
                }
            }
        }
        holed
    }

    /// A face whose edge touches itself at one point is separated into several simple faces.
    pub(crate) fn unpinch(&mut self, origin: &mut Vec<u32>) {
        for f in &mut self.faces {
            crate::mesh::tidy(&mut f.corners, |c| c.point);
        }
        for i in 0..self.faces.len() {
            let c = std::mem::take(&mut self.faces[i].corners);
            let mut seen = std::collections::HashSet::new();
            if c.iter().all(|c| seen.insert(c.point)) {
                self.faces[i].corners = c;
                continue;
            }
            let n = c.len();
            let loops = trace((0..n).map(|k| (c[k].point, c[(k + 1) % n].point)).collect());
            let pieces: Vec<Vec<Corner>> = loops
                .iter()
                .map(|l| {
                    l.iter()
                        .filter_map(|p| c.iter().find(|c| c.point == *p).copied())
                        .collect()
                })
                .collect();
            let area =
                |c: &[Corner]| newell(&c.iter().map(|c| self.at(c.point)).collect::<Vec<_>>());
            let up = area(&c);
            // A hole that touches the outline is not a face of its own.
            if pieces
                .iter()
                .any(|p| area(p).dot(up) < up.length_squared() * -0.01)
            {
                self.faces[i].corners = c;
                continue;
            }
            let (tags, source) = (self.faces[i].tags, origin[i]);
            let mut slot = Some(i);
            for corners in pieces {
                self.place(slot.take(), Face { corners, tags }, source, origin);
            }
        }
    }

    fn place(
        &mut self,
        slot: Option<usize>,
        face: Face,
        source: u32,
        origin: &mut Vec<u32>,
    ) -> usize {
        if let Some(i) = slot {
            self.faces[i] = face;
            return i;
        }
        self.faces.push(face);
        origin.push(source);
        self.faces.len() - 1
    }

    /// Fill a face with holes with triangles that use only its loop points, without points in the
    /// middle of the face.
    pub(crate) fn refill(&mut self, holed: Vec<Vec<usize>>, origin: &mut Vec<u32>) {
        for rings in holed {
            let source = origin[rings[0]];
            let tags = self.faces[rings[0]].tags;
            let loops: Vec<Vec<Corner>> = rings
                .iter()
                .map(|i| std::mem::take(&mut self.faces[*i].corners))
                .collect();
            let at = |c: &Corner| self.at(c.point);
            let n: Vec3 = loops
                .iter()
                .map(|l| newell(&l.iter().map(at).collect::<Vec<_>>()))
                .sum();
            let all: Vec<Vec3> = loops.iter().flatten().map(at).collect();
            let mut flat = tri::flatten(&all, n.normalize_or(Vec3::Y)).into_iter();
            let flat: Vec<Vec<_>> = loops
                .iter()
                .map(|l| flat.by_ref().take(l.len()).collect())
                .collect();
            let mut slots = rings.into_iter();
            for piece in tri::fill(&flat) {
                let face = Face {
                    corners: piece.into_iter().map(|(l, k)| loops[l][k]).collect(),
                    tags,
                };
                self.place(slots.next(), face, source, origin);
            }
        }
    }

    /// Drop points made by cutting that merely sit in the middle of a straight edge.
    pub(crate) fn straighten(&mut self, originals: u32, near: f32) {
        // Per point: its pair of neighbors, or None when there are more than two.
        let mut sides: HashMap<u32, Option<[u32; 2]>> = HashMap::new();
        for f in &self.faces {
            let c = &f.corners;
            for k in 0..c.len() {
                if c[k].point < originals {
                    continue;
                }
                let e = key(
                    c[(k + 1) % c.len()].point,
                    c[(k + c.len() - 1) % c.len()].point,
                );
                sides
                    .entry(c[k].point)
                    .and_modify(|s| {
                        if *s != Some(e) {
                            *s = None;
                        }
                    })
                    .or_insert(Some(e));
            }
        }
        let drop: std::collections::HashSet<u32> = sides
            .into_iter()
            .filter_map(|(p, s)| {
                let [a, b] = s?;
                let (u, v) = (self.at(a), self.at(b) - self.at(a));
                let off = (self.at(p) - u).cross(v).length() / v.length().max(1e-30);
                (off <= near).then_some(p)
            })
            .collect();
        if drop.is_empty() {
            return;
        }
        for f in &mut self.faces {
            if f.corners
                .iter()
                .filter(|c| !drop.contains(&c.point))
                .count()
                < 3
            {
                // All faces around it must lose the same point; if one of them would vanish,
                // nothing is done.
                if f.corners.is_empty() {
                    continue;
                }
                return;
            }
        }
        // Pieces of a sharp edge are joined again across the dropped point.
        for i in 0..self.faces.len() {
            let c: Vec<u32> = self.faces[i].corners.iter().map(|c| c.point).collect();
            let Some(start) = c.iter().position(|p| !drop.contains(p)) else {
                continue;
            };
            let mut from = c[start];
            for k in 1..=c.len() {
                let (prev, at) = (c[(start + k - 1) % c.len()], c[(start + k) % c.len()]);
                if !drop.contains(&at) {
                    if prev != from {
                        self.copy_edge([prev, at], [from, at]);
                    }
                    from = at;
                }
            }
            self.faces[i].corners.retain(|c| !drop.contains(&c.point));
        }
    }
}
