//! Unanchored parts without a Motor6D become rigid bodies; the rest become obstacles.

mod shape;
mod solver;

use crate::joints::Tree;
use crate::space::{
    Warnings, at, part_place, rigid, shape as shape_name, shape_size, size, turn, workspace,
};
use panggung_core::glam::{Affine3A, Mat3, Vec3};
use panggung_core::{Dom, Id, Value};
use shape::Shape;
use solver::{Body, Collider, Fixed, STEP, Solver};
use std::collections::{HashMap, HashSet};

/// (density, friction, elasticity) of Roblox's built-in materials.
fn substance(material: &str) -> (f32, f32, f32) {
    match material {
        "SmoothPlastic" => (0.7, 0.2, 0.5),
        "Wood" | "WoodPlanks" => (0.35, 0.48, 0.2),
        "Marble" => (2.56, 0.2, 0.17),
        "Slate" | "Granite" | "Basalt" | "Rock" => (2.69, 0.4, 0.2),
        "Concrete" | "Asphalt" | "Pavement" => (2.4, 0.7, 0.2),
        "Brick" => (1.92, 0.8, 0.15),
        "Pebble" | "Cobblestone" | "Limestone" => (2.4, 0.5, 0.17),
        "CorrodedMetal" => (7.85, 0.7, 0.2),
        "DiamondPlate" | "Metal" => (7.85, 0.4, 0.25),
        "Foil" => (2.7, 0.4, 0.25),
        "Grass" | "LeafyGrass" | "Ground" | "Mud" => (0.9, 0.4, 0.1),
        "Sand" | "Snow" | "Salt" => (1.6, 0.5, 0.05),
        "Fabric" | "Carpet" | "Leather" | "Cardboard" => (0.7, 0.35, 0.05),
        "Ice" | "Glacier" => (0.92, 0.02, 0.15),
        "Glass" | "ForceField" => (2.4, 0.25, 0.2),
        "Rubber" => (1.3, 1.0, 0.95),
        _ => (0.7, 0.3, 0.5),
    }
}

fn velocity(dom: &Dom, id: Id) -> (Vec3, Vec3) {
    let read = |new, old| {
        let v = dom.vec3(id, new, dom.vec3(id, old, Vec3::ZERO));
        if v.is_finite() { v } else { Vec3::ZERO }
    };
    (
        read("AssemblyLinearVelocity", "Velocity"),
        read("AssemblyAngularVelocity", "RotVelocity"),
    )
}

/// What makes mass and shape need recomputing when it changes.
#[derive(PartialEq)]
struct Make {
    part: Id,
    shape: &'static str,
    size: Vec3,
    material: String,
    collides: bool,
    offset: Affine3A,
}

struct Entry {
    makes: Vec<Make>,
    /// The center of mass in root space.
    center: Vec3,
    written: (Affine3A, Vec3, Vec3),
    /// How many frames in a row the script has moved it.
    moved: u32,
}

