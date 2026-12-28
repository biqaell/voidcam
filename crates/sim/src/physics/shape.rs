//! Collision shapes and contact point search (SAT with face clipping).

use panggung_core::glam::{Affine3A, Mat3, Vec3};

pub struct Hull {
    pub points: Vec<Vec3>,
    /// Outward normal and point order counterclockwise when seen from outside.
    faces: Vec<(Vec3, Vec<usize>)>,
    edges: Vec<Vec3>,
}

pub enum Shape {
    Ball(f32),
    Hull(Hull),
}

const SIDES: usize = 20;

impl Hull {
    fn new(points: Vec<Vec3>, loops: Vec<Vec<usize>>) -> Self {
        let center = points.iter().sum::<Vec3>() / points.len() as f32;
        let mut edges: Vec<Vec3> = vec![];
        let faces = loops
            .into_iter()
            .map(|mut l| {
                let (a, b, c) = (points[l[0]], points[l[1]], points[l[2]]);
                let mut n = (b - a).cross(c - a).normalize_or(Vec3::Y);
                if n.dot(a - center) < 0.0 {
                    l.reverse();
                    n = -n;
                }
                for k in 0..l.len() {
                    let e = (points[l[(k + 1) % l.len()]] - points[l[k]]).normalize_or_zero();
                    if e != Vec3::ZERO && !edges.iter().any(|o| o.dot(e).abs() > 0.9999) {
                        edges.push(e);
                    }
                }
                (n, l)
            })
            .collect();
        Self {
            points,
            faces,
            edges,
        }
    }

    fn support(&self, d: Vec3) -> f32 {
        self.points
            .iter()
            .map(|p| p.dot(d))
            .fold(f32::MIN, f32::max)
    }
}

impl Shape {
    pub fn new(name: &str, size: Vec3) -> Self {
        let p = |list: &[[f32; 3]]| {
            list.iter()
                .map(|c| Vec3::from_array(*c) * 0.5 * size)
                .collect::<Vec<_>>()
        };
        let (l, r, b, t, f, k) = (-1.0, 1.0, -1.0, 1.0, -1.0, 1.0);
        Self::Hull(match name {
            "Ball" => return Self::Ball(size.x * 0.5),
            "Wedge" => Hull::new(
                p(&[
                    [l, b, f],
                    [r, b, f],
                    [l, b, k],
                    [r, b, k],
                    [l, t, k],
                    [r, t, k],
                ]),
                vec![
                    vec![0, 1, 3, 2],
                    vec![2, 3, 5, 4],
                    vec![0, 1, 5, 4],
                    vec![0, 2, 4],
                    vec![1, 3, 5],
                ],
            ),
            "CornerWedge" => Hull::new(
                p(&[[l, b, f], [r, b, f], [l, b, k], [r, b, k], [r, t, f]]),
                vec![
                    vec![0, 1, 3, 2],
                    vec![0, 1, 4],
                    vec![1, 3, 4],
                    vec![2, 3, 4],
                    vec![0, 2, 4],
                ],
            ),
            "Cylinder" => {
                let points = (0..SIDES * 2)
                    .map(|i| {
                        let a = (i / 2) as f32 / SIDES as f32 * std::f32::consts::TAU;
                        let x = if i % 2 == 0 { -1.0 } else { 1.0 };
                        Vec3::new(x, a.cos(), a.sin()) * 0.5 * size
                    })
                    .collect();
                let mut loops: Vec<Vec<usize>> = (0..SIDES)
                    .map(|i| {
                        let j = (i + 1) % SIDES;
                        vec![2 * i, 2 * i + 1, 2 * j + 1, 2 * j]
                    })
                    .collect();
                loops.push((0..SIDES).map(|i| 2 * i).collect());
                loops.push((0..SIDES).map(|i| 2 * i + 1).collect());
                Hull::new(points, loops)
            }
            _ => Hull::new(
                p(&[
                    [l, b, f],
                    [r, b, f],
                    [r, t, f],
                    [l, t, f],
                    [l, b, k],
                    [r, b, k],
                    [r, t, k],
                    [l, t, k],
                ]),
                vec![
                    vec![0, 1, 2, 3],
                    vec![4, 5, 6, 7],
                    vec![0, 1, 5, 4],
                    vec![3, 2, 6, 7],
                    vec![0, 3, 7, 4],
                    vec![1, 2, 6, 5],
                ],
            ),
        })
    }

