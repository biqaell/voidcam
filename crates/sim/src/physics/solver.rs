//! Rigid bodies and a sequential impulse solver with a fixed step.

use super::shape::{Shape, Touch, collide};
use crate::space::rigid;
use panggung_core::Id;
use panggung_core::glam::{Affine3A, Mat3, Quat, Vec3};
use std::collections::HashMap;

/// A fixed step, independent of fps, so that previews and recordings show the same motion.
pub const STEP: f64 = 1.0 / 240.0;
const H: f32 = STEP as f32;
const SLOP: f32 = 0.01;
const PUSH: f32 = 15.0;
const BOUNCE: f32 = 4.0;
const QUIET: f32 = 0.5;

pub struct Collider {
    pub part: Id,
    pub shape: Shape,
    pub friction: f32,
    pub bounce: f32,
}

pub struct Body {
    /// The center of mass and orientation, plus the state one step earlier for interpolation.
    pub x: Vec3,
    pub q: Quat,
    pub before: (Vec3, Quat),
    pub v: Vec3,
    pub w: Vec3,
    pub inv_mass: f32,
    pub inv_inertia: Mat3,
    /// The position of each part relative to the center of mass.
    pub colliders: Vec<(Collider, Affine3A)>,
    pub radius: f32,
    pub still: f32,
    pub asleep: bool,
    /// Being moved by a script: hits other bodies but is not simulated itself.
    pub held: bool,
}

/// A part not handled by physics: anchored or moved by joints.
pub struct Fixed {
    pub collider: Collider,
    pub from: Affine3A,
    pub to: Affine3A,
    pub bounds: (Vec3, Vec3),
    pub velocity: Vec3,
    pub spin: Vec3,
    /// Surface motion like a conveyor belt.
    pub belt: (Vec3, Vec3),
}

impl Fixed {
    fn place(&self, k: f32) -> Affine3A {
        if self.from == self.to {
            return self.to;
        }
        let (a, b) = (
            self.from.to_scale_rotation_translation(),
            self.to.to_scale_rotation_translation(),
        );
        rigid(a.1.slerp(b.1, k), a.2.lerp(b.2, k))
    }
}

struct Point {
    ra: Vec3,
    rb: Vec3,
    gap: f32,
    push: f32,
    slide: [f32; 2],
    mass: [f32; 3],
    incoming: f32,
    surface: Vec3,
}

struct Contact {
    a: Option<usize>,
    b: usize,
    key: (Id, Id),
    axes: [Vec3; 3],
    friction: f32,
    bounce: f32,
    height: f32,
    points: Vec<Point>,
}

/// Old contact points: position relative to body `b`, push, friction in world space.
type Memory = Vec<(Vec3, f32, Vec3)>;

#[derive(Default)]
pub struct Solver {
    warm: HashMap<(Id, Id), Memory>,
}

impl Body {
    pub fn place(&self) -> Affine3A {
        rigid(self.q, self.x)
    }
    fn moves(&self) -> bool {
        !self.asleep && !self.held
    }
    fn inertia(&self) -> Mat3 {
        let r = Mat3::from_quat(self.q);
        r * self.inv_inertia * r.transpose()
    }
}

fn overlap(a: (Vec3, Vec3), b: (Vec3, Vec3), margin: f32) -> bool {
    (a.0 - margin).cmple(b.1).all() && (b.0 - margin).cmple(a.1).all()
}