#[derive(Default)]
pub struct Physics {
    roots: Vec<Id>,
    entries: HashMap<Id, Entry>,
    bodies: HashMap<Id, Body>,
    fixed: HashMap<Id, (Vec3, &'static str, Fixed)>,
    solver: Solver,
    /// How far the simulation is ahead of scene time.
    ahead: f64,
    /// Time since the last step. With motion blur, some calls may take no step.
    waited: f64,
    /// Places that changed since the last step; sleeping bodies near them are woken.
    disturbed: Vec<(Vec3, Vec3)>,
}

impl Physics {
    /// Advance the loose bodies and put the result in `tree`. Returns the velocities that need to
    /// be written.
    pub fn step(
        &mut self,
        dom: &Dom,
        tree: &mut Tree,
        dt: f64,
        warn: &mut Warnings,
    ) -> Vec<(Id, Vec3, Vec3)> {
        let ws = workspace(dom);
        let number = |name, default| ws.map_or(default, |w| dom.number(w, name, default));
        let gravity = Vec3::NEG_Y
            * Some(number("Gravity", 196.2))
                .filter(|g| g.is_finite())
                .unwrap_or(196.2);
        let floor = number("FallenPartsDestroyHeight", -500.0);

        let loose = loose(dom, tree, warn);
        let alive: HashSet<Id> = loose.iter().map(|a| tree.parts[a[0]]).collect();
        // A part that was just anchored stops: its leftover velocity is not a conveyor belt made by
        // a script.
        let free: HashSet<Id> = loose.iter().flatten().map(|m| tree.parts[*m]).collect();
        let stopped: HashSet<Id> = self
            .entries
            .values()
            .flat_map(|e| e.makes.iter().map(|m| (m.part, (e.written.1, e.written.2))))
            .filter(|(id, left)| !free.contains(id) && velocity(dom, *id) == *left)
            .map(|(id, _)| id)
            .collect();
        let mut out: Vec<(Id, Vec3, Vec3)> = stopped
            .iter()
            .map(|id| (*id, Vec3::ZERO, Vec3::ZERO))
            .collect();
        for id in std::mem::take(&mut self.roots) {
            if !alive.contains(&id)
                && let Some(b) = self.bodies.remove(&id)
            {
                self.entries.remove(&id);
                self.disturbed.push((b.x - b.radius, b.x + b.radius));
            }
        }
        if loose.is_empty() {
            self.fixed.clear();
            self.disturbed.clear();
            (self.ahead, self.waited) = (0.0, 0.0);
            return out;
        }
        for a in &loose {
            self.sync(dom, tree, a);
        }
        self.roots = loose.iter().map(|a| tree.parts[a[0]]).collect();
        let mut bodies: Vec<Body> = self
            .roots
            .iter()
            .filter_map(|r| self.bodies.remove(r))
            .collect();
        let part_of_body: HashSet<usize> = loose.iter().flat_map(|a| a.iter().copied()).collect();
        self.waited += dt;
        self.obstacles(dom, tree, &part_of_body, &stopped);

        self.ahead -= dt;
        let steps = ((-self.ahead / STEP) - 1e-6).ceil().max(0.0);
        if steps > 0.0 {
            self.ahead += steps * STEP;
            self.waited = 0.0;
            let disturbed = std::mem::take(&mut self.disturbed);
            // Time jumps longer than 10 seconds need not be computed in full.
            let steps = (steps as usize).min(2400);
            let mut ids: Vec<Id> = self.fixed.keys().copied().collect();
            ids.sort_unstable();
            let mut fixed: Vec<Fixed> = ids
                .iter()
                .filter_map(|i| self.fixed.remove(i))
                .map(|f| f.2)
                .collect();
            let time = steps as f32 * STEP as f32;
            let near: Vec<Vec<usize>> = bodies
                .iter_mut()
                .map(|b| {
                    if b.x.y < floor || !b.x.is_finite() {
                        b.asleep = true;
                    }
                    let r = Vec3::splat(b.radius);
                    let own = (b.x - r, b.x + r);
                    let meets = |o: &(Vec3, Vec3), m: f32| {
                        (own.0 - m).cmple(o.1).all() && (o.0 - m).cmple(own.1).all()
                    };
                    if b.asleep && b.x.y >= floor && disturbed.iter().any(|d| meets(d, 0.1)) {
                        b.asleep = false;
                        b.still = 0.0;
                    }
                    let reach = 1.0 + b.v.length() * time + gravity.length() * time * time;
                    (0..fixed.len())
                        .filter(|n| meets(&fixed[*n].bounds, reach))
                        .collect()
                })
                .collect();
            for n in 0..steps {
                let k = (n + 1) as f32 / steps as f32;
                self.solver.step(&mut bodies, &fixed, &near, k, gravity);
            }
            for f in &mut fixed {
                f.from = f.to;
            }
            for (id, f) in ids.into_iter().zip(fixed) {
                self.fixed
                    .insert(id, (size(dom, id), shape_name(dom, id), f));
            }
        }
        let k = (1.0 - self.ahead / STEP).clamp(0.0, 1.0) as f32;
        for ((a, root), b) in loose.iter().zip(&self.roots).zip(bodies) {
            let Some(e) = self.entries.get_mut(root) else {
                continue;
            };
            if !b.held && b.x.is_finite() && b.q.is_finite() {
                let body = rigid(b.before.1.slerp(b.q, k), b.before.0.lerp(b.x, k));
                let body = if b.asleep { b.place() } else { body };
                let place = body * Affine3A::from_translation(-e.center);
                // Still bodies are not rewritten so that they do not drift from rounding.
                if !place.abs_diff_eq(tree.places[a[0]], 1e-6) {
                    tree.places[a[0]] = place;
                }
            }
            if (e.written.1, e.written.2) != (b.v, b.w) {
                out.extend(a.iter().map(|m| (tree.parts[*m], b.v, b.w)));
            }
            (e.written.1, e.written.2) = (b.v, b.w);
            self.bodies.insert(*root, b);
        }
        tree.solve();
        out
    }

    /// After all `CFrame`s are written, remember the result to recognize changes by scripts.
    pub fn remember(&mut self, dom: &Dom) {
        for (id, e) in &mut self.entries {
            e.written.0 = part_place(dom, *id);
        }
    }

