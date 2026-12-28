//! ParticleEmitter and the older Fire, Smoke, and Sparkles.

use crate::look::{Look, spread};
use crate::space::{Warnings, at, face_normal, local, range, size, turn, workspace};
use panggung_core::glam::{Affine3A, Quat, Vec2, Vec3, Vec4};
use panggung_core::{Dom, Id, Value, sample_colors};
use std::collections::HashMap;

const LIMIT: usize = 20_000;

struct Particle {
    /// World, or emitter space when `locked`.
    position: Vec3,
    velocity: Vec3,
    age: f32,
    life: f32,
    locked: bool,
    seed: u64,
}

#[derive(Default)]
pub struct Emitter {
    particles: Vec<Particle>,
    /// The fraction of a particle that is not whole yet.
    owed: f64,
    spawned: u64,
    last: Option<Affine3A>,
}

/// A fixed random number for trait `n` of a particle, 0..1.
pub fn chance(seed: u64, n: u64) -> f32 {
    let mut z = seed.wrapping_add((n + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
}

pub fn between(r: (f32, f32), k: f32) -> f32 {
    r.0 + (r.1 - r.0) * k
}

/// How one emitter spawns and moves particles.
struct Motion {
    enabled: bool,
    rate: f32,
    life: (f32, f32),
    speed: (f32, f32),
    angles: Vec2,
    acceleration: Vec3,
    drag: f32,
    wind: Vec3,
    direction: Vec3,
    shape: String,
    surface: bool,
    in_out: String,
    partial: f32,
    inherit: f32,
    locked: bool,
    time_scale: f32,
}

fn motion(dom: &Dom, id: Id) -> Motion {
    let n = |name, d| {
        Some(dom.number(id, name, d))
            .filter(|v| v.is_finite())
            .unwrap_or(d)
    };
    let base = Motion {
        enabled: dom.bool(id, "Enabled", true),
        rate: 20.0,
        life: (5.0, 10.0),
        speed: (5.0, 5.0),
        angles: Vec2::ZERO,
        acceleration: Vec3::ZERO,
        drag: 0.0,
        wind: Vec3::ZERO,
        direction: Vec3::Y,
        shape: "Point".into(),
        surface: false,
        in_out: String::new(),
        partial: 1.0,
        inherit: 0.0,
        locked: false,
        time_scale: n("TimeScale", 1.0).clamp(0.0, 100.0),
    };
    match dom.get(id).class.as_str() {
        "Fire" => {
            let (heat, size) = (n("Heat", 9.0), n("Size", 5.0).clamp(2.0, 30.0));
            Motion {
                rate: 60.0,
                life: (0.5, 1.0),
                speed: (heat * 0.6, heat),
                angles: Vec2::splat(10.0),
                acceleration: Vec3::Y * size,
                ..base
            }
        }
        "Smoke" => {
            let rise = n("RiseVelocity", 1.0);
            Motion {
                rate: 15.0,
                life: (3.0, 5.0),
                speed: (rise * 0.8, rise * 1.2),
                angles: Vec2::splat(20.0),
                ..base
            }
        }
        "Sparkles" => Motion {
            rate: 30.0,
            life: (0.8, 1.6),
            speed: (3.0, 7.0),
            angles: Vec2::splat(180.0),
            acceleration: Vec3::Y * -5.0,
            ..base
        },
        _ => {
            let wind = workspace(dom)
                .filter(|_| dom.bool(id, "WindAffectsDrag", false))
                .map_or(Vec3::ZERO, |w| dom.vec3(w, "GlobalWind", Vec3::ZERO));
            Motion {
                rate: n("Rate", 20.0).clamp(0.0, 100_000.0),
                life: range(dom, id, "Lifetime", (5.0, 10.0)),
                speed: range(dom, id, "Speed", (5.0, 5.0)),
                angles: match dom.prop(id, "SpreadAngle") {
                    Some(Value::Vector2(v)) => *v,
                    _ => Vec2::ZERO,
                },
                acceleration: dom.vec3(id, "Acceleration", Vec3::ZERO),
                drag: n("Drag", 0.0),
                wind,
                direction: match dom.enum_name(id, "EmissionDirection") {
                    "" => Vec3::Y,
                    face => face_normal(face),
                },
                shape: dom.enum_name(id, "Shape").into(),
                surface: dom.enum_name(id, "ShapeStyle") == "Surface",
                in_out: dom.enum_name(id, "ShapeInOut").into(),
                partial: n("ShapePartial", 1.0).clamp(0.0, 1.0),
                inherit: n("VelocityInheritance", 0.0),
                locked: dom.bool(id, "LockedToPart", false),
                ..base
            }
        }
    }
}

/// Spawn position and direction of motion in emitter space; `box_size` is zero for an Attachment.
fn birth(m: &Motion, box_size: Vec3, seed: u64) -> (Vec3, Vec3) {
    let r = |n| chance(seed, n);
    let half = box_size * 0.5;
    let axis = m.direction;
    let turn = (r(9) * 2.0 - 1.0, r(10) * 2.0 - 1.0);
    // The two axes perpendicular to the emission direction; for Top they are X and Z.
    let (u, v) = if axis.y != 0.0 {
        (Vec3::X, Vec3::Z)
    } else if axis.z != 0.0 {
        (Vec3::X, Vec3::Y)
    } else {
        (Vec3::Z, Vec3::Y)
    };
    let inward = match m.in_out.as_str() {
        "Inward" => true,
        "InAndOut" => r(8) < 0.5,
        _ => false,
    };
    let around = r(1) * std::f32::consts::TAU;
    let (position, direction) = match m.shape.as_str() {
        "Point" => (Vec3::ZERO, axis),
        "Sphere" => {
            // ShapePartial cuts the sphere to a dome facing the emission direction.
            let up = 1.0 - 2.0 * r(0) * m.partial;
            let flat = (1.0 - up * up).max(0.0).sqrt();
            let d = axis * up + (u * around.cos() + v * around.sin()) * flat;
            let depth = if m.surface { 1.0 } else { r(2).cbrt() };
            (d * half * depth, d)
        }
        "Cylinder" => {
            // ShapePartial shrinks the radius of the upper end: 0 = a cone.
            let along = r(0) * 2.0 - 1.0;
            let wide = 1.0 + (m.partial - 1.0) * (along + 1.0) * 0.5;
            let depth = if m.surface { 1.0 } else { r(2).sqrt() };
            let d = u * around.cos() + v * around.sin();
            ((axis * along + d * wide * depth) * half, d)
        }
        "Disc" => {
            // ShapePartial makes a hole in the middle of the disc.
            let hole = if m.surface { 1.0 } else { 1.0 - m.partial };
            let depth = (hole * hole + (1.0 - hole * hole) * r(2)).sqrt();
            ((u * around.cos() + v * around.sin()) * depth * half, axis)
        }
        _ => {
            let p = Vec3::new(r(0), r(1), r(2)) * 2.0 - 1.0;
            let p = if m.surface {
                p - axis * p.dot(axis) + axis
            } else {
                p
            };
            (p * half, axis)
        }
    };
    let direction = if inward { -direction } else { direction };
    let (a, b) = (m.angles.x * turn.0, m.angles.y * turn.1);
    let bend = Quat::from_axis_angle(u, a.to_radians()) * Quat::from_axis_angle(v, b.to_radians());
    (position, bend * direction)
}

impl Particle {
    /// Motion with constant acceleration and drag is solved exactly, so it does not depend on fps.
    fn advance(&mut self, m: &Motion, acceleration: Vec3, wind: Vec3, dt: f32) {
        self.age += dt;
        let k = m.drag * std::f32::consts::LN_2;
        if k.abs() < 1e-4 {
            self.position += self.velocity * dt + acceleration * (0.5 * dt * dt);
            self.velocity += acceleration * dt;
        } else {
            let end = acceleration / k + wind;
            let fade = (-k * dt).exp();
            self.position += end * dt + (self.velocity - end) * ((1.0 - fade) / k);
            self.velocity = end + (self.velocity - end) * fade;
        }
    }
}

/// Particles ready to draw.
pub struct Seen {
    pub position: Vec3,
    pub velocity: Vec3,
    pub size: Vec2,
    pub rotation: f32,
    pub color: Vec4,
    pub uv: Vec4,
}

#[derive(Default)]
pub struct Emitters {
    pub list: HashMap<Id, Emitter>,
}

impl Emitters {
    pub fn step(&mut self, dom: &mut Dom, ids: &[Id], dt: f64, warn: &mut Warnings) {
        self.list.retain(|id, _| dom.try_get(*id).is_some());
        for id in ids {
            let burst = dom.number(*id, "_Emit", 0.0).max(0.0) as usize;
            let clear = dom.bool(*id, "_Clear", false);
            if burst > 0 {
                dom.set(*id, "_Emit", Value::Number(0.0));
            }
            if clear {
                dom.set(*id, "_Clear", Value::Bool(false));
            }
            let Some((place, box_size, moving)) = source(dom, *id) else {
                continue;
            };
            let e = self.list.entry(*id).or_default();
            if clear {
                e.particles.clear();
            }
            let m = motion(dom, *id);
            e.step(&m, id.0 as u64, place, box_size, moving, burst, dt);
            if e.particles.len() >= LIMIT {
                warn.once(format!(
                    "{} reaches the limit of {LIMIT} particles; the rest are not created. Reduce Rate, Lifetime, or Emit",
                    dom.full_name(*id)
                ));
            }
        }
    }
}

/// The emitter's position, the size of its box, and the velocity of its assembly.
fn source(dom: &Dom, id: Id) -> Option<(Affine3A, Vec3, Vec3)> {
    let parent = dom.get(id).parent?;
    let place = crate::space::world(dom, parent)?;
    let part = local(dom, parent)?.0;
    let box_size = if part == Some(parent) {
        size(dom, parent)
    } else {
        Vec3::ZERO
    };
    let moving = part.map_or(Vec3::ZERO, |p| {
        dom.vec3(p, "AssemblyLinearVelocity", Vec3::ZERO)
    });
    Some((
        crate::space::rigid(turn(&place), at(&place)),
        box_size,
        moving,
    ))
}

impl Emitter {
    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        m: &Motion,
        key: u64,
        place: Affine3A,
        box_size: Vec3,
        moving: Vec3,
        burst: usize,
        dt: f64,
    ) {
        let last = self.last.replace(place).unwrap_or(place);
        let dt = dt * m.time_scale as f64;
        let step = dt as f32;
        // Locked: particles live in emitter space, and world acceleration is brought there.
        let back = turn(&place).inverse();
        for p in &mut self.particles {
            let (a, w) = if p.locked {
                (back * m.acceleration, back * m.wind)
            } else {
                (m.acceleration, m.wind)
            };
            p.advance(m, a, w, step);
        }
        self.particles.retain(|p| p.age < p.life);

        let drift = if dt > 0.0 {
            (at(&place) - at(&last)) / step
        } else {
            Vec3::ZERO
        };
        let drift = if drift == Vec3::ZERO { moving } else { drift };
        let (from, to) = (turn(&last), turn(&place));
        let mut spawn = |list: &mut Vec<Particle>, old: f32| {
            if list.len() >= LIMIT {
                return;
            }
            let seed = (key << 32) ^ self.spawned;
            self.spawned += 1;
            let life = between(m.life, chance(seed, 3));
            if !life.is_finite() || life <= old {
                return;
            }
            let (offset, direction) = birth(m, box_size, seed);
            let speed = between(m.speed, chance(seed, 4));
            let mut p = Particle {
                position: offset,
                velocity: direction * speed,
                age: 0.0,
                life,
                locked: m.locked,
                seed,
            };
            let (mut a, mut w) = (back * m.acceleration, back * m.wind);
            if !m.locked {
                // Spawned along the path between two frames, not clumped at the last position.
                let k = if step > 0.0 { 1.0 - old / step } else { 1.0 };
                let q = from.slerp(to, k);
                p.position = at(&last).lerp(at(&place), k) + q * p.position;
                p.velocity = q * p.velocity + drift * m.inherit;
                (a, w) = (m.acceleration, m.wind);
            }
            p.advance(m, a, w, old);
            if p.position.is_finite() && p.velocity.is_finite() {
                list.push(p);
            }
        };
        if m.enabled && m.rate > 0.0 && dt > 0.0 {
            self.owed += m.rate as f64 * dt;
            while self.owed >= 1.0 - 1e-9 && self.particles.len() < LIMIT {
                self.owed -= 1.0;
                spawn(
                    &mut self.particles,
                    (self.owed.max(0.0) / m.rate as f64).min(dt) as f32,
                );
            }
            self.owed = self.owed.clamp(0.0, 1.0);
        } else if !m.enabled {
            self.owed = 0.0;
        }
        for _ in 0..burst.min(LIMIT) {
            spawn(&mut self.particles, 0.0);
        }
    }

    pub fn seen(&self, dom: &Dom, id: Id, look: &Look) -> Vec<Seen> {
        let place = source(dom, id).map_or(Affine3A::IDENTITY, |s| s.0);
        let q = turn(&place);
        self.particles
            .iter()
            .filter_map(|p| {
                let t = p.age / p.life;
                let r = |n| chance(p.seed, n);
                let size = spread(&look.size, t, r(20)).max(0.0);
                let alpha = 1.0 - spread(&look.transparency, t, r(21)).clamp(0.0, 1.0);
                if size <= 0.0 || alpha <= 0.0 {
                    return None;
                }
                let squash = spread(&look.squash, t, r(22)).clamp(-8.0, 8.0);
                let color = sample_colors(&look.color, t).linear() * look.brightness;
                let turned = between(look.rotation, r(5)) + between(look.spin, r(6)) * p.age;
                let (position, velocity) = if p.locked {
                    (place.transform_point3(p.position), q * p.velocity)
                } else {
                    (p.position, p.velocity)
                };
                Some(Seen {
                    position,
                    velocity,
                    size: Vec2::new(size * (-squash).exp2(), size * squash.exp2()),
                    rotation: turned.to_radians(),
                    color: color.extend(alpha),
                    uv: look
                        .flipbook
                        .as_ref()
                        .map_or(Vec4::new(0.0, 0.0, 1.0, 1.0), |f| f.cell(p.seed, p.age, t)),
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(props: &[(&str, Value)]) -> (Dom, Id, Id) {
        let mut dom = Dom::default();
        let ws = dom.service("Workspace");
        let part = dom.create("Part");
        dom.set(part, "Anchored", Value::Bool(true));
        dom.set_parent(part, Some(ws)).unwrap();
        let e = dom.create("ParticleEmitter");
        dom.set_parent(e, Some(part)).unwrap();
        for (k, v) in props {
            dom.set(e, k, v.clone());
        }
        (dom, part, e)
    }

    fn run(dom: &mut Dom, id: Id, frames: usize, dt: f64) -> Emitters {
        let mut all = Emitters::default();
        for _ in 0..frames {
            all.step(dom, &[id], dt, &mut Warnings::default());
        }
        all
    }

    #[test]
    fn same_particles_at_any_frame_rate() {
        let (mut dom, _, id) = setup(&[
            ("Rate", Value::Number(50.0)),
            ("Lifetime", Value::NumberRange(0.3, 0.6)),
            ("Drag", Value::Number(2.0)),
            ("Acceleration", Value::Vector3(Vec3::new(0.0, -20.0, 3.0))),
            ("SpreadAngle", Value::Vector2(Vec2::splat(30.0))),
        ]);
        let slow = run(&mut dom, id, 30, 1.0 / 30.0);
        let fast = run(&mut dom, id, 120, 1.0 / 120.0);
        let (a, b) = (&slow.list[&id].particles, &fast.list[&id].particles);
        assert!(
            a.len() == b.len() && (15..=30).contains(&a.len()),
            "{} {}",
            a.len(),
            b.len()
        );
        for (x, y) in a.iter().zip(b) {
            assert!(x.seed == y.seed && x.position.distance(y.position) < 1e-3);
        }
    }

    #[test]
    fn fast_emitter_leaves_even_trail() {
        let (mut dom, part, id) = setup(&[
            ("Rate", Value::Number(100.0)),
            ("Speed", Value::NumberRange(0.0, 0.0)),
        ]);
        dom.set(part, "Size", Value::Vector3(Vec3::splat(0.001)));
        let mut all = Emitters::default();
        let mut warn = Warnings::default();
        for x in [0.0, 100.0] {
            dom.set(
                part,
                "CFrame",
                Value::CFrame(Affine3A::from_translation(Vec3::X * x)),
            );
            all.step(&mut dom, &[id], 0.1, &mut warn);
        }
        let mut xs: Vec<f32> = all.list[&id].particles[10..]
            .iter()
            .map(|p| p.position.x)
            .collect();
        xs.sort_by(f32::total_cmp);
        assert_eq!(xs.len(), 10);
        assert!(
            xs.windows(2).all(|w| (w[1] - w[0] - 10.0).abs() < 0.1),
            "{xs:?}"
        );
    }

    #[test]
    fn burst_and_clear() {
        let (mut dom, _, id) = setup(&[
            ("Enabled", Value::Bool(false)),
            ("_Emit", Value::Number(7.0)),
        ]);
        let mut all = run(&mut dom, id, 2, 0.1);
        assert_eq!(all.list[&id].particles.len(), 7);
        dom.set(id, "_Clear", Value::Bool(true));
        all.step(&mut dom, &[id], 0.1, &mut Warnings::default());
        assert!(all.list[&id].particles.is_empty() && !dom.bool(id, "_Clear", true));
    }
}
