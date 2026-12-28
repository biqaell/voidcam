//! Cuts, duplicates, joins, and cleans up meshes.

use crate::caster::Caster;
use crate::mesh::{
    Corner, EditMesh, Face, cluster, count, degrees_between, direction, finite, key, newell,
    number, room, sides,
};
use crate::tri;
use crate::uv::{box_uv, shells};
use panggung_core::glam::{Affine3A, Quat, Vec2, Vec3};
use panggung_core::{Error, Result};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The part `slice` keeps; Above = the side the plane's normal points to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    Both,
    Above,
    Below,
}
names!(Keep, "Keep", Both, Above, Below);

impl EditMesh {
    /// Cut with an infinite plane. `fill` closes the cut.
    pub fn slice(&mut self, point: Vec3, normal: Vec3, keep: Keep, fill: bool) -> Result<Vec<u32>> {
        finite("point", point)?;
        let n = direction("normal", normal)?;
        if keep == Keep::Both && fill {
            return Err(Error::new(
                "fill only applies to Keep Above or Below; with Both the two sides stay joined",
            ));
        }
        self.edit(|m| {
            let (lo, hi) = m.bounds();
            let slack = (hi - lo).length() * 1e-6;
            let mut far: Vec<f32> = m
                .points
                .iter()
                .map(|p| {
                    let d = (p.at - point).dot(n);
                    if d.abs() <= slack { 0.0 } else { d }
                })
                .collect();
            let mut mids: HashMap<[u32; 2], u32> = HashMap::new();
            let mut done = vec![];
            let mut queue: Vec<Face> = std::mem::take(&mut m.faces);
            queue.reverse();
            while let Some(f) = queue.pop() {
                let side = |c: &Corner| far[c.point as usize];
                let above = f.corners.iter().any(|c| side(c) > 0.0);
                let below = f.corners.iter().any(|c| side(c) < 0.0);
                if !(above && below) {
                    let up = above
                        || (!below && newell(&m.positions(&f)).dot(n) < 0.0);
                    done.push((f, up));
                    continue;
                }
                let signs: Vec<bool> = f
                    .corners
                    .iter()
                    .map(side)
                    .filter(|d| *d != 0.0)
                    .map(|d| d > 0.0)
                    .collect();
                let turns = (0..signs.len())
                    .filter(|i| signs[*i] != signs[(i + 1) % signs.len()])
                    .count();
                if turns > 2 {
                    // A concave face that is cut several times: split it first, then cut each of
                    // its triangles.
                    for t in tri::polygon(&m.positions(&f)).into_iter().rev() {
                        queue.push(Face {
                            corners: t.map(|i| f.corners[i as usize]).to_vec(),
                            tags: f.tags,
                        });
                    }
                    continue;
                }
                let (mut top, mut bottom) = (vec![], vec![]);
                for i in 0..f.corners.len() {
                    let (a, b) = (f.corners[i], f.corners[(i + 1) % f.corners.len()]);
                    let (da, db) = (far[a.point as usize], far[b.point as usize]);
                    if da >= 0.0 {
                        top.push(a);
                    }
                    if da <= 0.0 {
                        bottom.push(a);
                    }
                    if da * db < 0.0 {
                        let k = key(a.point, b.point);
                        let mid = *mids.entry(k).or_insert_with(|| {
                            let (d0, d1) = (far[k[0] as usize], far[k[1] as usize]);
                            let id = m.midpoint(k[0], k[1], d0 / (d0 - d1));
                            m.split_edge(k[0], k[1], &[id]);
                            far.push(0.0);
                            id
                        });
                        let c = a.lerp(&b, da / (da - db), mid);
                        top.push(c);
                        bottom.push(c);
                    }
                }
                for (corners, up) in [(top, true), (bottom, false)] {
                    done.push((
                        Face {
                            corners,
                            tags: f.tags,
                        },
                        up,
                    ));
                }
            }
            m.faces = done
                .into_iter()
                .filter(|(_, up)| match keep {
                    Keep::Both => true,
                    Keep::Above => *up,
                    Keep::Below => !*up,
                })
                .map(|(f, _)| f)
                .collect();
            if m.faces.is_empty() {
                return Err(Error::new(
                    "The whole mesh is on the discarded side; move point or flip normal",
                ));
            }
            if !fill {
                return Ok(vec![]);
            }
            let map = m.edges_map();
            let flat = |p: u32| far[p as usize] == 0.0;
            let edges: Vec<(u32, u32)> = map
                .groups()
                .filter(|g| g.len() == 1 && g[0].key.iter().all(|p| flat(*p)))
                .map(|g| {
                    let c = &m.faces[g[0].face as usize].corners;
                    let i = g[0].corner as usize;
                    (c[(i + 1) % c.len()].point, c[i].point)
                })
                .collect();
            let total = edges.len();
            let loops = crate::select::trace(edges);
            if loops.iter().map(Vec::len).sum::<usize>() < total {
                return Err(Error::new(
                    "The cut does not form a closed loop because this mesh has holes; use fill_holes first or fill = false",
                ));
            }
            sides(total)?;
            let out = if keep == Keep::Above { -n } else { n };
            Ok(m.fill_flat(&loops, out))
        })
    }

