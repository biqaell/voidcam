//! Curves, and surfaces built from a row of sections: lathe, sweep, loft.

use crate::mesh::{Corner, EditMesh, Face, Point, count, finite, number, room, tidy};
use panggung_core::glam::{Quat, Vec2, Vec3};
use panggung_core::{Error, Result};

#[derive(Debug, Clone)]
pub struct Sweep {
    pub closed_profile: bool,
    pub closed_path: bool,
    /// Close both ends of an open path.
    pub caps: bool,
    /// Section scales, spread evenly along the path. Empty = 1.
    pub scale: Vec<f32>,
    /// Total twist in degrees.
    pub twist: f32,
}

impl Default for Sweep {
    fn default() -> Self {
        Self {
            closed_profile: true,
            closed_path: false,
            caps: true,
            scale: vec![],
            twist: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Loft {
    pub closed_sections: bool,
    /// The last section is joined to the first.
    pub closed: bool,
    pub caps: bool,
    /// More than 1: intermediate sections are inserted along a smooth curve.
    pub segments: u32,
}

impl Default for Loft {
    fn default() -> Self {
        Self {
            closed_sections: true,
            closed: false,
            caps: true,
            segments: 1,
        }
    }
}

/// A chain of cubic Bezier curves: point, control, control, point, control, ...
pub fn bezier(points: &[Vec3], segments: u32) -> Result<Vec<Vec3>> {
    count("segments", segments, 1, 1000)?;
    if points.len() < 4 || points.len() % 3 != 1 {
        return Err(Error::new(format!(
            "bezier needs 4, 7, 10, ... points (point, two controls, point, ...), not {}",
            points.len()
        )));
    }
    all_finite("points", points)?;
    room(points.len() / 3 * segments as usize)?;
    let mut out = vec![points[0]];
    for k in (0..points.len() - 1).step_by(3) {
        let [a, b, c, d] = [points[k], points[k + 1], points[k + 2], points[k + 3]];
        out.extend((1..=segments).map(|i| {
            let t = i as f32 / segments as f32;
            let s = 1.0 - t;
            a * (s * s * s) + b * (3.0 * s * s * t) + c * (3.0 * s * t * t) + d * (t * t * t)
        }));
    }
    Ok(out)
}

/// A smooth curve through all points. When `closed`, the first point is not repeated at the end.
pub fn catmull_rom(points: &[Vec3], closed: bool, segments: u32) -> Result<Vec<Vec3>> {
    count("segments", segments, 1, 1000)?;
    all_finite("points", points)?;
    if points.len() < if closed { 3 } else { 2 } {
        return Err(Error::new(
            "catmull_rom needs at least 2 points (3 when closed)",
        ));
    }
    room(points.len() * segments as usize)?;
    let n = points.len();
    let mut out = vec![];
    for k in 0..if closed { n } else { n - 1 } {
        let p = around(n, k, closed).map(|i| match i {
            Ok(i) => points[i],
            // Phantom points beyond the ends keep the ends of the curve naturally straight.
            Err((near, far)) => points[near] * 2.0 - points[far],
        });
        out.extend((0..segments).map(|i| spline(p, i as f32 / segments as f32)));
    }
    if !closed {
        out.push(points[n - 1]);
    }
    Ok(out)
}

type Slot = std::result::Result<usize, (usize, usize)>;

fn around(n: usize, k: usize, closed: bool) -> [Slot; 4] {
    if closed {
        return [Ok((k + n - 1) % n), Ok(k), Ok((k + 1) % n), Ok((k + 2) % n)];
    }
    [
        if k == 0 { Err((0, 1)) } else { Ok(k - 1) },
        Ok(k),
        Ok(k + 1),
        if k + 2 < n {
            Ok(k + 2)
        } else {
            Err((n - 1, n - 2))
        },
    ]
}

fn spline([a, b, c, d]: [Vec3; 4], t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    (b * 2.0
        + (c - a) * t
        + (a * 2.0 - b * 5.0 + c * 4.0 - d) * t2
        + (b * 3.0 - a - c * 3.0 + d) * t3)
        * 0.5
}

/// Redivide a line into `total` evenly spaced points.
pub fn resample(points: &[Vec3], closed: bool, total: u32) -> Result<Vec<Vec3>> {
    count("count", total, 2, 100_000)?;
    all_finite("points", points)?;
    if points.len() < 2 {
        return Err(Error::new("resample needs at least 2 points"));
    }
    let marks = fractions(points, closed);
    let mut k = 0;
    Ok((0..total)
        .map(|i| {
            let t = i as f32 / if closed { total } else { total - 1 } as f32;
            while k + 2 < marks.len() && marks[k + 1] <= t {
                k += 1;
            }
            let f = ((t - marks[k]) / (marks[k + 1] - marks[k]).max(1e-12)).clamp(0.0, 1.0);
            points[k].lerp(points[(k + 1) % points.len()], f)
        })
        .collect())
}

pub(crate) fn all_finite(name: &str, points: &[Vec3]) -> Result<()> {
    points.iter().try_for_each(|p| finite(name, *p))
}

pub(crate) fn flat3(points: &[Vec2]) -> Vec<Vec3> {
    points.iter().map(|p| p.extend(0.0)).collect()
}

pub(crate) fn signed_area(p: &[Vec2]) -> f32 {
    (0..p.len())
        .map(|i| (p[i] - p[0]).perp_dot(p[(i + 1) % p.len()] - p[0]))
        .sum::<f32>()
        * 0.5
}

/// Cumulative distance 0..1 at each point; one extra value (1) when closed.
fn fractions(p: &[Vec3], closed: bool) -> Vec<f32> {
    let mut out = vec![0.0];
    for i in 1..p.len() + usize::from(closed) {
        out.push(out[i - 1] + p[i - 1].distance(p[i % p.len()]));
    }
    let total = out[out.len() - 1];
    let last = (out.len() - 1).max(1) as f32;
    for (i, v) in out.iter_mut().enumerate() {
        *v = if total > 0.0 {
            *v / total
        } else {
            i as f32 / last
        };
    }
    out
}

/// A grid from rows of points; outward = column direction x row direction. A row whose points all
/// coincide becomes a pole. `caps` closes the first and last rows. Second result: point indices per
/// row.
pub(crate) fn grid(
    rows: &[Vec<Vec3>],
    wrap_u: bool,
    wrap_v: bool,
    caps: [bool; 2],
) -> Result<(EditMesh, Vec<Vec<u32>>)> {
    let (h, w) = (rows.len(), rows[0].len());
    room(h * w)?;
    let mut mesh = EditMesh::default();
    let mut pole = vec![false; h];
    let ids: Vec<Vec<u32>> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            pole[i] = row.iter().all(|p| *p == row[0]);
            if pole[i] {
                return vec![mesh.add(Point::new(row[0])); w];
            }
            row.iter().map(|p| mesh.add(Point::new(*p))).collect()
        })
        .collect();
    let length = |r: &[Vec3]| r.windows(2).map(|p| p[0].distance(p[1])).sum::<f32>();
    let widest = rows
        .iter()
        .max_by(|a, b| length(a).total_cmp(&length(b)))
        .unwrap_or(&rows[0]);
    let us = fractions(widest, wrap_u);
    let vs = fractions(&rows.iter().map(|r| r[0]).collect::<Vec<_>>(), wrap_v);
    for i in 0..if wrap_v { h } else { h - 1 } {
        for j in 0..if wrap_u { w } else { w - 1 } {
            let corner = |di: usize, dj: usize| {
                let r = (i + di) % h;
                let u = if pole[r] {
                    (us[j] + us[j + 1]) * 0.5
                } else {
                    us[j + dj]
                };
                Corner::new(ids[r][(j + dj) % w], Vec2::new(u, 1.0 - vs[i + di]))
            };
            mesh.faces.push(Face {
                corners: vec![corner(0, 0), corner(0, 1), corner(1, 1), corner(1, 0)],
                tags: 0,
            });
        }
    }
    for (on, r) in [(caps[0], 0), (caps[1], h - 1)] {
        if on && !pole[r] {
            let mut ring = ids[r].clone();
            if r == 0 {
                ring.reverse();
            }
            let face = mesh.cap(&ring);
            mesh.faces.push(face);
        }
    }
    Ok((mesh, ids))
}

impl EditMesh {
    /// Cap faces with flat UVs that fill 0..1.
    pub(crate) fn cap(&self, ring: &[u32]) -> Face {
        let at: Vec<Vec3> = ring.iter().map(|i| self.at(*i)).collect();
        let n = crate::mesh::newell(&at).normalize_or(Vec3::Y);
        let flat: Vec<Vec2> = at.iter().map(|p| crate::uv::box_uv(n, *p)).collect();
        let (lo, hi) = flat
            .iter()
            .fold((flat[0], flat[0]), |(a, b), p| (a.min(*p), b.max(*p)));
        let span = (hi - lo).max_element().max(1e-12);
        Face {
            corners: ring
                .iter()
                .zip(flat)
                .map(|(i, p)| Corner::new(*i, (p - (lo + hi) * 0.5) / span + 0.5))
                .collect(),
            tags: 0,
        }
    }

