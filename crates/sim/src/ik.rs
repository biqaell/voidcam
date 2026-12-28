//! IKControl: bends a chain of joints so that its end reaches the target.

use crate::anim::{Overrides, Pose};
use crate::joints::{Tree, ends};
use crate::space::{Warnings, at, is_part, rigid, turn};
use panggung_core::glam::{Affine3A, Quat, Vec3};
use panggung_core::{Dom, Id};
use std::collections::HashMap;

/// One joint in the chain: world position = parent * rest * transform.
struct Joint {
    id: Id,
    rest: Affine3A,
    transform: Affine3A,
    reversed: bool,
}

struct Chain {
    base: Affine3A,
    joints: Vec<Joint>,
    /// From the last joint to the EndEffector.
    tail: Affine3A,
}

impl Chain {
    /// The world position of each joint, then the end.
    fn frames(&self) -> Vec<Affine3A> {
        let mut at = self.base;
        let mut out = Vec::with_capacity(self.joints.len() + 1);
        for j in &self.joints {
            at = at * j.rest * j.transform;
            out.push(at);
        }
        out.push(at * self.tail);
        out
    }

    /// Rotate joint `i` by `by` (world space) at its pivot.
    fn rotate(&mut self, i: usize, by: Quat) {
        let parent = self.joints[..i]
            .iter()
            .fold(self.base, |m, j| m * j.rest * j.transform)
            * self.joints[i].rest;
        let now = turn(&parent) * turn(&self.joints[i].transform);
        let mut pose = Pose::of(&self.joints[i].transform);
        pose.r = (turn(&parent).inverse() * by * now).normalize();
        self.joints[i].transform = pose.matrix();
    }
}

/// The shortest rotation from `a` to `b`; exactly opposite directions rotate around the `up` axis.
fn arc(a: Vec3, b: Vec3, up: Vec3) -> Quat {
    let (Some(a), Some(b)) = (a.try_normalize(), b.try_normalize()) else {
        return Quat::IDENTITY;
    };
    if a.dot(b) < -0.99999 {
        let axis = (up - a * up.dot(a))
            .try_normalize()
            .unwrap_or_else(|| a.any_orthonormal_vector());
        return Quat::from_axis_angle(axis, std::f32::consts::PI);
    }
    Quat::from_rotation_arc(a, b)
}

/// FABRIK on the pivot points. `side` decides which way a straight chain bends, `pole` the final
/// bend direction.
fn reach(points: &mut [Vec3], target: Vec3, side: Vec3, pole: Option<Vec3>) {
    let n = points.len();
    let root = points[0];
    let lengths: Vec<f32> = points.windows(2).map(|w| w[0].distance(w[1])).collect();
    let total: f32 = lengths.iter().sum();
    let to = target - root;
    if total < 1e-6 {
        return;
    }
    if to.length() >= total * 0.99999 {
        // Out of reach: stretch it straight.
        let dir = to.normalize();
        for i in 1..n {
            points[i] = points[i - 1] + dir * lengths[i - 1];
        }
        return;
    }
    let away = |points: &[Vec3], axis: Vec3| {
        let bend = |p: Vec3| (p - root) - axis * (p - root).dot(axis);
        points[1..n - 1]
            .iter()
            .map(|p| bend(*p))
            .max_by(|a, b| a.length().total_cmp(&b.length()))
    };
    let axis = (points[n - 1] - root).normalize_or(to.normalize_or(Vec3::NEG_Y));
    if away(points, axis).is_some_and(|b| b.length() < total * 1e-3) {
        let hint = pole.map_or(side, |p| p - root);
        let hint = (hint - axis * hint.dot(axis))
            .try_normalize()
            .unwrap_or_else(|| axis.any_orthonormal_vector());
        // Start from an even arc so the bend is spread out rather than piled up in the last
        // segment.
        let (dir, long) = (to.normalize_or(axis), to.length());
        let high = (total * total - long * long).max(0.0).sqrt() * 0.5;
        for (i, p) in points.iter_mut().enumerate().skip(1) {
            let k = i as f32 / (n - 1) as f32;
            *p = root + dir * long * k + hint * high * (k * std::f32::consts::PI).sin();
        }
    }
    for _ in 0..64 {
        points[n - 1] = target;
        for i in (0..n - 1).rev() {
            points[i] =
                points[i + 1] + (points[i] - points[i + 1]).normalize_or(Vec3::Y) * lengths[i];
        }
        points[0] = root;
        for i in 1..n {
            points[i] = points[i - 1]
                + (points[i] - points[i - 1]).normalize_or(Vec3::NEG_Y) * lengths[i - 1];
        }
        if points[n - 1].distance(target) < total * 1e-5 {
            break;
        }
    }
    let axis = (points[n - 1] - root).normalize_or_zero();
    if let (Some(pole), Some(bend)) = (pole, away(points, axis)) {
        let want = (pole - root) - axis * (pole - root).dot(axis);
        if bend.length() > 1e-5 && want.length() > 1e-5 && axis != Vec3::ZERO {
            let angle = bend.cross(want).dot(axis).atan2(bend.dot(want));
            let q = Quat::from_axis_angle(axis, angle);
            for p in &mut points[1..n - 1] {
                *p = root + q * (*p - root);
            }
        }
    }
}

