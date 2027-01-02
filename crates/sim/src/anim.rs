//! AnimationTrack -> `Transform` of Motor6D, AnimationConstraint, and Bone.

use crate::joints::ends;
use crate::space::{Warnings, turn};
use std::collections::HashMap;
use std::sync::Arc;
use voidcam_core::glam::{Affine3A, Quat, Vec3, Vec4};
use voidcam_core::{Assets, Channel, Clip, ClipTrack, Dom, Id, Value};

/// A `Transform` that `sim` filled in. The script's own value is restored before the next frame, so
/// a clip that stops or an IK that is turned off does not leave its last pose behind.
#[derive(Default)]
pub struct Overrides {
    transforms: HashMap<Id, (Affine3A, Affine3A)>,
    morphs: HashMap<(Id, String), (Option<Value>, Value)>,
}

impl Overrides {
    pub fn restore(&mut self, dom: &mut Dom) {
        for (id, (own, written)) in self.transforms.drain() {
            // Different means the script has just set it itself.
            if dom.cframe(id, "Transform") == written {
                dom.set(id, "Transform", Value::CFrame(own));
            }
        }
        for ((id, key), (own, written)) in self.morphs.drain() {
            if let Some(part) = dom.get_mut(id)
                && part.attributes.get(&key) == Some(&written)
            {
                match own {
                    Some(value) => {
                        part.attributes.insert(key, value);
                    }
                    None => {
                        part.attributes.remove(&key);
                    }
                }
            }
        }
    }

    fn morph(&mut self, dom: &mut Dom, id: Id, key: String, weight: f32) {
        if let Some(part) = dom.get_mut(id) {
            let written = Value::Number(f64::from(weight));
            let own = part.attributes.insert(key.clone(), written.clone());
            self.morphs
                .entry((id, key))
                .and_modify(|entry| entry.1 = written.clone())
                .or_insert((own, written));
        }
    }

    pub fn set(&mut self, dom: &mut Dom, id: Id, value: Affine3A) {
        if !value.is_finite() {
            return;
        }
        let own = dom.cframe(id, "Transform");
        self.transforms.entry(id).or_insert((own, value)).1 = value;
        dom.set(id, "Transform", Value::CFrame(value));
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub t: Vec3,
    pub r: Quat,
    pub s: Vec3,
}

impl Pose {
    pub const REST: Self = Self {
        t: Vec3::ZERO,
        r: Quat::IDENTITY,
        s: Vec3::ONE,
    };
    pub fn of(m: &Affine3A) -> Self {
        let m3 = m.matrix3;
        let mut s = Vec3::new(m3.x_axis.length(), m3.y_axis.length(), m3.z_axis.length());
        // `turn` builds the Z axis from X and Y, so mirroring always ends up in the Z scale.
        if m3.determinant() < 0.0 {
            s.z = -s.z;
        }
        Self {
            t: m.translation.into(),
            r: turn(m),
            s,
        }
    }
    /// Decompose with the same scale signs as `like`, so it can be blended with it.
    fn signed(m: &Affine3A, like: Vec3) -> Self {
        let sign = Vec3::select(like.cmplt(Vec3::ZERO), Vec3::NEG_ONE, Vec3::ONE);
        if sign.element_product() * m.matrix3.determinant() <= 0.0 {
            return Self::of(m);
        }
        let mut p = Self::of(&(*m * Affine3A::from_scale(sign)));
        p.s *= sign;
        p
    }
    pub fn matrix(&self) -> Affine3A {
        Affine3A::from_scale_rotation_translation(self.s, self.r, self.t)
    }
    pub fn mix(self, to: Self, k: f32) -> Self {
        Self {
            t: self.t.lerp(to.t, k),
            r: self.r.slerp(to.r, k),
            s: self.s.lerp(to.s, k),
        }
    }
}

/// The value of one track at second `time`; outside its range the first or last key is used.
pub fn sample(track: &ClipTrack, time: f32) -> Option<Vec4> {
    let n = track.times.len().min(track.values.len());
    let (times, values) = (&track.times[..n], &track.values[..n]);
    let after = times.partition_point(|t| *t <= time);
    let a = after.saturating_sub(1);
    let (first, second) = (*values.get(a)?, values.get(after).copied());
    let Some(second) = second.filter(|_| after > 0 && !track.step) else {
        return Some(first);
    };
    let k = (time - times[a]) / (times[after] - times[a]).max(1e-9);
    Some(if track.channel == Channel::Rotation {
        let q = |v: Vec4| Quat::from_vec4(v.normalize_or(Vec4::W));
        q(first).slerp(q(second), k).into()
    } else {
        first.lerp(second, k)
    })
}

fn pose(tracks: &[&ClipTrack], time: f32, rest: Pose) -> Pose {
    let mut p = rest;
    for track in tracks {
        let Some(v) = sample(track, time).filter(|v| v.is_finite()) else {
            continue;
        };
        match track.channel {
            Channel::Translation => p.t = v.truncate(),
            Channel::Rotation => p.r = Quat::from_vec4(v.normalize_or(Vec4::W)),
            Channel::Scale => p.s = v.truncate(),
            Channel::Morph(_) => {}
        }
    }
    p
}

/// An active track and its clip.
type Clips = Vec<(Id, Arc<Clip>)>;

struct Playing<'a> {
    rank: u8,
    weight: f32,
    time: f32,
    /// Clips from scripts hold `Transform`; clips from files hold the full position relative to the
    /// parent.
    relative: bool,
    targets: HashMap<&'a str, Vec<&'a ClipTrack>>,
}

