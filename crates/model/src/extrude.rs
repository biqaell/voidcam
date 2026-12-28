//! Pulls, shrinks, thickens, and connects faces.

use crate::curve::{all_finite, frames};
use crate::mesh::{
    Corner, EditMesh, Face, Union, count, direction, finite, key, number, positive, room,
};
use panggung_core::glam::{Mat3, Quat, Vec2, Vec3};
use panggung_core::{Error, Result};
use std::collections::{HashMap, HashSet};

/// The outer side of a group of faces: directed edge `a -> b` belonging to corner `corner` of face
/// `face`.
struct Rim {
    group: usize,
    face: u32,
    corner: usize,
    a: u32,
    b: u32,
    /// There is no other face across this edge.
    open: bool,
}

impl EditMesh {
    fn rims(&self, groups: &[Vec<u32>]) -> Vec<Rim> {
        let mut owner = vec![usize::MAX; self.faces.len()];
        for (g, faces) in groups.iter().enumerate() {
            for f in faces {
                owner[*f as usize] = g;
            }
        }
        let mut out = vec![];
        for g in self.edges_map().groups() {
            for s in g {
                let group = owner[s.face as usize];
                if group == usize::MAX
                    || g.iter().any(|o| o != s && owner[o.face as usize] == group)
                {
                    continue;
                }
                let c = &self.faces[s.face as usize].corners;
                let i = s.corner as usize;
                out.push(Rim {
                    group,
                    face: s.face,
                    corner: i,
                    a: c[i].point,
                    b: c[(i + 1) % c.len()].point,
                    open: g.len() == 1,
                });
            }
        }
        out
    }

    /// The direction in which each point of the group moves so that all its faces shift by 1.
    fn even_normals(&self, faces: &[u32]) -> HashMap<u32, Vec3> {
        let mut sum: HashMap<u32, (Vec3, Vec<Vec3>)> = HashMap::new();
        for f in faces {
            let n = self.normal(*f);
            let p = self.positions(&self.faces[*f as usize]);
            for (k, c) in self.faces[*f as usize].corners.iter().enumerate() {
                let (a, b) = (
                    p[(k + p.len() - 1) % p.len()] - p[k],
                    p[(k + 1) % p.len()] - p[k],
                );
                let e = sum.entry(c.point).or_default();
                e.0 += n * a.cross(b).length().atan2(a.dot(b));
                e.1.push(n);
            }
        }
        sum.into_iter()
            .map(|(p, (total, list))| {
                let n = total.normalize_or_zero();
                let lean = list.iter().map(|m| n.dot(*m)).sum::<f32>() / list.len() as f32;
                (p, n / lean.max(0.3))
            })
            .collect()
    }

    pub(crate) fn copy_edge(&mut self, from: [u32; 2], to: [u32; 2]) {
        if self.sharp.contains(&key(from[0], from[1])) {
            self.sharp.insert(key(to[0], to[1]));
        }
        if let Some(c) = self.creases.get(&key(from[0], from[1])).copied() {
            self.creases.insert(key(to[0], to[1]), c);
        }
    }

