//! `panggung check`: run the whole scene without a GPU and report what can be computed.

mod space;

use crate::record::{seconds, to_frame};
use crate::scene::{Log, Player, Settings, UNKNOWN_LIMIT};
use panggung_core::glam::{Affine3A, Quat, Vec3};
use panggung_core::{Assets, Camera, Dom, Draw, FrameScene, Id, Result, Value};
use serde_json::{Value as Json, json};
use space::{Floor, View};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

/// Expensive checks are done this many times per scene second.
const LOOKS_PER_SECOND: u32 = 6;
/// Floor: an Anchored block whose two horizontal sides are at least this wide.
const FLOOR: f32 = 8.0;
/// Problems of one kind that are written out one by one; the rest are counted.
const LISTED: usize = 8;

#[derive(Debug, Clone)]
pub struct Problem {
    pub kind: &'static str,
    pub time: f64,
    pub message: String,
}

#[derive(Debug, Default, Clone, Copy)]
struct Most {
    draws: usize,
    triangles: usize,
    particles: usize,
    lights: usize,
    ui: usize,
}

pub struct Checked {
    pub log: Log,
    pub problems: Vec<Problem>,
    settings: Settings,
    frames: u64,
    /// The scene stopped by itself rather than being cut off by the limit.
    finished: bool,
    parts: usize,
    most: Most,
    sounds: usize,
    cuts: Vec<f64>,
    characters: Vec<(String, f64)>,
}

/// One tracked object: a whole character, or a single part.
struct Subject {
    name: String,
    anchor: Id,
    character: bool,
    first: Vec3,
    place: Affine3A,
    /// Movement (studs) and rotation (degrees) in the previous frame.
    step: (f32, f32),
    pending: Option<(f64, f32, f32, bool)>,
    moved: bool,
    looks: u32,
    seen: u32,
    visible: bool,
}

#[derive(Default)]
struct Watch {
    subjects: BTreeMap<Id, Subject>,
    owners: HashMap<Id, Id>,
    camera: Option<(Vec3, Quat)>,
    camera_step: (f32, f32),
    camera_pending: Option<(f64, f32, f32)>,
    cuts: Vec<f64>,
    problems: Vec<Problem>,
    /// Deepest floor penetration: (object, floor) -> (depth, second).
    sunk: BTreeMap<(Id, Id), (f32, f64)>,
    dark: Span,
    empty: Span,
    inside: BTreeMap<Id, Span>,
    fallen: HashSet<Id>,
    most: Most,
}

/// The time span of a state that lasts or repeats.
#[derive(Default, Clone, Copy)]
struct Span {
    first: f64,
    looks: u32,
}

impl Span {
    fn add(&mut self, time: f64) {
        if self.looks == 0 {
            self.first = time;
        }
        self.looks += 1;
    }

    fn length(self) -> f64 {
        f64::from(self.looks) / f64::from(LOOKS_PER_SECOND)
    }
}

