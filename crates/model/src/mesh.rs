//! The mesh data structure, conversion from and to `MeshData`, and shared helpers.

use crate::tri;
use panggung_core::glam::{Vec2, Vec3, Vec4};
use panggung_core::{Error, Result};
use std::collections::{HashMap, HashSet};

/// The limit on points and on faces of one mesh, so that a script does not exhaust memory.
pub const MAX_POINTS: usize = 500_000;
/// The limit on corners of one face; splitting it into triangles takes quadratic time.
pub(crate) const MAX_SIDES: usize = 10_000;
const SMOOTH: f32 = 40.0;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Point {
    pub at: Vec3,
    pub joints: [u16; 4],
    pub weights: Vec4,
    pub tags: u64,
}

impl Point {
    pub fn new(at: Vec3) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }
    pub fn moved(self, at: Vec3) -> Self {
        Self { at, ..self }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Corner {
    pub point: u32,
    pub uv: Vec2,
    pub color: Vec4,
}

impl Corner {
    pub fn new(point: u32, uv: Vec2) -> Self {
        Self {
            point,
            uv,
            color: Vec4::ONE,
        }
    }
    pub fn on(self, point: u32) -> Self {
        Self { point, ..self }
    }
    pub fn lerp(&self, to: &Self, t: f32, point: u32) -> Self {
        Self {
            point,
            uv: self.uv.lerp(to.uv, t),
            color: self.color.lerp(to.color, t),
        }
    }
    pub fn mix<'a>(point: u32, list: impl IntoIterator<Item = (&'a Self, f32)>) -> Self {
        let mut out = Self {
            point,
            uv: Vec2::ZERO,
            color: Vec4::ZERO,
        };
        for (c, w) in list {
            out.uv += c.uv * w;
            out.color += c.color * w;
        }
        out
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Face {
    pub corners: Vec<Corner>,
    pub tags: u64,
}

/// An editable polygon mesh. See the module documentation for the list of operations.
#[derive(Debug, Clone)]
pub struct EditMesh {
    pub(crate) points: Vec<Point>,
    pub(crate) faces: Vec<Face>,
    pub(crate) tags: Vec<String>,
    pub(crate) sharp: HashSet<[u32; 2]>,
    pub(crate) creases: HashMap<[u32; 2], f32>,
    /// Folds above this angle (degrees) look sharp.
    pub(crate) smooth: f32,
}

impl Default for EditMesh {
    fn default() -> Self {
        Self {
            points: vec![],
            faces: vec![],
            tags: vec![],
            sharp: HashSet::new(),
            creases: HashMap::new(),
            smooth: SMOOTH,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FaceInfo {
    pub points: Vec<u32>,
    pub center: Vec3,
    pub normal: Vec3,
    pub area: f32,
}

pub(crate) fn key(a: u32, b: u32) -> [u32; 2] {
    if a < b { [a, b] } else { [b, a] }
}

/// One side of an edge: corner `corner` of face `face` toward the next corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Side {
    pub key: [u32; 2],
    pub face: u32,
    pub corner: u32,
}

/// All sides sorted by edge; the order is fixed so the result is always the same.
pub(crate) struct Edges(Vec<Side>);

impl Edges {
    pub fn groups(&self) -> impl Iterator<Item = &[Side]> {
        self.0.chunk_by(|a, b| a.key == b.key)
    }
    pub fn at(&self, a: u32, b: u32) -> &[Side] {
        let k = key(a, b);
        let start = self.0.partition_point(|s| s.key < k);
        let len = self.0[start..].partition_point(|s| s.key == k);
        &self.0[start..start + len]
    }
}

pub(crate) fn number(name: &str, v: f32, min: f32, max: f32) -> Result<()> {
    if v.is_finite() && (min..=max).contains(&v) {
        return Ok(());
    }
    Err(Error::new(if max >= f32::MAX {
        format!("{name} must be a number of at least {min}, not {v}")
    } else {
        format!("{name} must be between {min} and {max}, not {v}")
    }))
}

pub(crate) fn count(name: &str, v: u32, min: u32, max: u32) -> Result<()> {
    if (min..=max).contains(&v) {
        return Ok(());
    }
    Err(Error::new(format!(
        "{name} must be between {min} and {max}, not {v}"
    )))
}

pub(crate) fn positive(name: &str, v: f32) -> Result<()> {
    if v.is_finite() && v > 0.0 {
        return Ok(());
    }
    Err(Error::new(format!(
        "{name} must be greater than 0, not {v}"
    )))
}

pub(crate) fn finite(name: &str, v: Vec3) -> Result<()> {
    if v.is_finite() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{name} contains an invalid number: {v}"
    )))
}

