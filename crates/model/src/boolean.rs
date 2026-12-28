//! Union, difference, and intersection of two solids.
//!
//! Each triangle is cut only by the opposing triangles that really touch it, and then every piece
//! is judged inside, outside, or exactly on the opposing surface. Pieces that did not need to be
//! cut are merged back into their original face.

use crate::caster::{Caster, Tri, box_of};
use crate::mesh::{Corner, EditMesh, Face, cluster, key, room};
use crate::tri;
use panggung_core::glam::{Affine3A, DVec3, Vec3};
use panggung_core::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boolean {
    Union,
    Difference,
    Intersect,
}
names!(
    Boolean,
    "The boolean operation",
    Union,
    Difference,
    Intersect
);

#[derive(Clone, Copy, PartialEq)]
enum Place {
    Inside,
    Outside,
    /// Lies on the opposing surface; true when it faces the same direction.
    On(bool),
}

struct Piece {
    face: u32,
    /// The corners of the face this triangle came from.
    corners: [usize; 3],
    tri: Tri,
    n: DVec3,
}

/// Split a convex polygon by a plane. `None` when it is not really cut.
fn split(
    poly: &[DVec3],
    n: DVec3,
    o: DVec3,
    eps: f64,
    touches: impl Fn(DVec3, DVec3) -> bool,
) -> Option<[Vec<DVec3>; 2]> {
    let far: Vec<f64> = poly
        .iter()
        .map(|p| {
            let d = (*p - o).dot(n);
            if d.abs() <= eps { 0.0 } else { d }
        })
        .collect();
    if !far.iter().any(|d| *d > 0.0) || !far.iter().any(|d| *d < 0.0) {
        return None;
    }
    let (mut up, mut down, mut line) = (vec![], vec![], vec![]);
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        if far[i] >= 0.0 {
            up.push(poly[i]);
        }
        if far[i] <= 0.0 {
            down.push(poly[i]);
        }
        if far[i] == 0.0 {
            line.push(poly[i]);
        }
        if far[i] * far[j] < 0.0 {
            let p = poly[i].lerp(poly[j], far[i] / (far[i] - far[j]));
            up.push(p);
            down.push(p);
            line.push(p);
        }
    }
    let [a, b] = line[..] else { return None };
    touches(a, b).then_some([up, down])
}

/// The length of segment a-b inside the triangle (assumed coplanar with its cutting line) exceeds
/// `eps`.
fn overlaps(a: DVec3, b: DVec3, t: &Tri, n: DVec3, eps: f64) -> bool {
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for i in 0..3 {
        let e = (t[(i + 1) % 3] - t[i]).normalize_or_zero();
        let inward = n.cross(e);
        let (da, db) = ((a - t[i]).dot(inward), (b - t[i]).dot(inward));
        if da < 0.0 && db < 0.0 {
            return false;
        }
        if da < 0.0 {
            lo = lo.max(da / (da - db));
        } else if db < 0.0 {
            hi = hi.min(da / (da - db));
        }
    }
    (hi - lo) * a.distance(b) > eps
}

impl EditMesh {
    /// Join, cut, or intersect with another solid. `other` must be closed; so must this mesh,
    /// except when cutting a sheet with Difference or Intersect.
    pub fn boolean(&mut self, other: &Self, op: Boolean) -> Result<()> {
        let closed = self.is_closed();
        if !other.is_closed() || (op == Boolean::Union && !closed) {
            return Err(Error::new(format!(
                "Boolean needs closed solids, but the {} mesh has open edges or faces with mixed directions. Try weld, fill_holes, then orient",
                if other.is_closed() { "first" } else { "second" }
            )));
        }
        let mut both = self.clone();
        if closed && self.volume() < 0.0 {
            both.flip(None)?;
        }
        let first = both.faces.len();
        let first_points = both.points.len();
        let mut tool = other.clone();
        if tool.volume() < 0.0 {
            tool.flip(None)?;
        }
        both.append(&tool, Affine3A::IDENTITY)?;
        let (lo, hi) = both.bounds();
        let eps = (hi - lo).length().max(lo.abs().max(hi.abs()).max_element()) * 1e-6;
        for attempt in 0..5 {
            // Nearly coincident arrangements can fail; shift the second solid very slightly and try
            // again.
            let nudge = Vec3::new(0.531, 0.733, -0.426) * (eps * 10.0 * attempt as f32);
            let mut m = both.clone();
            for p in &mut m.points[first_points..] {
                p.at += nudge;
            }
            let mut out = m.combine(first, op, f64::from(eps), closed)?;
            out.clean();
            out.check()?;
            if out.faces.is_empty() {
                return Err(Error::new(match op {
                    Boolean::Intersect => "The two solids do not intersect, so the result is empty",
                    _ => "The second solid covers this whole mesh, so the result is empty",
                }));
            }
            if !closed || out.is_closed() {
                *self = out;
                return Ok(());
            }
        }
        Err(Error::new(
            "Boolean could not produce a closed solid because the surfaces are too complex along the cut. Move one of the solids slightly, or clean up with weld or remesh",
        ))
    }

