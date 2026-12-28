//! Selects faces, edges, and points by conditions; named tags.

use crate::mesh::{Edges, EditMesh, Side, Union, degrees_between, direction, finite, key, number};
use panggung_core::glam::Vec3;
use panggung_core::{Error, Result};
use std::collections::HashSet;

/// Every condition that is set must hold.
#[derive(Debug, Clone)]
pub struct Query {
    /// Facing direction; compared with a tolerance of `angle` degrees.
    pub normal: Option<Vec3>,
    pub angle: f32,
    pub min: Option<Vec3>,
    pub max: Option<Vec3>,
    pub tag: Option<String>,
    pub indices: Option<Vec<u32>>,
    /// Only those touching an edge with a fold above this angle (degrees).
    pub sharper: Option<f32>,
    /// `Some(true)` only hole edges, `Some(false)` only the others.
    pub boundary: Option<bool>,
    pub invert: bool,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            normal: None,
            angle: 30.0,
            min: None,
            max: None,
            tag: None,
            indices: None,
            sharper: None,
            boundary: None,
            invert: false,
        }
    }
}

struct Test<'a> {
    query: &'a Query,
    normal: Option<Vec3>,
    slack: f32,
    mask: u64,
    indices: Option<HashSet<u32>>,
}

impl Test<'_> {
    fn place(&self, p: Vec3) -> bool {
        let slack = Vec3::splat(self.slack);
        self.query.min.is_none_or(|m| (p + slack).cmpge(m).all())
            && self.query.max.is_none_or(|m| (p - slack).cmple(m).all())
    }
    fn facing(&self, n: impl FnOnce() -> Vec3) -> bool {
        self.normal
            .is_none_or(|want| degrees_between(n(), want) <= self.query.angle)
    }
    fn index(&self, i: u32) -> bool {
        self.indices.as_ref().is_none_or(|s| s.contains(&i))
    }
}