    pub(crate) fn finish(mut self) -> Result<Self> {
        self.clean();
        self.check()?;
        if self.faces.is_empty() {
            return Err(Error::new(
                "The result has no faces at all; its size is zero or all its points are collinear",
            ));
        }
        Ok(self)
    }

    /// Revolve a profile (x = radius, y = height) around the Y axis.
    pub fn lathe(profile: &[Vec2], segments: u32, degrees: f32, closed: bool) -> Result<Self> {
        count("segments", segments, 3, 4096)?;
        number("degrees", degrees, 0.01, 360.0)?;
        all_finite("profile", &flat3(profile))?;
        if profile.iter().any(|p| p.x < 0.0) {
            return Err(Error::new("profile.x is the radius and cannot be negative"));
        }
        let mut profile = profile.to_vec();
        if closed {
            tidy(&mut profile, |p| p.to_array().map(f32::to_bits));
        } else {
            profile.dedup();
        }
        if profile.len() < if closed { 3 } else { 2 } {
            return Err(Error::new(
                "profile needs at least 2 distinct points (3 when closed)",
            ));
        }
        let n = profile.len();
        let turn = |f: fn(Vec2, Vec2) -> f32| {
            (0..if closed { n } else { n - 1 })
                .map(|i| f(profile[i], profile[(i + 1) % n]))
                .sum::<f32>()
        };
        // The profile may be drawn in either direction: a positive volume means it already faces
        // outward; a flat disc faces up.
        let inside = turn(|a, b| (a.x * a.x + a.x * b.x + b.x * b.x) * (b.y - a.y));
        if inside < 0.0 || (inside == 0.0 && turn(|a, b| b.x - a.x) > 0.0) {
            profile.reverse();
        }
        let full = degrees >= 360.0;
        let columns = segments + u32::from(!full);
        let rows: Vec<Vec<Vec3>> = profile
            .iter()
            .map(|p| {
                (0..columns)
                    .map(|j| {
                        let a = (degrees * j as f32 / segments as f32).to_radians();
                        Vec3::new(p.x * a.sin(), p.y, p.x * a.cos())
                    })
                    .collect()
            })
            .collect();
        let (mut mesh, ids) = grid(&rows, full, closed, [false; 2])?;
        if !full && (closed || (profile[0].x == 0.0 && profile[n - 1].x == 0.0)) {
            let first: Vec<u32> = ids.iter().map(|r| r[0]).collect();
            let last: Vec<u32> = ids.iter().rev().map(|r| r[columns as usize - 1]).collect();
            for ring in [first, last] {
                let face = mesh.cap(&ring);
                mesh.faces.push(face);
            }
        }
        mesh.finish()
    }