    /// Close coplanar loops (may be nested) with faces that face `n`.
    fn fill_flat(&mut self, loops: &[Vec<u32>], n: Vec3) -> Vec<u32> {
        let at: Vec<Vec3> = loops.iter().flatten().map(|p| self.at(*p)).collect();
        let mut flat = tri::flatten(&at, n).into_iter();
        let rings: Vec<_> = loops
            .iter()
            .map(|l| flat.by_ref().take(l.len()).collect::<Vec<_>>())
            .collect();
        let uv: Vec<Vec2> = at.iter().map(|p| box_uv(n, *p)).collect();
        let (lo, hi) = uv
            .iter()
            .fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        let span = (hi - lo).max_element().max(1e-12);
        let first = self.faces.len() as u32;
        for piece in tri::fill(&rings) {
            let corners = piece
                .into_iter()
                .map(|(l, k)| {
                    let p = loops[l][k];
                    let uv = (box_uv(n, self.at(p)) - (lo + hi) * 0.5) / span + 0.5;
                    Corner::new(p, uv)
                })
                .collect();
            self.faces.push(Face { corners, tags: 0 });
        }
        (first..self.faces.len() as u32).collect()
    }

    /// Add a mirrored copy. Points near the plane are snapped to it and shared.
    pub fn mirror(&mut self, point: Vec3, normal: Vec3, weld: f32) -> Result<()> {
        finite("point", point)?;
        let n = direction("normal", normal)?;
        number("weld", weld, 0.0, f32::MAX)?;
        room(self.points.len().max(self.faces.len()) * 2)?;
        self.change(|m| {
            let mut slot = vec![];
            for i in 0..m.points.len() {
                let p = m.points[i];
                let d = (p.at - point).dot(n);
                slot.push(if d.abs() <= weld {
                    m.points[i].at = p.at - n * d;
                    i as u32
                } else {
                    m.add(p.moved(p.at - n * (2.0 * d)))
                });
            }
            // A face lying in the mirror plane would become a partition inside the solid.
            m.faces
                .retain(|f| f.corners.iter().any(|c| slot[c.point as usize] != c.point));
            let copies: Vec<Face> = m
                .faces
                .iter()
                .map(|f| Face {
                    corners: f
                        .corners
                        .iter()
                        .rev()
                        .map(|c| c.on(slot[c.point as usize]))
                        .collect(),
                    tags: f.tags,
                })
                .collect();
            m.faces.extend(copies);
            let edges: Vec<[u32; 2]> = m.sharp.iter().chain(m.creases.keys()).copied().collect();
            for [a, b] in edges {
                m.copy_edge([a, b], [slot[a as usize], slot[b as usize]]);
            }
            Ok(())
        })
    }

    /// `amount` copies in total (including the original), each shifted by `offset`.
    pub fn array(&mut self, amount: u32, offset: Vec3) -> Result<()> {
        finite("offset", offset)?;
        self.repeat(amount, |i| Affine3A::from_translation(offset * i as f32))
    }