/// Turn the resulting points into joint rotations without twisting the bones.
fn aim(chain: &mut Chain, points: &[Vec3], up: Vec3) {
    for i in 0..chain.joints.len().min(points.len() - 1) {
        let f = chain.frames();
        let by = arc(at(&f[i + 1]) - at(&f[i]), points[i + 1] - points[i], up);
        chain.rotate(i, by);
    }
}

/// Spread the missing rotation over the whole chain; the last joint covers the remainder.
fn share(chain: &mut Chain, missing: impl Fn(&Affine3A) -> Quat) {
    let n = chain.joints.len();
    for _ in 0..4 {
        for i in 0..n {
            let effector = chain.frames()[n];
            let by = missing(&effector);
            chain.rotate(i, Quat::IDENTITY.slerp(by, 1.0 / (n - i) as f32));
        }
    }
}

fn solve(chain: &mut Chain, kind: &str, target: &Affine3A, pole: Option<Vec3>, side: Vec3) {
    let n = chain.joints.len();
    let facing = turn(target);
    match kind {
        "LookAt" => share(chain, |e| {
            let q = turn(e);
            arc(q * Vec3::NEG_Z, at(target) - at(e), q * Vec3::Y)
        }),
        "Rotation" => share(chain, |e| {
            let by = facing * turn(e).inverse();
            if by.w < 0.0 { -by } else { by }
        }),
        _ => {
            let frames = chain.frames();
            let mut points: Vec<Vec3> = frames.iter().map(at).collect();
            let full = kind != "Position";
            if full {
                // The direction of the end is fixed by the target, so what is chased is the pivot
                // of the last joint.
                let goal = facing * turn(&chain.tail).inverse();
                // `tail` is measured in joint space, which can be scaled (Armature 0.01).
                let last = &frames[n - 1];
                let reach_out = last.transform_vector3(at(&chain.tail));
                let pivot = at(target) - goal * (turn(last).inverse() * reach_out);
                points.truncate(n);
                if n > 1 {
                    reach(&mut points, pivot, side, pole);
                    aim(chain, &points, side);
                }
                let now = turn(&chain.frames()[n - 1]);
                chain.rotate(n - 1, goal * now.inverse());
            } else {
                reach(&mut points, at(target), side, pole);
                aim(chain, &points, side);
            }
        }
    }
}