    fn sync(&mut self, dom: &Dom, tree: &Tree, members: &[usize]) {
        let root = tree.parts[members[0]];
        let place = tree.places[members[0]];
        let back = place.inverse();
        let makes: Vec<Make> = members
            .iter()
            .map(|m| {
                let id = tree.parts[*m];
                let shape = shape_name(dom, id);
                Make {
                    part: id,
                    shape,
                    size: shape_size(shape, size(dom, id)),
                    material: dom.enum_name(id, "Material").into(),
                    collides: dom.bool(id, "CanCollide", true),
                    offset: back * tree.places[*m],
                }
            })
            .collect();
        let same = |e: &Entry| {
            e.makes.len() == makes.len()
                && e.makes.iter().zip(&makes).all(|(x, y)| {
                    x.offset.abs_diff_eq(y.offset, 1e-3)
                        && (x.part, x.shape, x.size, x.collides)
                            == (y.part, y.shape, y.size, y.collides)
                        && x.material == y.material
                })
        };
        let set = |b: &mut Body, center: Vec3| {
            b.q = turn(&place);
            b.x = place.transform_point3(center);
            b.before = (b.x, b.q);
            (b.asleep, b.still) = (false, 0.0);
        };
        let given = velocity(dom, root);
        if !self.entries.get(&root).is_some_and(same) {
            let (mut body, center) = build(&makes);
            set(&mut body, center);
            (body.v, body.w) = given;
            if let Some(v) = members
                .iter()
                .map(|m| velocity(dom, tree.parts[*m]))
                .find(|v| v.0 != Vec3::ZERO)
            {
                (body.v, body.w) = v;
            }
            self.bodies.insert(root, body);
            self.entries.insert(
                root,
                Entry {
                    makes,
                    center,
                    // NaN: the first velocity is always written to all members.
                    written: (place, Vec3::NAN, Vec3::NAN),
                    moved: 0,
                },
            );
            return;
        }
        let (Some(e), Some(b)) = (self.entries.get_mut(&root), self.bodies.get_mut(&root)) else {
            return;
        };
        e.moved = if e.written.0 == place { 0 } else { e.moved + 1 };
        b.held = e.moved > 1;
        if e.moved > 0 {
            set(b, e.center);
        }
        if b.held {
            // Moved every frame (tween, script): gravity must not build up silently.
            (b.v, b.w) = (Vec3::ZERO, Vec3::ZERO);
        }
        let changed = members
            .iter()
            .map(|m| velocity(dom, tree.parts[*m]))
            .find(|v| *v != (e.written.1, e.written.2));
        if let Some((v, w)) = changed {
            (b.v, b.w) = (v, w);
            (b.asleep, b.still) = (false, 0.0);
        }
    }

