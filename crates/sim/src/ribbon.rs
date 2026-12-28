//! Turns Trail and Beam into triangle ribbons.

use crate::look::{colors, numbers};
use crate::space::{at, turn, world};
use panggung_core::glam::{Quat, Vec2, Vec3, Vec4};
use panggung_core::{Dom, Id, Value, sample_colors, sample_numbers};
use std::collections::{HashMap, VecDeque};

pub type Points = Vec<(Vec3, Vec2, Vec4)>;

#[derive(Clone, Copy)]
struct Mark {
    a: Vec3,
    b: Vec3,
    age: f32,
    /// Distance traveled since the trail began, for textures that stay in place.
    travelled: f32,
}

#[derive(Default)]
struct Trail {
    /// A separate piece each time the trail is turned off and on again; the newest in front.
    pieces: VecDeque<VecDeque<Mark>>,
    open: bool,
}

#[derive(Default)]
pub struct Ribbons {
    trails: HashMap<Id, Trail>,
    beams: HashMap<Id, f32>,
}

fn ends(dom: &Dom, id: Id) -> Option<[(Vec3, Quat); 2]> {
    let end = |name| {
        let w = world(dom, dom.reference(id, name)?)?;
        w.is_finite().then(|| (at(&w), turn(&w)))
    };
    Some([end("Attachment0")?, end("Attachment1")?])
}

impl Ribbons {
    pub fn step(&mut self, dom: &mut Dom, trails: &[Id], beams: &[Id], dt: f32) {
        self.trails.retain(|id, _| dom.try_get(*id).is_some());
        self.beams.retain(|id, _| dom.try_get(*id).is_some());
        for id in trails {
            let clear = dom.bool(*id, "_Clear", false);
            if clear {
                dom.set(*id, "_Clear", Value::Bool(false));
            }
            let t = self.trails.entry(*id).or_default();
            if clear {
                *t = Trail::default();
            }
            t.step(dom, *id, dt);
        }
        for id in beams {
            *self.beams.entry(*id).or_default() += dom.number(*id, "TextureSpeed", 1.0) * dt;
        }
    }

    pub fn trail(&self, dom: &Dom, id: Id, eye: Vec3) -> Vec<Points> {
        self.trails
            .get(&id)
            .map_or(vec![], |t| t.points(dom, id, eye))
    }

    pub fn beam(&self, dom: &Dom, id: Id, eye: Vec3) -> Option<Points> {
        if !dom.bool(id, "Enabled", true) {
            return None;
        }
        let [(p0, q0), (p3, q1)] = ends(dom, id)?;
        let n = |name, d| {
            Some(dom.number(id, name, d))
                .filter(|v| v.is_finite())
                .unwrap_or(d)
        };
        let p1 = p0 + q0 * Vec3::X * n("CurveSize0", 0.0);
        let p2 = p3 - q1 * Vec3::X * n("CurveSize1", 0.0);
        let segments = n("Segments", 10.0).clamp(1.0, 1000.0) as usize;
        let point = |t: f32| {
            let u = 1.0 - t;
            p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
        };
        let line: Vec<Vec3> = (0..=segments)
            .map(|i| point(i as f32 / segments as f32))
            .collect();
        let total: f32 = line.windows(2).map(|w| w[0].distance(w[1])).sum();
        let repeat = repeats(dom, id, total);
        let phase = self.beams.get(&id).copied().unwrap_or(0.0).rem_euclid(1.0);
        let (color, clear) = (
            colors(dom, id, "Color"),
            numbers(dom, id, "Transparency", 0.5),
        );
        let (w0, w1, bright, z) = (
            n("Width0", 1.0),
            n("Width1", 1.0),
            n("Brightness", 1.0),
            n("ZOffset", 0.0),
        );
        let facing = dom.bool(id, "FaceCamera", false);
        let mut out = Vec::with_capacity(line.len() * 2);
        let mut side = Vec3::ZERO;
        let mut walked = 0.0;
        for (i, p) in line.iter().enumerate() {
            let t = i as f32 / segments as f32;
            if i > 0 {
                walked += line[i - 1].distance(*p);
            }
            let along = line[(i + 1).min(segments)] - line[i.saturating_sub(1)];
            let up = if facing {
                eye - *p
            } else {
                q0.slerp(q1, t) * Vec3::Y
            };
            let fresh = along.cross(up).try_normalize();
            side = fresh.unwrap_or(if side == Vec3::ZERO {
                q0 * Vec3::Z
            } else {
                side
            });
            let half = side * (w0 + (w1 - w0) * t) * 0.5;
            let p = *p + (eye - *p).normalize_or_zero() * z;
            let tint = (sample_colors(&color, t).linear() * bright)
                .extend(1.0 - sample_numbers(&clear, t).clamp(0.0, 1.0));
            let u = walked / total.max(1e-6) * repeat - phase;
            out.push((p - half, Vec2::new(u, 0.0), tint));
            out.push((p + half, Vec2::new(u, 1.0), tint));
        }
        Some(out)
    }
}