    /// Copies in a circle. 360 degrees is divided evenly; with less, the last copy is exactly at
    /// the end of the arc.
    pub fn array_radial(
        &mut self,
        amount: u32,
        center: Vec3,
        axis: Vec3,
        degrees: f32,
    ) -> Result<()> {
        finite("center", center)?;
        let axis = direction("axis", axis)?;
        number("degrees", degrees, -360.0, 360.0)?;
        let gaps = if degrees.abs() >= 360.0 {
            amount
        } else {
            amount.saturating_sub(1).max(1)
        };
        self.repeat(amount, |i| {
            let q = Quat::from_axis_angle(axis, (degrees * i as f32 / gaps as f32).to_radians());
            Affine3A::from_rotation_translation(q, center - q * center)
        })
    }

    fn repeat(&mut self, amount: u32, place: impl Fn(u32) -> Affine3A) -> Result<()> {
        count("count", amount, 1, 100_000)?;
        room(self.points.len().max(self.faces.len()) * amount as usize)?;
        let one = self.clone();
        self.change(|m| (1..amount).try_for_each(|i| m.append(&one, place(i))))
    }

    /// Join another mesh as it is (without merging volumes; use `boolean` for that).
    pub fn join(&mut self, other: &Self, transform: Affine3A) -> Result<()> {
        solid(transform)?;
        self.change(|m| m.append(other, transform))
    }

    pub(crate) fn append(&mut self, other: &Self, by: Affine3A) -> Result<()> {
        room(self.points.len().max(self.faces.len()) + other.points.len().max(other.faces.len()))?;
        let mut baked;
        let mut other = other;
        if self.faces.is_empty() {
            self.smooth = other.smooth;
        } else if self.smooth != other.smooth {
            self.bake_sharp();
            baked = other.clone();
            baked.bake_sharp();
            other = &baked;
        }
        let mut bits = vec![];
        for name in &other.tags {
            let i = self
                .tags
                .iter()
                .position(|t| t == name)
                .unwrap_or(self.tags.len());
            if i == self.tags.len() {
                if i == 64 {
                    return Err(Error::new("The two meshes together have more than 64 tags"));
                }
                self.tags.push(name.clone());
            }
            bits.push(i);
        }
        let tags = |t: u64| {
            bits.iter()
                .enumerate()
                .filter(|(from, _)| t >> from & 1 == 1)
                .fold(0, |out, (_, to)| out | 1 << to)
        };
        let base = self.points.len() as u32;
        let flip = by.matrix3.determinant() < 0.0;
        for p in &other.points {
            let mut q = p.moved(by.transform_point3(p.at));
            q.tags = tags(p.tags);
            self.points.push(q);
        }
        for f in &other.faces {
            let mut f = f.clone();
            f.tags = tags(f.tags);
            for c in &mut f.corners {
                c.point += base;
            }
            if flip {
                f.corners.reverse();
            }
            self.faces.push(f);
        }
        self.sharp
            .extend(other.sharp.iter().map(|e| e.map(|p| p + base)));
        self.creases
            .extend(other.creases.iter().map(|(e, v)| (e.map(|p| p + base), *v)));
        Ok(())
    }

    /// Turn the angle rule into explicit sharp edges, so that two meshes with different rules can
    /// be joined.
    pub(crate) fn bake_sharp(&mut self) {
        let list: Vec<[u32; 2]> = self
            .edges_map()
            .groups()
            .filter(|g| self.fold(g).is_some_and(|a| a > self.smooth))
            .map(|g| g[0].key)
            .collect();
        self.sharp.extend(list);
        self.smooth = 180.0;
    }

    /// Move the selected faces to a new mesh.
    pub fn separate(&mut self, faces: &[u32]) -> Result<Self> {
        let set: HashSet<u32> = self.pick_faces(faces)?.into_iter().collect();
        let mut out = self.clone();
        self.delete_faces(faces)?;
        let mut i = 0;
        out.faces.retain(|_| {
            i += 1;
            set.contains(&(i - 1))
        });
        out.clean();
        Ok(out)
    }