/// `progress` receives (frames done, total frames if known).
pub fn check(
    path: &Path,
    settings: Settings,
    to: Option<f64>,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<Checked> {
    progress(0, None);
    let mut player = Player::open(path, settings)?;
    let mut watch = Watch::default();
    let stride = u64::from((settings.fps / LOOKS_PER_SECOND).max(1));
    let mut frame = 0;
    let finished = loop {
        let known = to.or(player.duration());
        let end = to_frame(known.unwrap_or(UNKNOWN_LIMIT), settings.fps);
        if frame >= end {
            break to.is_none() && player.duration().is_some();
        }
        if !player.advance_frame(frame, 1, |_, _| Ok(()))? {
            break true;
        }
        let time = seconds(frame, settings.fps);
        if frame.is_multiple_of(stride) {
            let scene = player.scene();
            let shared = player.shared.borrow();
            watch.look(&shared.dom, &shared.assets, &scene, settings.size, time);
        }
        watch.follow(&player.shared.borrow().dom, settings, time);
        frame += 1;
        progress(frame, known.map(|_| end));
    };
    if !finished && to.is_none() {
        watch.problems.push(Problem {
            kind: "never-finishes",
            time: UNKNOWN_LIMIT,
            message: format!("The scene never finishes; stopped at second {UNKNOWN_LIMIT}. Set Stage.Duration or call Stage:Finish()"),
        });
    }
    let (parts, sounds) = {
        let shared = player.shared.borrow();
        let dom = &shared.dom;
        let parts = dom
            .iter()
            .filter(|(id, i)| {
                i.props.contains_key("Size")
                    && i.props.contains_key("CFrame")
                    && dom.is_descendant(*id, dom.root())
            })
            .count();
        watch.finish(dom);
        (parts, shared.sounds.len())
    };
    let characters = watch
        .subjects
        .values()
        .filter(|s| s.character && s.looks > 0)
        .map(|s| (s.name.clone(), f64::from(s.seen) / f64::from(s.looks)))
        .collect();
    let mut problems = watch.problems;
    problems.sort_by(|a, b| a.time.total_cmp(&b.time).then(a.message.cmp(&b.message)));
    Ok(Checked {
        log: player.log,
        problems: shorten(problems),
        settings,
        frames: frame,
        finished,
        parts,
        most: watch.most,
        sounds,
        cuts: watch.cuts,
        characters,
    })
}

/// Fifty similar messages are no more useful than eight and a count.
fn shorten(problems: Vec<Problem>) -> Vec<Problem> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    let mut out: Vec<Problem> = vec![];
    for p in problems {
        let n = count.entry(p.kind).or_default();
        *n += 1;
        if *n <= LISTED {
            out.push(p);
        }
    }
    for (kind, n) in count {
        if n > LISTED {
            out.push(Problem {
                kind,
                time: 0.0,
                message: format!("... and {} more \"{kind}\" problems", n - LISTED),
            });
        }
    }
    out
}

fn solid(draw: &Draw) -> bool {
    draw.material.color.w > 0.9
}

/// The character this part belongs to, or the part itself.
fn owner(dom: &Dom, part: Id) -> (Id, bool) {
    let mut at = dom.try_get(part).and_then(|i| i.parent);
    let mut found = None;
    while let Some(id) = at {
        let rigged = ["Humanoid", "AnimationController"]
            .iter()
            .any(|c| dom.child_of_class(id, c).is_some());
        if rigged {
            found = Some(id);
        }
        at = dom.get(id).parent;
    }
    found.map_or((part, false), |id| (id, true))
}

/// The part that stands for the position of a character.
fn anchor(dom: &Dom, model: Id, part: Id) -> Id {
    dom.find_child(model, "HumanoidRootPart")
        .or_else(|| dom.reference(model, "PrimaryPart"))
        .unwrap_or(part)
}

fn at(c: &Affine3A) -> Vec3 {
    c.translation.into()
}

fn turned(a: &Affine3A, b: &Affine3A) -> f32 {
    let q = |m: &Affine3A| Quat::from_mat3a(&m.matrix3).normalize();
    let angle = q(a).angle_between(q(b)).to_degrees();
    if angle.is_finite() { angle } else { 0.0 }
}

/// A one-frame jump much larger than the motion before and after it.
fn spike(now: f32, before: f32, after: f32, least: f32) -> bool {
    now > least && now > 6.0 * before.max(after)
}

