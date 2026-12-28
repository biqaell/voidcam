//! Texture coordinates, point colors, and bone weights.

use crate::Axis;
use crate::curve::all_finite;
use crate::mesh::{
    EditMesh, Union, bounds, degrees_between, direction, newell, number, pairs, positive, set_bones,
};
use panggung_core::glam::{Vec2, Vec3};
use panggung_core::{Color3, Error, Result};
use std::collections::HashSet;
use std::f32::consts::TAU;

/// Projection onto the axis closest to `n`, upright when seen from outside.
pub(crate) fn box_uv(n: Vec3, p: Vec3) -> Vec2 {
    let a = n.abs();
    // A 45 degree slope must always fall on the same axis despite rounding errors.
    let axis = if a.y >= a.x - 1e-4 && a.y >= a.z - 1e-4 {
        Vec3::Y * n.y.signum()
    } else if a.x >= a.z - 1e-4 {
        Vec3::X * n.x.signum()
    } else {
        Vec3::Z * n.z.signum()
    };
    planar(axis, p)
}

fn planar(n: Vec3, p: Vec3) -> Vec2 {
    let up = if n.y.abs() > 0.99 {
        Vec3::NEG_Z
    } else {
        Vec3::Y.reject_from_normalized(n).normalize()
    };
    Vec2::new(p.dot(up.cross(n)), -p.dot(up))
}

const TOO_WIDE: f32 = 60.0;

impl EditMesh {
    /// One flat projection from direction `normal`.
    pub fn uv_planar(&mut self, faces: Option<&[u32]>, normal: Vec3, scale: f32) -> Result<()> {
        positive("scale", scale)?;
        let n = direction("normal", normal)?;
        self.map_uv(faces, |_, p| planar(n, p) / scale)
    }

    /// Each face is projected from the axis it faces most.
    pub fn uv_box(&mut self, faces: Option<&[u32]>, scale: f32) -> Result<()> {
        positive("scale", scale)?;
        self.map_uv(faces, |n, p| box_uv(n, p) / scale)
    }

    fn map_uv(&mut self, faces: Option<&[u32]>, f: impl Fn(Vec3, Vec3) -> Vec2) -> Result<()> {
        let faces = self.some_faces(faces)?;
        self.change(|m| {
            for i in faces {
                let n = m.normal(i);
                for k in 0..m.faces[i as usize].corners.len() {
                    let p = m.at(m.faces[i as usize].corners[k].point);
                    m.faces[i as usize].corners[k].uv = f(n, p);
                }
            }
            Ok(())
        })
    }

    pub fn uv_cylinder(&mut self, faces: Option<&[u32]>, axis: Axis) -> Result<()> {
        self.uv_round(faces, axis, false)
    }

    pub fn uv_ball(&mut self, faces: Option<&[u32]>, axis: Axis) -> Result<()> {
        self.uv_round(faces, axis, true)
    }

    fn uv_round(&mut self, faces: Option<&[u32]>, axis: Axis, ball: bool) -> Result<()> {
        let faces = self.some_faces(faces)?;
        let (h, a, b) = axis.frame();
        let (lo, hi) = bounds(
            faces
                .iter()
                .flat_map(|f| self.positions(&self.faces[*f as usize])),
        );
        let (center, size) = ((lo + hi) * 0.5, hi - lo);
        self.change(|m| {
            for f in faces {
                let n = m.normal(f);
                let at = m.positions(&m.faces[f as usize]);
                let corners = &mut m.faces[f as usize].corners;
                if !ball && n[h].abs() > 0.9 {
                    // Cylinder caps: a full circle in 0..1.
                    let span = size[a].max(size[b]).max(1e-12);
                    let flip = n[h].signum();
                    for (c, p) in corners.iter_mut().zip(&at) {
                        let d = (*p - center) / span;
                        c.uv = Vec2::new(d[b], d[a] * flip) + 0.5;
                    }
                    continue;
                }
                let mut angles: Vec<Option<f32>> = at
                    .iter()
                    .map(|p| {
                        let d = *p - center;
                        let r = Vec2::new(d[a], d[b]);
                        (r.length() > d.length().max(size[h]) * 1e-5)
                            .then(|| (r.y.atan2(r.x) / TAU).rem_euclid(1.0))
                    })
                    .collect();
                // Faces that cross the seam continue past 1 so the texture is not reversed.
                let first = angles.iter().flatten().next().copied().unwrap_or(0.0);
                for u in angles.iter_mut().flatten() {
                    *u -= (*u - first).round();
                }
                let known: Vec<f32> = angles.iter().flatten().copied().collect();
                let middle = known.iter().sum::<f32>() / known.len().max(1) as f32;
                for ((c, p), u) in corners.iter_mut().zip(&at).zip(angles) {
                    let d = *p - center;
                    let v = if ball {
                        (d[h] / d.length().max(1e-12)).clamp(-1.0, 1.0).acos() / (TAU * 0.5)
                    } else {
                        0.5 - d[h] / size[h].max(1e-12)
                    };
                    c.uv = Vec2::new(u.unwrap_or(middle), v);
                }
            }
            Ok(())
        })
    }