    /// Pull a profile along a path. Seen along the path: profile x goes right, y goes up.
    pub fn sweep(profile: &[Vec2], path: &[Vec3], options: &Sweep) -> Result<Self> {
        all_finite("profile", &flat3(profile))?;
        all_finite("path", path)?;
        number("twist", options.twist, -36_000.0, 36_000.0)?;
        if let Some(s) = options.scale.iter().find(|s| !s.is_finite() || **s < 0.0) {
            return Err(Error::new(format!(
                "scale must be a number of 0 or more, not {s}"
            )));
        }
        let mut profile = profile.to_vec();
        let mut path = path.to_vec();
        profile.dedup();
        path.dedup();
        let trim = |closed: bool, same: bool| closed && same;
        if trim(options.closed_profile, profile.first() == profile.last()) {
            profile.pop();
        }
        if trim(options.closed_path, path.first() == path.last()) {
            path.pop();
        }
        if profile.len() < if options.closed_profile { 3 } else { 2 } {
            return Err(Error::new(
                "profile needs at least 3 distinct points (2 when closed_profile = false)",
            ));
        }
        let n = path.len();
        if n < if options.closed_path { 3 } else { 2 } {
            return Err(Error::new(
                "path needs at least 2 distinct points (3 when closed_path)",
            ));
        }
        if options.closed_path && options.twist % 360.0 != 0.0 {
            return Err(Error::new(
                "A closed path can only be twisted by multiples of 360 degrees so that its ends meet",
            ));
        }
        room(n * profile.len())?;
        // Made clockwise because the grid faces outward relative to the path direction.
        if options.closed_profile && signed_area(&profile) > 0.0 {
            profile.reverse();
        }
        let frames = frames(&path, options.closed_path);
        let mut scales = if options.scale.is_empty() {
            vec![1.0]
        } else {
            options.scale.clone()
        };
        if options.closed_path {
            scales.push(scales[0]);
        }
        let steps = if options.closed_path { n } else { n - 1 } as f32;
        let rows: Vec<Vec<Vec3>> = (0..n)
            .map(|i| {
                let t = i as f32 / steps;
                let at = t * (scales.len() - 1) as f32;
                let k = (at as usize).min(scales.len() - 1);
                let next = scales[(k + 1).min(scales.len() - 1)];
                let scale = scales[k] + (next - scales[k]) * at.fract();
                let spin = Vec2::from_angle((options.twist * t).to_radians());
                let f = &frames[i];
                profile
                    .iter()
                    .map(|p| {
                        let q = spin.rotate(*p) * scale;
                        let o = f.right * q.x + f.up * q.y;
                        path[i] + o + f.bend * o.dot(f.bend) * (f.stretch - 1.0)
                    })
                    .collect()
            })
            .collect();
        let caps = options.caps && options.closed_profile && !options.closed_path;
        grid(
            &rows,
            options.closed_profile,
            options.closed_path,
            [caps; 2],
        )?
        .0
        .finish()
    }