pub(crate) fn direction(name: &str, v: Vec3) -> Result<Vec3> {
    v.try_normalize().ok_or_else(|| {
        Error::new(format!(
            "{name} must be a direction with non-zero length, not {v}"
        ))
    })
}

pub(crate) fn room(size: usize) -> Result<()> {
    if size <= MAX_POINTS {
        return Ok(());
    }
    Err(Error::new(format!(
        "Mesh too large: it needs about {size} points or faces, the limit is {MAX_POINTS}. Reduce the segments or the level"
    )))
}

pub(crate) fn sides(n: usize) -> Result<()> {
    if n <= MAX_SIDES {
        return Ok(());
    }
    Err(Error::new(format!(
        "One face or hole has {n} points on its edge; the limit is {MAX_SIDES}. Reduce them, for example with resample"
    )))
}

/// Refuse point x comparison work that would run too long.
pub(crate) fn pairs(a: usize, b: usize, hint: &str) -> Result<()> {
    if a.saturating_mul(b) <= 500_000_000 {
        return Ok(());
    }
    Err(Error::new(format!(
        "Too much to compare ({a} x {b}); {hint}"
    )))
}

pub(crate) fn degrees_between(a: Vec3, b: Vec3) -> f32 {
    a.cross(b).length().atan2(a.dot(b)).to_degrees()
}

/// The area vector (its length = the area) of a polygon, also right for concave or non-planar ones.
pub(crate) fn newell(points: &[Vec3]) -> Vec3 {
    let Some(&origin) = points.first() else {
        return Vec3::ZERO;
    };
    (1..points.len())
        .map(|i| (points[i] - origin).cross(points[(i + 1) % points.len()] - origin))
        .sum::<Vec3>()
        * 0.5
}

/// A set of merged points.
pub(crate) struct Union(pub Vec<u32>);

impl Union {
    pub fn new(n: usize) -> Self {
        Self((0..n as u32).collect())
    }
    pub fn root(&mut self, mut i: u32) -> u32 {
        while self.0[i as usize] != i {
            self.0[i as usize] = self.0[self.0[i as usize] as usize];
            i = self.0[i as usize];
        }
        i
    }
    /// The root is always the smallest index.
    pub fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

/// Merge positions no further apart than `distance`; the result is the root of each point.
pub(crate) fn cluster(at: &[Vec3], distance: f32) -> Union {
    let mut set = Union::new(at.len());
    if distance <= 0.0 {
        let mut seen: HashMap<[u32; 3], u32> = HashMap::new();
        for (i, p) in at.iter().enumerate() {
            // +0.0 makes -0 equal to 0.
            let first = *seen
                .entry((*p + 0.0).to_array().map(f32::to_bits))
                .or_insert(i as u32);
            set.join(first, i as u32);
        }
        return set;
    }
    let cell = |p: Vec3| {
        (p.as_dvec3() / f64::from(distance))
            .floor()
            .to_array()
            .map(|v| v as i64)
    };
    let mut grid: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    for (i, p) in at.iter().enumerate() {
        let c = cell(*p);
        for n in 0..27 {
            let near = [c[0] + n % 3 - 1, c[1] + n / 3 % 3 - 1, c[2] + n / 9 - 1];
            for &j in grid.get(&near).into_iter().flatten() {
                if at[j as usize].distance_squared(*p) <= distance * distance {
                    set.join(j, i as u32);
                }
            }
        }
        let list = grid.entry(c).or_default();
        // A very close neighbor already represents this point; without this a dense cell becomes
        // quadratic.
        let close = distance * 0.25;
        if !list
            .iter()
            .any(|j| at[*j as usize].distance_squared(*p) <= close * close)
        {
            list.push(i as u32);
        }
    }
    set
}

impl EditMesh {
    pub(crate) fn positions(&self, f: &Face) -> Vec<Vec3> {
        f.corners
            .iter()
            .map(|c| self.points[c.point as usize].at)
            .collect()
    }

    pub(crate) fn at(&self, point: u32) -> Vec3 {
        self.points[point as usize].at
    }

    pub(crate) fn normal(&self, face: u32) -> Vec3 {
        newell(&self.positions(&self.faces[face as usize])).normalize_or_zero()
    }

