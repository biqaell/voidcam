//! Divides faces: plain subdivision, Catmull-Clark, and loop cuts.

use crate::mesh::{Corner, EditMesh, Face, count, key, newell, number, room};
use crate::tri;
use panggung_core::glam::Vec3;
use panggung_core::{Error, Result};
use std::collections::{HashMap, HashSet};

impl EditMesh {
    fn convex(&self, f: &Face) -> bool {
        let p = self.positions(f);
        let n = newell(&p);
        (0..p.len()).all(|i| {
            let (a, b) = (
                p[(i + 1) % p.len()] - p[i],
                p[(i + p.len() - 1) % p.len()] - p[i],
            );
            a.cross(b).dot(n) >= -1e-6 * n.length() * a.length() * b.length()
        })
    }

    /// Divide each face into four (an n-gon into n) without changing the shape. The result is all
    /// the pieces.
    pub fn subdivide(&mut self, faces: Option<&[u32]>, levels: u32) -> Result<Vec<u32>> {
        count("levels", levels, 1, 8)?;
        let mut picked = self.some_faces(faces)?;
        let corners: usize = picked
            .iter()
            .map(|f| self.faces[*f as usize].corners.len())
            .sum();
        room(self.faces.len() + corners * 4usize.pow(levels - 1))?;
        self.edit(|m| {
            for _ in 0..levels {
                picked = m.quarter(&picked);
            }
            Ok(picked)
        })
    }

    fn quarter(&mut self, picked: &[u32]) -> Vec<u32> {
        let set: HashSet<u32> = picked.iter().copied().collect();
        let mut pieces: Vec<Face> = vec![];
        for f in picked {
            let face = std::mem::take(&mut self.faces[*f as usize]);
            if self.convex(&face) {
                pieces.push(face);
            } else {
                // The center point of a concave face can fall outside it.
                pieces.extend(
                    tri::polygon(&self.positions(&face))
                        .into_iter()
                        .map(|t| Face {
                            corners: t.map(|k| face.corners[k as usize]).to_vec(),
                            tags: face.tags,
                        }),
                );
            }
        }
        let mut mids: HashMap<[u32; 2], u32> = HashMap::new();
        let mut out = vec![];
        let mut slots = picked.iter().copied();
        for face in pieces {
            let c = &face.corners;
            let n = c.len();
            let mid: Vec<Corner> = (0..n)
                .map(|i| {
                    let (a, b) = (c[i], c[(i + 1) % n]);
                    let k = key(a.point, b.point);
                    let id = *mids.entry(k).or_insert_with(|| {
                        let id = self.midpoint(k[0], k[1], 0.5);
                        self.split_edge(k[0], k[1], &[id]);
                        id
                    });
                    a.lerp(&b, 0.5, id)
                })
                .collect();
            let mut made: Vec<Vec<Corner>> = vec![];
            if n == 3 {
                made.extend((0..3).map(|i| vec![c[i], mid[i], mid[(i + 2) % 3]]));
                made.push(mid);
            } else {
                let w = 1.0 / n as f32;
                let parts: Vec<(u32, f32)> = c.iter().map(|c| (c.point, w)).collect();
                let p = self.blend(&parts);
                let id = self.add(p);
                let center = Corner::mix(id, c.iter().map(|c| (c, w)));
                made.extend((0..n).map(|i| vec![c[i], mid[i], center, mid[(i + n - 1) % n]]));
            }
            for corners in made {
                let piece = Face {
                    corners,
                    tags: face.tags,
                };
                if let Some(slot) = slots.next() {
                    self.faces[slot as usize] = piece;
                    out.push(slot);
                } else {
                    self.faces.push(piece);
                    out.push(self.faces.len() as u32 - 1);
                }
            }
        }
        let done: HashSet<u32> = out.iter().copied().collect();
        for f in (0..self.faces.len() as u32).filter(|f| !set.contains(f) && !done.contains(f)) {
            insert(&mut self.faces[f as usize], |k| {
                mids.get(&k).map(|m| vec![(*m, 0.5)])
            });
        }
        out
    }

    /// Catmull-Clark subdivision: the shape becomes smooth, creases keep edges sharp.
    pub fn smooth_subdivide(&mut self, levels: u32) -> Result<()> {
        count("levels", levels, 1, 6)?;
        let corners: usize = self.faces.iter().map(|f| f.corners.len()).sum();
        room(corners * 4usize.pow(levels - 1))?;
        self.change(|m| {
            for _ in 0..levels {
                m.catmull_clark();
            }
            Ok(())
        })
    }