    /// Cut into islands at folds above `angle`, project each island, then lay them out in 0..1.
    pub fn uv_unwrap(&mut self, angle: f32, margin: f32) -> Result<()> {
        number("angle", angle, 0.0, 180.0)?;
        number("margin", margin, 0.0, 0.1)?;
        let area: Vec<Vec3> = self
            .faces
            .iter()
            .map(|f| newell(&self.positions(f)))
            .collect();
        let unit: Vec<Vec3> = area.iter().map(|a| a.normalize_or_zero()).collect();
        let mut near = vec![vec![]; self.faces.len()];
        for g in self.edges_map().groups() {
            if let [a, b] = g
                && !self.sharp.contains(&a.key)
                && degrees_between(unit[a.face as usize], unit[b.face as usize]) <= angle
            {
                near[a.face as usize].push(b.face);
                near[b.face as usize].push(a.face);
            }
        }
        let mut order: Vec<u32> = (0..self.faces.len() as u32).collect();
        order.sort_by(|a, b| {
            let size = |i: &u32| area[*i as usize].length_squared();
            size(b).total_cmp(&size(a)).then(a.cmp(b))
        });
        let mut done = vec![false; self.faces.len()];
        let mut charts = vec![];
        for seed in order {
            if std::mem::replace(&mut done[seed as usize], true) {
                continue;
            }
            let n = unit[seed as usize].try_normalize().unwrap_or(Vec3::Y);
            let mut list = vec![seed];
            let mut k = 0;
            while k < list.len() {
                for &f in &near[list[k] as usize] {
                    // Faces too slanted relative to the projection direction would be flattened or
                    // overlap.
                    if !done[f as usize] && degrees_between(unit[f as usize], n) <= TOO_WIDE {
                        done[f as usize] = true;
                        list.push(f);
                    }
                }
                k += 1;
            }
            charts.push(self.chart(list, n));
        }
        self.change(|m| {
            m.pack(charts, margin);
            Ok(())
        })
    }

    fn chart(&self, faces: Vec<u32>, n: Vec3) -> Chart {
        let uv: Vec<Vec2> = faces
            .iter()
            .flat_map(|f| self.positions(&self.faces[*f as usize]))
            .map(|p| planar(n, p))
            .collect();
        let turned = |deg: f32| {
            let r = Vec2::from_angle(deg.to_radians());
            let t: Vec<Vec2> = uv.iter().map(|p| r.rotate(*p)).collect();
            let (lo, hi) = t
                .iter()
                .fold((t[0], t[0]), |(a, b), p| (a.min(*p), b.max(*p)));
            (t, lo, hi - lo)
        };
        let (mut uv, lo, size) = (0..18)
            .map(|i| turned(i as f32 * 5.0))
            .reduce(|a, b| {
                if b.2.element_product() < a.2.element_product() * 0.999 {
                    b
                } else {
                    a
                }
            })
            .unwrap_or_default();
        for p in &mut uv {
            *p -= lo;
        }
        Chart { faces, uv, size }
    }

    /// Arrange the islands in rows from the tallest.
    fn pack(&mut self, mut charts: Vec<Chart>, margin: f32) {
        for c in &mut charts {
            if c.size.y > c.size.x {
                for p in &mut c.uv {
                    *p = Vec2::new(c.size.y - p.y, p.x);
                }
                c.size = Vec2::new(c.size.y, c.size.x);
            }
        }
        charts.sort_by(|a, b| b.size.y.total_cmp(&a.size.y));
        let total: f32 = charts.iter().map(|c| c.size.element_product()).sum();
        let widest = charts.iter().map(|c| c.size.x).fold(0.0, f32::max);
        let mut best: Option<(f32, f32, Vec<Vec2>)> = None;
        for grow in 0..12 {
            let width = (total.sqrt() * (1.0 + grow as f32 * 0.1)).max(widest);
            let gap = width * margin;
            let (mut at, mut row, mut right) = (Vec2::splat(gap), 0.0f32, 0.0f32);
            let places: Vec<Vec2> = charts
                .iter()
                .map(|c| {
                    if at.x > gap && at.x + c.size.x > width + gap {
                        at = Vec2::new(gap, at.y + row + gap);
                        row = 0.0;
                    }
                    let here = at;
                    at.x += c.size.x + gap;
                    row = row.max(c.size.y);
                    right = right.max(at.x);
                    here
                })
                .collect();
            let side = right.max(at.y + row + gap);
            if best.as_ref().is_none_or(|b| side < b.0) {
                best = Some((side, gap, places));
            }
        }
        let Some((side, _, places)) = best.filter(|b| b.0 > 0.0) else {
            return;
        };
        for (c, place) in charts.iter().zip(places) {
            let mut uv = c.uv.iter();
            for f in &c.faces {
                for (corner, p) in self.faces[*f as usize].corners.iter_mut().zip(&mut uv) {
                    corner.uv = (place + *p) / side;
                }
            }
        }
    }