impl Watch {
    fn look(
        &mut self,
        dom: &Dom,
        assets: &Assets,
        scene: &FrameScene,
        size: (u32, u32),
        time: f64,
    ) {
        let view = View::new(&scene.camera, size);
        let triangles = |d: &Draw| {
            assets
                .meshes
                .get(&d.mesh)
                .map_or(0, |m| m.indices.len() / 3)
        };
        let now = Most {
            draws: scene.draws.len(),
            triangles: scene.draws.iter().map(triangles).sum(),
            particles: scene.sprites.iter().map(|s| s.sprites.len()).sum(),
            lights: scene.lights.len(),
            ui: scene.ui.len(),
        };
        self.most = Most {
            draws: self.most.draws.max(now.draws),
            triangles: self.most.triangles.max(now.triangles),
            particles: self.most.particles.max(now.particles),
            lights: self.most.lights.max(now.lights),
            ui: self.most.ui.max(now.ui),
        };

        let (mut on_screen, mut any) = (HashSet::new(), false);
        let mut present = HashSet::new();
        for draw in &scene.draws {
            let Some(id) = draw.id else { continue };
            let key = self.subject(dom, id, time);
            present.insert(key);
            let seen = space::ball(draw, assets).is_some_and(|(c, r)| view.sees(c, r));
            if seen {
                any = true;
                on_screen.insert(key);
            }
        }
        for (id, s) in &mut self.subjects {
            s.looks += u32::from(present.contains(id));
            s.visible = on_screen.contains(id);
            s.seen += u32::from(s.visible);
        }
        let effects = !scene.ui.is_empty()
            || !scene.ribbons.is_empty()
            || scene
                .sprites
                .iter()
                .flat_map(|b| &b.sprites)
                .any(|s| view.sees(s.position, s.size.max_element()));
        if !any && !effects {
            self.empty.add(time);
        }

        let e = &scene.environment;
        let glows = |d: &Draw| d.material.unlit || d.material.emissive.max_element() > 0.05;
        if any
            && e.sun_color.max_element() < 0.05
            && e.ambient.max_element() < 0.02
            && scene.lights.is_empty()
            && !scene.draws.iter().any(glows)
        {
            self.dark.add(time);
        }

        for draw in scene.draws.iter().filter(|d| solid(d)) {
            if let (Some(id), Some(mesh)) = (draw.id, assets.meshes.get(&draw.mesh))
                && space::contains(draw, mesh, scene.camera.position)
            {
                self.inside.entry(id).or_default().add(time);
            }
        }
        self.floors(dom, assets, scene, time);
    }

    fn floors(&mut self, dom: &Dom, assets: &Assets, scene: &FrameScene, time: f64) {
        let floors: Vec<(Id, Floor)> = scene
            .draws
            .iter()
            .filter(|d| solid(d) && &*d.mesh == "shape:Block")
            .filter_map(|d| {
                let id = d.id?;
                let fixed = dom.bool(id, "Anchored", false) && dom.bool(id, "CanCollide", true);
                let still = !self.subjects.get(&self.owners[&id])?.moved;
                (fixed && still).then(|| Some((id, Floor::of(&d.transform, FLOOR)?)))?
            })
            .collect();
        if floors.is_empty() {
            return;
        }
        let mut bodies: BTreeMap<Id, Vec<&Draw>> = BTreeMap::new();
        for draw in scene.draws.iter().filter(|d| solid(d)) {
            let Some(key) = draw.id.map(|id| self.owners[&id]) else {
                continue;
            };
            if self
                .subjects
                .get(&key)
                .is_some_and(|s| s.character || s.moved)
            {
                bodies.entry(key).or_default().push(draw);
            }
        }
        for (key, draws) in bodies {
            let points: Vec<Vec3> = draws
                .iter()
                .filter_map(|d| Some(space::points(d, assets.meshes.get(&d.mesh)?)))
                .flatten()
                .collect();
            let high = points.iter().map(|p| p.y).fold(f32::MIN, f32::max);
            let low = points.iter().map(|p| p.y).fold(f32::MAX, f32::min);
            let allowed = ((high - low) * 0.05).max(0.15);
            for (floor_id, floor) in &floors {
                if high <= floor.top || low >= floor.top - allowed || *floor_id == key {
                    continue;
                }
                let depth = points
                    .iter()
                    .filter(|p| p.y < floor.top && floor.covers(**p))
                    .map(|p| floor.top - p.y)
                    .fold(0.0, f32::max);
                if depth > allowed {
                    let worst = self.sunk.entry((key, *floor_id)).or_insert((0.0, time));
                    if depth > worst.0 {
                        *worst = (depth, time);
                    }
                }
            }
        }
    }

    /// The object this part belongs to; registered when first seen.
    fn subject(&mut self, dom: &Dom, part: Id, time: f64) -> Id {
        if let Some(key) = self.owners.get(&part) {
            return *key;
        }
        let (key, character) = owner(dom, part);
        self.owners.insert(part, key);
        self.subjects.entry(key).or_insert_with(|| {
            let anchor = if character {
                anchor(dom, key, part)
            } else {
                part
            };
            let place = dom.cframe(anchor, "CFrame");
            if !place.is_finite() {
                self.problems.push(Problem {
                    kind: "invalid-number",
                    time,
                    message: format!(
                        "The CFrame of {} contains NaN or infinity",
                        dom.full_name(anchor)
                    ),
                });
            }
            Subject {
                name: dom.full_name(key),
                anchor,
                character,
                first: at(&place),
                place,
                step: (f32::INFINITY, f32::INFINITY),
                pending: None,
                moved: false,
                looks: 0,
                seen: 0,
                visible: false,
            }
        });
        key
    }