/// How many times the texture repeats along the ribbon.
fn repeats(dom: &Dom, id: Id, length: f32) -> f32 {
    let tile = dom.number(id, "TextureLength", 1.0).max(0.01);
    if matches!(dom.enum_name(id, "TextureMode"), "" | "Stretch") {
        if dom.get(id).class == "Beam" {
            tile
        } else {
            1.0
        }
    } else {
        length / tile
    }
}

/// A Catmull-Rom curve so that fast swings do not look jagged.
fn curve(p: [Vec3; 4], t: f32) -> Vec3 {
    let (t2, t3) = (t * t, t * t * t);
    ((p[1] * 2.0)
        + (p[2] - p[0]) * t
        + (p[0] * 2.0 - p[1] * 5.0 + p[2] * 4.0 - p[3]) * t2
        + (p[1] * 3.0 - p[0] - p[2] * 3.0 + p[3]) * t3)
        * 0.5
}

impl Trail {
    fn step(&mut self, dom: &Dom, id: Id, dt: f32) {
        let life = dom.number(id, "Lifetime", 2.0);
        for piece in &mut self.pieces {
            piece.iter_mut().for_each(|m| m.age += dt);
            // Keep one expired point so the tail shortens smoothly.
            while piece.len() > 1 && piece[piece.len() - 2].age >= life {
                piece.pop_back();
            }
        }
        self.pieces
            .retain(|p| p.front().is_some_and(|m| m.age < life));
        let ends = ends(dom, id).filter(|_| dom.bool(id, "Enabled", true));
        let Some([(a, _), (b, _)]) = ends else {
            self.open = false;
            return;
        };
        if !self.open || self.pieces.is_empty() {
            self.pieces.push_front(VecDeque::new());
            self.open = true;
        }
        let piece = &mut self.pieces[0];
        let mark = |travelled| Mark {
            a,
            b,
            age: 0.0,
            travelled,
        };
        // The front point always sticks to the Attachment; it becomes fixed once MinLength away.
        let min = dom.number(id, "MinLength", 0.1).max(0.0);
        let far = |x: &Mark, y: &Mark| x.a.distance(y.a).max(x.b.distance(y.b));
        let Some(front) = piece.front().copied() else {
            piece.push_front(mark(0.0));
            return;
        };
        let settled = piece.get(1).is_none_or(|p| far(&front, p) >= min);
        let anchor = if settled { front } else { piece[1] };
        // The average of both ends: a blade spinning in place travels a distance too.
        let step = (a.distance(anchor.a) + b.distance(anchor.b)) * 0.5;
        if !settled {
            piece.pop_front();
        }
        piece.push_front(mark(anchor.travelled + step));
    }

