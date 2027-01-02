//! Motion and scene extraction: joints, clips, IK, physics, particles, ribbons, then `FrameScene`.

mod anim;
mod emitter;
mod extract;
mod ik;
mod joints;
mod look;
mod physics;
mod ribbon;
mod skin;
mod space;
pub use skin::{Skinning, skin_position};
#[cfg(test)]
mod tests;

use voidcam_core::{Assets, Dom, FrameScene, Value};

/// Holds all state between frames. One `Simulator` for one `Dom`.
#[derive(Default)]
pub struct Simulator {
    overrides: anim::Overrides,
    joints: joints::Joints,
    ik: ik::Ik,
    physics: physics::Physics,
    emitters: emitter::Emitters,
    ribbons: ribbon::Ribbons,
    extractor: extract::Extractor,
    warnings: space::Warnings,
    started: bool,
}

impl Simulator {
    pub fn new() -> Self {
        Self::default()
    }

    /// Advance the scene by `dt` seconds. Called after the scripts, once for every point in time
    /// that is drawn. `_time` is not used: all state advances by `dt`, so the result is the same
    /// wherever it starts.
    pub fn step(&mut self, dom: &mut Dom, assets: &Assets, _time: f64, dt: f64) {
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let warn = &mut self.warnings;
        self.overrides.restore(dom);
        let scan = space::scan(dom, warn);
        anim::play(dom, assets, &scan.tracks, &mut self.overrides, warn);
        let mut tree = self.joints.tree(dom, &scan, warn);
        if !scan.ik.is_empty() {
            // The first frame reaches the target immediately; smoothing is only for later motion.
            let ease = if self.started {
                dt as f32
            } else {
                f32::INFINITY
            };
            self.ik
                .step(dom, &mut tree, &scan.ik, &mut self.overrides, ease, warn);
        }
        let speeds = self.physics.step(dom, &mut tree, dt, warn);
        physics::write(dom, speeds);
        for (id, place) in self.joints.finish(dom, &tree) {
            dom.set(id, "CFrame", Value::CFrame(place));
        }
        self.physics.remember(dom);
        self.emitters.step(dom, &scan.emitters, dt, warn);
        self.ribbons.step(dom, &scan.trails, &scan.beams, dt as f32);
        self.started = true;
    }

    /// Take a snapshot of the current state; `ui` is left empty.
    pub fn extract(&mut self, dom: &Dom, assets: &mut Assets) -> FrameScene {
        self.extractor.run(
            dom,
            assets,
            &self.emitters,
            &self.ribbons,
            &mut self.warnings,
        )
    }

    /// New warnings since the last call; each message appears only once.
    pub fn warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings.fresh)
    }
}