    /// The core of every pull: each group of faces is moved through `layers` layers, with walls
    /// built on its outer edge. An open sheet without neighbors gets a base, so it becomes a solid.
    fn raise(
        &mut self,
        groups: &[Vec<u32>],
        layers: usize,
        place: impl Fn(usize, usize, u32, Vec3) -> Vec3,
    ) -> Result<Vec<u32>> {
        let rims = self.rims(groups);
        if rims.is_empty() {
            return Err(Error::new(
                "This selection covers the whole closed solid, so there is no edge to pull from. Select only some of its faces",
            ));
        }
        room(self.faces.len() + rims.len() * layers)?;
        // Islands within the same group are checked separately: only those that are truly loose get
        // a base.
        let mut island = Union::new(self.faces.len());
        let mut owner = vec![usize::MAX; self.faces.len()];
        for (g, faces) in groups.iter().enumerate() {
            for f in faces {
                owner[*f as usize] = g;
            }
        }
        for g in self.edges_map().groups() {
            for s in &g[1..] {
                let (a, b) = (owner[g[0].face as usize], owner[s.face as usize]);
                if a == b && a != usize::MAX {
                    island.join(g[0].face, s.face);
                }
            }
        }
        let mut attached = HashSet::new();
        for r in rims.iter().filter(|r| !r.open) {
            attached.insert(island.root(r.face));
        }
        let size = {
            let (lo, hi) = self.bounds();
            (hi - lo).length() * 1e-7
        };
        let mut stacks: HashMap<(usize, u32), Vec<u32>> = HashMap::new();
        for (g, faces) in groups.iter().enumerate() {
            for f in faces {
                for k in 0..self.faces[*f as usize].corners.len() {
                    let p = self.faces[*f as usize].corners[k].point;
                    if stacks.contains_key(&(g, p)) {
                        continue;
                    }
                    let base = self.points[p as usize];
                    let mut stack = vec![p];
                    for layer in 1..=layers {
                        let at = place(layer, g, p, base.at);
                        let last = stack[layer - 1];
                        // Points on the rotation axis do not move; they are reused so that no flat
                        // faces appear.
                        stack.push(if at.distance(self.at(last)) <= size {
                            last
                        } else {
                            self.add(base.moved(at))
                        });
                    }
                    stacks.insert((g, p), stack);
                }
            }
        }
        let mut backwards = HashSet::new();
        let mut lean: HashMap<u32, f32> = HashMap::new();
        for (g, faces) in groups.iter().enumerate() {
            for f in faces {
                let r = island.root(*f);
                if attached.contains(&r) {
                    continue;
                }
                let n = crate::mesh::newell(&self.positions(&self.faces[*f as usize]));
                let c = &self.faces[*f as usize].corners;
                let step: Vec3 = c
                    .iter()
                    .map(|c| {
                        let s = &stacks[&(g, c.point)];
                        self.at(s[1]) - self.at(s[0])
                    })
                    .sum();
                *lean.entry(r).or_default() += n.dot(step) / c.len() as f32;
            }
        }
        for (r, v) in lean {
            if v < 0.0 {
                backwards.insert(r);
            }
        }
        let mut walls = vec![];
        for r in &rims {
            let c = &self.faces[r.face as usize].corners;
            let (ca, cb) = (c[r.corner], c[(r.corner + 1) % c.len()]);
            let (sa, sb) = (&stacks[&(r.group, r.a)], &stacks[&(r.group, r.b)]);
            let width = self.at(r.a).distance(self.at(r.b));
            let density = ca.uv.distance(cb.uv) / width.max(1e-12);
            let flip = backwards.contains(&island.root(r.face));
            let mut v = 0.0;
            for l in 1..=layers {
                let rise = self.at(sa[l - 1]).distance(self.at(sa[l])) * density;
                let mut corners = vec![
                    Corner {
                        uv: Vec2::new(0.0, -v),
                        ..ca.on(sa[l - 1])
                    },
                    Corner {
                        uv: Vec2::new(width * density, -v),
                        ..cb.on(sb[l - 1])
                    },
                    Corner {
                        uv: Vec2::new(width * density, -v - rise),
                        ..cb.on(sb[l])
                    },
                    Corner {
                        uv: Vec2::new(0.0, -v - rise),
                        ..ca.on(sa[l])
                    },
                ];
                if flip {
                    corners.reverse();
                }
                walls.push(Face { corners, tags: 0 });
                v += rise;
            }
        }
        for (g, faces) in groups.iter().enumerate() {
            for f in faces {
                let r = island.root(*f);
                let mut face = self.faces[*f as usize].clone();
                let old = face.corners.clone();
                if !attached.contains(&r) {
                    let mut corners = old.clone();
                    if !backwards.contains(&r) {
                        corners.reverse();
                    }
                    walls.push(Face { corners, tags: 0 });
                }
                for c in &mut face.corners {
                    c.point = stacks[&(g, c.point)][layers];
                }
                for i in 0..old.len() {
                    let j = (i + 1) % old.len();
                    self.copy_edge(
                        [old[i].point, old[j].point],
                        [face.corners[i].point, face.corners[j].point],
                    );
                }
                if backwards.contains(&r) {
                    face.corners.reverse();
                }
                self.faces[*f as usize] = face;
            }
        }
        self.faces.extend(walls);
        Ok(groups.concat())
    }

    /// Pull one region along its normal. A negative amount = inward.
    pub fn extrude(&mut self, faces: &[u32], amount: f32) -> Result<Vec<u32>> {
        nonzero("amount", amount)?;
        let faces = self.pick_faces(faces)?;
        self.edit(|m| {
            let dir = m.even_normals(&faces);
            m.raise(&[faces], 1, |_, _, i, p| p + dir[&i] * amount)
        })
    }