    fn pieces(&self, eps: f64) -> Vec<Piece> {
        let mut out = vec![];
        for (f, face) in self.faces.iter().enumerate() {
            let p = self.positions(face);
            for t in tri::polygon(&p) {
                let corners = t.map(|i| i as usize);
                let tri = corners.map(|i| p[i].as_dvec3());
                let n = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
                let longest = (0..3)
                    .map(|i| tri[i].distance(tri[(i + 1) % 3]))
                    .fold(0.0, f64::max);
                // A triangle as thin as the tolerance has no reliable direction; its crack is
                // closed by `stitch`.
                if n.length() > eps * longest {
                    out.push(Piece {
                        face: f as u32,
                        corners,
                        tri,
                        n: n.normalize(),
                    });
                }
            }
        }
        out
    }

    fn combine(self, first: usize, op: Boolean, eps: f64, closed: bool) -> Result<Self> {
        let pieces = self.pieces(eps);
        // A sheet has no inside, so no opposing wall is brought along.
        let half = pieces.partition_point(|p| (p.face as usize) < first);
        let (a, b) = pieces.split_at(half);
        let casters = [a, b].map(|l| Caster::new(l.iter().map(|p| p.tri).collect()));
        let mut kept: Vec<(usize, Vec<DVec3>)> = vec![];
        // A face whose pieces all survive is used whole.
        let mut whole = vec![true; self.faces.len()];
        for (i, p) in pieces.iter().enumerate() {
            let is_a = i < half;
            let (foes, caster) = if is_a {
                (b, &casters[1])
            } else {
                (a, &casters[0])
            };
            for (poly, place) in shatter(p, foes, caster, eps) {
                let keep = match (is_a, op, place) {
                    (true, Boolean::Union, Place::Outside | Place::On(true))
                    | (true, Boolean::Difference, Place::Outside | Place::On(false))
                    | (true, Boolean::Intersect, Place::Inside | Place::On(true))
                    | (false, Boolean::Union, Place::Outside)
                    | (false, Boolean::Difference | Boolean::Intersect, Place::Inside) => {
                        is_a || closed
                    }
                    _ => false,
                };
                if keep {
                    kept.push((i, poly));
                } else {
                    whole[p.face as usize] = false;
                }
            }
            room(kept.len())?;
        }
        let flip = |f: u32| op == Boolean::Difference && f as usize >= first;
        let mut out = Self {
            points: self.points.clone(),
            faces: vec![],
            sharp: Default::default(),
            creases: Default::default(),
            tags: self.tags.clone(),
            smooth: self.smooth,
        };
        let mut origin: Vec<u32> = vec![];
        let mut marks: Vec<([u32; 2], [u32; 2])> = vec![];
        let mut last = u32::MAX;
        for (i, poly) in kept {
            let p = &pieces[i];
            let source = &self.faces[p.face as usize];
            if whole[p.face as usize] {
                if last != p.face {
                    last = p.face;
                    out.faces.push(source.clone());
                    origin.push(p.face);
                    let c = &source.corners;
                    for k in 0..c.len() {
                        let e = [c[k].point, c[(k + 1) % c.len()].point];
                        marks.push((e, e));
                    }
                }
                continue;
            }
            let from = p.corners.map(|k| source.corners[k]);
            let double = (p.tri[1] - p.tri[0]).cross(p.tri[2] - p.tri[0]).length();
            let corners: Vec<Corner> = poly
                .iter()
                .map(|q| {
                    let w = [0, 1, 2].map(|k| {
                        let (u, v) = (p.tri[(k + 1) % 3], p.tri[(k + 2) % 3]);
                        ((u - *q).cross(v - *q).dot(p.n) / double).clamp(0.0, 1.0) as f32
                    });
                    let mut point = self.blend(&[
                        (from[0].point, w[0]),
                        (from[1].point, w[1]),
                        (from[2].point, w[2]),
                    ]);
                    point.at = q.as_vec3();
                    let id = out.add(point);
                    Corner::mix(id, from.iter().zip(w))
                })
                .collect();
            for k in 0..corners.len() {
                let j = (k + 1) % corners.len();
                for e in 0..3 {
                    let (u, v) = (p.tri[e], p.tri[(e + 1) % 3]);
                    let away = |q: DVec3| (q - u).reject_from(v - u).length();
                    if away(poly[k]) <= eps && away(poly[j]) <= eps {
                        marks.push((
                            [corners[k].point, corners[j].point],
                            [from[e].point, from[(e + 1) % 3].point],
                        ));
                    }
                }
            }
            out.faces.push(Face {
                corners,
                tags: source.tags,
            });
            origin.push(p.face);
        }
        room(out.points.len())?;
        for (f, o) in out.faces.iter_mut().zip(&origin) {
            if flip(*o) {
                f.corners.reverse();
            }
        }
        for (new, old) in marks {
            if self.sharp.contains(&key(old[0], old[1])) {
                out.sharp.insert(key(new[0], new[1]));
            }
            if let Some(c) = self.creases.get(&key(old[0], old[1])) {
                out.creases.insert(key(new[0], new[1]), *c);
            }
        }
        let originals = self.points.len() as u32;
        let near = (eps * 4.0) as f32;
        let at: Vec<Vec3> = out.points.iter().map(|p| p.at).collect();
        out.merge(&mut cluster(&at, near));
        for _ in 0..4 {
            if !out.stitch(near) {
                break;
            }
        }
        out.unpinch(&mut origin);
        let holed = out.melt(&mut origin, &whole);
        out.straighten(originals, near);
        out.refill(holed, &mut origin);
        // The cut line must look sharp even when both meshes use explicit sharp edges.
        if out.smooth > 90.0 {
            let mut owner = origin.iter().map(|o| (*o as usize) < first);
            let side: Vec<bool> = (0..out.faces.len())
                .map(|_| owner.next().unwrap_or(false))
                .collect();
            let map = out.edges_map();
            let seams: Vec<[u32; 2]> = map
                .groups()
                .filter(|g| {
                    g.len() == 2
                        && side[g[0].face as usize] != side[g[1].face as usize]
                        && out.fold(g).is_some_and(|a| a > 30.0)
                })
                .map(|g| g[0].key)
                .collect();
            out.sharp.extend(seams);
        }
        Ok(out)
    }
}