    fn catmull_clark(&mut self) {
        let map = self.edges_map();
        let old = self.points.len();
        let place: Vec<Vec3> = self.points.iter().map(|p| p.at).collect();
        let centers: Vec<u32> = (0..self.faces.len())
            .map(|f| {
                let c = &self.faces[f].corners;
                let w = 1.0 / c.len() as f32;
                let parts: Vec<(u32, f32)> = c.iter().map(|c| (c.point, w)).collect();
                let p = self.blend(&parts);
                self.add(p)
            })
            .collect();
        // Per point: number of faces, face points, edge midpoints, and its sharp edges.
        let mut ring: Vec<(f32, Vec3)> = vec![(0.0, Vec3::ZERO); old];
        for (f, face) in self.faces.iter().enumerate() {
            for c in &face.corners {
                let r = &mut ring[c.point as usize];
                r.0 += 1.0;
                r.1 += self.at(centers[f]);
            }
        }
        let mut spokes: Vec<(f32, Vec3)> = vec![(0.0, Vec3::ZERO); old];
        let mut hard: Vec<Vec<(u32, f32)>> = vec![vec![]; old];
        let mut mids: HashMap<[u32; 2], u32> = HashMap::new();
        let mut creases = HashMap::new();
        for g in map.groups() {
            let [a, b] = g[0].key;
            let crease = if g.len() == 2 {
                self.creases.get(&g[0].key).copied().unwrap_or(0.0)
            } else {
                f32::MAX
            };
            let id = self.midpoint(a, b, 0.5);
            let flat = self.at(id);
            for (p, q) in [(a, b), (b, a)] {
                let s = &mut spokes[p as usize];
                s.0 += 1.0;
                s.1 += flat;
                if crease > 0.0 {
                    hard[p as usize].push((q, crease));
                }
            }
            if crease < 1.0 {
                let faces =
                    self.at(centers[g[0].face as usize]) + self.at(centers[g[1].face as usize]);
                let round = (place[a as usize] + place[b as usize] + faces) * 0.25;
                self.points[id as usize].at = round.lerp(flat, crease);
            }
            self.split_edge(a, b, &[id]);
            if g.len() == 2 && crease > 1.0 {
                creases.insert(key(a, id), crease - 1.0);
                creases.insert(key(id, b), crease - 1.0);
            }
            mids.insert(g[0].key, id);
        }
        self.creases = creases;
        for i in 0..old {
            let p = place[i];
            let (n, s) = (ring[i].0, spokes[i]);
            let mut round = p;
            if n > 0.0 && s.0 > 0.0 {
                let k = s.0;
                round = (ring[i].1 / n + s.1 / k * 2.0 + p * (k - 3.0)) / k;
            }
            self.points[i].at = match hard[i].as_slice() {
                [] | [_] => round,
                [a, b] => {
                    let line = p * 0.75 + (place[a.0 as usize] + place[b.0 as usize]) * 0.125;
                    round.lerp(line, (a.1 * 0.5 + b.1 * 0.5).min(1.0))
                }
                _ => {
                    let mean =
                        hard[i].iter().map(|h| h.1.min(1.0)).sum::<f32>() / hard[i].len() as f32;
                    round.lerp(p, mean)
                }
            };
        }
        let faces = std::mem::take(&mut self.faces);
        for (f, face) in faces.iter().enumerate() {
            let c = &face.corners;
            let n = c.len();
            let center = Corner::mix(centers[f], c.iter().map(|c| (c, 1.0 / n as f32)));
            let mid = |i: usize| {
                let (a, b) = (c[i % n], c[(i + 1) % n]);
                a.lerp(&b, 0.5, mids[&key(a.point, b.point)])
            };
            self.faces.extend((0..n).map(|i| Face {
                corners: vec![c[i], mid(i), center, mid(i + n - 1)],
                tags: face.tags,
            }));
        }
    }

    /// Edge sharpness for `smooth_subdivide`: 0 smooth, 1 sharp for one level, and so on.
    pub fn crease(&mut self, edges: &[[u32; 2]], amount: f32) -> Result<()> {
        number("amount", amount, 0.0, 10.0)?;
        for e in self.pick_edges(edges, &self.edges_map())? {
            if amount > 0.0 {
                self.creases.insert(e, amount);
            } else {
                self.creases.remove(&e);
            }
        }
        Ok(())
    }

