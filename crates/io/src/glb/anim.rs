//! glTF animations -> `Clip` and `Animation` instances.

use super::scene::{Nodes, rename, solid};
use super::{MAX_COUNT, Source, rotation};
use crate::Warnings;
use gltf::animation::{Interpolation, Property};
use panggung_core::glam::Vec4;
use panggung_core::{AssetKey, Assets, Channel, Clip, ClipTrack, Dom, Error, Id, Result, Value};
use std::collections::{BTreeSet, HashSet};

/// Sampling density of CUBICSPLINE curves.
const SAMPLES_PER_SECOND: f32 = 60.0;

pub fn clips(
    source: &Source,
    nodes: &Nodes,
    model: Id,
    dom: &mut Dom,
    assets: &mut Assets,
    warn: &mut Warnings,
) -> Result<()> {
    let mut controller = None;
    let mut names: HashSet<String> = HashSet::from(["Animator".into()]);
    for a in source.doc.animations() {
        let clip = clip(source, nodes, &a, warn)
            .map_err(|e| Error::new(format!("animation {}: {e}", a.index())))?;
        let base = match a.name().map(str::trim) {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => format!("Animasi{}", a.index() + 1),
        };
        if clip.tracks.is_empty() {
            warn.once(&format!("clip{}", a.index()), || {
                format!("Animation \"{base}\" does not move any node and is skipped")
            });
            continue;
        }
        let key: AssetKey = format!("{}#anim{}", source.key, a.index()).into();
        assets
            .clips
            .entry(key.clone())
            .or_insert_with(|| clip.into());
        let parent = match controller {
            Some(c) => c,
            None => {
                let c = dom.create("AnimationController");
                let animator = dom.create("Animator");
                dom.set_parent(animator, Some(c))?;
                dom.set_parent(c, Some(model))?;
                *controller.insert(c)
            }
        };
        let mut name = base.clone();
        let mut count = 1;
        while !names.insert(name.clone()) {
            count += 1;
            name = format!("{base}_{count}");
        }
        let animation = dom.create("Animation");
        rename(dom, animation, &name);
        dom.set(animation, "AnimationId", Value::String(key.to_string()));
        dom.set_parent(animation, Some(parent))?;
    }
    Ok(())
}

fn clip(
    source: &Source,
    nodes: &Nodes,
    animation: &gltf::Animation,
    warn: &mut Warnings,
) -> Result<Clip> {
    let mut clip = Clip::default();
    let mut moved: BTreeSet<usize> = BTreeSet::new();
    let mut have: HashSet<(usize, u8)> = HashSet::new();
    for c in animation.channels() {
        let index = c.target().node().index();
        let Some(node) = &nodes.list[index] else {
            continue;
        };
        let (channel, dims) = match c.target().property() {
            Property::Translation => (Channel::Translation, 3),
            Property::Rotation => (Channel::Rotation, 4),
            Property::Scale => (Channel::Scale, 3),
            Property::MorphTargetWeights => {
                warn.once("morph-animation", || {
                    "Morph target (shape key) animations are not supported yet and are skipped"
                        .into()
                });
                continue;
            }
        };
        let s = c.sampler();
        let times = source.read(&s.input(), &[1])?;
        let flat = source.read(&s.output(), &[dims])?;
        let sorted = times.windows(2).all(|t| t[0] <= t[1]);
        if !sorted
            || times.iter().chain(&flat).any(|v| !v.is_finite())
            || times.first() < Some(&0.0)
        {
            return Err(Error::new("invalid key time or value"));
        }
        let values: Vec<Vec4> = flat
            .chunks_exact(dims)
            .map(|v| Vec4::new(v[0], v[1], v[2], v.get(3).copied().unwrap_or(0.0)))
            .collect();
        let cubic = s.interpolation() == Interpolation::CubicSpline;
        if values.len() != times.len() * if cubic { 3 } else { 1 } {
            return Err(Error::new(
                "the number of values does not match the number of times",
            ));
        }
        let (times, mut values) = if cubic {
            spline(&times, &values)?
        } else {
            (times, values)
        };
        for v in &mut values {
            *v = match channel {
                Channel::Translation => source.point(v.truncate()).extend(0.0),
                Channel::Rotation => rotation(*v).into(),
                Channel::Scale => solid(v.truncate()).extend(0.0),
            };
        }
        clip.duration = clip.duration.max(times.last().copied().unwrap_or(0.0));
        moved.insert(index);
        have.insert((index, channel as u8));
        clip.tracks.push(ClipTrack {
            target: node.name.clone(),
            channel,
            times,
            values,
            step: s.interpolation() == Interpolation::Step,
        });
    }
    // The sign of a scale cannot be read back from a Bone's CFrame, so the rest pose of a mirrored
    // node is written in full, from the file's original numbers: its clip channels use the same
    // split of rotation and scale.
    for node in source.doc.nodes().filter(|n| moved.contains(&n.index())) {
        let index = node.index();
        let (place, turn, scale) = node.transform().decomposed();
        let Some(node) = nodes.list[index]
            .as_ref()
            .filter(|_| scale.iter().any(|s| *s < 0.0))
        else {
            continue;
        };
        for (channel, value) in [
            (Channel::Translation, source.point(place.into()).extend(0.0)),
            (Channel::Rotation, rotation(turn.into()).into()),
            (Channel::Scale, solid(scale.into()).extend(0.0)),
        ] {
            if !have.contains(&(index, channel as u8)) {
                clip.tracks.push(ClipTrack {
                    target: node.name.clone(),
                    channel,
                    times: vec![0.0],
                    values: vec![value],
                    step: true,
                });
            }
        }
    }
    Ok(clip)
}

/// Sample a glTF Hermite curve; each key holds (in tangent, value, out tangent).
fn spline(times: &[f32], keys: &[Vec4]) -> Result<(Vec<f32>, Vec<Vec4>)> {
    let (mut at, mut out) = (vec![], vec![]);
    for (k, t) in times.windows(2).enumerate() {
        let span = t[1] - t[0];
        let steps = (span * SAMPLES_PER_SECOND).ceil().max(1.0) as usize;
        if out.len().saturating_add(steps) > MAX_COUNT / 20 {
            return Err(Error::new("animation too long"));
        }
        let (a, leave) = (keys[k * 3 + 1], keys[k * 3 + 2] * span);
        let (arrive, b) = (keys[k * 3 + 3] * span, keys[k * 3 + 4]);
        for i in 0..steps {
            let s = i as f32 / steps as f32;
            let (s2, s3) = (s * s, s * s * s);
            at.push(t[0] + span * s);
            out.push(
                a * (2.0 * s3 - 3.0 * s2 + 1.0)
                    + leave * (s3 - 2.0 * s2 + s)
                    + b * (3.0 * s2 - 2.0 * s3)
                    + arrive * (s3 - s2),
            );
        }
    }
    if let (Some(t), [.., value, _]) = (times.last(), keys) {
        at.push(*t);
        out.push(*value);
    }
    Ok((at, out))
}