    pub fn delete_faces(&mut self, faces: &[u32]) -> Result<()> {
        let faces = self.pick_faces(faces)?;
        if faces.len() == self.faces.len() {
            return Err(Error::new(
                "All faces are selected, so the mesh would be empty; narrow the selection",
            ));
        }
        self.change(|m| {
            for f in faces {
                m.faces[f as usize].corners.clear();
            }
            Ok(())
        })
    }

    /// Merge points at most `distance` apart into their average.
    pub fn weld(&mut self, points: Option<&[u32]>, distance: f32) -> Result<()> {
        number("distance", distance, 0.0, f32::MAX)?;
        let points = self.some_points(points)?;
        self.change(|m| {
            let at: Vec<Vec3> = points.iter().map(|p| m.at(*p)).collect();
            let mut near = cluster(&at, distance);
            let mut set = crate::mesh::Union::new(m.points.len());
            let mut sums: BTreeMap<u32, (Vec3, f32)> = BTreeMap::new();
            for (i, p) in points.iter().enumerate() {
                let r = points[near.root(i as u32) as usize];
                set.join(r, *p);
                let s = sums.entry(r).or_default();
                s.0 += at[i];
                s.1 += 1.0;
            }
            let ring = |f: &Face| {
                let mut p: Vec<u32> = f.corners.iter().map(|c| c.point).collect();
                p.sort_unstable();
                p
            };
            let before: Vec<Vec<u32>> = m.faces.iter().map(ring).collect();
            for (r, (sum, n)) in sums {
                let root = set.root(r);
                if n > 1.0 {
                    m.points[root as usize].at = sum / n;
                }
            }
            m.merge(&mut set);
            // Two back-to-back faces that have just met are a partition inside the solid; two-sided
            // sheets that already shared points before are left alone.
            let mut twins: HashMap<Vec<u32>, Vec<usize>> = HashMap::new();
            for i in 0..m.faces.len() {
                let k = ring(&m.faces[i]);
                if k.windows(2).any(|w| w[0] == w[1]) {
                    continue;
                }
                let list = twins.entry(k).or_default();
                let n = m.normal(i as u32);
                let twin = list
                    .iter()
                    .position(|j| before[*j] != before[i] && m.normal(*j as u32).dot(n) < 0.0);
                match twin {
                    Some(t) => {
                        let j = list.swap_remove(t);
                        m.faces[i].corners.clear();
                        m.faces[j].corners.clear();
                    }
                    None => list.push(i),
                }
            }
            Ok(())
        })
    }

    pub fn transform(&mut self, points: Option<&[u32]>, transform: Affine3A) -> Result<()> {
        let list = self.some_points(points)?;
        if points.is_none() {
            solid(transform)?;
        }
        self.change(|m| {
            for p in list {
                let p = &mut m.points[p as usize];
                p.at = transform.transform_point3(p.at);
            }
            if points.is_none() && transform.matrix3.determinant() < 0.0 {
                for f in &mut m.faces {
                    f.corners.reverse();
                }
            }
            Ok(())
        })
    }

    pub fn set_point(&mut self, point: u32, position: Vec3) -> Result<()> {
        self.pick_points(&[point])?;
        finite("position", position)?;
        self.points[point as usize].at = position;
        Ok(())
    }

    pub fn flip(&mut self, faces: Option<&[u32]>) -> Result<()> {
        for f in self.some_faces(faces)? {
            self.faces[f as usize].corners.reverse();
        }
        Ok(())
    }

