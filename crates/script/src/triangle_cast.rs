//! Swept translational probes against one two-sided triangle.
use voidcam_core::glam::{Affine3A, Vec3};

pub struct Sweep {
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

pub enum Contact {
    Clear,
    Overlapping,
    Hit(Sweep),
}

fn inside(p: Vec3, a: Vec3, b: Vec3, c: Vec3, normal: Vec3) -> bool {
    [(a, b), (b, c), (c, a)]
        .iter()
        .all(|&(from, to)| ((to - from).cross(p - from)).dot(normal) >= -1e-6)
}

fn segment_point(p: Vec3, a: Vec3, b: Vec3) -> Vec3 {
    let edge = b - a;
    let f = (p - a).dot(edge) / edge.length_squared().max(f32::MIN_POSITIVE);
    a + edge * f.clamp(0.0, 1.0)
}

fn quadratic_enter(origin: Vec3, travel: Vec3, radius: f32) -> Option<f32> {
    let speed = travel.length_squared();
    let b = origin.dot(travel);
    let c = origin.length_squared() - radius * radius;
    let disc = b * b - speed * c;
    if speed <= f32::MIN_POSITIVE || disc < 0.0 || b >= 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / speed;
    (0.0..=1.0).contains(&t).then_some(t)
}

pub fn sphere(origin: Vec3, delta: Vec3, radius: f32, tri: [Vec3; 3]) -> Contact {
    let [a, b, c] = tri;
    let face = (b - a).cross(c - a).normalize_or_zero();
    if face == Vec3::ZERO {
        return Contact::Clear;
    }
    let signed = (origin - a).dot(face);
    let projection = origin - signed * face;
    let edges = [(a, b), (b, c), (c, a)];
    let min_sq = if inside(projection, a, b, c, face) {
        signed * signed
    } else {
        edges
            .into_iter()
            .map(|(start, end)| origin.distance_squared(segment_point(origin, start, end)))
            .min_by(f32::total_cmp)
            .unwrap_or(f32::INFINITY)
    };
    if min_sq < radius * radius * (1.0 - 1e-5) {
        return Contact::Overlapping;
    }
    let mut hit: Option<Sweep> = None;
    let mut consider = |t: f32, point: Vec3| {
        if hit.as_ref().is_none_or(|h| t < h.t) {
            let normal = (origin + delta * t - point).normalize_or_zero();
            if normal != Vec3::ZERO {
                hit = Some(Sweep { t, point, normal });
            }
        }
    };
    let speed = delta.dot(face);
    if speed != 0.0 {
        let side = -speed.signum();
        let t = (side * radius - signed) / speed;
        let point = origin + delta * t - face * (side * radius);
        if (0.0..=1.0).contains(&t) && inside(point, a, b, c, face) {
            consider(t, point);
        }
    }
    for (start, end) in edges {
        let e = end - start;
        let unit = e.normalize_or_zero();
        let o = origin - start;
        let lateral_o = o - unit * o.dot(unit);
        let lateral_d = delta - unit * delta.dot(unit);
        if let Some(t) = quadratic_enter(lateral_o, lateral_d, radius) {
            let axial = (o + delta * t).dot(unit);
            if axial >= 0.0 && axial <= e.length() {
                consider(t, start + unit * axial);
            }
        }
        if let Some(t) = quadratic_enter(o, delta, radius) {
            consider(t, start);
        }
    }
    hit.map_or(Contact::Clear, Contact::Hit)
}

/// Swept separating axes of a box and a triangle, in the box's local frame.
pub fn block(frame: Affine3A, delta: Vec3, half: Vec3, tri: [Vec3; 3]) -> Contact {
    let inverse = frame.inverse();
    let [a, b, c] = tri.map(|v| inverse.transform_point3(v));
    let travel = inverse.transform_vector3(delta);
    let basis = [Vec3::X, Vec3::Y, Vec3::Z];
    let edges = [b - a, c - b, a - c];
    let face = edges[0].cross(edges[1]);
    if face.length_squared() <= f32::MIN_POSITIVE {
        return Contact::Clear;
    }
    let normals = basis.into_iter().chain([face]).chain(
        basis
            .into_iter()
            .flat_map(|axis| edges.map(|edge| axis.cross(edge))),
    );
    let mut enter = f32::NEG_INFINITY;
    let mut leave = 1.0_f32;
    let mut normal = Vec3::ZERO;
    for axis in normals {
        let axis = axis.normalize_or_zero();
        if axis == Vec3::ZERO {
            continue;
        }
        let [p, q, r] = [axis.dot(a), axis.dot(b), axis.dot(c)];
        let radius = axis.abs().dot(half);
        let low = p.min(q).min(r) - radius;
        let high = p.max(q).max(r) + radius;
        let speed = travel.dot(axis);
        if speed == 0.0 {
            if low > 0.0 || high < 0.0 {
                return Contact::Clear;
            }
            continue;
        }
        let (front, back) = (low / speed, high / speed);
        if front.min(back) > enter {
            enter = front.min(back);
            normal = -speed.signum() * axis;
        }
        leave = leave.min(front.max(back));
        if enter > leave || leave < 0.0 {
            return Contact::Clear;
        }
    }
    if enter < -1e-6 {
        return Contact::Overlapping;
    }
    let t = enter.max(0.0);
    // Clip the triangle to the six planes of the box at impact. The average is on the contact patch.
    let mut polygon = vec![a - travel * t, b - travel * t, c - travel * t];
    for axis in 0..3 {
        for side in [-1.0, 1.0] {
            let previous = std::mem::take(&mut polygon);
            for (&from, &to) in previous.iter().zip(previous.iter().cycle().skip(1)) {
                let x = side * from[axis] - half[axis];
                let y = side * to[axis] - half[axis];
                if x <= 1e-5 {
                    polygon.push(from);
                }
                if (x <= 0.0) != (y <= 0.0) {
                    polygon.push(from.lerp(to, x / (x - y)));
                }
            }
        }
    }
    if polygon.is_empty() {
        return Contact::Clear;
    }
    let average = polygon.iter().copied().sum::<Vec3>() / polygon.len() as f32;
    Contact::Hit(Sweep {
        t,
        point: frame.transform_point3(average + travel * t),
        normal: frame.transform_vector3(normal),
    })
}