fn chain(dom: &Dom, tree: &Tree, root: Id, effector: Id, offset: Affine3A) -> Option<Chain> {
    enum Step {
        Move {
            id: Id,
            pre: Affine3A,
            post: Affine3A,
            reversed: bool,
        },
        Fixed(Affine3A),
    }
    let mut steps = vec![Step::Fixed(offset)];
    let mut at = effector;
    let base = loop {
        let i = dom.try_get(at)?;
        match i.class.as_str() {
            "Attachment" => {
                steps.push(Step::Fixed(dom.cframe(at, "CFrame")));
                at = i.parent?;
            }
            "Bone" => {
                steps.push(Step::Move {
                    id: at,
                    pre: dom.cframe(at, "CFrame"),
                    post: Affine3A::IDENTITY,
                    reversed: false,
                });
                let done = at == root;
                at = i.parent?;
                if done {
                    break tree.place(dom, at).unwrap_or(Affine3A::IDENTITY);
                }
            }
            class if is_part(class) => {
                let n = *tree.index.get(&at)?;
                let Some(link) = &tree.links[n] else {
                    if at != root {
                        return None;
                    }
                    break tree.places[n];
                };
                let edge = &tree.edges[link.edge];
                match ends(dom, edge.id).filter(|_| edge.motor) {
                    Some(e) if link.reversed => steps.push(Step::Move {
                        id: edge.id,
                        pre: e.post,
                        post: e.pre,
                        reversed: true,
                    }),
                    Some(e) => steps.push(Step::Move {
                        id: edge.id,
                        pre: e.pre,
                        post: e.post,
                        reversed: false,
                    }),
                    None => steps.push(Step::Fixed(tree.step_of(link))),
                }
                let done = at == root;
                at = tree.parts[link.parent];
                if done {
                    break tree.places[link.parent];
                }
            }
            _ => return None,
        }
    };
    let mut joints = vec![];
    let mut carry = Affine3A::IDENTITY;
    for step in steps.into_iter().rev() {
        match step {
            Step::Fixed(m) => carry *= m,
            Step::Move {
                id,
                pre,
                post,
                reversed,
            } => {
                let t = dom.cframe(id, "Transform");
                joints.push(Joint {
                    id,
                    rest: carry * pre,
                    transform: if reversed { t.inverse() } else { t },
                    reversed,
                });
                carry = post.inverse();
            }
        }
    }
    (!joints.is_empty()).then_some(Chain {
        base,
        joints,
        tail: carry,
    })
}

/// The smoothed target, stored in the space of the chain's base so a walking character does not
/// leave it behind.
#[derive(Default)]
pub struct Ik(HashMap<Id, Affine3A>);