impl Solver {
    /// `near[i]` = the list of `Fixed` that body `i` might touch during this frame.
    pub fn step(
        &mut self,
        bodies: &mut [Body],
        fixed: &[Fixed],
        near: &[Vec<usize>],
        k: f32,
        gravity: Vec3,
    ) {
        for b in bodies.iter_mut() {
            b.before = (b.x, b.q);
            if b.moves() {
                b.v += gravity * H;
                b.w *= 1.0 - 0.2 * H;
            }
        }
        if !bodies.iter().any(Body::moves) {
            return;
        }
        let mut contacts = self.find(bodies, fixed, near, k);
        let inertia: Vec<(f32, Mat3)> = bodies
            .iter()
            .map(|b| {
                if b.moves() {
                    (b.inv_mass, b.inertia())
                } else {
                    (0.0, Mat3::ZERO)
                }
            })
            .collect();
        for c in &mut contacts {
            prepare(c, bodies, &inertia);
        }
        // After all incoming velocities are recorded: inherited impulses must not be read as a
        // collision.
        for c in &mut contacts {
            if let Some(old) = self.warm.get(&c.key) {
                warm_start(c, old, bodies, &inertia);
            }
        }
        // From bottom to top, then the reverse: the load of a tall stack spreads in one pass.
        contacts.sort_by(|x, y| x.height.total_cmp(&y.height));
        for _ in 0..5 {
            contacts
                .iter_mut()
                .for_each(|c| relax(c, bodies, &inertia, true));
            contacts
                .iter_mut()
                .rev()
                .for_each(|c| relax(c, bodies, &inertia, true));
        }
        for b in bodies.iter_mut().filter(|b| b.moves()) {
            b.x += b.v * H;
            b.q = (Quat::from_scaled_axis(b.w * H) * b.q).normalize();
        }
        for _ in 0..2 {
            contacts
                .iter_mut()
                .for_each(|c| relax(c, bodies, &inertia, false));
            contacts
                .iter_mut()
                .rev()
                .for_each(|c| relax(c, bodies, &inertia, false));
        }
        for c in &mut contacts {
            rebound(c, bodies, &inertia);
        }
        self.warm = contacts
            .iter()
            .map(|c| {
                let back = bodies[c.b].q.inverse();
                (
                    c.key,
                    c.points
                        .iter()
                        .map(|p| {
                            (
                                back * p.rb,
                                p.push,
                                c.axes[1] * p.slide[0] + c.axes[2] * p.slide[1],
                            )
                        })
                        .collect(),
                )
            })
            .collect();
        rest(bodies, &contacts);
    }

    fn find(
        &self,
        bodies: &mut [Body],
        fixed: &[Fixed],
        near: &[Vec<usize>],
        k: f32,
    ) -> Vec<Contact> {
        let mut out = vec![];
        let places: Vec<Vec<Affine3A>> = bodies
            .iter()
            .map(|b| b.colliders.iter().map(|c| b.place() * c.1).collect())
            .collect();
        let bounds: Vec<Vec<(Vec3, Vec3)>> = bodies
            .iter()
            .zip(&places)
            .map(|(b, p)| {
                b.colliders
                    .iter()
                    .zip(p)
                    .map(|(c, p)| c.0.shape.bounds(p))
                    .collect()
            })
            .collect();
        for (i, b) in bodies.iter().enumerate().filter(|(_, b)| b.moves()) {
            for n in &near[i] {
                let f = &fixed[*n];
                let place = f.place(k);
                let margin = 0.05 + (b.v - f.velocity).length() * H + b.w.length() * b.radius * H;
                for (m, (c, _)) in b.colliders.iter().enumerate() {
                    if !overlap(f.bounds, bounds[i][m], margin) {
                        continue;
                    }
                    if let Some(hit) =
                        collide(&f.collider.shape, &place, &c.shape, &places[i][m], margin)
                    {
                        let surface = |at: Vec3| {
                            let r = at - Vec3::from(place.translation);
                            f.velocity + f.belt.0 + (f.spin + f.belt.1).cross(r)
                        };
                        out.push(contact(None, i, &f.collider, c, hit, bodies, surface));
                    }
                }
            }
        }
        let mut order: Vec<usize> = (0..bodies.len()).collect();
        let low = |i: usize| bodies[i].x.x - bodies[i].radius - 0.5;
        order.sort_by(|a, b| low(*a).total_cmp(&low(*b)).then(a.cmp(b)));
        let mut woken = vec![];
        for (n, i) in order.iter().enumerate() {
            let end = bodies[*i].x.x + bodies[*i].radius + 0.5 + bodies[*i].v.length() * H;
            for j in order[n + 1..].iter().take_while(|j| low(**j) <= end) {
                let (i, j) = (*i.min(j), *i.max(j));
                let (a, b) = (&bodies[i], &bodies[j]);
                let margin = 0.05
                    + (a.v - b.v).length() * H
                    + (a.w.length() * a.radius + b.w.length() * b.radius) * H;
                let reach = a.radius + b.radius + margin;
                if !(a.moves() || b.moves()) || a.x.distance_squared(b.x) > reach * reach {
                    continue;
                }
                for (m, (ca, _)) in a.colliders.iter().enumerate() {
                    for (l, (cb, _)) in b.colliders.iter().enumerate() {
                        if !overlap(bounds[i][m], bounds[j][l], margin) {
                            continue;
                        }
                        if let Some(hit) =
                            collide(&ca.shape, &places[i][m], &cb.shape, &places[j][l], margin)
                        {
                            woken.extend([i, j]);
                            out.push(contact(Some(i), j, ca, cb, hit, bodies, |_| Vec3::ZERO));
                        }
                    }
                }
            }
        }
        for i in woken {
            if bodies[i].asleep {
                bodies[i].asleep = false;
                bodies[i].still = 0.0;
            }
        }
        out
    }
}