impl EditMesh {
    fn test<'a>(&self, query: &'a Query) -> Result<Test<'a>> {
        number("Query.angle", query.angle, 0.0, 180.0)?;
        if let Some(a) = query.sharper {
            number("Query.sharper", a, 0.0, 180.0)?;
        }
        for (name, v) in [("Query.min", query.min), ("Query.max", query.max)] {
            // Infinity is allowed and means no limit on that axis.
            if v.is_some_and(|v| v.is_nan()) {
                finite(name, Vec3::NAN)?;
            }
        }
        let mask = match &query.tag {
            Some(name) => 1 << self.tag_index(name)?,
            None => 0,
        };
        let (lo, hi) = self.bounds();
        Ok(Test {
            query,
            normal: query
                .normal
                .map(|n| direction("Query.normal", n))
                .transpose()?,
            slack: (hi - lo).length() * 1e-5,
            mask,
            indices: query.indices.as_ref().map(|l| l.iter().copied().collect()),
        })
    }

    fn tag_index(&self, name: &str) -> Result<usize> {
        self.tags.iter().position(|t| t == name).ok_or_else(|| {
            Error::new(format!(
                "There is no tag \"{name}\" in this mesh. Available: {}",
                if self.tags.is_empty() {
                    "(none yet)".into()
                } else {
                    self.tags.join(", ")
                }
            ))
        })
    }

    pub(crate) fn fold(&self, g: &[Side]) -> Option<f32> {
        let [a, b] = g else { return None };
        Some(degrees_between(self.normal(a.face), self.normal(b.face)))
    }

    fn edge_ok(&self, g: &[Side], q: &Query) -> bool {
        q.sharper
            .is_none_or(|min| self.fold(g).is_some_and(|a| a > min))
            && q.boundary.is_none_or(|want| (g.len() == 1) == want)
    }

    pub fn faces(&self, query: &Query) -> Result<Vec<u32>> {
        let t = self.test(query)?;
        let touched = (query.sharper.is_some() || query.boundary.is_some()).then(|| {
            let mut set = HashSet::new();
            for g in self.edges_map().groups().filter(|g| self.edge_ok(g, query)) {
                set.extend(g.iter().map(|s| s.face));
            }
            set
        });
        Ok((0..self.faces.len() as u32)
            .filter(|&i| {
                (t.index(i)
                    && t.place(self.center(i))
                    && (query.tag.is_none() || self.faces[i as usize].tags & t.mask != 0)
                    && t.facing(|| self.normal(i))
                    && touched.as_ref().is_none_or(|s| s.contains(&i)))
                    != query.invert
            })
            .collect())
    }

    /// Tagged points include the points of tagged faces.
    pub fn points(&self, query: &Query) -> Result<Vec<u32>> {
        let t = self.test(query)?;
        let touched = (query.sharper.is_some() || query.boundary.is_some()).then(|| {
            let map = self.edges_map();
            map.groups()
                .filter(|g| self.edge_ok(g, query))
                .flat_map(|g| g[0].key)
                .collect::<HashSet<u32>>()
        });
        let normals = t.normal.map(|_| self.point_normals());
        let tagged: Option<HashSet<u32>> = query.tag.as_ref().map(|_| {
            self.faces
                .iter()
                .filter(|f| f.tags & t.mask != 0)
                .flat_map(|f| f.corners.iter().map(|c| c.point))
                .collect()
        });
        Ok((0..self.points.len() as u32)
            .filter(|&i| {
                let p = &self.points[i as usize];
                (t.index(i)
                    && t.place(p.at)
                    && tagged
                        .as_ref()
                        .is_none_or(|s| p.tags & t.mask != 0 || s.contains(&i))
                    && t.facing(|| normals.as_ref().map_or(Vec3::ZERO, |n| n[i as usize]))
                    && touched.as_ref().is_none_or(|s| s.contains(&i)))
                    != query.invert
            })
            .collect())
    }

    /// `indices` on edges means both end points are in the list.
    pub fn edges(&self, query: &Query) -> Result<Vec<[u32; 2]>> {
        let t = self.test(query)?;
        let map = self.edges_map();
        Ok(map
            .groups()
            .filter(|g| {
                let [a, b] = g[0].key;
                let (pa, pb) = (&self.points[a as usize], &self.points[b as usize]);
                (t.index(a)
                    && t.index(b)
                    && t.place((pa.at + pb.at) * 0.5)
                    && (query.tag.is_none()
                        || pa.tags & pb.tags & t.mask != 0
                        || g.iter()
                            .any(|s| self.faces[s.face as usize].tags & t.mask != 0))
                    && t.facing(|| g.iter().map(|s| self.normal(s.face)).sum())
                    && self.edge_ok(g, query))
                    != query.invert
            })
            .map(|g| g[0].key)
            .collect())
    }

    fn new_tag(&mut self, name: &str) -> Result<u64> {
        if let Some(i) = self.tags.iter().position(|t| t == name) {
            return Ok(1 << i);
        }
        if name.is_empty() {
            return Err(Error::new("A tag name cannot be empty"));
        }
        if self.tags.len() == 64 {
            return Err(Error::new(
                "A mesh can have at most 64 tags; remove unused ones with untag",
            ));
        }
        self.tags.push(name.into());
        Ok(1 << (self.tags.len() - 1))
    }

    /// Add faces to a tag; the tag is created if it does not exist yet.
    pub fn tag_faces(&mut self, name: &str, faces: &[u32]) -> Result<()> {
        let faces = self.pick_faces(faces)?;
        let mask = self.new_tag(name)?;
        for f in faces {
            self.faces[f as usize].tags |= mask;
        }
        Ok(())
    }

    pub fn tag_points(&mut self, name: &str, points: &[u32]) -> Result<()> {
        let points = self.pick_points(points)?;
        let mask = self.new_tag(name)?;
        for p in points {
            self.points[p as usize].tags |= mask;
        }
        Ok(())
    }

    /// Remove a tag; does nothing when the tag does not exist.
    pub fn untag(&mut self, name: &str) {
        let Some(i) = self.tags.iter().position(|t| t == name) else {
            return;
        };
        self.tags.remove(i);
        let low = (1u64 << i) - 1;
        let drop = |t: u64| (t & low) | ((t >> 1) & !low);
        for f in &mut self.faces {
            f.tags = drop(f.tags);
        }
        for p in &mut self.points {
            p.tags = drop(p.tags);
        }
    }

    /// Edges that continue straight through points with four neighbors, or along the edge of a
    /// hole.
    pub fn edge_loop(&self, edge: [u32; 2]) -> Result<Vec<[u32; 2]>> {
        let map = self.edges_map();
        let start = self.pick_edges(&[edge], &map)?[0];
        let near = self.neighbors();
        let open = map.at(start[0], start[1]).len() == 1;
        let share = |a: [u32; 2], b: [u32; 2]| {
            map.at(a[0], a[1])
                .iter()
                .any(|s| map.at(b[0], b[1]).iter().any(|t| t.face == s.face))
        };
        let mut out = vec![start];
        let mut seen = HashSet::from([start]);
        for (mut from, mut at) in [(start[0], start[1]), (start[1], start[0])] {
            loop {
                let here = key(from, at);
                let mut ahead = near[at as usize].iter().copied().filter(|n| {
                    let e = key(at, *n);
                    *n != from
                        && if open {
                            map.at(e[0], e[1]).len() == 1
                        } else {
                            near[at as usize].len() == 4 && !share(here, e)
                        }
                });
                let (Some(next), None) = (ahead.next(), ahead.next()) else {
                    break;
                };
                if !seen.insert(key(at, next)) {
                    break;
                }
                out.push(key(at, next));
                (from, at) = (at, next);
            }
        }
        Ok(out)
    }

    /// Opposite edges along a row of quads.
    pub fn edge_ring(&self, edge: [u32; 2]) -> Result<Vec<[u32; 2]>> {
        let map = self.edges_map();
        let start = self.pick_edges(&[edge], &map)?[0];
        let mut out = vec![start];
        let mut seen = HashSet::from([start]);
        for side in map.at(start[0], start[1]).iter().take(2) {
            let mut side = *side;
            loop {
                let c = &self.faces[side.face as usize].corners;
                if c.len() != 4 {
                    break;
                }
                let i = side.corner as usize;
                let e = key(c[(i + 2) % 4].point, c[(i + 3) % 4].point);
                if !seen.insert(e) {
                    break;
                }
                out.push(e);
                let [a, b] = map.at(e[0], e[1]) else { break };
                side = if a.face == side.face { *b } else { *a };
            }
        }
        Ok(out)
    }

    pub fn face_points(&self, faces: &[u32]) -> Result<Vec<u32>> {
        let mut out: Vec<u32> = self
            .pick_faces(faces)?
            .iter()
            .flat_map(|f| self.faces[*f as usize].corners.iter().map(|c| c.point))
            .collect();
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// The outer edges of a selection: those that belong to only one selected face.
    pub fn face_edges(&self, faces: &[u32]) -> Result<Vec<[u32; 2]>> {
        let set: HashSet<u32> = self.pick_faces(faces)?.into_iter().collect();
        Ok(self
            .edges_map()
            .groups()
            .filter(|g| g.iter().filter(|s| set.contains(&s.face)).count() == 1)
            .map(|g| g[0].key)
            .collect())
    }

    /// The selection plus all faces that share a point with it.
    pub fn grow(&self, faces: &[u32]) -> Result<Vec<u32>> {
        let points: HashSet<u32> = self.face_points(faces)?.into_iter().collect();
        Ok((0..self.faces.len() as u32)
            .filter(|f| {
                self.faces[*f as usize]
                    .corners
                    .iter()
                    .any(|c| points.contains(&c.point))
            })
            .collect())
    }

    /// Groups of faces connected through points.
    pub fn islands(&self) -> Vec<Vec<u32>> {
        let mut set = Union::new(self.points.len());
        for f in &self.faces {
            for c in &f.corners[1..] {
                set.join(f.corners[0].point, c.point);
            }
        }
        let mut slot = vec![usize::MAX; self.points.len()];
        let mut out: Vec<Vec<u32>> = vec![];
        for (i, f) in self.faces.iter().enumerate() {
            let r = set.root(f.corners[0].point) as usize;
            if slot[r] == usize::MAX {
                slot[r] = out.len();
                out.push(vec![]);
            }
            out[slot[r]].push(i as u32);
        }
        out
    }

    /// Hole edge loops; in the same order as the face that would close them.
    pub fn boundary_loops(&self) -> Vec<Vec<u32>> {
        self.open_loops(&self.edges_map())
    }

    pub(crate) fn open_loops(&self, map: &Edges) -> Vec<Vec<u32>> {
        let edges = map
            .groups()
            .filter(|g| g.len() == 1)
            .map(|g| {
                let c = &self.faces[g[0].face as usize].corners;
                let i = g[0].corner as usize;
                (c[(i + 1) % c.len()].point, c[i].point)
            })
            .collect();
        trace(edges)
    }
}

/// Chain directed edges into simple closed loops. Chains that do not close are dropped.
pub(crate) fn trace(mut edges: Vec<(u32, u32)>) -> Vec<Vec<u32>> {
    edges.sort_unstable();
    let mut used = vec![false; edges.len()];
    let mut out = vec![];
    for first in 0..edges.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut path = vec![edges[first].0];
        let mut on_path = HashSet::from([edges[first].0]);
        let mut at = edges[first].1;
        loop {
            // Back at a point already passed: cut the loop off there, the rest goes on.
            if !on_path.insert(at)
                && let Some(k) = path.iter().position(|p| *p == at)
            {
                let ring = path.split_off(k);
                for p in &ring[1..] {
                    on_path.remove(p);
                }
                if ring.len() > 2 {
                    out.push(ring);
                }
                if path.is_empty() {
                    break;
                }
            }
            path.push(at);
            let from = edges.partition_point(|e| e.0 < at);
            let Some(k) = (from..edges.len())
                .take_while(|k| edges[*k].0 == at)
                .find(|k| !used[*k])
            else {
                break;
            };
            used[k] = true;
            at = edges[k].1;
        }
    }
    out
}