    pub fn extrude_by(&mut self, faces: &[u32], offset: Vec3) -> Result<Vec<u32>> {
        finite("offset", offset)?;
        nonzero("offset length", offset.length())?;
        let faces = self.pick_faces(faces)?;
        self.edit(|m| m.raise(&[faces], 1, |_, _, _, p| p + offset))
    }

    /// Each face is pulled on its own along its normal.
    pub fn extrude_faces(&mut self, faces: &[u32], amount: f32) -> Result<Vec<u32>> {
        nonzero("amount", amount)?;
        let faces = self.pick_faces(faces)?;
        self.edit(|m| {
            let dirs: Vec<Vec3> = faces.iter().map(|f| m.normal(*f)).collect();
            let groups: Vec<Vec<u32>> = faces.iter().map(|f| vec![*f]).collect();
            m.raise(&groups, 1, |_, g, _, p| p + dirs[g] * amount)
        })
    }

    /// Pull along a path (positions relative to the center of the selection).
    pub fn extrude_along(
        &mut self,
        faces: &[u32],
        path: &[Vec3],
        scale: f32,
        twist: f32,
    ) -> Result<Vec<u32>> {
        all_finite("path", path)?;
        number("scale", scale, 0.0, f32::MAX)?;
        number("twist", twist, -36_000.0, 36_000.0)?;
        let faces = self.pick_faces(faces)?;
        let mut way = vec![Vec3::ZERO];
        way.extend(path);
        way.dedup();
        if way.len() < 2 {
            return Err(Error::new(
                "path needs at least one non-zero point (relative to the center of the selection)",
            ));
        }
        let mut center = Vec3::ZERO;
        let points = self.face_points(&faces)?;
        for p in &points {
            center += self.at(*p) / points.len() as f32;
        }
        let frame = frames(&way, false);
        let basis = |i: usize| Mat3::from_cols(frame[i].right, frame[i].up, frame[i].forward);
        let home = basis(0).transpose();
        let last = way.len() - 1;
        self.edit(|m| {
            m.raise(&[faces], last, |l, _, _, p| {
                let t = l as f32 / last as f32;
                let f = &frame[l];
                let turn = Quat::from_axis_angle(f.forward, (twist * t).to_radians());
                let o = turn * (basis(l) * home * (p - center)) * (1.0 + (scale - 1.0) * t);
                center + way[l] + o + f.bend * o.dot(f.bend) * (f.stretch - 1.0)
            })
        })
    }

    /// Pull in a rotation around an axis.
    pub fn spin(
        &mut self,
        faces: &[u32],
        center: Vec3,
        axis: Vec3,
        degrees: f32,
        segments: u32,
    ) -> Result<Vec<u32>> {
        finite("center", center)?;
        let axis = direction("axis", axis)?;
        count("segments", segments, 1, 4096)?;
        if !degrees.is_finite() || degrees == 0.0 || degrees.abs() >= 360.0 {
            return Err(Error::new(format!(
                "degrees must be between -360 and 360 and not 0, not {degrees}. For a full turn use lathe"
            )));
        }
        let faces = self.pick_faces(faces)?;
        self.edit(|m| {
            m.raise(&[faces], segments as usize, |l, _, _, p| {
                let a = (degrees * l as f32 / segments as f32).to_radians();
                center + Quat::from_axis_angle(axis, a) * (p - center)
            })
        })
    }

    /// Shrink the outer edge of a region inward and leave a frame around it.
    pub fn inset(&mut self, faces: &[u32], amount: f32, depth: f32) -> Result<Vec<u32>> {
        let faces = self.pick_faces(faces)?;
        self.shrink(vec![faces], amount, depth)
    }

    pub fn inset_faces(&mut self, faces: &[u32], amount: f32, depth: f32) -> Result<Vec<u32>> {
        let groups = self.pick_faces(faces)?.into_iter().map(|f| vec![f]);
        self.shrink(groups.collect(), amount, depth)
    }