    /// Every frame: look for jumping motion and camera cuts.
    fn follow(&mut self, dom: &Dom, settings: Settings, time: f64) {
        let camera = camera(dom);
        let place = (camera.position, camera.rotation);
        let mut cut_before = false;
        let before = time - 1.0 / f64::from(settings.fps);
        if let Some(old) = self.camera.replace(place) {
            let step = (
                old.0.distance(place.0),
                old.1.angle_between(place.1).to_degrees(),
            );
            // A frame is examined once the next frame is known.
            if let Some((when, moved, turned)) = self.camera_pending.take() {
                cut_before = spike(moved, self.camera_step.0, step.0, 3.0)
                    || spike(turned, self.camera_step.1, step.1, 15.0);
                if cut_before {
                    self.cuts.push(when);
                }
                self.camera_step = (moved, turned);
            }
            self.camera_pending = Some((time, step.0, step.1));
        }
        let view = View::new(&camera, settings.size);
        for s in self.subjects.values_mut() {
            let Some(part) = dom.try_get(s.anchor) else {
                continue;
            };
            let Some(Value::CFrame(now)) = part.props.get("CFrame") else {
                continue;
            };
            if !now.is_finite() {
                if s.place.is_finite() {
                    self.problems.push(Problem {
                        kind: "invalid-number",
                        time,
                        message: format!("The CFrame of {} becomes NaN or infinity", s.name),
                    });
                }
                s.place = *now;
                continue;
            }
            let step = (at(now).distance(at(&s.place)), turned(now, &s.place));
            s.moved |= step.0 > 1e-3;
            let shown = s.visible && view.sees(at(now), 1.0);
            if let Some((when, moved, turned, was_shown)) = s.pending.take() {
                let jumped = spike(moved, s.step.0, step.0, 1.5);
                // Small objects that get hit can indeed spin fast for a moment.
                let loose = !s.character && !dom.bool(s.anchor, "Anchored", false);
                let spun = !loose && spike(turned, s.step.1, step.1, 45.0);
                if (jumped || spun) && was_shown && shown && !cut_before {
                    let what = if jumped {
                        format!("moves {moved:.1} studs")
                    } else {
                        format!("turns {turned:.0} degrees")
                    };
                    self.problems.push(Problem {
                        kind: "jump",
                        time: when,
                        message: format!(
                            "{} {what} within one frame in front of the camera (frame at second {before:.2})",
                            s.name
                        ),
                    });
                }
                s.step = (moved, turned);
            }
            s.pending = Some((time, step.0, step.1, shown));
            s.place = *now;
            if at(now).y < -100.0 && s.first.y > -50.0 && self.fallen.insert(s.anchor) {
                self.problems.push(Problem {
                    kind: "falling",
                    time,
                    message: format!(
                        "{} falls below the world. Set Anchored = true, or put a floor under it",
                        s.name
                    ),
                });
            }
        }
    }

    fn finish(&mut self, dom: &Dom) {
        let name = |id: Id| {
            dom.try_get(id)
                .map_or("(already removed)".into(), |_| dom.full_name(id))
        };
        for ((body, floor), (depth, time)) in &self.sunk {
            let body = &self.subjects[body].name;
            self.problems.push(Problem {
                kind: "through-floor",
                time: *time,
                message: format!("{body} sinks {depth:.2} studs into {}", name(*floor)),
            });
        }
        for (id, span) in &self.inside {
            self.problems.push(Problem {
                kind: "camera-inside-object",
                time: span.first,
                message: format!(
                    "The camera is inside {} for about {:.1} seconds",
                    name(*id),
                    span.length()
                ),
            });
        }
        if self.dark.looks > 0 {
            self.problems.push(Problem {
                kind: "dark",
                time: self.dark.first,
                message: format!("There is no light at all for about {:.1} seconds. Add a PointLight/SpotLight, or raise Lighting.Ambient, Brightness, or ClockTime", self.dark.length()),
            });
        }
        if self.empty.looks > 0 {
            self.problems.push(Problem {
                kind: "empty-screen",
                time: self.empty.first,
                message: format!(
                    "There is nothing in front of the camera for about {:.1} seconds",
                    self.empty.length()
                ),
            });
        }
        for s in self.subjects.values() {
            // Moving objects are meant to be seen; still objects off screen are normal.
            if (s.character || s.moved) && s.looks > 1 && s.seen == 0 {
                self.problems.push(Problem {
                    kind: "off-screen",
                    time: 0.0,
                    message: format!("{} never appears on screen", s.name),
                });
            }
        }
    }
}