    /// Make connected faces agree in direction, then face them outward; a cavity inside a solid
    /// faces its cavity.
    pub fn orient(&mut self) -> Result<()> {
        let map = self.edges_map();
        let mut near: Vec<Vec<(u32, bool)>> = vec![vec![]; self.faces.len()];
        for g in map.groups() {
            if let [a, b] = g {
                let start = |s: &crate::mesh::Side| {
                    self.faces[s.face as usize].corners[s.corner as usize].point
                };
                let same = start(a) == start(b);
                near[a.face as usize].push((b.face, same));
                near[b.face as usize].push((a.face, same));
            }
        }
        let mut turn: Vec<Option<bool>> = vec![None; self.faces.len()];
        for seed in 0..self.faces.len() {
            if turn[seed].is_some() {
                continue;
            }
            turn[seed] = Some(false);
            let mut stack = vec![seed as u32];
            while let Some(f) = stack.pop() {
                let own = turn[f as usize] == Some(true);
                for (g, same) in &near[f as usize] {
                    if turn[*g as usize].is_none() {
                        turn[*g as usize] = Some(own != *same);
                        stack.push(*g);
                    }
                }
            }
        }
        for (f, t) in self.faces.iter_mut().zip(turn) {
            if t == Some(true) {
                f.corners.reverse();
            }
        }
        let mut set = shells(self);
        let mut groups: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for i in 0..self.faces.len() {
            groups.entry(set.root(i as u32)).or_default().push(i);
        }
        let (lo, hi) = self.bounds();
        let middle = (lo + hi) * 0.5;
        let parts: Vec<(Vec<usize>, Self)> = groups
            .into_values()
            .map(|list| {
                let part = self.subset(&list);
                (list, part)
            })
            .collect();
        let casters: Vec<Option<Caster>> = parts
            .iter()
            .map(|(_, m)| (parts.len() > 1 && m.is_closed()).then(|| Caster::of(m)))
            .collect();
        for (i, (list, m)) in parts.iter().enumerate() {
            let outward = if m.is_closed() {
                let p = m.points[0].at.as_dvec3();
                let depth = casters
                    .iter()
                    .enumerate()
                    .filter(|(j, c)| {
                        *j != i && c.as_ref().is_some_and(|c| c.winding(p).abs() > 0.5)
                    })
                    .count();
                (m.volume() >= 0.0) == (depth % 2 == 0)
            } else {
                // Open sheet: away from the center of the mesh.
                m.faces
                    .iter()
                    .map(|f| {
                        let p = m.positions(f);
                        newell(&p).dot(p[0] - middle)
                    })
                    .sum::<f32>()
                    >= 0.0
            };
            if !outward {
                for f in list {
                    self.faces[*f].corners.reverse();
                }
            }
        }
        Ok(())
    }

    /// A copy of some of the faces with only the points they use.
    fn subset(&self, faces: &[usize]) -> Self {
        let mut slot: HashMap<u32, u32> = HashMap::new();
        let mut out = Self::default();
        for i in faces {
            let mut f = self.faces[*i].clone();
            for c in &mut f.corners {
                c.point = *slot
                    .entry(c.point)
                    .or_insert_with(|| out.add(self.points[c.point as usize]));
            }
            out.faces.push(f);
        }
        out
    }

    /// Folds above this angle look sharp. Clears sharp edges that were set before.
    pub fn shade(&mut self, degrees: f32) -> Result<()> {
        number("degrees", degrees, 0.0, 180.0)?;
        self.smooth = degrees;
        self.sharp.clear();
        Ok(())
    }

    pub fn sharp(&mut self, edges: &[[u32; 2]], on: bool) -> Result<()> {
        let map = self.edges_map();
        let edges = self.pick_edges(edges, &map)?;
        if !on
            && edges.iter().any(|e| {
                self.fold(map.at(e[0], e[1]))
                    .is_some_and(|a| a > self.smooth)
            })
        {
            // This edge is sharp because of its angle; the angle rule is frozen so that edges can
            // be exempted one by one.
            self.bake_sharp();
        }
        for e in edges {
            if on {
                self.sharp.insert(e);
            } else {
                self.sharp.remove(&e);
            }
        }
        Ok(())
    }