    /// A surface through several sections. Different point counts are first made equal with
    /// `resample`.
    pub fn loft(sections: &[Vec<Vec3>], options: &Loft) -> Result<Self> {
        count("segments", options.segments, 1, 1000)?;
        if sections.len() < if options.closed { 3 } else { 2 } {
            return Err(Error::new("loft needs at least 2 sections (3 when closed)"));
        }
        let least = if options.closed_sections { 3 } else { 2 };
        for (i, s) in sections.iter().enumerate() {
            all_finite("sections", s)?;
            // A single point is allowed: it becomes a pointed end.
            if s.len() < least && s.len() != 1 {
                return Err(Error::new(format!(
                    "Section {i} has {} points; it needs at least {least}, or 1 for a pointed end",
                    s.len()
                )));
            }
        }
        let width = sections.iter().map(Vec::len).max().unwrap_or(0);
        if width < least {
            return Err(Error::new("Every section contains only one point"));
        }
        room(width * sections.len() * options.segments as usize)?;
        let mut rows = vec![];
        for s in sections {
            rows.push(match s.len() {
                1 => vec![s[0]; width],
                n if n == width => s.clone(),
                _ => resample(s, options.closed_sections, width as u32)?,
            });
        }
        if options.segments > 1 {
            let columns = (0..width)
                .map(|j| {
                    let c: Vec<Vec3> = rows.iter().map(|r| r[j]).collect();
                    catmull_rom(&c, options.closed, options.segments)
                })
                .collect::<Result<Vec<_>>>()?;
            rows = (0..columns[0].len())
                .map(|i| columns.iter().map(|c| c[i]).collect())
                .collect();
        }
        let caps = options.caps && options.closed_sections && !options.closed;
        let mut mesh = grid(&rows, options.closed_sections, options.closed, [caps; 2])?
            .0
            .finish()?;
        if mesh.is_closed() && mesh.volume() < 0.0 {
            mesh.flip(None)?;
        }
        Ok(mesh)
    }
}

pub(crate) struct Frame {
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    /// The direction of a turn and its stretch, so that the section keeps its thickness at path
    /// corners.
    pub bend: Vec3,
    pub stretch: f32,
}

/// A twist-free frame at each path point (consecutive points must differ).
pub(crate) fn frames(path: &[Vec3], closed: bool) -> Vec<Frame> {
    let n = path.len();
    let step = |i: usize| (path[(i + 1) % n] - path[i]).normalize();
    let ways: Vec<(Vec3, Vec3)> = (0..n)
        .map(|i| match (i, closed) {
            (0, false) => (step(0), step(0)),
            (i, false) if i == n - 1 => (step(n - 2), step(n - 2)),
            _ => (step((i + n - 1) % n), step(i)),
        })
        .collect();
    let tangent = |(a, b): (Vec3, Vec3)| (a + b).try_normalize().unwrap_or(b);
    let first = tangent(ways[0]);
    let upward = if first.y.abs() > 0.99 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let mut right = first.cross(upward).normalize();
    let mut last = first;
    let mut out: Vec<Frame> = ways
        .iter()
        .map(|w| {
            let forward = tangent(*w);
            right = Quat::from_rotation_arc(last, forward) * right;
            right = right.reject_from_normalized(forward).normalize();
            last = forward;
            Frame {
                right,
                up: right.cross(forward),
                forward,
                bend: (w.1 - w.0).normalize_or_zero(),
                stretch: (1.0 / forward.dot(w.0).max(0.25)).max(1.0),
            }
        })
        .collect();
    if closed {
        let home = Quat::from_rotation_arc(last, first) * right;
        let gap = home
            .cross(out[0].right)
            .dot(first)
            .atan2(home.dot(out[0].right));
        for (i, f) in out.iter_mut().enumerate() {
            let q = Quat::from_axis_angle(f.forward, gap * i as f32 / n as f32);
            f.right = q * f.right;
            f.up = q * f.up;
        }
    }
    out
}
