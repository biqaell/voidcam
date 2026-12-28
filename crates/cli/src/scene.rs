//! Plays one scene: script, simulation, and GUI advance together. Does not touch the GPU.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use voidcam_core::{Assets, Dom, Error, FrameScene, Result};
use voidcam_gui::Gui;
use voidcam_script::{Options, Runtime, Shared};
use voidcam_sim::Simulator;

/// The part of a frame during which the "shutter" is open for motion blur; 0.5 = a 180 degree
/// shutter, as in film.
const SHUTTER: f64 = 0.5;
/// Without `Stage.Duration` and `--to`, the scene is stopped here.
pub const UNKNOWN_LIMIT: f64 = 60.0;
/// Distinct messages kept per kind; an error that mentions a changing number can be new in every
/// frame.
const MAX_NOTES: usize = 1_000;
const MARK: &str = "[warning] ";

#[derive(Debug, Clone, Copy)]
pub struct Settings {
    pub fps: u32,
    pub size: (u32, u32),
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            fps: 30,
            size: (1280, 720),
        }
    }
}

/// A script error with the second it first appeared.
#[derive(Debug, Clone)]
pub struct Fault {
    pub time: f64,
    pub message: String,
}

/// Everything the user needs to know; identical messages are recorded only once.
#[derive(Default)]
pub struct Log {
    pub output: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<Fault>,
    seen: HashSet<String>,
}

impl Log {
    pub fn warn(&mut self, message: String) {
        if self.warnings.len() < MAX_NOTES && self.seen.insert(message.clone()) {
            self.warnings.push(message);
        }
    }

    fn error(&mut self, time: f64, text: &Error) {
        for line in text.0.lines() {
            if self.errors.len() < MAX_NOTES && self.seen.insert(line.into()) {
                self.errors.push(Fault {
                    time,
                    message: line.into(),
                });
            }
        }
    }
}

pub struct Player {
    pub shared: Rc<RefCell<Shared>>,
    pub settings: Settings,
    pub log: Log,
    runtime: Runtime,
    sim: Simulator,
    gui: Gui,
    time: Option<f64>,
}

impl Player {
    /// Load the scene and run its script up to the first pause. Script errors go to `log`, not
    /// `Err`.
    pub fn open(path: &Path, settings: Settings) -> Result<Self> {
        let path = std::path::absolute(path)
            .map_err(|e| Error::new(format!("Invalid path {}: {e}", path.display())))?;
        let folder = path.parent().unwrap_or(&path).to_path_buf();
        let extension = extension(&path);
        let mut log = Log::default();
        let mut shared = Shared {
            dom: Dom::default(),
            assets: Assets::default(),
            sounds: vec![],
            folder: folder.clone(),
        };
        add_shapes(&mut shared.assets);
        let source = match extension.as_str() {
            "luau" | "lua" => Some(read_source(&path)?),
            "rbxlx" | "rbxl" => {
                let loaded = voidcam_io::load(&path, &mut shared.dom, &mut shared.assets)?;
                loaded.warnings.into_iter().for_each(|w| log.warn(w));
                let workspace = shared.dom.service("Workspace");
                for root in loaded.roots {
                    shared.dom.set_parent(root, Some(workspace))?;
                }
                None
            }
            _ => {
                return Err(Error::new(format!(
                    "{} is not a scene. A scene is a .luau, .rbxlx, or .rbxl file; load models and GLB files from a script with Stage:Import",
                    path.display()
                )));
            }
        };
        let shared = Rc::new(RefCell::new(shared));
        let mut gui = Gui::new();
        gui.set_folder(folder);
        let options = Options {
            fps: settings.fps,
            size: settings.size,
        };
        let mut player = Self {
            runtime: Runtime::new(shared.clone(), options)?,
            shared,
            settings,
            log,
            sim: Simulator::new(),
            gui,
            time: None,
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let ran = match source {
            Some(source) => player.runtime.run(&name, &source),
            None => player.runtime.run_dom_scripts(),
        };
        player.collect(0.0, ran.err());
        Ok(player)
    }

    /// `Stage.Duration`, if the script set it.
    pub fn duration(&self) -> Option<f64> {
        self.runtime.duration()
    }

    /// `Stage.MotionBlur`, if the script set it.
    pub fn motion_blur(&self) -> Option<u32> {
        self.runtime.motion_blur()
    }

    /// Advance to second `time`. `false` = the scene has finished and this frame need not be drawn.
    pub fn advance(&mut self, time: f64) -> bool {
        let passed = self.time.map_or(0.0, |t| time - t);
        let dt = if self.time.is_some() {
            passed
        } else {
            1.0 / f64::from(self.settings.fps)
        };
        self.time = Some(time);
        let stepped = self.runtime.step(time, dt);
        let more = !matches!(stepped, Ok(false));
        if more {
            let shared = &mut *self.shared.borrow_mut();
            self.sim.step(&mut shared.dom, &shared.assets, time, passed);
        }
        self.collect(time, stepped.err());
        more
    }

    /// Advance one video frame; `each` is called at every point in time that contributes to its
    /// image.
    pub fn advance_frame(
        &mut self,
        frame: u64,
        blur: u32,
        mut each: impl FnMut(&mut Self, f32) -> Result<()>,
    ) -> Result<bool> {
        let times = sample_times(frame, self.settings.fps, blur);
        for time in &times {
            crate::cancel::check()?;
            if !self.advance(*time) {
                return Ok(false);
            }
            each(self, 1.0 / times.len() as f32)?;
        }
        Ok(true)
    }

    /// The current state as data to draw; must be used before the next `scene`.
    pub fn scene(&mut self) -> FrameScene {
        let scene = {
            let shared = &mut *self.shared.borrow_mut();
            let mut scene = self.sim.extract(&shared.dom, &mut shared.assets);
            scene.ui = self
                .gui
                .layout(&shared.dom, &mut shared.assets, self.settings.size);
            scene
        };
        self.collect(self.time.unwrap_or(0.0), None);
        scene
    }

    fn collect(&mut self, time: f64, error: Option<Error>) {
        for line in self.runtime.take_output() {
            match line.strip_prefix(MARK) {
                Some(text) => self.log.warn(text.into()),
                None => self.log.output.push(line),
            }
        }
        for warning in self.sim.warnings().into_iter().chain(self.gui.warnings()) {
            self.log.warn(warning);
        }
        if let Some(e) = error {
            self.log.error(time, &e);
        }
    }
}

/// The seconds drawn for one frame. The last is always exactly `frame / fps`.
pub fn sample_times(frame: u64, fps: u32, blur: u32) -> Vec<f64> {
    if frame == 0 {
        return vec![0.0];
    }
    let blur = blur.max(1);
    (0..blur)
        .rev()
        .map(|k| (frame as f64 - SHUTTER * f64::from(k) / f64::from(blur)) / f64::from(fps))
        .collect()
}

pub fn add_shapes(assets: &mut Assets) {
    for name in voidcam_model::shape_names() {
        if let Some(mesh) = voidcam_model::shape(name) {
            assets
                .meshes
                .insert(format!("shape:{name}").into(), mesh.into());
        }
    }
}

pub fn extension(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn read_source(path: &PathBuf) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|e| {
        Error::new(if e.kind() == std::io::ErrorKind::NotFound {
            format!("File {} not found", path.display())
        } else {
            format!("File {} could not be read: {e}", path.display())
        })
    })?;
    let text = String::from_utf8(bytes)
        .map_err(|_| Error::new(format!("{} is not UTF-8 text", path.display())))?;
    Ok(text.trim_start_matches('\u{feff}').into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Temp, play};