    pub fn triangulate(&mut self, faces: Option<&[u32]>) -> Result<Vec<u32>> {
        let faces = self.some_faces(faces)?;
        room(self.triangle_count())?;
        self.edit(|m| {
            let mut out = vec![];
            for f in faces {
                let face = std::mem::take(&mut m.faces[f as usize]);
                for (i, t) in tri::polygon(&m.positions(&face)).into_iter().enumerate() {
                    let piece = Face {
                        corners: t.map(|k| face.corners[k as usize]).to_vec(),
                        tags: face.tags,
                    };
                    if i == 0 {
                        m.faces[f as usize] = piece;
                        out.push(f);
                    } else {
                        m.faces.push(piece);
                        out.push(m.faces.len() as u32 - 1);
                    }
                }
            }
            Ok(out)
        })
    }

    /// Join pairs of triangles whose fold is at most `angle` into convex quads.
    pub fn quads(&mut self, angle: f32) -> Result<Vec<u32>> {
        number("angle", angle, 0.0, 180.0)?;
        self.edit(|m| {
            let mut pairs = vec![];
            for g in m.edges_map().groups() {
                let [a, b] = g else { continue };
                let (fa, fb) = (&m.faces[a.face as usize], &m.faces[b.face as usize]);
                if fa.corners.len() != 3
                    || fb.corners.len() != 3
                    || fa.tags != fb.tags
                    || fa.corners[a.corner as usize].point == fb.corners[b.corner as usize].point
                    || m.sharp.contains(&a.key)
                    || m.uv_split(*a, *b)
                    || m.fold(g).is_none_or(|f| f > angle)
                {
                    continue;
                }
                let c = |f: &Face, i: u32| f.corners[(i % 3) as usize];
                let quad = vec![
                    c(fa, a.corner + 1),
                    c(fa, a.corner + 2),
                    c(fa, a.corner),
                    c(fb, b.corner + 2),
                ];
                let p: Vec<Vec3> = quad.iter().map(|c| m.at(c.point)).collect();
                let n = newell(&p).normalize_or_zero();
                let mut skew = 0.0f32;
                let mut convex = true;
                for i in 0..4 {
                    let (u, v) = (p[(i + 1) % 4] - p[i], p[(i + 3) % 4] - p[i]);
                    convex &= u.cross(v).dot(n) > u.length() * v.length() * 1e-3;
                    skew = skew.max((degrees_between(u, v) - 90.0).abs());
                }
                if convex {
                    pairs.push((skew, a.face, b.face, quad));
                }
            }
            pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then((a.1, a.2).cmp(&(b.1, b.2))));
            let mut used = vec![false; m.faces.len()];
            let mut out = vec![];
            for (_, a, b, quad) in pairs {
                if used[a as usize] || used[b as usize] {
                    continue;
                }
                (used[a as usize], used[b as usize]) = (true, true);
                m.faces[a as usize].corners = quad;
                m.faces[b as usize].corners.clear();
                out.push(a);
            }
            Ok(out)
        })
    }

    /// Split each face into a fan of triangles around a center point shifted by `depth`.
    pub fn poke(&mut self, faces: &[u32], depth: f32) -> Result<Vec<u32>> {
        number("depth", depth, f32::MIN, f32::MAX)?;
        let faces = self.pick_faces(faces)?;
        self.edit(|m| {
            let mut out = vec![];
            for f in faces {
                let n = m.normal(f);
                let face = std::mem::take(&mut m.faces[f as usize]);
                let w = 1.0 / face.corners.len() as f32;
                let parts: Vec<(u32, f32)> = face.corners.iter().map(|c| (c.point, w)).collect();
                let mut p = m.blend(&parts);
                p.at += n * depth;
                let id = m.add(p);
                let middle = Corner::mix(id, face.corners.iter().map(|c| (c, w)));
                for i in 0..face.corners.len() {
                    let next = face.corners[(i + 1) % face.corners.len()];
                    m.faces.push(Face {
                        corners: vec![face.corners[i], next, middle],
                        tags: face.tags,
                    });
                    out.push(m.faces.len() as u32 - 1);
                }
            }
            Ok(out)
        })
    }
}

fn solid(t: Affine3A) -> Result<()> {
    if t.is_finite() && t.matrix3.determinant() != 0.0 {
        return Ok(());
    }
    Err(Error::new(
        "transform makes the mesh flat (scale 0) or contains invalid numbers",
    ))
}