fn contact(
    a: Option<usize>,
    b: usize,
    ca: &Collider,
    cb: &Collider,
    (n, touches): (Vec3, Vec<Touch>),
    bodies: &[Body],
    surface: impl Fn(Vec3) -> Vec3,
) -> Contact {
    let (t, u) = n.any_orthonormal_pair();
    Contact {
        a,
        b,
        key: (ca.part, cb.part),
        axes: [n, t, u],
        friction: (ca.friction + cb.friction) * 0.5,
        bounce: (ca.bounce + cb.bounce) * 0.5,
        height: touches.iter().map(|t| t.at.y).fold(f32::MAX, f32::min),
        points: touches
            .iter()
            .map(|t| Point {
                ra: a.map_or(Vec3::ZERO, |a| t.at - bodies[a].x),
                rb: t.at - bodies[b].x,
                gap: t.gap,
                push: 0.0,
                slide: [0.0; 2],
                mass: [0.0; 3],
                incoming: 0.0,
                surface: surface(t.at),
            })
            .collect(),
    }
}

/// The velocity of `b` relative to `a` at the contact point.
fn slip(c: &Contact, p: &Point, bodies: &[Body]) -> Vec3 {
    let b = &bodies[c.b];
    let base =
        c.a.map_or(p.surface, |a| bodies[a].v + bodies[a].w.cross(p.ra));
    b.v + b.w.cross(p.rb) - base
}

fn kick(
    c: (Option<usize>, usize),
    p: (Vec3, Vec3),
    j: Vec3,
    bodies: &mut [Body],
    inertia: &[(f32, Mat3)],
) {
    let (m, i) = inertia[c.1];
    bodies[c.1].v += j * m;
    bodies[c.1].w += i * p.1.cross(j);
    if let Some(a) = c.0 {
        let (m, i) = inertia[a];
        bodies[a].v -= j * m;
        bodies[a].w -= i * p.0.cross(j);
    }
}

fn prepare(c: &mut Contact, bodies: &[Body], inertia: &[(f32, Mat3)]) {
    for k in 0..c.points.len() {
        let p = &c.points[k];
        let incoming = slip(c, p, bodies).dot(c.axes[0]);
        let mass = c.axes.map(|n| {
            let part =
                |i: usize, r: Vec3| inertia[i].0 + (inertia[i].1 * r.cross(n)).cross(r).dot(n);
            let sum = part(c.b, p.rb) + c.a.map_or(0.0, |a| part(a, p.ra));
            if sum > 1e-12 { 1.0 / sum } else { 0.0 }
        });
        let p = &mut c.points[k];
        (p.incoming, p.mass) = (incoming, mass);
    }
}

fn warm_start(c: &mut Contact, old: &Memory, bodies: &mut [Body], inertia: &[(f32, Mat3)]) {
    let back = bodies[c.b].q.inverse();
    let near = (bodies[c.b].radius * 0.1).clamp(0.02, 0.5);
    // An old contact point may be inherited only once; inheriting it twice adds energy.
    let mut left = old.clone();
    for p in &mut c.points {
        let here = back * p.rb;
        let Some(n) = (0..left.len())
            .min_by(|x, y| {
                left[*x]
                    .0
                    .distance_squared(here)
                    .total_cmp(&left[*y].0.distance_squared(here))
            })
            .filter(|n| left[*n].0.distance(here) < near)
        else {
            continue;
        };
        let o = left.swap_remove(n);
        // The friction axes can flip when the normal shifts slightly, so the world direction is
        // what is remembered.
        (p.push, p.slide) = (o.1, [o.2.dot(c.axes[1]), o.2.dot(c.axes[2])]);
        let j = c.axes[0] * p.push + c.axes[1] * p.slide[0] + c.axes[2] * p.slide[1];
        kick((c.a, c.b), (p.ra, p.rb), j, bodies, inertia);
    }
}