    fn shrink(&mut self, groups: Vec<Vec<u32>>, amount: f32, depth: f32) -> Result<Vec<u32>> {
        positive("amount", amount)?;
        number("depth", depth, f32::MIN, f32::MAX)?;
        self.edit(|m| {
            let rims = m.rims(&groups);
            if rims.is_empty() {
                return Err(Error::new(
                    "This selection covers the whole closed solid, so it has no outer edge to inset",
                ));
            }
            room(m.faces.len() + rims.len())?;
            let mut into: HashMap<(usize, u32), Vec3> = HashMap::new();
            let mut from: HashMap<(usize, u32), Vec3> = HashMap::new();
            for r in &rims {
                let side = m
                    .normal(r.face)
                    .cross(m.at(r.b) - m.at(r.a))
                    .normalize_or_zero();
                let twice = into.insert((r.group, r.b), side).is_some()
                    | from.insert((r.group, r.a), side).is_some();
                if twice {
                    return Err(Error::new(format!(
                        "The selection touches at only one point (point {}); inset the two parts separately",
                        r.a
                    )));
                }
            }
            let shift: HashMap<(usize, u32), Vec3> = from
                .iter()
                .map(|(k, a)| {
                    let b = into.get(k).copied().unwrap_or(*a);
                    (*k, (*a + b) / (1.0 + a.dot(b)).max(0.05) * amount)
                })
                .collect();
            let still = Vec3::ZERO;
            let mut most = f32::MAX;
            for (g, faces) in groups.iter().enumerate() {
                for f in faces {
                    let c = &m.faces[*f as usize].corners;
                    for i in 0..c.len() {
                        let (a, b) = (c[i].point, c[(i + 1) % c.len()].point);
                        most = most.min(room_along(
                            m.at(b) - m.at(a),
                            *shift.get(&(g, a)).unwrap_or(&still),
                            *shift.get(&(g, b)).unwrap_or(&still),
                        ));
                    }
                }
            }
            if most <= 1.0 {
                return Err(too_wide("amount", amount, most));
            }
            let mut fresh: HashMap<(usize, u32), u32> = HashMap::new();
            let mut lift: Vec<(u32, Vec3)> = vec![];
            for (g, faces) in groups.iter().enumerate() {
                let up = m.even_normals(faces);
                let mut order: Vec<u32> = up.keys().copied().collect();
                order.sort_unstable();
                for p in order {
                    let rise = up[&p] * depth;
                    match shift.get(&(g, p)) {
                        Some(s) => {
                            let point = m.points[p as usize];
                            let id = m.add(point.moved(point.at + *s));
                            fresh.insert((g, p), id);
                            lift.push((id, rise));
                        }
                        None => lift.push((p, rise)),
                    }
                }
            }
            let mut inner: HashMap<(u32, usize), Corner> = HashMap::new();
            for (g, faces) in groups.iter().enumerate() {
                for f in faces {
                    for k in 0..m.faces[*f as usize].corners.len() {
                        let p = m.faces[*f as usize].corners[k].point;
                        if let Some(id) = fresh.get(&(g, p)) {
                            inner.insert((*f, k), m.slide(*f, k, *id));
                        }
                    }
                }
            }
            for r in &rims {
                let c = &m.faces[r.face as usize].corners;
                let next = (r.corner + 1) % c.len();
                let corners = vec![
                    c[r.corner],
                    c[next],
                    inner[&(r.face, next)],
                    inner[&(r.face, r.corner)],
                ];
                m.faces.push(Face { corners, tags: 0 });
            }
            for (g, faces) in groups.iter().enumerate() {
                for f in faces {
                    let old: Vec<u32> = m.faces[*f as usize]
                        .corners
                        .iter()
                        .map(|c| c.point)
                        .collect();
                    let now = |p: u32| fresh.get(&(g, p)).copied().unwrap_or(p);
                    for i in 0..old.len() {
                        let (a, b) = (old[i], old[(i + 1) % old.len()]);
                        m.copy_edge([a, b], [now(a), now(b)]);
                        if let Some(c) = inner.get(&(*f, i)) {
                            m.faces[*f as usize].corners[i] = *c;
                        }
                    }
                }
            }
            for (p, by) in lift {
                m.points[p as usize].at += by;
            }
            Ok(groups.concat())
        })
    }

    /// UV and color of corner `k` if its point were moved to point `to` in the plane of that face.
    pub(crate) fn slide(&self, face: u32, k: usize, to: u32) -> Corner {
        self.slide_to(face, k, self.at(to), to)
    }