impl Ik {
    pub fn step(
        &mut self,
        dom: &mut Dom,
        tree: &mut Tree,
        controls: &[Id],
        put: &mut Overrides,
        dt: f32,
        warn: &mut Warnings,
    ) {
        self.0.retain(|id, _| controls.contains(id));
        let mut order = controls.to_vec();
        order.sort_by_key(|id| dom.number(*id, "Priority", 0.0) as i64);
        for id in order {
            let weight = dom.number(id, "Weight", 1.0).clamp(0.0, 1.0);
            if !dom.bool(id, "Enabled", true) || weight.is_nan() || weight <= 0.0 {
                self.0.remove(&id);
                continue;
            }
            let part = |name| dom.reference(id, name);
            let (Some(root), Some(effector), Some(target)) =
                (part("ChainRoot"), part("EndEffector"), part("Target"))
            else {
                warn.once(format!(
                    "{} is incomplete: set ChainRoot, EndEffector, and Target",
                    dom.full_name(id)
                ));
                continue;
            };
            let Some(mut chain) = chain(
                dom,
                tree,
                root,
                effector,
                dom.cframe(id, "EndEffectorOffset"),
            ) else {
                warn.once(format!(
                    "{}: there is no Motor6D or Bone chain from ChainRoot \"{}\" to EndEffector \"{}\"",
                    dom.full_name(id),
                    dom.full_name(root),
                    dom.full_name(effector)
                ));
                continue;
            };
            let place = |id| match dom.get(id).class.as_str() {
                "Camera" => Some(dom.cframe(id, "CFrame")),
                "Model" => dom
                    .reference(id, "PrimaryPart")
                    .and_then(|p| tree.place(dom, p)),
                _ => tree.place(dom, id),
            };
            let Some(goal) = place(target)
                .map(|t| t * dom.cframe(id, "Offset"))
                .filter(|t| t.is_finite())
            else {
                warn.once(format!(
                    "{}: Target must be a Part, Attachment, Bone, or Model with a PrimaryPart",
                    dom.full_name(id)
                ));
                continue;
            };
            let pole = part("Pole").and_then(place).map(|p| at(&p));
            let kind = match dom.enum_name(id, "Type") {
                "" => "Transform",
                other => other,
            }
            .to_string();
            let frames = chain.frames();
            let smooth = dom.number(id, "SmoothTime", 0.05);
            let follow = if smooth > 1e-4 {
                1.0 - (-2.0 * dt / smooth).exp()
            } else {
                1.0
            };
            let start = if kind == "LookAt" {
                let ahead = at(&goal).distance(at(&frames[frames.len() - 1]));
                frames[frames.len() - 1] * Affine3A::from_translation(Vec3::NEG_Z * ahead)
            } else {
                frames[frames.len() - 1]
            };
            let home = rigid(turn(&chain.base), at(&chain.base));
            let old = Pose::of(self.0.entry(id).or_insert(home.inverse() * start));
            let near = old.mix(Pose::of(&(home.inverse() * goal)), follow).matrix();
            self.0.insert(id, near);
            let before: Vec<Affine3A> = chain.joints.iter().map(|j| j.transform).collect();
            // Without a Pole, a straight chain bends toward the front of the body (-Z of its base).
            solve(
                &mut chain,
                &kind,
                &(home * near),
                pole,
                turn(&home) * Vec3::NEG_Z,
            );
            for (j, old) in chain.joints.iter().zip(before) {
                let mixed = Pose::of(&old).mix(Pose::of(&j.transform), weight).matrix();
                put.set(dom, j.id, if j.reversed { mixed.inverse() } else { mixed });
            }
            tree.refresh(dom);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limb(bones: usize) -> Chain {
        let joint = |n: usize| Joint {
            id: Id(n as u32),
            rest: Affine3A::from_translation(if n == 0 { Vec3::ZERO } else { Vec3::NEG_Y }),
            transform: Affine3A::IDENTITY,
            reversed: false,
        };
        Chain {
            base: rigid(Quat::from_rotation_y(0.4), Vec3::new(1.0, 5.0, 2.0)),
            joints: (0..bones).map(joint).collect(),
            tail: Affine3A::from_translation(Vec3::NEG_Y * 0.5),
        }
    }

    #[test]
    fn position_and_transform_reach_target() {
        let target = rigid(Quat::from_rotation_x(0.7), Vec3::new(1.3, 3.6, 1.2));
        for kind in ["Position", "Transform"] {
            let mut c = limb(3);
            solve(&mut c, kind, &target, None, Vec3::NEG_Z);
            let end = c.frames()[3];
            assert!(at(&end).distance(at(&target)) < 1e-2, "{kind} {end:?}");
            if kind == "Transform" {
                assert!(turn(&end).angle_between(turn(&target)) < 1e-2);
            }
            let f = c.frames();
            assert!((at(&f[0]).distance(at(&f[1])) - 1.0).abs() < 1e-4);
        }
    }

    #[test]
    fn pole_picks_bend_side() {
        for x in [-1.0, 1.0] {
            let mut c = limb(3);
            let target = Affine3A::from_translation(Vec3::new(1.0, 3.5, 2.0));
            let pole = Vec3::new(1.0 + 10.0 * x, 4.0, 2.0);
            solve(&mut c, "Position", &target, Some(pole), Vec3::NEG_Z);
            let f = c.frames();
            assert!((at(&f[1]).x - 1.0) * x > 0.2, "{x} {f:?}");
        }
    }

    #[test]
    fn look_at_and_unreachable() {
        let mut c = limb(2);
        let target = Affine3A::from_translation(Vec3::new(9.0, 9.0, 9.0));
        solve(&mut c, "LookAt", &target, None, Vec3::NEG_Z);
        let end = c.frames()[2];
        let want = (at(&target) - at(&end)).normalize();
        assert!((turn(&end) * Vec3::NEG_Z).dot(want) > 0.9999);
        let mut c = limb(3);
        solve(&mut c, "Position", &target, None, Vec3::NEG_Z);
        let f = c.frames();
        assert!((at(&f[0]).distance(at(&f[3])) - 2.5).abs() < 1e-3);
    }
}