    /// Scale, rotate (around the center 0.5, 0.5), then shift the UVs.
    pub fn uv_transform(
        &mut self,
        faces: Option<&[u32]>,
        scale: Vec2,
        degrees: f32,
        offset: Vec2,
    ) -> Result<()> {
        let faces = self.some_faces(faces)?;
        let turn = Vec2::from_angle(degrees.to_radians());
        self.change(|m| {
            for f in faces {
                for c in &mut m.faces[f as usize].corners {
                    c.uv = turn.rotate((c.uv - 0.5) * scale) + 0.5 + offset;
                }
            }
            Ok(())
        })
    }

    pub fn paint_faces(&mut self, faces: Option<&[u32]>, color: Color3, alpha: f32) -> Result<()> {
        let faces = self.some_faces(faces)?;
        number("alpha", alpha, 0.0, 1.0)?;
        self.change(|m| {
            for f in faces {
                for c in &mut m.faces[f as usize].corners {
                    c.color = color.linear().extend(alpha);
                }
            }
            Ok(())
        })
    }

    pub fn paint_points(
        &mut self,
        points: Option<&[u32]>,
        color: Color3,
        strength: f32,
    ) -> Result<()> {
        let points: HashSet<u32> = self.some_points(points)?.into_iter().collect();
        number("strength", strength, 0.0, 1.0)?;
        self.change(|m| {
            for c in m.faces.iter_mut().flat_map(|f| &mut f.corners) {
                if points.contains(&c.point) {
                    c.color = c.color.lerp(color.linear().extend(c.color.w), strength);
                }
            }
            Ok(())
        })
    }

    /// The influence of one bone; the other bones at that point are scaled so the sum stays 1. A
    /// point without other bones follows this bone fully.
    pub fn set_weight(&mut self, points: &[u32], joint: u16, weight: f32) -> Result<()> {
        let points = self.pick_points(points)?;
        number("weight", weight, 0.0, 1.0)?;
        for p in points {
            let p = &mut self.points[p as usize];
            let mut others: Vec<(u16, f32)> = p
                .joints
                .into_iter()
                .zip(p.weights.to_array())
                .filter(|(j, w)| *j != joint && *w > 0.0)
                .collect();
            others.sort_by(|a, b| b.1.total_cmp(&a.1));
            others.truncate(3);
            let sum: f32 = others.iter().map(|o| o.1).sum();
            for o in &mut others {
                o.1 *= (1.0 - weight) / sum;
            }
            others.push((joint, weight));
            others.retain(|o| o.1 > 0.0);
            set_bones(p, others);
        }
        Ok(())
    }

    /// Weights from the distance to bone segments; the larger `sharpness`, the firmer the boundary
    /// between bones.
    pub fn weights_by_distance(
        &mut self,
        points: Option<&[u32]>,
        bones: &[(Vec3, Vec3)],
        sharpness: f32,
    ) -> Result<()> {
        let points = self.some_points(points)?;
        number("sharpness", sharpness, 0.1, 64.0)?;
        if bones.is_empty() || bones.len() > usize::from(u16::MAX) {
            return Err(Error::new("bones needs 1 to 65535 bones"));
        }
        pairs(points.len(), bones.len(), "reduce the points or the bones")?;
        for (a, b) in bones {
            all_finite("bones", &[*a, *b])?;
        }
        for i in points {
            let p = &mut self.points[i as usize];
            let far: Vec<f32> = bones
                .iter()
                .map(|(a, b)| {
                    let d = *b - *a;
                    let t = (p.at - *a).dot(d) / d.length_squared().max(1e-12);
                    p.at.distance(*a + d * t.clamp(0.0, 1.0)).max(1e-5)
                })
                .collect();
            let nearest = far.iter().copied().fold(f32::MAX, f32::min);
            let list = far
                .iter()
                .enumerate()
                .map(|(j, d)| (j as u16, (nearest / d).powf(sharpness)))
                .filter(|(_, w)| *w > 0.01)
                .collect();
            set_bones(p, list);
        }
        Ok(())
    }

    pub fn clear_weights(&mut self) {
        for p in &mut self.points {
            set_bones(p, vec![]);
        }
    }

    /// Groups of faces with continuous UVs; used to recognize UV seams.
    pub(crate) fn uv_split(&self, a: crate::mesh::Side, b: crate::mesh::Side) -> bool {
        let uv = |s: crate::mesh::Side, next: u32| {
            let c = &self.faces[s.face as usize].corners;
            c[(s.corner + next) as usize % c.len()].uv
        };
        uv(a, 0).distance_squared(uv(b, 1)) > 1e-10 || uv(a, 1).distance_squared(uv(b, 0)) > 1e-10
    }
}

struct Chart {
    faces: Vec<u32>,
    uv: Vec<Vec2>,
    size: Vec2,
}

/// Used by `orient` and `solidify`: groups of faces connected through edges.
pub(crate) fn shells(m: &EditMesh) -> Union {
    let mut set = Union::new(m.faces.len());
    for g in m.edges_map().groups() {
        for s in &g[1..] {
            set.join(g[0].face, s.face);
        }
    }
    set
}