    /// Half the size of the world-aligned bounding box and its center relative to the part's
    /// center.
    pub fn bounds(&self, place: &Affine3A) -> (Vec3, Vec3) {
        match self {
            Self::Ball(r) => {
                let c = Vec3::from(place.translation);
                (c - *r, c + *r)
            }
            Self::Hull(h) => {
                h.points
                    .iter()
                    .fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| {
                        let w = place.transform_point3(*p);
                        (lo.min(w), hi.max(w))
                    })
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Touch {
    pub at: Vec3,
    /// Negative when they penetrate each other.
    pub gap: f32,
}

/// Contact points and the normal from `a` to `b`, or `None` when the gap is wider than `margin`.
pub fn collide(
    a: &Shape,
    pa: &Affine3A,
    b: &Shape,
    pb: &Affine3A,
    margin: f32,
) -> Option<(Vec3, Vec<Touch>)> {
    match (a, b) {
        (Shape::Ball(ra), Shape::Ball(rb)) => {
            let (ca, cb) = (Vec3::from(pa.translation), Vec3::from(pb.translation));
            let gap = ca.distance(cb) - ra - rb;
            let n = (cb - ca).normalize_or(Vec3::Y);
            (gap <= margin).then(|| {
                (
                    n,
                    vec![Touch {
                        at: ca + n * (ra + gap * 0.5),
                        gap,
                    }],
                )
            })
        }
        (Shape::Hull(h), Shape::Ball(r)) => ball(h, pa, pb.translation.into(), *r, margin),
        (Shape::Ball(r), Shape::Hull(h)) => {
            ball(h, pb, pa.translation.into(), *r, margin).map(|(n, t)| (-n, t))
        }
        (Shape::Hull(ha), Shape::Hull(hb)) => hulls(ha, pa, hb, pb, margin),
    }
}

/// The normal from the hull to the ball.
fn ball(
    h: &Hull,
    place: &Affine3A,
    center: Vec3,
    r: f32,
    margin: f32,
) -> Option<(Vec3, Vec<Touch>)> {
    let c = place.inverse().transform_point3(center);
    let above = |f: &(Vec3, Vec<usize>)| f.0.dot(c - h.points[f.1[0]]);
    let deepest = h
        .faces
        .iter()
        .max_by(|x, y| above(x).total_cmp(&above(y)))?;
    let (n, gap, on) = if above(deepest) <= 0.0 {
        let d = above(deepest);
        (deepest.0, d - r, c - deepest.0 * d)
    } else {
        let near = h
            .faces
            .iter()
            .filter(|f| above(f) > 0.0)
            .map(|f| nearest(h, f, c))
            .min_by(|x, y| x.distance_squared(c).total_cmp(&y.distance_squared(c)))?;
        let d = near.distance(c);
        ((c - near).normalize_or(deepest.0), d - r, near)
    };
    (gap <= margin).then(|| {
        let touch = Touch {
            at: place.transform_point3(on),
            gap,
        };
        (place.transform_vector3(n), vec![touch])
    })
}

fn nearest(h: &Hull, (n, l): &(Vec3, Vec<usize>), c: Vec3) -> Vec3 {
    let mut p = c - *n * n.dot(c - h.points[l[0]]);
    let mut best = f32::INFINITY;
    let inside = p;
    for k in 0..l.len() {
        let (a, b) = (h.points[l[k]], h.points[l[(k + 1) % l.len()]]);
        if (b - a).cross(*n).dot(inside - a) > 0.0 {
            let on = a
                + (b - a)
                    * ((inside - a).dot(b - a) / (b - a).length_squared().max(1e-12))
                        .clamp(0.0, 1.0);
            let d = on.distance_squared(inside);
            if d < best {
                (best, p) = (d, on);
            }
        }
    }
    p
}

fn hulls(
    ha: &Hull,
    pa: &Affine3A,
    hb: &Hull,
    pb: &Affine3A,
    margin: f32,
) -> Option<(Vec3, Vec<Touch>)> {
    // Everything is computed in the space of `a`; `to_b` brings a direction from the space of `a`
    // to that of `b`.
    let m = pa.inverse() * *pb;
    let (turn, shift) = (Mat3::from(m.matrix3), Vec3::from(m.translation));
    let to_b = turn.transpose();
    let mut best_a = (f32::MIN, 0);
    for (i, (n, l)) in ha.faces.iter().enumerate() {
        let gap = n.dot(shift) - hb.support(to_b * -*n) - n.dot(ha.points[l[0]]);
        if gap > margin {
            return None;
        }
        if gap > best_a.0 {
            best_a = (gap, i);
        }
    }
    let mut best_b = (f32::MIN, 0);
    for (i, (n, l)) in hb.faces.iter().enumerate() {
        let w = turn * *n;
        let gap = -w.dot(shift) - n.dot(hb.points[l[0]]) - ha.support(-w);
        if gap > margin {
            return None;
        }
        if gap > best_b.0 {
            best_b = (gap, i);
        }
    }
    let mut best_e = (f32::MIN, Vec3::ZERO);
    for ea in &ha.edges {
        for eb in &hb.edges {
            let c = ea.cross(turn * *eb);
            if c.length_squared() < 1e-6 {
                continue;
            }
            let mut n = c.normalize();
            // Pick the direction away from `a`, judged by the center of its points.
            let ahead = n.dot(shift) - hb.support(to_b * -n) - ha.support(n);
            let behind = -n.dot(shift) - hb.support(to_b * n) - ha.support(-n);
            if behind > ahead {
                n = -n;
            }
            let gap = ahead.max(behind);
            if gap > margin {
                return None;
            }
            if gap > best_e.0 {
                best_e = (gap, n);
            }
        }
    }
    let (n, touches) = if best_e.0 > best_a.0.max(best_b.0) + 0.01 {
        (best_e.1, vec![cross_edges(ha, hb, &m, best_e.1, best_e.0)])
    } else if best_b.0 > best_a.0 + 0.01 {
        let (n, l) = &hb.faces[best_b.1];
        let back = m.inverse();
        let list = clip(hb, *n, l, ha, &back, margin);
        let list = list
            .into_iter()
            .map(|t| Touch {
                at: m.transform_point3(t.at),
                ..t
            })
            .collect();
        (-(turn * *n), list)
    } else {
        let (n, l) = &ha.faces[best_a.1];
        (*n, clip(ha, *n, l, hb, &m, margin))
    };
    if touches.is_empty() {
        return None;
    }
    let touches = reduce(touches, n);
    let touches = touches
        .into_iter()
        .map(|t| Touch {
            at: pa.transform_point3(t.at),
            ..t
        })
        .collect();
    Some((pa.transform_vector3(n), touches))
}

/// Clip the most opposing face of the other shape against the sides of the reference face.
fn clip(h: &Hull, n: Vec3, face: &[usize], other: &Hull, m: &Affine3A, margin: f32) -> Vec<Touch> {
    let Some((_, l)) = other.faces.iter().min_by(|x, y| {
        m.transform_vector3(x.0)
            .dot(n)
            .total_cmp(&m.transform_vector3(y.0).dot(n))
    }) else {
        return vec![];
    };
    let mut poly: Vec<Vec3> = l
        .iter()
        .map(|i| m.transform_point3(other.points[*i]))
        .collect();
    for k in 0..face.len() {
        let (a, b) = (h.points[face[k]], h.points[face[(k + 1) % face.len()]]);
        let out = (b - a).cross(n).normalize_or_zero();
        let side = |p: Vec3| out.dot(p - a);
        let mut kept = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let (sp, sq) = (side(p), side(q));
            if sp <= 0.0 {
                kept.push(p);
            }
            if (sp < 0.0 && sq > 0.0) || (sp > 0.0 && sq < 0.0) {
                kept.push(p + (q - p) * (sp / (sp - sq)));
            }
        }
        poly = kept;
    }
    let base = h.points[face[0]];
    poly.into_iter()
        .filter_map(|p| {
            let gap = n.dot(p - base);
            (gap <= margin).then(|| Touch {
                at: p - n * gap * 0.5,
                gap,
            })
        })
        .collect()
}

/// The four most supportive points are enough and far cheaper.
fn reduce(all: Vec<Touch>, n: Vec3) -> Vec<Touch> {
    if all.len() <= 4 {
        return all;
    }
    let pick = |score: &dyn Fn(&Touch) -> f32| {
        *all.iter()
            .max_by(|x, y| score(x).total_cmp(&score(y)))
            .expect("the list is not empty")
    };
    let a = pick(&|t| -t.gap);
    let b = pick(&|t| t.at.distance_squared(a.at));
    let area = |t: &Touch| (b.at - a.at).cross(t.at - a.at).dot(n);
    let mut out = vec![a, b];
    for t in [pick(&area), pick(&|t| -area(t))] {
        if out.iter().all(|o| o.at.distance_squared(t.at) > 1e-8) {
            out.push(t);
        }
    }
    out
}

fn cross_edges(ha: &Hull, hb: &Hull, m: &Affine3A, n: Vec3, gap: f32) -> Touch {
    let ends = |points: &mut dyn Iterator<Item = Vec3>, d: Vec3| {
        let mut list: Vec<Vec3> = points.collect();
        list.sort_by(|x, y| y.dot(d).total_cmp(&x.dot(d)));
        (list[0], list[1])
    };
    let (a0, a1) = ends(&mut ha.points.iter().copied(), n);
    let (b0, b1) = ends(&mut hb.points.iter().map(|p| m.transform_point3(*p)), -n);
    let (u, v, w) = (a1 - a0, b1 - b0, a0 - b0);
    let (a, b, c, d, e) = (u.dot(u), u.dot(v), v.dot(v), u.dot(w), v.dot(w));
    let den = a * c - b * b;
    let s = if den > 1e-9 {
        ((b * e - c * d) / den).clamp(0.0, 1.0)
    } else {
        0.5
    };
    let on_a = a0 + u * s;
    Touch {
        at: on_a + n * gap * 0.5,
        gap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use panggung_core::glam::Quat;

    fn put(p: Vec3, q: Quat) -> Affine3A {
        Affine3A::from_rotation_translation(q, p)
    }

    #[test]
    fn box_on_box_has_four_touches() {
        let (a, b) = (
            Shape::new("Block", Vec3::new(10.0, 1.0, 10.0)),
            Shape::new("Block", Vec3::splat(2.0)),
        );
        let pb = put(Vec3::new(1.0, 1.49, 0.0), Quat::from_rotation_y(0.5));
        let (n, t) = collide(&a, &Affine3A::IDENTITY, &b, &pb, 0.05).unwrap();
        assert!(n.dot(Vec3::Y) > 0.999);
        assert_eq!(t.len(), 4);
        assert!(t.iter().all(|t| (t.gap + 0.01).abs() < 1e-3), "{t:?}");
        let (n, _) = collide(&b, &pb, &a, &Affine3A::IDENTITY, 0.05).unwrap();
        assert!(n.dot(Vec3::NEG_Y) > 0.999);
        let far = put(Vec3::Y * 1.7, Quat::IDENTITY);
        assert!(collide(&a, &Affine3A::IDENTITY, &b, &far, 0.05).is_none());
    }

    #[test]
    fn crossed_edges_and_corner_ball() {
        let cube = Shape::new("Block", Vec3::splat(2.0));
        let half = std::f32::consts::FRAC_PI_4;
        let pa = put(Vec3::ZERO, Quat::from_rotation_x(half));
        let pb = put(Vec3::Y * 2.8, Quat::from_rotation_z(half));
        let (n, t) = collide(&cube, &pa, &cube, &pb, 0.0).unwrap();
        assert!(n.y > 0.999 && t.len() == 1, "{n} {t:?}");
        assert!((t[0].gap - (2.8 - 2.0 * 2f32.sqrt())).abs() < 1e-3);
        assert!(t[0].at.distance(Vec3::Y * 1.4) < 1e-2);
        let d = Vec3::ONE.normalize();
        let ball = put(Vec3::ONE + d * 0.4, Quat::IDENTITY);
        let (n, t) = collide(&cube, &Affine3A::IDENTITY, &Shape::Ball(0.5), &ball, 0.0).unwrap();
        assert!(n.dot(d) > 0.999 && (t[0].gap + 0.1).abs() < 1e-4);
    }

    #[test]
    fn every_hull_face_points_out() {
        for name in ["Block", "Wedge", "CornerWedge", "Cylinder"] {
            let Shape::Hull(h) = Shape::new(name, Vec3::new(2.0, 3.0, 4.0)) else {
                panic!()
            };
            for (n, l) in &h.faces {
                let d = n.dot(h.points[l[0]]);
                assert!(h.points.iter().all(|p| p.dot(*n) <= d + 1e-3), "{name}");
            }
        }
    }
}
