//! Moves points without changing the faces: bend, twist, smooth, noise, sculpt.

use crate::Axis;
use crate::mesh::{EditMesh, count, finite, number, pairs, positive};
use panggung_core::glam::{Vec2, Vec3};
use panggung_core::{Error, Result};
use std::collections::HashSet;

/// How the influence fades from the center (1) to the edge of the radius (0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Falloff {
    Smooth,
    Sphere,
    Linear,
    Sharp,
    Constant,
}
names!(Falloff, "Falloff", Smooth, Sphere, Linear, Sharp, Constant);

impl Falloff {
    /// `t` = distance / radius.
    fn weight(self, t: f32) -> f32 {
        if t > 1.0 {
            return 0.0;
        }
        let k = 1.0 - t;
        match self {
            Self::Smooth => k * k * (3.0 - 2.0 * k),
            Self::Sphere => (1.0 - t * t).sqrt(),
            Self::Linear => k,
            Self::Sharp => k * k,
            Self::Constant => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Brush {
    Inflate,
    Grab,
    Smooth,
    Pinch,
    Flatten,
}
names!(Brush, "Brush", Inflate, Grab, Smooth, Pinch, Flatten);

impl EditMesh {
    /// Move the selected points fully, and other points within `radius` partially.
    pub fn move_soft(
        &mut self,
        points: &[u32],
        offset: Vec3,
        radius: f32,
        falloff: Falloff,
    ) -> Result<()> {
        finite("offset", offset)?;
        number("radius", radius, 0.0, f32::MAX)?;
        let list = self.pick_points(points)?;
        let picked: HashSet<u32> = list.iter().copied().collect();
        self.change(|m| {
            if radius > 0.0 {
                // shortcut: distance is measured from the points on the border of the selection
                // only, switch to the distance from all points when a selection contains a fully
                // selected island that must pull another island.
                let near = m.neighbors();
                let mut rim: Vec<Vec3> = list
                    .iter()
                    .filter(|p| near[**p as usize].iter().any(|q| !picked.contains(q)))
                    .map(|p| m.at(*p))
                    .collect();
                if rim.is_empty() {
                    rim = list.iter().map(|p| m.at(*p)).collect();
                }
                pairs(
                    rim.len(),
                    m.points.len(),
                    "select fewer points for move_soft",
                )?;
                for (i, p) in m.points.iter_mut().enumerate() {
                    if picked.contains(&(i as u32)) {
                        continue;
                    }
                    let far = rim
                        .iter()
                        .map(|r| r.distance_squared(p.at))
                        .fold(f32::MAX, f32::min)
                        .sqrt();
                    p.at += offset * falloff.weight(far / radius);
                }
            }
            for p in &list {
                m.points[*p as usize].at += offset;
            }
            Ok(())
        })
    }

    /// Smooth. Hole edges follow only hole edges, so they do not shrink inward.
    pub fn smooth(
        &mut self,
        points: Option<&[u32]>,
        iterations: u32,
        strength: f32,
        keep_volume: bool,
    ) -> Result<()> {
        count("iterations", iterations, 1, 500)?;
        number("strength", strength, 0.0, 1.0)?;
        let list = self.some_points(points)?;
        self.change(|m| {
            let near = m.smooth_neighbors();
            // Taubin: a shrinking step followed by a slightly larger growing step (pass band 0.1).
            let grow = if keep_volume && strength > 0.0 {
                1.0 / (0.1 - 1.0 / strength)
            } else {
                0.0
            };
            for _ in 0..iterations {
                m.relax(&list, &near, |_| strength);
                if grow != 0.0 {
                    m.relax(&list, &near, |_| grow);
                }
            }
            Ok(())
        })
    }

    pub(crate) fn smooth_neighbors(&self) -> Vec<Vec<u32>> {
        let mut near = self.neighbors();
        let mut rim: Vec<Vec<u32>> = vec![vec![]; self.points.len()];
        for g in self.edges_map().groups().filter(|g| g.len() == 1) {
            let [a, b] = g[0].key;
            rim[a as usize].push(b);
            rim[b as usize].push(a);
        }
        for (n, r) in near.iter_mut().zip(rim) {
            if !r.is_empty() {
                *n = r;
            }
        }
        near
    }

    pub(crate) fn relax(
        &mut self,
        list: &[u32],
        near: &[Vec<u32>],
        strength: impl Fn(Vec3) -> f32,
    ) {
        let moved: Vec<Vec3> = list
            .iter()
            .map(|p| {
                let (at, n) = (self.at(*p), &near[*p as usize]);
                if n.is_empty() {
                    return at;
                }
                let mean = n.iter().map(|q| self.at(*q)).sum::<Vec3>() / n.len() as f32;
                at + (mean - at) * strength(at)
            })
            .collect();
        for (p, at) in list.iter().zip(moved) {
            self.points[*p as usize].at = at;
        }
    }

    /// Shift each point along its normal by noise of -amount..amount.
    pub fn displace(
        &mut self,
        points: Option<&[u32]>,
        amount: f32,
        scale: f32,
        octaves: u32,
        seed: u32,
    ) -> Result<()> {
        number("amount", amount, f32::MIN, f32::MAX)?;
        positive("scale", scale)?;
        count("octaves", octaves, 1, 10)?;
        let list = self.some_points(points)?;
        let normals = self.point_normals();
        self.change(|m| {
            for i in list {
                let p = &mut m.points[i as usize];
                let (mut sum, mut total, mut size, mut power) = (0.0, 0.0, 1.0 / scale, 1.0);
                for o in 0..octaves {
                    sum += noise(p.at * size, seed.wrapping_add(o)) * power;
                    total += power;
                    size *= 2.0;
                    power *= 0.5;
                }
                p.at += normals[i as usize] * (sum / total * amount);
            }
            Ok(())
        })
    }

    /// Bend the long axis `axis` into an arc of `degrees` toward `toward`.
    pub fn bend(&mut self, axis: Axis, toward: Axis, degrees: f32) -> Result<()> {
        number("degrees", degrees, -3600.0, 3600.0)?;
        if axis == toward {
            return Err(Error::new("axis and toward must be two different axes"));
        }
        let (h, d) = (axis.frame().0, toward.frame().0);
        let (lo, hi) = self.bounds();
        let (middle, length) = ((lo + hi) * 0.5, hi[h] - lo[h]);
        if degrees == 0.0 || length == 0.0 {
            return Ok(());
        }
        let radius = length / degrees.to_radians();
        self.change(|m| {
            for p in &mut m.points {
                let (s, c) = ((p.at[h] - middle[h]) / radius).sin_cos();
                let arm = radius - (p.at[d] - middle[d]);
                p.at[h] = middle[h] + arm * s;
                p.at[d] = middle[d] + radius - arm * c;
            }
            Ok(())
        })
    }

    /// Twist around an axis; the negative end stays still, the positive end turns fully.
    pub fn twist(&mut self, axis: Axis, degrees: f32) -> Result<()> {
        number("degrees", degrees, -36_000.0, 36_000.0)?;
        self.along(axis, |t, o| {
            Vec2::from_angle((degrees * t).to_radians()).rotate(o)
        })
    }

    /// Section scale from 1 at the negative end to `scale` at the positive end.
    pub fn taper(&mut self, axis: Axis, scale: f32) -> Result<()> {
        number("scale", scale, 0.0, 1000.0)?;
        self.along(axis, |t, o| o * (1.0 + (scale - 1.0) * t))
    }

    fn along(&mut self, axis: Axis, f: impl Fn(f32, Vec2) -> Vec2) -> Result<()> {
        let (h, a, b) = axis.frame();
        let (lo, hi) = self.bounds();
        let middle = (lo + hi) * 0.5;
        let length = (hi[h] - lo[h]).max(1e-12);
        self.change(|m| {
            for p in &mut m.points {
                let o = Vec2::new(p.at[a] - middle[a], p.at[b] - middle[b]);
                let o = f((p.at[h] - lo[h]) / length, o);
                p.at[a] = middle[a] + o.x;
                p.at[b] = middle[b] + o.y;
            }
            Ok(())
        })
    }

    /// One brush stroke on all points within `radius` of `center`.
    pub fn sculpt(
        &mut self,
        brush: Brush,
        center: Vec3,
        radius: f32,
        strength: f32,
        direction: Vec3,
        falloff: Falloff,
    ) -> Result<()> {
        finite("center", center)?;
        positive("radius", radius)?;
        match brush {
            Brush::Inflate | Brush::Grab => number("strength", strength, f32::MIN, f32::MAX)?,
            _ => number("strength", strength, 0.0, 1.0)?,
        }
        if brush == Brush::Grab {
            finite("direction", direction)?;
        }
        let weight = |p: Vec3| falloff.weight(p.distance(center) / radius);
        let list: Vec<u32> = (0..self.points.len() as u32)
            .filter(|p| self.at(*p).distance(center) <= radius)
            .collect();
        if list.is_empty() {
            let near = self
                .points
                .iter()
                .map(|p| p.at.distance(center))
                .fold(f32::MAX, f32::min);
            return Err(Error::new(format!(
                "The brush does not touch any point; the nearest one is {near:.3} away while the radius is {radius}"
            )));
        }
        self.change(|m| {
            if brush == Brush::Smooth {
                let near = m.smooth_neighbors();
                m.relax(&list, &near, |p| strength * weight(p));
                return Ok(());
            }
            let normals = m.point_normals();
            let (mut facing, mut middle, mut total) = (Vec3::ZERO, Vec3::ZERO, 0.0);
            for p in &list {
                let w = weight(m.at(*p)).max(1e-6);
                facing += normals[*p as usize] * w;
                middle += m.at(*p) * w;
                total += w;
            }
            let (facing, middle) = (facing.normalize_or_zero(), middle / total);
            for p in list {
                let at = m.at(p);
                let w = weight(at) * strength;
                m.points[p as usize].at += match brush {
                    Brush::Inflate => normals[p as usize] * w,
                    Brush::Grab => direction * w,
                    // Sideways only, so the surface does not become concave as well.
                    Brush::Pinch => {
                        let d = center - at;
                        (d - facing * d.dot(facing)) * w
                    }
                    Brush::Flatten => facing * ((middle - at).dot(facing) * w),
                    Brush::Smooth => Vec3::ZERO,
                };
            }
            Ok(())
        })
    }
}

/// Three-dimensional gradient noise, roughly -1..1, the same on every machine.
fn noise(p: Vec3, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let base = cell.to_array().map(|v| v as i64 as u32);
    let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let mut sum = 0.0;
    for i in 0..8u32 {
        let o = [i & 1, i >> 1 & 1, i >> 2];
        let mut h = seed ^ 0x9e37_79b9;
        for (b, o) in base.iter().zip(o) {
            h = (h ^ b.wrapping_add(o)).wrapping_mul(0x85eb_ca6b);
            h ^= h >> 15;
        }
        h = h.wrapping_mul(0xc2b2_ae35);
        h ^= h >> 16;
        let o = Vec3::new(o[0] as f32, o[1] as f32, o[2] as f32);
        let d = f - o;
        // The twelve directions of cube edges, as in Perlin.
        let (a, b) = match h % 3 {
            0 => (d.x, d.y),
            1 => (d.y, d.z),
            _ => (d.x, d.z),
        };
        let g = if h & 16 == 0 { a } else { -a } + if h & 32 == 0 { b } else { -b };
        let w = Vec3::ONE - o + (o * 2.0 - 1.0) * fade;
        sum += g * w.element_product();
    }
    sum
}