fn rank(name: &str) -> u8 {
    match name {
        "Core" => 0,
        "Idle" => 1,
        "Movement" => 2,
        "Action2" => 4,
        "Action3" => 5,
        "Action4" => 6,
        _ => 3,
    }
}

/// The model an Animator moves.
fn rig(dom: &Dom, animator: Id) -> Option<Id> {
    let holder = |id: Id| {
        matches!(
            dom.get(id).class.as_str(),
            "Animator" | "Humanoid" | "AnimationController"
        )
    };
    let mut at = animator;
    while holder(at) {
        at = dom.get(at).parent?;
    }
    Some(at)
}

/// Blend by priority: a higher group covers those below it by the sum of its weights. Weights below
/// 1 are filled up with `rest`.
fn blend(rest: Pose, layers: impl Iterator<Item = (u8, f32, Pose)>) -> Option<Pose> {
    let mut out: Option<Pose> = None;
    let mut group: Option<(u8, f32, Pose)> = None;
    let close = |out: &mut Option<Pose>, (_, sum, pose): (u8, f32, Pose)| {
        *out = Some(out.unwrap_or(rest).mix(pose, sum.min(1.0)));
    };
    for (rank, weight, pose) in layers {
        group = Some(match group {
            Some((r, sum, mixed)) if r == rank => {
                (r, sum + weight, mixed.mix(pose, weight / (sum + weight)))
            }
            other => {
                if let Some(done) = other {
                    close(&mut out, done);
                }
                (rank, weight, pose)
            }
        });
    }
    if let Some(done) = group {
        close(&mut out, done);
    }
    out
}

pub fn play(
    dom: &mut Dom,
    assets: &Assets,
    tracks: &[Id],
    put: &mut Overrides,
    warn: &mut Warnings,
) {
    let mut rigs: Vec<(Id, Clips)> = vec![];
    for id in tracks {
        if !dom.bool(*id, "IsPlaying", false) || dom.number(*id, "WeightCurrent", 1.0) <= 0.0 {
            continue;
        }
        let key = dom.text(*id, "AnimationId");
        let Some(clip) = assets.clips.get(key) else {
            warn.once(format!(
                "Animation \"{key}\" ({}) is not in the assets, so it is not played. rbxassetid animations are not downloaded; use a clip from a GLB file or a KeyframeSequence",
                dom.full_name(*id)
            ));
            continue;
        };
        let Some(root) = dom.get(*id).parent.and_then(|a| rig(dom, a)) else {
            continue;
        };
        match rigs.iter_mut().find(|r| r.0 == root) {
            Some(r) => r.1.push((*id, clip.clone())),
            None => rigs.push((root, vec![(*id, clip.clone())])),
        }
    }
    for (root, clips) in rigs {
        let (joints, morphs) = rig_pose(dom, root, &clips, warn);
        for (id, attribute, weight) in morphs {
            put.morph(dom, id, attribute, weight);
        }
        for (id, transform) in joints {
            put.set(dom, id, transform);
        }
    }
}

type RigPose = (Vec<(Id, Affine3A)>, Vec<(Id, String, f32)>);