    fn points(&self, dom: &Dom, id: Id, eye: Vec3) -> Vec<Points> {
        let n = |name, d| {
            Some(dom.number(id, name, d))
                .filter(|v| v.is_finite())
                .unwrap_or(d)
        };
        let (life, bright) = (n("Lifetime", 2.0).max(1e-3), n("Brightness", 1.0));
        let limit = Some(n("MaxLength", 0.0))
            .filter(|m| *m > 0.0)
            .unwrap_or(f32::INFINITY);
        let (color, clear, wide) = (
            colors(dom, id, "Color"),
            numbers(dom, id, "Transparency", 0.5),
            numbers(dom, id, "WidthScale", 1.0),
        );
        let facing = dom.bool(id, "FaceCamera", false);
        let fixed = dom.enum_name(id, "TextureMode") == "Static";
        let tile = n("TextureLength", 1.0).max(0.01);
        let mut out = vec![];
        for piece in self.pieces.iter().filter(|p| p.len() > 1) {
            let head = piece[0].travelled;
            let mut marks: Vec<Mark> = vec![piece[0]];
            for i in 0..piece.len() - 1 {
                let near =
                    [i.saturating_sub(1), i, i + 1, (i + 2).min(piece.len() - 1)].map(|k| piece[k]);
                for s in 1..=4 {
                    let t = s as f32 * 0.25;
                    marks.push(Mark {
                        a: curve(near.map(|m| m.a), t),
                        b: curve(near.map(|m| m.b), t),
                        age: near[1].age + (near[2].age - near[1].age) * t,
                        travelled: near[1].travelled + (near[2].travelled - near[1].travelled) * t,
                    });
                }
            }
            // Cut exactly at the age or length limit.
            let over = |m: &Mark| {
                ((m.age - life) / life).max((head - m.travelled - limit) / limit.min(1e9))
            };
            if let Some(i) = marks.iter().position(|m| over(m) > 0.0) {
                if i > 0 {
                    let (x, y) = (marks[i - 1], marks[i]);
                    let (ox, oy) = (over(&x), over(&y));
                    let t = (ox / (ox - oy)).clamp(0.0, 1.0);
                    marks[i] = Mark {
                        a: x.a.lerp(y.a, t),
                        b: x.b.lerp(y.b, t),
                        age: x.age + (y.age - x.age) * t,
                        travelled: x.travelled + (y.travelled - x.travelled) * t,
                    };
                }
                marks.truncate(i + 1);
            }
            let length = head - marks[marks.len() - 1].travelled;
            if marks.len() < 2 || length <= 0.0 {
                continue;
            }
            let repeat = repeats(dom, id, length);
            let mut points = Vec::with_capacity(marks.len() * 2);
            for (i, m) in marks.iter().enumerate() {
                let t = (m.age / life)
                    .max((head - m.travelled) / limit)
                    .clamp(0.0, 1.0);
                let middle = (m.a + m.b) * 0.5;
                let mut half = (m.b - m.a) * 0.5;
                if facing {
                    let along = marks[(i + 1).min(marks.len() - 1)];
                    let before = marks[i.saturating_sub(1)];
                    let along = (along.a + along.b - before.a - before.b) * 0.5;
                    let side = along
                        .cross(eye - middle)
                        .normalize_or(half.normalize_or_zero());
                    half = side * half.length();
                }
                half *= sample_numbers(&wide, t).max(0.0);
                let tint = (sample_colors(&color, t).linear() * bright)
                    .extend(1.0 - sample_numbers(&clear, t).clamp(0.0, 1.0));
                let u = if fixed {
                    m.travelled / tile
                } else {
                    (head - m.travelled) / length * repeat
                };
                points.push((middle - half, Vec2::new(u, 0.0), tint));
                points.push((middle + half, Vec2::new(u, 1.0), tint));
            }
            out.push(points);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use panggung_core::glam::Affine3A;

    fn attachment(dom: &mut Dom, p: Vec3) -> Id {
        let ws = dom.service("Workspace");
        let part = dom.create("Part");
        dom.set_parent(part, Some(ws)).unwrap();
        let a = dom.create("Attachment");
        dom.set_parent(a, Some(part)).unwrap();
        dom.set(part, "CFrame", Value::CFrame(Affine3A::from_translation(p)));
        a
    }

    #[test]
    fn beam_curves_and_repeats() {
        let mut dom = Dom::default();
        let (a, b) = (
            attachment(&mut dom, Vec3::ZERO),
            attachment(&mut dom, Vec3::X * 10.0),
        );
        let id = dom.create("Beam");
        dom.set(id, "Attachment0", Value::Ref(Some(a)));
        dom.set(id, "Attachment1", Value::Ref(Some(b)));
        dom.set(id, "Segments", Value::Number(4.0));
        dom.set(id, "Width1", Value::Number(3.0));
        let p = Ribbons::default().beam(&dom, id, Vec3::Y * 50.0).unwrap();
        assert_eq!(p.len(), 10);
        assert!((p[8].0.distance(p[9].0) - 3.0).abs() < 1e-4);
        assert!((p[9].1.x - 1.0).abs() < 1e-4 && (p[5].0.x - 5.0).abs() < 1e-3);
    }

    #[test]
    fn spinning_blade_leaves_a_trail() {
        let mut dom = Dom::default();
        let ends = [Vec3::X, Vec3::NEG_X].map(|p| attachment(&mut dom, p));
        let id = dom.create("Trail");
        dom.set(id, "Attachment0", Value::Ref(Some(ends[0])));
        dom.set(id, "Attachment1", Value::Ref(Some(ends[1])));
        let mut r = Ribbons::default();
        for i in 0..6 {
            for (at, x) in ends.into_iter().zip([2.0, -2.0]) {
                let part = dom.get(at).parent.unwrap();
                let turn = Affine3A::from_rotation_y(i as f32 * 0.3);
                let place = Affine3A::from_translation(turn.transform_point3(Vec3::X * x));
                dom.set(part, "CFrame", Value::CFrame(place));
            }
            r.step(&mut dom, &[id], &[], 0.05);
        }
        assert_eq!(r.trail(&dom, id, Vec3::Y * 9.0).len(), 1);
    }

    #[test]
    fn trail_length_follows_lifetime() {
        let mut dom = Dom::default();
        let (a, b) = (
            attachment(&mut dom, Vec3::ZERO),
            attachment(&mut dom, Vec3::Y),
        );
        let id = dom.create("Trail");
        dom.set(id, "Attachment0", Value::Ref(Some(a)));
        dom.set(id, "Attachment1", Value::Ref(Some(b)));
        dom.set(id, "Lifetime", Value::Number(0.5));
        let mut r = Ribbons::default();
        for i in 0..20 {
            for (at, y) in [(a, 0.0), (b, 1.0)] {
                let part = dom.get(at).parent.unwrap();
                let p = Affine3A::from_translation(Vec3::new(i as f32, y, 0.0));
                dom.set(part, "CFrame", Value::CFrame(p));
            }
            r.step(&mut dom, &[id], &[], 0.1);
        }
        let all = r.trail(&dom, id, Vec3::Z * 50.0);
        let p = &all[0];
        assert!((p[0].0.x - 19.0).abs() < 1e-4);
        assert!(
            (p[p.len() - 1].0.x - 14.0).abs() < 1e-2,
            "{:?}",
            p[p.len() - 1]
        );
        dom.set(id, "Enabled", Value::Bool(false));
        for _ in 0..6 {
            r.step(&mut dom, &[id], &[], 0.1);
        }
        assert!(r.trail(&dom, id, Vec3::ZERO).is_empty());
    }
}