    pub(crate) fn slide_to(&self, face: u32, k: usize, at: Vec3, to: u32) -> Corner {
        let c = &self.faces[face as usize].corners;
        let n = c.len();
        let (here, next, prev) = (c[k], c[(k + 1) % n], c[(k + n - 1) % n]);
        let o = self.at(here.point);
        let (e, f, d) = (self.at(next.point) - o, self.at(prev.point) - o, at - o);
        let (ee, ff, ef) = (e.dot(e), f.dot(f), e.dot(f));
        let det = ee * ff - ef * ef;
        let (a, b) = if det > ee * ff * 1e-6 {
            (
                (d.dot(e) * ff - d.dot(f) * ef) / det,
                (d.dot(f) * ee - d.dot(e) * ef) / det,
            )
        } else {
            (d.dot(e) / ee.max(1e-20), 0.0)
        };
        let mut out = Corner::mix(to, [(&here, 1.0 - a - b), (&next, a), (&prev, b)]);
        out.color = out.color.max(panggung_core::glam::Vec4::ZERO);
        out
    }

    /// Give a sheet thickness, or a closed solid a cavity.
    pub fn solidify(&mut self, thickness: f32) -> Result<()> {
        nonzero("thickness", thickness)?;
        self.change(|m| {
            let all: Vec<u32> = (0..m.faces.len() as u32).collect();
            room(m.points.len().max(m.faces.len()) * 2)?;
            let dir = m.even_normals(&all);
            let n = m.points.len() as u32;
            for p in 0..n {
                let point = m.points[p as usize];
                m.add(point.moved(point.at - dir.get(&p).copied().unwrap_or_default() * thickness));
            }
            let mut fresh = vec![];
            for g in m.edges_map().groups().filter(|g| g.len() == 1) {
                let c = &m.faces[g[0].face as usize].corners;
                let i = g[0].corner as usize;
                let (a, b) = (c[i], c[(i + 1) % c.len()]);
                fresh.push(Face {
                    corners: vec![b, a, a.on(a.point + n), b.on(b.point + n)],
                    tags: 0,
                });
            }
            for f in &m.faces {
                let mut back = f.clone();
                back.corners.reverse();
                for c in &mut back.corners {
                    c.point += n;
                }
                fresh.push(back);
            }
            let edges: Vec<[u32; 2]> = m.sharp.iter().chain(m.creases.keys()).copied().collect();
            for [a, b] in edges {
                m.copy_edge([a, b], [a + n, b + n]);
            }
            m.faces.extend(fresh);
            if thickness < 0.0 {
                for f in &mut m.faces {
                    f.corners.reverse();
                }
            }
            Ok(())
        })
    }

    /// Remove two faces and connect the holes with a tunnel.
    pub fn bridge(&mut self, a: u32, b: u32, segments: u32) -> Result<Vec<u32>> {
        self.pick_faces(&[a, b])?;
        if a == b {
            return Err(Error::new("bridge needs two different faces"));
        }
        self.edit(|m| {
            let ring = |f: u32| -> Vec<u32> {
                m.faces[f as usize]
                    .corners
                    .iter()
                    .map(|c| c.point)
                    .collect()
            };
            let (ra, rb) = (ring(a), ring(b));
            let out = m.connect(&ra, &rb, segments)?;
            // Emptied rather than removed, so that the resulting indices stay valid until cleanup.
            for f in [a, b] {
                m.faces[f as usize].corners.clear();
            }
            Ok(out)
        })
    }

    /// Connect two hole loops from `boundary_loops`.
    pub fn bridge_loops(&mut self, a: &[u32], b: &[u32], segments: u32) -> Result<Vec<u32>> {
        let open: HashSet<[u32; 2]> = self
            .edges_map()
            .groups()
            .filter(|g| g.len() == 1)
            .map(|g| g[0].key)
            .collect();
        for l in [a, b] {
            if self.pick_points(l)?.len() != l.len() || l.len() < 3 {
                return Err(Error::new(
                    "A loop must contain at least 3 points, all different",
                ));
            }
            if (0..l.len()).any(|i| !open.contains(&key(l[i], l[(i + 1) % l.len()]))) {
                return Err(Error::new(
                    "A loop must be the edge of a hole; use the result of boundary_loops()",
                ));
            }
        }
        self.edit(|m| m.connect(a, b, segments))
    }