    fn obstacles(
        &mut self,
        dom: &Dom,
        tree: &Tree,
        bodies: &HashSet<usize>,
        stopped: &HashSet<Id>,
    ) {
        let mut old = std::mem::take(&mut self.fixed);
        let disturbed = &mut self.disturbed;
        let rate = if self.waited > 0.0 {
            1.0 / self.waited as f32
        } else {
            0.0
        };
        for (i, id) in tree.parts.iter().enumerate() {
            if bodies.contains(&i) || !dom.bool(*id, "CanCollide", true) {
                continue;
            }
            let (place, size, shape) = (tree.places[i], size(dom, *id), shape_name(dom, *id));
            let (_, friction, bounce) = substance(dom.enum_name(*id, "Material"));
            let belt = if dom.bool(*id, "Anchored", false) && !stopped.contains(id) {
                velocity(dom, *id)
            } else {
                Default::default()
            };
            let kept = old.remove(id).filter(|o| (o.0, o.1) == (size, shape));
            let mut f = kept.map_or_else(
                || {
                    let shape = Shape::new(shape, shape_size(shape, size));
                    let bounds = shape.bounds(&place);
                    disturbed.push(bounds);
                    Fixed {
                        collider: Collider {
                            part: *id,
                            shape,
                            friction,
                            bounce,
                        },
                        from: place,
                        to: place,
                        bounds,
                        velocity: Vec3::ZERO,
                        spin: Vec3::ZERO,
                        belt,
                    }
                },
                |o| o.2,
            );
            if belt != f.belt {
                disturbed.push(f.bounds);
            }
            (f.collider.friction, f.collider.bounce, f.belt) = (friction, bounce, belt);
            f.to = place;
            let step = at(&place) - at(&f.from);
            if f.from == place {
                (f.velocity, f.spin) = (Vec3::ZERO, Vec3::ZERO);
            } else if step.length() > 20.0 {
                // Relocated instantly, not in motion: do not fling the objects in its path.
                (f.from, f.velocity, f.spin) = (place, Vec3::ZERO, Vec3::ZERO);
                f.bounds = f.collider.shape.bounds(&place);
                disturbed.push(f.bounds);
            } else {
                let by = turn(&place) * turn(&f.from).inverse();
                let by = if by.w < 0.0 { -by } else { by };
                (f.velocity, f.spin) = (step * rate, by.to_scaled_axis() * rate);
                let (a, b) = (
                    f.collider.shape.bounds(&f.from),
                    f.collider.shape.bounds(&place),
                );
                f.bounds = (a.0.min(b.0), a.1.max(b.1));
                disturbed.push(f.bounds);
            }
            self.fixed.insert(*id, (size, shape, f));
        }
        disturbed.extend(old.into_values().map(|o| o.2.bounds));
    }
}

/// An assembly handled by physics: not anchored, no motorized joints, not a character.
fn loose(dom: &Dom, tree: &Tree, warn: &mut Warnings) -> Vec<Vec<usize>> {
    let mut out = vec![];
    for a in &tree.assemblies {
        if a.anchored {
            continue;
        }
        let character = |m: &usize| {
            let model = dom.get(tree.parts[*m]).parent;
            model.is_some_and(|p| dom.child_of_class(p, "Humanoid").is_some())
        };
        if a.motor || a.members.iter().any(character) {
            let root = tree.parts[a.members[0]];
            if velocity(dom, root) != (Vec3::ZERO, Vec3::ZERO) {
                warn.once(format!(
                    "{} has a Motor6D or Humanoid, so its velocity does not move it. Move it with CFrame, TweenService, or Model:PivotTo",
                    dom.full_name(root)
                ));
            }
            continue;
        }
        out.push(a.members.clone());
    }
    out
}

fn build(makes: &[Make]) -> (Body, Vec3) {
    let mass_of = |m: &Make| {
        let fill = match m.shape {
            "Ball" => std::f32::consts::PI / 6.0,
            "Cylinder" => std::f32::consts::FRAC_PI_4,
            "Wedge" => 0.5,
            "CornerWedge" => 1.0 / 3.0,
            _ => 1.0,
        };
        (m.size.x * m.size.y * m.size.z * fill * substance(&m.material).0).max(1e-6)
    };
    // A wedge is heavier at the bottom and back; its center of mass is not the center of its box.
    let heavy = |m: &Make| {
        let c = match m.shape {
            "Wedge" => Vec3::new(0.0, -1.0 / 6.0, 1.0 / 6.0),
            "CornerWedge" => Vec3::new(0.125, -0.25, -0.125),
            _ => Vec3::ZERO,
        };
        m.offset.transform_point3(c * m.size)
    };
    let total: f32 = makes.iter().map(mass_of).sum();
    let center = makes.iter().map(|m| heavy(m) * mass_of(m)).sum::<Vec3>() / total;
    let mut inertia = Mat3::ZERO;
    let mut radius = 0.0f32;
    let mut colliders = vec![];
    for m in makes {
        let mass = mass_of(m);
        let s = m.size * m.size;
        let own = match m.shape {
            "Ball" => Vec3::splat(0.1 * s.x),
            "Cylinder" => Vec3::new(s.y / 8.0, s.x / 12.0 + s.y / 16.0, s.x / 12.0 + s.y / 16.0),
            _ => Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) / 12.0,
        } * mass;
        let r = Mat3::from_quat(turn(&m.offset));
        let d = heavy(m) - center;
        let away = Mat3::from_diagonal(Vec3::splat(d.length_squared()))
            - Mat3::from_cols(d * d.x, d * d.y, d * d.z);
        inertia += r * Mat3::from_diagonal(own) * r.transpose() + away * mass;
        let offset = Affine3A::from_translation(-center) * m.offset;
        radius = radius.max(at(&offset).length() + m.size.length() * 0.5);
        if m.collides {
            let (_, friction, bounce) = substance(&m.material);
            colliders.push((
                Collider {
                    part: m.part,
                    shape: Shape::new(m.shape, m.size),
                    friction,
                    bounce,
                },
                offset,
            ));
        }
    }
    let body = Body {
        x: Vec3::ZERO,
        q: Default::default(),
        before: Default::default(),
        v: Vec3::ZERO,
        w: Vec3::ZERO,
        inv_mass: 1.0 / total,
        inv_inertia: inertia.inverse(),
        colliders,
        radius,
        still: 0.0,
        asleep: false,
        held: false,
    };
    (body, center)
}

/// Write velocities so scripts can read them.
pub fn write(dom: &mut Dom, list: Vec<(Id, Vec3, Vec3)>) {
    for (id, v, w) in list {
        dom.set(id, "AssemblyLinearVelocity", Value::Vector3(v));
        dom.set(id, "AssemblyAngularVelocity", Value::Vector3(w));
    }
}