fn rig_pose(dom: &Dom, root: Id, clips: &Clips, warn: &mut Warnings) -> RigPose {
    let mut playing: Vec<Playing> = clips
        .iter()
        .map(|(id, clip)| {
            let mut time = dom.number(*id, "TimePosition", 0.0);
            if dom.bool(*id, "Looped", false)
                && clip.duration > 0.0
                && !(0.0..=clip.duration).contains(&time)
            {
                time = time.rem_euclid(clip.duration);
            }
            let mut targets: HashMap<&str, Vec<&ClipTrack>> = HashMap::new();
            for t in &clip.tracks {
                targets.entry(&t.target).or_default().push(t);
            }
            Playing {
                rank: rank(dom.enum_name(*id, "Priority")),
                weight: dom.number(*id, "WeightCurrent", 1.0),
                time,
                relative: dom.text(*id, "AnimationId").starts_with("clip:"),
                targets,
            }
        })
        .collect();
    playing.sort_by_key(|p| p.rank);
    let mut out = vec![];
    let mut morphs = vec![];
    for id in dom.descendants(root) {
        let i = dom.get(id);
        if let Some(Value::String(binding)) = i.attributes.get("MorphBinding") {
            let Value::Number(count) = i
                .attributes
                .get("MorphCount")
                .unwrap_or(&Value::Number(0.0))
            else {
                continue;
            };
            for index in 0..(*count as u8).min(64) {
                let key = format!("Morph{}", index + 1);
                let scalar = |weight| Pose {
                    t: Vec3::new(weight, 0.0, 0.0),
                    ..Pose::REST
                };
                let rest = match i.attributes.get(&key) {
                    Some(Value::Number(w)) if w.is_finite() => *w as f32,
                    _ => 0.0,
                };
                let layers = playing.iter().filter_map(|p| {
                    let t = p
                        .targets
                        .get(binding.as_str())?
                        .iter()
                        .find(|t| t.channel == Channel::Morph(index))?;
                    let v = sample(t, p.time)?.x;
                    v.is_finite().then_some((p.rank, p.weight, scalar(v)))
                });
                if let Some(mixed) = blend(scalar(rest), layers) {
                    morphs.push((id, key, mixed.t.x));
                }
            }
        }
        let (rest, after) = match i.class.as_str() {
            "Bone" => (dom.cframe(id, "CFrame"), Affine3A::IDENTITY),
            "Motor6D" | "AnimationConstraint" => match ends(dom, id) {
                Some(e) => (e.pre, e.post),
                None => continue,
            },
            _ => continue,
        };
        // Roblox poses are named after the part they move, other clips after their joint.
        let part = ends(dom, id).map(|e| dom.get(e.b).name.as_str());
        let found: Vec<(&Playing, &Vec<&ClipTrack>)> = playing
            .iter()
            .filter_map(|p| {
                let named = p.targets.get(i.name.as_str());
                Some((p, named.or_else(|| p.targets.get(part?))?))
            })
            .collect();
        // If any clip holds full positions, all are blended as full positions: dividing by a `rest`
        // with non-uniform scale can produce shear, and that does not fit in `Pose`.
        let full = found.iter().find(|(p, _)| !p.relative);
        let place = rest * after.inverse();
        let own = full.map_or(Pose::REST, |(p, tracks)| {
            Pose::signed(&place, pose(tracks, p.time, Pose::REST).s)
        });
        let layers = found.iter().map(|(p, tracks)| {
            let pose = if p.relative && full.is_some() {
                let own_move = pose(tracks, p.time, Pose::REST).matrix();
                Pose::signed(&(rest * own_move * after.inverse()), own.s)
            } else {
                pose(tracks, p.time, own)
            };
            (p.rank, p.weight, pose)
        });
        if let Some(mixed) = blend(own, layers) {
            let mixed = mixed.matrix();
            out.push((
                id,
                if full.is_some() {
                    rest.inverse() * mixed * after
                } else {
                    mixed
                },
            ));
        }
    }
    if out.is_empty() && morphs.is_empty() {
        warn.once(format!(
            "The animation on {} does not move anything: there is no Motor6D or Bone whose name matches a clip track",
            dom.full_name(root)
        ));
    }
    (out, morphs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned(angle: f32) -> Pose {
        Pose {
            r: Quat::from_rotation_y(angle),
            ..Pose::REST
        }
    }

    #[test]
    fn samples_slerp_step_and_ends() {
        let mut track = ClipTrack {
            target: "a".into(),
            channel: Channel::Rotation,
            times: vec![1.0, 3.0],
            values: vec![Quat::IDENTITY.into(), Quat::from_rotation_y(2.0).into()],
            step: false,
        };
        let angle = |t: &ClipTrack, at| Quat::from_vec4(sample(t, at).unwrap()).to_axis_angle().1;
        assert!((angle(&track, 1.5) - 0.5).abs() < 1e-5);
        assert!(angle(&track, 0.0).abs() < 1e-5);
        assert!((angle(&track, 9.0) - 2.0).abs() < 1e-5);
        track.step = true;
        assert!(angle(&track, 2.9).abs() < 1e-5);
        track.values.clear();
        assert!(sample(&track, 1.0).is_none());
    }

    #[test]
    fn higher_priority_covers_lower() {
        let angle = |l: Vec<(u8, f32, Pose)>| {
            blend(Pose::REST, l.into_iter())
                .unwrap()
                .r
                .to_axis_angle()
                .1
        };
        assert!((angle(vec![(1, 1.0, turned(1.0)), (3, 0.25, turned(0.0))]) - 0.75).abs() < 1e-4);
        assert!((angle(vec![(1, 1.0, turned(1.0)), (3, 1.0, turned(0.2))]) - 0.2).abs() < 1e-4);
        assert!((angle(vec![(1, 1.0, turned(1.0)), (1, 3.0, turned(0.2))]) - 0.4).abs() < 1e-4);
        assert!((angle(vec![(1, 0.5, turned(1.0))]) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn mirrored_poses_survive() {
        let r = Quat::from_rotation_x(0.4) * Quat::from_rotation_z(1.1);
        for s in [
            Vec3::new(1.0, 1.0, -2.0),
            Vec3::new(1.0, -1.0, 1.0),
            Vec3::new(-1.0, 3.0, -1.0),
            Vec3::splat(-1.0),
        ] {
            let m = Affine3A::from_scale_rotation_translation(s, r, Vec3::X);
            assert!(Pose::of(&m).matrix().abs_diff_eq(m, 1e-5));
            let p = Pose::signed(&m, s);
            assert!(p.s.abs_diff_eq(s, 1e-5) && p.r.dot(r).abs() > 0.99999);
        }
    }
}