    fn connect(&mut self, a: &[u32], b: &[u32], segments: u32) -> Result<Vec<u32>> {
        count("segments", segments, 1, 1000)?;
        if a.iter().any(|p| b.contains(p)) {
            return Err(Error::new("The two sides being joined cannot share points"));
        }
        let n = a.len();
        // b is read backwards so that the walls face the same way as the faces around them.
        let back: Vec<u32> = b.iter().rev().copied().collect();
        let near = |k: usize| {
            (0..n)
                .map(|i| {
                    let j = (i * back.len() / n + k) % back.len();
                    self.at(a[i]).distance_squared(self.at(back[j]))
                })
                .sum::<f32>()
        };
        let start = (0..back.len())
            .map(|k| (near(k), k))
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map_or(0, |x| x.1);
        let far: Vec<u32> = (0..back.len())
            .map(|i| back[(i + start) % back.len()])
            .collect();
        let first = self.faces.len() as u32;
        if back.len() == n {
            room(self.points.len() + n * segments as usize)?;
            let mut rows = vec![a.to_vec()];
            for s in 1..segments {
                let t = s as f32 / segments as f32;
                rows.push((0..n).map(|i| self.midpoint(a[i], far[i], t)).collect());
            }
            rows.push(far);
            for s in 0..segments as usize {
                for i in 0..n {
                    let j = (i + 1) % n;
                    let uv = |x: usize, y: usize| {
                        Vec2::new(x as f32 / n as f32, 1.0 - y as f32 / segments as f32)
                    };
                    let corners = vec![
                        Corner::new(rows[s][i], uv(i, s)),
                        Corner::new(rows[s][j], uv(i + 1, s)),
                        Corner::new(rows[s + 1][j], uv(i + 1, s + 1)),
                        Corner::new(rows[s + 1][i], uv(i, s + 1)),
                    ];
                    self.faces.push(Face { corners, tags: 0 });
                }
            }
        } else {
            if segments > 1 {
                return Err(Error::new(format!(
                    "The two sides have different point counts ({n} and {}), so segments must be 1",
                    back.len()
                )));
            }
            let (mut i, mut j) = (0, 0);
            let m = far.len();
            while i < n || j < m {
                let (u, v) = (i as f32 / n as f32, j as f32 / m as f32);
                let ca = Corner::new(a[i % n], Vec2::new(u, 1.0));
                let cb = Corner::new(far[j % m], Vec2::new(v, 0.0));
                // Advance on the side that lags behind.
                let third = if j == m || (i < n && (i + 1) * m <= (j + 1) * n) {
                    i += 1;
                    Corner::new(a[i % n], Vec2::new(i as f32 / n as f32, 1.0))
                } else {
                    j += 1;
                    Corner::new(far[j % m], Vec2::new(j as f32 / m as f32, 0.0))
                };
                self.faces.push(Face {
                    corners: vec![ca, third, cb],
                    tags: 0,
                });
            }
        }
        Ok((first..self.faces.len() as u32).collect())
    }

    /// Close holes with at most `max_sides` edges (0 = all). The result is the cap faces.
    pub fn fill_holes(&mut self, max_sides: u32) -> Result<Vec<u32>> {
        self.edit(|m| {
            let first = m.faces.len() as u32;
            for l in m.boundary_loops() {
                if max_sides == 0 || l.len() <= max_sides as usize {
                    let face = m.cap(&l);
                    m.faces.push(face);
                }
            }
            Ok((first..m.faces.len() as u32).collect())
        })
    }
}

fn nonzero(name: &str, v: f32) -> Result<()> {
    if v.is_finite() && v != 0.0 {
        return Ok(());
    }
    Err(Error::new(format!(
        "{name} must be a non-zero number, not {v}"
    )))
}

/// The multiple of the shift before edge `edge` runs out, when its ends shift by `a` and `b`.
pub(crate) fn room_along(edge: Vec3, a: Vec3, b: Vec3) -> f32 {
    let eaten = (a - b).dot(edge);
    if eaten > 0.0 {
        edge.length_squared() / eaten
    } else {
        f32::MAX
    }
}

pub(crate) fn too_wide(name: &str, value: f32, most: f32) -> Error {
    Error::new(format!(
        "{name} {value} is too large for the faces here; at most about {:.3e}. If that number is very small, some edge is very short: weld first or select less",
        value * most * 0.98
    ))
}