    /// Add a loop cut across the row of quads that `edge` belongs to.
    pub fn loop_cut(&mut self, edge: [u32; 2], cuts: u32, slide: f32) -> Result<Vec<[u32; 2]>> {
        count("cuts", cuts, 1, 1000)?;
        number("slide", slide, -0.999, 0.999)?;
        let map = self.edges_map();
        let start = self.pick_edges(&[edge], &map)?[0];
        // Every edge is given a parallel direction so that the cuts do not cross.
        let mut ring: HashMap<[u32; 2], [u32; 2]> = HashMap::from([(start, [edge[0], edge[1]])]);
        let mut order = vec![start];
        let mut k = 0;
        while k < order.len() {
            let way = ring[&order[k]];
            for s in map.at(way[0], way[1]) {
                let c = &self.faces[s.face as usize].corners;
                if c.len() != 4 {
                    continue;
                }
                let i = s.corner as usize;
                let (near, far) = (c[(i + 3) % 4].point, c[(i + 2) % 4].point);
                let across = if c[i].point == way[0] {
                    [near, far]
                } else {
                    [far, near]
                };
                ring.entry(key(near, far)).or_insert_with(|| {
                    order.push(key(near, far));
                    across
                });
            }
            k += 1;
        }
        let quads = |f: &Face| -> Option<usize> {
            let c = &f.corners;
            if c.len() != 4 {
                return None;
            }
            let on = |i: usize| ring.contains_key(&key(c[i % 4].point, c[(i + 1) % 4].point));
            (0..2).find(|i| on(*i) && on(i + 2))
        };
        for f in &self.faces {
            let c = &f.corners;
            if c.len() == 4
                && (0..4).all(|i| ring.contains_key(&key(c[i].point, c[(i + 1) % 4].point)))
            {
                return Err(Error::new(
                    "This row of faces crosses itself; choose another edge or use subdivide",
                ));
            }
        }
        let step = 1.0 / (cuts + 1) as f32;
        let at: Vec<f32> = (1..=cuts).map(|i| (i as f32 + slide) * step).collect();
        room(self.faces.len() + order.len() * cuts as usize)?;
        let mut made = vec![];
        self.change(|m| {
            let mut mids: HashMap<[u32; 2], Vec<u32>> = HashMap::new();
            for k in &order {
                let [a, b] = ring[k];
                let ids: Vec<u32> = at.iter().map(|t| m.midpoint(a, b, *t)).collect();
                m.split_edge(a, b, &ids);
                mids.insert(*k, ids);
            }
            // The cut point on edge (a, b) with its fractional distance from a.
            let along = |a: u32, b: u32| {
                let k = key(a, b);
                mids.get(&k).map(|ids| {
                    let mut l: Vec<(u32, f32)> =
                        ids.iter().copied().zip(at.iter().copied()).collect();
                    if ring[&k][0] != a {
                        l.reverse();
                        for x in &mut l {
                            x.1 = 1.0 - x.1;
                        }
                    }
                    l
                })
            };
            for f in 0..m.faces.len() {
                let Some(i) = quads(&m.faces[f]) else {
                    insert(&mut m.faces[f], |k| along(k[0], k[1]));
                    continue;
                };
                let face = m.faces[f].clone();
                let c = |k: usize| face.corners[(i + k) % 4];
                let (a, b, d, e) = (c(0), c(1), c(2), c(3));
                let (Some(low), Some(high)) = (along(a.point, b.point), along(e.point, d.point))
                else {
                    continue;
                };
                let mut last = (a, e);
                let mut strips = vec![];
                for (l, h) in low.iter().zip(&high) {
                    let now = (a.lerp(&b, l.1, l.0), e.lerp(&d, h.1, h.0));
                    strips.push(vec![last.0, now.0, now.1, last.1]);
                    made.push([l.0, h.0]);
                    last = now;
                }
                strips.push(vec![last.0, b, d, last.1]);
                let mut strips = strips.into_iter().map(|corners| Face {
                    corners,
                    tags: face.tags,
                });
                m.faces[f] = strips.next().unwrap_or_default();
                m.faces.extend(strips);
            }
            Ok(())
        })?;
        // New points are added at the end and none are dropped, so the indices stay.
        Ok(made)
    }
}

/// Insert points into the edges of a face. `find(key)` gives the points and their fractional
/// distance from `key[0]`.
pub(crate) fn insert(face: &mut Face, find: impl Fn([u32; 2]) -> Option<Vec<(u32, f32)>>) {
    let n = face.corners.len();
    let mut out: Vec<Corner> = Vec::with_capacity(n);
    for i in 0..n {
        let (a, b) = (face.corners[i], face.corners[(i + 1) % n]);
        out.push(a);
        let k = key(a.point, b.point);
        if let Some(mut list) = find(k) {
            if k[0] != a.point {
                list.reverse();
                for x in &mut list {
                    x.1 = 1.0 - x.1;
                }
            }
            out.extend(list.iter().map(|(p, t)| a.lerp(&b, *t, *p)));
        }
    }
    face.corners = out;
}