    pub(crate) fn center(&self, face: u32) -> Vec3 {
        let p = self.positions(&self.faces[face as usize]);
        p.iter().sum::<Vec3>() / p.len() as f32
    }

    /// Point normals weighted by angle and area.
    pub(crate) fn point_normals(&self) -> Vec<Vec3> {
        let mut out = vec![Vec3::ZERO; self.points.len()];
        for f in &self.faces {
            let p = self.positions(f);
            let n = newell(&p).normalize_or_zero();
            for (k, c) in f.corners.iter().enumerate() {
                let (a, b) = (
                    p[(k + p.len() - 1) % p.len()] - p[k],
                    p[(k + 1) % p.len()] - p[k],
                );
                out[c.point as usize] += n * a.cross(b).length().atan2(a.dot(b));
            }
        }
        out.into_iter().map(Vec3::normalize_or_zero).collect()
    }

    pub(crate) fn edges_map(&self) -> Edges {
        let mut list = vec![];
        for (f, face) in self.faces.iter().enumerate() {
            let n = face.corners.len();
            for i in 0..n {
                list.push(Side {
                    key: key(face.corners[i].point, face.corners[(i + 1) % n].point),
                    face: f as u32,
                    corner: i as u32,
                });
            }
        }
        list.sort_unstable();
        Edges(list)
    }

    pub(crate) fn neighbors(&self) -> Vec<Vec<u32>> {
        let mut out = vec![vec![]; self.points.len()];
        for g in self.edges_map().groups() {
            let [a, b] = g[0].key;
            out[a as usize].push(b);
            out[b as usize].push(a);
        }
        out
    }

    pub(crate) fn add(&mut self, p: Point) -> u32 {
        self.points.push(p);
        self.points.len() as u32 - 1
    }

    /// A blend of several points, including their bone weights (the four largest). Tags only when
    /// all of them have it.
    pub(crate) fn blend(&self, parts: &[(u32, f32)]) -> Point {
        let mut out = Point {
            tags: u64::MAX,
            ..Point::default()
        };
        let mut bones: Vec<(u16, f32)> = vec![];
        for (i, w) in parts {
            let p = &self.points[*i as usize];
            out.at += p.at * *w;
            out.tags &= p.tags;
            for (j, b) in p.joints.iter().zip(p.weights.to_array()) {
                if b * w > 0.0 {
                    match bones.iter_mut().find(|x| x.0 == *j) {
                        Some(x) => x.1 += b * w,
                        None => bones.push((*j, b * w)),
                    }
                }
            }
        }
        set_bones(&mut out, bones);
        out
    }

    pub(crate) fn midpoint(&mut self, a: u32, b: u32, t: f32) -> u32 {
        let p = self.blend(&[(a, 1.0 - t), (b, t)]);
        self.add(p)
    }

    /// Run a change on a copy; the original mesh is replaced only when the result is valid. The
    /// face indices `f` returns are adjusted to the cleanup result.
    pub(crate) fn edit(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<Vec<u32>>,
    ) -> Result<Vec<u32>> {
        let mut next = self.clone();
        let picked = f(&mut next)?;
        let map = next.clean();
        next.check()?;
        *self = next;
        Ok(picked
            .into_iter()
            .map(|i| map[i as usize])
            .filter(|i| *i != u32::MAX)
            .collect())
    }

    pub(crate) fn change(&mut self, f: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.edit(|m| f(m).map(|()| vec![])).map(|_| ())
    }

    pub(crate) fn check(&self) -> Result<()> {
        room(self.points.len().max(self.faces.len()))?;
        sides(
            self.faces
                .iter()
                .map(|f| f.corners.len())
                .max()
                .unwrap_or(0),
        )?;
        if self.points.iter().any(|p| !p.at.is_finite()) {
            return Err(Error::new(
                "This operation produces invalid positions (too large or NaN); check the numbers",
            ));
        }
        if self
            .faces
            .iter()
            .flat_map(|f| &f.corners)
            .any(|c| !c.uv.is_finite() || !c.color.is_finite())
        {
            return Err(Error::new(
                "This operation produces invalid UVs or colors; check the numbers",
            ));
        }
        Ok(())
    }