    #[test]
    fn blur_samples_end_on_the_frame() {
        assert_eq!(sample_times(0, 30, 8), [0.0]);
        assert_eq!(sample_times(30, 30, 1), [1.0]);
        let t = sample_times(1, 10, 4);
        assert_eq!((t.len(), t[3]), (4, 0.1));
        assert!(t[0] > 0.05 && t.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn plays_script_physics_and_gui_together() {
        let (_temp, mut p) = play(
            r#"
            Stage.Duration = 1
            local ball = Instance.new("Part")
            ball.Name, ball.Shape = "Ball", Enum.PartType.Ball
            ball.Position = Vector3.new(0, 50, 0)
            ball.Parent = workspace
            local gui = Instance.new("ScreenGui")
            local frame = Instance.new("Frame", gui)
            frame.Size = UDim2.fromScale(1, 1)
            gui.Parent = game:GetService("StarterGui")
            print("halo") warn("awas") warn("awas")
            game:GetService("RunService").Heartbeat:Connect(function() error("broken") end)
            "#,
        );
        let mut frames = 0;
        while p.advance_frame(frames, 2, |_, _| Ok(())).unwrap() {
            frames += 1;
        }
        // The last frame ends exactly at Duration and is not drawn.
        assert_eq!((frames, p.duration()), (30, Some(1.0)));
        let scene = p.scene();
        assert_eq!((scene.draws.len(), scene.ui.is_empty()), (1, false));
        assert!(scene.draws[0].transform.w_axis.y < 45.0);
        assert_eq!(&*scene.draws[0].mesh, "shape:Ball");
        assert_eq!((p.log.output.len(), p.log.warnings.len()), (1, 1));
        assert_eq!(p.log.errors.len(), 1, "the same error is recorded once");
        assert!(p.log.errors[0].message.contains("main.luau:12: broken"));
    }

    #[test]
    fn place_files_run_their_own_scripts() {
        let temp = Temp::new();
        let mut dom = Dom::default();
        let workspace = dom.service("Workspace");
        let script = dom.create("Script");
        dom.set(
            script,
            "Source",
            voidcam_core::Value::String(
                "Instance.new('Part', workspace) Stage.Duration = 0.1".into(),
            ),
        );
        dom.set_parent(script, Some(workspace)).unwrap();
        let path = temp.0.join("tempat.rbxlx");
        voidcam_io::save(&path, &dom, &[dom.root()]).unwrap();
        let mut p = Player::open(&path, Settings::default()).unwrap();
        assert!(p.log.errors.is_empty() && p.advance(0.0));
        assert_eq!(p.scene().draws.len(), 1);
        assert!(Player::open(&temp.0.join("x.glb"), Settings::default()).is_err());
        assert!(Player::open(&temp.0.join("missing.luau"), Settings::default()).is_err());
    }
}