fn relax(c: &mut Contact, bodies: &mut [Body], inertia: &[(f32, Mat3)], correct: bool) {
    for k in 0..c.points.len() {
        let v = slip(c, &c.points[k], bodies);
        let (ends, axes, limit) = ((c.a, c.b), c.axes, c.friction);
        let p = &mut c.points[k];
        let arms = (p.ra, p.rb);
        // Friction first, normal last, so that the rule against penetration wins.
        let old = p.slide;
        let wish = [1, 2].map(|i| old[i - 1] - v.dot(axes[i]) * p.mass[i]);
        let long = wish[0].hypot(wish[1]);
        let scale = if long > limit * p.push {
            limit * p.push / long
        } else {
            1.0
        };
        p.slide = wish.map(|w| w * scale);
        let j = axes[1] * (p.slide[0] - old[0]) + axes[2] * (p.slide[1] - old[1]);
        kick(ends, arms, j, bodies, inertia);
        let vn = slip(c, &c.points[k], bodies).dot(axes[0]);
        let p = &mut c.points[k];
        let bias = if p.gap > 0.0 {
            p.gap / H
        } else if correct {
            (0.15 * (p.gap + SLOP).min(0.0) / H).max(-PUSH)
        } else {
            0.0
        };
        let old = p.push;
        p.push = (old - (vn + bias) * p.mass[0]).max(0.0);
        let j = axes[0] * (p.push - old);
        kick(ends, arms, j, bodies, inertia);
    }
}

fn rebound(c: &mut Contact, bodies: &mut [Body], inertia: &[(f32, Mat3)]) {
    for k in 0..c.points.len() {
        let p = &c.points[k];
        if p.incoming > -BOUNCE || p.push <= 0.0 || c.bounce <= 0.0 {
            continue;
        }
        let vn = slip(c, p, bodies).dot(c.axes[0]);
        let (ends, n, wanted) = ((c.a, c.b), c.axes[0], -c.bounce * p.incoming);
        let p = &mut c.points[k];
        let old = p.push;
        p.push = (old + (wanted - vn) * p.mass[0]).max(0.0);
        let (j, arms) = (n * (p.push - old), (p.ra, p.rb));
        kick(ends, arms, j, bodies, inertia);
    }
}

/// Put a whole stack to sleep at once; waking it takes only a touch.
fn rest(bodies: &mut [Body], contacts: &[Contact]) {
    let mut group: Vec<usize> = (0..bodies.len()).collect();
    fn top(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut supported = vec![false; bodies.len()];
    for c in contacts {
        supported[c.b] = true;
        if let Some(a) = c.a {
            supported[a] = true;
            let (x, y) = (top(&mut group, a), top(&mut group, c.b));
            group[x.max(y)] = x.min(y);
        } else if c.points.iter().any(|p| p.surface.length_squared() > 1e-4) {
            supported[c.b] = false;
        }
    }
    for (b, on) in bodies.iter_mut().zip(supported) {
        let slow = b.v.length_squared() < 0.04 && (b.w * b.radius).length_squared() < 0.04;
        b.still = if slow && on { b.still + H } else { 0.0 };
    }
    let mut calm = vec![f32::INFINITY; bodies.len()];
    for (i, b) in bodies.iter().enumerate() {
        let t = top(&mut group, i);
        calm[t] = calm[t].min(if b.held { 0.0 } else { b.still });
    }
    for (i, b) in bodies.iter_mut().enumerate() {
        if !b.asleep && calm[top(&mut group, i)] >= QUIET {
            b.asleep = true;
            (b.v, b.w) = (Vec3::ZERO, Vec3::ZERO);
        }
    }
}