    /// Drop duplicate corners, faces collapsed to a line, and unused points. The result is a map
    /// from old to new face indices (`u32::MAX` = gone).
    pub(crate) fn clean(&mut self) -> Vec<u32> {
        let mut map = vec![u32::MAX; self.faces.len()];
        let mut kept = 0;
        let mut old = 0;
        self.faces.retain_mut(|f| {
            tidy(&mut f.corners, |c| c.point);
            old += 1;
            if f.corners.len() < 3 {
                return false;
            }
            map[old - 1] = kept;
            kept += 1;
            true
        });
        let mut slot = vec![u32::MAX; self.points.len()];
        for c in self.faces.iter().flat_map(|f| &f.corners) {
            slot[c.point as usize] = 0;
        }
        if slot.contains(&u32::MAX) {
            for (n, s) in slot.iter_mut().filter(|s| **s == 0).enumerate() {
                *s = n as u32;
            }
            let mut i = 0;
            self.points.retain(|_| {
                i += 1;
                slot[i - 1] != u32::MAX
            });
            self.remap(&slot);
        }
        map
    }

    /// Replace point indices in faces and edge data; `u32::MAX` = the point is gone.
    pub(crate) fn remap(&mut self, slot: &[u32]) {
        for c in self.faces.iter_mut().flat_map(|f| &mut f.corners) {
            c.point = slot[c.point as usize];
        }
        let edge = |k: &[u32; 2]| {
            let (a, b) = (*slot.get(k[0] as usize)?, *slot.get(k[1] as usize)?);
            (a != u32::MAX && b != u32::MAX && a != b).then(|| key(a, b))
        };
        self.sharp = self.sharp.iter().filter_map(edge).collect();
        let mut creases: HashMap<[u32; 2], f32> = HashMap::new();
        for (k, v) in &self.creases {
            if let Some(k) = edge(k) {
                let c = creases.entry(k).or_default();
                *c = c.max(*v);
            }
        }
        self.creases = creases;
    }

    /// Pieces of an edge inherit the sharpness and crease of the original edge.
    pub(crate) fn split_edge(&mut self, a: u32, b: u32, mids: &[u32]) {
        let k = key(a, b);
        let (sharp, crease) = (self.sharp.contains(&k), self.creases.get(&k).copied());
        if !sharp && crease.is_none() {
            return;
        }
        let chain: Vec<u32> = [a].iter().chain(mids).chain([&b]).copied().collect();
        for w in chain.windows(2) {
            if sharp {
                self.sharp.insert(key(w[0], w[1]));
            }
            if let Some(c) = crease {
                self.creases.insert(key(w[0], w[1]), c);
            }
        }
    }

    /// Merge points according to `set` (the root wins) without cleaning up faces.
    pub(crate) fn merge(&mut self, set: &mut Union) {
        let slot: Vec<u32> = (0..self.points.len() as u32).map(|i| set.root(i)).collect();
        for (i, r) in slot.iter().enumerate() {
            let tags = self.points[i].tags;
            self.points[*r as usize].tags |= tags;
        }
        self.remap(&slot);
    }