/// Cut one triangle by all opposing ones that touch it and judge each piece.
fn shatter(p: &Piece, foes: &[Piece], caster: &Caster, eps: f64) -> Vec<(Vec<DVec3>, Place)> {
    let (lo, hi) = box_of(&p.tri);
    let slack = DVec3::splat(eps);
    let (lo, hi) = (lo - slack, hi + slack);
    let mut near = vec![];
    caster.tree.visit(
        |a, b| a.cmple(hi).all() && b.cmpge(lo).all(),
        |i| near.push(i),
    );
    near.sort_unstable();
    let mut flat: Vec<&Piece> = vec![];
    let mut parts = vec![p.tri.to_vec()];
    for i in near {
        let foe = &foes[i as usize];
        let level = |n: DVec3, o: DVec3, t: &Tri| t.iter().all(|q| (*q - o).dot(n).abs() <= eps);
        let coplanar = p.n.dot(foe.n).abs() > 0.5
            && (level(p.n, p.tri[0], &foe.tri) || level(foe.n, foe.tri[0], &p.tri));
        let mut cut = |n: DVec3, o: DVec3, touches: &dyn Fn(DVec3, DVec3) -> bool| {
            let mut next = Vec::with_capacity(parts.len() + 1);
            for poly in parts.drain(..) {
                match split(&poly, n, o, eps, touches) {
                    Some(two) => next.extend(two),
                    None => next.push(poly),
                }
            }
            parts = next;
        };
        if coplanar {
            flat.push(foe);
            for k in 0..3 {
                let (u, v) = (foe.tri[k], foe.tri[(k + 1) % 3]);
                let along = (v - u).normalize_or_zero();
                let length = u.distance(v);
                cut(along.cross(foe.n), u, &|a, b| {
                    let (s, t) = ((a - u).dot(along), (b - u).dot(along));
                    s.max(t).min(length) - s.min(t).max(0.0) > eps
                });
            }
        } else {
            cut(foe.n, foe.tri[0], &|a, b| {
                overlaps(a, b, &foe.tri, foe.n, eps)
            });
        }
    }
    parts
        .into_iter()
        .map(|poly| {
            let c = poly.iter().sum::<DVec3>() / poly.len() as f64;
            let on = flat.iter().find(|f| {
                (0..3).all(|k| {
                    let (u, v) = (f.tri[k], f.tri[(k + 1) % 3]);
                    f.n.cross((v - u).normalize_or_zero()).dot(c - u) >= -eps
                })
            });
            let place = match on {
                Some(f) => Place::On(f.n.dot(p.n) > 0.0),
                None if caster.winding(c) > 0.5 => Place::Inside,
                None => Place::Outside,
            };
            (poly, place)
        })
        .collect()
}