fn camera(dom: &Dom) -> Camera {
    let mut out = Camera::default();
    let id = dom
        .child_of_class(dom.root(), "Workspace")
        .and_then(|w| dom.reference(w, "CurrentCamera"));
    if let Some(id) = id {
        let place = dom.cframe(id, "CFrame");
        if place.is_finite() {
            out.position = at(&place);
            out.rotation = Quat::from_mat3a(&place.matrix3).normalize();
        }
        out.fov = dom
            .number(id, "FieldOfView", 70.0)
            .clamp(1.0, 120.0)
            .to_radians();
    }
    out
}

impl Checked {
    pub fn ok(&self) -> bool {
        self.log.errors.is_empty()
    }

    pub fn json(&self) -> Json {
        let Most {
            draws,
            triangles,
            particles,
            lights,
            ui,
        } = self.most;
        json!({
            "ok": self.ok(),
            "duration": seconds(self.frames, self.settings.fps),
            "finished": self.finished,
            "fps": self.settings.fps,
            "size": [self.settings.size.0, self.settings.size.1],
            "frames": self.frames,
            "parts": self.parts,
            "max": { "draws": draws, "triangles": triangles, "particles": particles, "lights": lights, "ui": ui },
            "sounds": self.sounds,
            "camera_cuts": self.cuts.iter().map(|t| round(*t)).collect::<Vec<_>>(),
            "characters": self.characters.iter().map(|(name, seen)| json!({ "name": name, "on_screen": round(*seen) })).collect::<Vec<_>>(),
            "errors": self.log.errors.iter().map(|e| json!({ "time": round(e.time), "message": e.message })).collect::<Vec<_>>(),
            "problems": self.problems.iter().map(|p| json!({ "kind": p.kind, "time": round(p.time), "message": p.message })).collect::<Vec<_>>(),
            "warnings": self.log.warnings,
            "output": self.log.output,
        })
    }

    pub fn text(&self) -> String {
        let mut out = String::new();
        let m = self.most;
        let _ = writeln!(
            out,
            "Duration {:.2} seconds ({} frames, {} fps){}",
            seconds(self.frames, self.settings.fps),
            self.frames,
            self.settings.fps,
            if self.finished {
                ""
            } else {
                ", not finished when it was stopped"
            }
        );
        let _ = writeln!(
            out,
            "Parts {}, most in a single frame: {} draws, {} triangles, {} particles, {} lights, {} GUI elements. Sounds {}",
            self.parts, m.draws, m.triangles, m.particles, m.lights, m.ui, self.sounds
        );
        if !self.cuts.is_empty() {
            let cuts: Vec<_> = self.cuts.iter().map(|t| format!("{t:.2}")).collect();
            let _ = writeln!(out, "Camera cuts at second {}", cuts.join(", "));
        }
        for (name, seen) in &self.characters {
            let _ = writeln!(
                out,
                "Character {name} is visible {:.0}% of the time",
                seen * 100.0
            );
        }
        let mut list = |title: &str, lines: Vec<String>| {
            if !lines.is_empty() {
                let _ = writeln!(out, "\n{title}");
                for line in lines {
                    let _ = writeln!(out, "  {line}");
                }
            }
        };
        let errors = self.log.errors.iter();
        list(
            "Script errors:",
            errors
                .map(|e| format!("[{:.2}s] {}", e.time, e.message))
                .collect(),
        );
        let problems = self.problems.iter();
        list(
            "Problems:",
            problems
                .map(|p| format!("[{:.2}s] {}: {}", p.time, p.kind, p.message))
                .collect(),
        );
        list("Warnings:", self.log.warnings.clone());
        list("Script output:", self.log.output.clone());
        if self.ok() && self.problems.is_empty() && self.log.warnings.is_empty() {
            out.push_str("\nNo problems found. Look at the result with panggung shot\n");
        }
        out
    }
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

#[cfg(test)]
mod tests;