    pub(crate) fn pick_faces(&self, faces: &[u32]) -> Result<Vec<u32>> {
        pick(faces, self.faces.len(), "face")
    }
    pub(crate) fn pick_points(&self, points: &[u32]) -> Result<Vec<u32>> {
        pick(points, self.points.len(), "point")
    }
    pub(crate) fn some_faces(&self, faces: Option<&[u32]>) -> Result<Vec<u32>> {
        faces.map_or_else(
            || Ok((0..self.faces.len() as u32).collect()),
            |f| self.pick_faces(f),
        )
    }
    pub(crate) fn some_points(&self, points: Option<&[u32]>) -> Result<Vec<u32>> {
        points.map_or_else(
            || Ok((0..self.points.len() as u32).collect()),
            |p| self.pick_points(p),
        )
    }
    pub(crate) fn pick_edges(&self, edges: &[[u32; 2]], map: &Edges) -> Result<Vec<[u32; 2]>> {
        if edges.is_empty() {
            return Err(Error::new(
                "The edge selection is empty; check its Query conditions",
            ));
        }
        let mut out: Vec<[u32; 2]> = edges.iter().map(|e| key(e[0], e[1])).collect();
        if let Some(e) = out.iter().find(|e| map.at(e[0], e[1]).is_empty()) {
            return Err(Error::new(format!(
                "There is no edge between points {} and {}. Indices can change after other operations; select again",
                e[0], e[1]
            )));
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    pub fn face_count(&self) -> usize {
        self.faces.len()
    }
    pub fn point_count(&self) -> usize {
        self.points.len()
    }
    pub fn triangle_count(&self) -> usize {
        self.faces.iter().map(|f| f.corners.len() - 2).sum()
    }
    pub fn point(&self, i: u32) -> Result<Vec3> {
        self.pick_points(&[i])?;
        Ok(self.at(i))
    }
    pub fn face(&self, i: u32) -> Result<FaceInfo> {
        self.pick_faces(&[i])?;
        let f = &self.faces[i as usize];
        let area = newell(&self.positions(f));
        Ok(FaceInfo {
            points: f.corners.iter().map(|c| c.point).collect(),
            center: self.center(i),
            normal: area.normalize_or_zero(),
            area: area.length(),
        })
    }
    pub fn bounds(&self) -> (Vec3, Vec3) {
        bounds(self.points.iter().map(|p| p.at))
    }
    pub fn area(&self) -> f32 {
        self.faces
            .iter()
            .map(|f| newell(&self.positions(f)).length())
            .sum()
    }
    /// The volume of a closed mesh; negative when all faces are inverted.
    pub fn volume(&self) -> f32 {
        let origin = self.points.first().map_or(Vec3::ZERO, |p| p.at);
        self.faces
            .iter()
            .flat_map(|f| {
                let p = self.positions(f);
                tri::polygon(&p).into_iter().map(move |t| {
                    let [a, b, c] = t.map(|i| (p[i as usize] - origin).as_dvec3());
                    a.dot(b.cross(c)) / 6.0
                })
            })
            .sum::<f64>() as f32
    }
    /// There are no open edges and all neighboring faces agree in direction.
    pub fn is_closed(&self) -> bool {
        !self.faces.is_empty()
            && self.edges_map().groups().all(|g| {
                let forward = g
                    .iter()
                    .filter(|s| {
                        self.faces[s.face as usize].corners[s.corner as usize].point == s.key[0]
                    })
                    .count();
                forward * 2 == g.len()
            })
    }
    /// Points - edges + faces. A closed solid without through holes = 2.
    pub fn euler(&self) -> i64 {
        self.points.len() as i64 - self.edges_map().groups().count() as i64
            + self.faces.len() as i64
    }
}

/// Drop equal consecutive elements and spikes (a, b, a) from a loop.
pub(crate) fn tidy<T, K: PartialEq>(list: &mut Vec<T>, id: impl Fn(&T) -> K) {
    let mut i = 0;
    let mut quiet = 0;
    while list.len() > 1 && quiet < list.len() {
        i %= list.len();
        let next = (i + 1) % list.len();
        let after = (i + 2) % list.len();
        if id(&list[i]) == id(&list[next]) {
            list.remove(next);
        } else if list.len() > 2 && id(&list[i]) == id(&list[after]) {
            list.remove(next.max(after));
            list.remove(next.min(after));
        } else {
            i += 1;
            quiet += 1;
            continue;
        }
        // Step back a little: a removal can expose a new spike behind it.
        i = i.saturating_sub(2);
        quiet = 0;
    }
}

pub(crate) fn set_bones(p: &mut Point, mut bones: Vec<(u16, f32)>) {
    bones.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    bones.truncate(4);
    let sum: f32 = bones.iter().map(|b| b.1).sum();
    (p.joints, p.weights) = ([0; 4], Vec4::ZERO);
    if sum > 0.0 {
        for (i, (j, w)) in bones.into_iter().enumerate() {
            p.joints[i] = j;
            p.weights[i] = w / sum;
        }
    }
}

fn pick(list: &[u32], len: usize, what: &str) -> Result<Vec<u32>> {
    if list.is_empty() {
        return Err(Error::new(format!(
            "The {what} selection is empty; check its Query conditions"
        )));
    }
    if let Some(i) = list.iter().find(|i| **i as usize >= len) {
        return Err(Error::new(format!(
            "There is no {what} index {i}; this mesh has {len} {what}s (0 to {})",
            len.saturating_sub(1)
        )));
    }
    let mut out = list.to_vec();
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub(crate) fn bounds(points: impl Iterator<Item = Vec3>) -> (Vec3, Vec3) {
    points
        .fold(None, |b: Option<(Vec3, Vec3)>, p| {
            Some(b.map_or((p, p), |(lo, hi)| (lo.min(p), hi.max(p))))
        })
        .unwrap_or_default()
}
