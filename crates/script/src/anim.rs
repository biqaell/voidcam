//! Tween and AnimationTrack: both are driven by virtual time through `State::set_value`.

use crate::ease::{ease, lerp};
use crate::instance::{I, Member};
use crate::meta::{self, Kind, Prop};
use crate::types::{TweenInfo, enum_item, from_lua_as};
use crate::virtuals::Group;
use crate::{State, fail, state};
use mlua::{IntoLua, IntoLuaMulti, Lua, MultiValue, Table};
use panggung_core::glam::{Quat, Vec4};
use panggung_core::{Channel, Clip, ClipTrack, EnumItem, Id, Value};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

struct Goal {
    prop: Rc<Prop>,
    group: Group,
    start: Option<Value>,
    end: Value,
}

struct Tween {
    target: Id,
    info: TweenInfo,
    goals: Vec<Goal>,
    playing: bool,
    /// The time of Play; while paused it holds how long it has already run.
    clock: f64,
    paused: bool,
}

struct Track {
    /// What the script sees. `IsPlaying` in `Dom` stays true until the fade-out is over.
    playing: bool,
    fade: f64,
    /// Markers at the starting second have been checked.
    begun: bool,
}

/// Time markers in a clip: (second, name, value).
pub type Marker = (f64, String, String);

#[derive(Default)]
pub struct Motion {
    tweens: BTreeMap<Id, Tween>,
    tracks: BTreeMap<Id, Track>,
    pub markers: BTreeMap<String, Vec<Marker>>,
    /// The clip's own Loop and Priority from the KeyframeSequence.
    looks: BTreeMap<String, (bool, EnumItem)>,
    clips: u32,
}

fn playback(name: &str) -> EnumItem {
    meta::enum_by_name("PlaybackState", name).expect("PlaybackState is in the database")
}

pub fn tween_info(lua: &Lua, id: Id) -> mlua::Result<mlua::Value> {
    let info = state(lua)
        .motion
        .borrow()
        .tweens
        .get(&id)
        .map(|t| t.info.clone());
    info.into_lua(lua)
}

fn create_tween(lua: &Lua, (target, info, goals): (I, TweenInfo, Table)) -> mlua::Result<I> {
    let st = state(lua);
    let class = st.class_of(target.0)?;
    let mut list = vec![];
    for pair in goals.pairs::<String, mlua::Value>() {
        let (name, v) = pair?;
        let (prop, group) = match st.member(&class, &name)? {
            Some(Member::Prop(p, g)) if !p.read_only => (p, g),
            _ => {
                let near = meta::suggest(&name, meta::prop_names(&class).into_iter());
                return Err(fail(format!(
                    "TweenService:Create: {class} has no changeable property '{name}'{near}"
                )));
            }
        };
        let end = from_lua_as(&v, prop.kind, lua).map_err(|e| {
            fail(format!(
                "TweenService:Create: {class}.{name}: {}",
                crate::errors::message(&e)
            ))
        })?;
        let now = st.value(target.0, &prop, group)?;
        // A value that was never set (an additional property) starts from the zero of the same
        // type.
        if now != Value::Nil && lerp(&now, &end, 0.5).is_none() {
            return Err(fail(format!(
                "TweenService:Create: {class}.{name} cannot be animated with a tween"
            )));
        }
        list.push(Goal {
            prop,
            group,
            start: None,
            end,
        });
    }
    // The order of table contents is not guaranteed; a fixed order keeps the result the same.
    list.sort_by_key(|g| g.prop.name);
    st.count_new(1)?;
    let id = {
        let dom = &mut st.shared.borrow_mut().dom;
        let id = dom.create("Tween");
        dom.set(id, "Instance", Value::Ref(Some(target.0)));
        dom.set(id, "PlaybackState", Value::Enum(playback("Begin")));
        id
    };
    let tween = Tween {
        target: target.0,
        info,
        goals: list,
        playing: false,
        clock: 0.0,
        paused: false,
    };
    st.motion.borrow_mut().tweens.insert(id, tween);
    Ok(I(id))
}

impl State {
    fn set_playback(&self, id: Id, name: &str) {
        self.shared
            .borrow_mut()
            .dom
            .set(id, "PlaybackState", Value::Enum(playback(name)));
    }

    fn end_tween(&self, lua: &Lua, id: Id, name: &str) -> mlua::Result<()> {
        if let Some(t) = self.motion.borrow_mut().tweens.get_mut(&id) {
            (t.playing, t.paused) = (false, false);
            t.goals.iter_mut().for_each(|g| g.start = None);
        }
        self.set_playback(id, name);
        self.fire(id, "Completed", || {
            enum_item(lua, &playback(name))?.into_lua_multi(lua)
        })?;
        self.trash.borrow_mut().push(id);
        Ok(())
    }

    fn play_tween(&self, lua: &Lua, id: Id) -> mlua::Result<()> {
        let now = self.time.get();
        let rivals: Vec<Id> = {
            let mut m = self.motion.borrow_mut();
            let Some(t) = m.tweens.get_mut(&id) else {
                return Err(fail("This tween has been removed"));
            };
            if t.playing {
                return Ok(());
            }
            t.clock = if t.paused { now - t.clock } else { now };
            (t.playing, t.paused) = (true, false);
            let (target, names) = (
                t.target,
                t.goals.iter().map(|g| g.prop.name).collect::<Vec<_>>(),
            );
            m.tweens
                .iter()
                .filter(|(other, o)| {
                    **other != id
                        && o.playing
                        && o.target == target
                        && o.goals.iter().any(|g| names.contains(&g.prop.name))
                })
                .map(|(other, _)| *other)
                .collect()
        };
        for r in rivals {
            self.end_tween(lua, r, "Cancelled")?;
        }
        self.move_tween(lua, id, true)
    }

    /// Apply the tween values for the current time. A tween that ends right at `Play` is only
    /// declared finished in the next frame, so that `Play()` followed by `Completed:Wait()` does
    /// not hang.
    fn move_tween(&self, lua: &Lua, id: Id, starting: bool) -> mlua::Result<()> {
        let (target, elapsed, alpha, done) = {
            let m = self.motion.borrow();
            let Some(t) = m.tweens.get(&id).filter(|t| t.playing) else {
                return Ok(());
            };
            let i = &t.info;
            let elapsed = self.time.get() - t.clock - i.delay;
            let period = i.time * if i.reverses { 2.0 } else { 1.0 };
            let turn = if period > 0.0 {
                (elapsed / period + 1e-9).floor()
            } else {
                f64::INFINITY
            };
            let done = i.repeats >= 0 && turn >= i.repeats as f64 + 1.0 || period == 0.0;
            let x = if done {
                if i.reverses { 0.0 } else { 1.0 }
            } else {
                let local = (elapsed - turn * period).max(0.0) / i.time;
                if local > 1.0 { 2.0 - local } else { local }
            };
            let alpha = ease(&i.style.name, &i.direction.name, x).unwrap_or(x);
            (t.target, elapsed, alpha, done)
        };
        if elapsed < -1e-9 {
            self.set_playback(id, "Delayed");
            return Ok(());
        }
        let count = self
            .motion
            .borrow()
            .tweens
            .get(&id)
            .map_or(0, |t| t.goals.len());
        for index in 0..count {
            let (prop, group, start, end) = {
                let m = self.motion.borrow();
                let g = &m.tweens[&id].goals[index];
                (g.prop.clone(), g.group, g.start.clone(), g.end.clone())
            };
            let start = match start {
                Some(v) => v,
                None => {
                    let v = match self.value(target, &prop, group)? {
                        Value::Nil => match &end {
                            Value::Number(_) => Value::Number(0.0),
                            Value::Color3(_) => {
                                Value::Color3(panggung_core::Color3::new(0.0, 0.0, 0.0))
                            }
                            other => other.clone(),
                        },
                        v => v,
                    };
                    if let Some(t) = self.motion.borrow_mut().tweens.get_mut(&id) {
                        t.goals[index].start = Some(v.clone());
                    }
                    v
                }
            };
            let v = match lerp(&start, &end, alpha as f32) {
                // The end is exactly equal to the goal, without rounding error.
                Some(_) if alpha == 1.0 => end,
                Some(Value::Number(n)) if prop.kind == Kind::Int => Value::Number(n.round()),
                Some(v) => v,
                None => continue,
            };
            self.set_value(lua, target, &prop, group, v)?;
        }
        if done && !starting {
            self.end_tween(lua, id, "Completed")
        } else {
            self.set_playback(id, "Playing");
            Ok(())
        }
    }

    /// Forget tweens that have finished and are not held by a script. Their listeners go too:
    /// nothing can play that tween again.
    pub fn sweep_tween(&self, id: Id) {
        let mut m = self.motion.borrow_mut();
        if m.tweens.get(&id).is_some_and(|t| !t.playing && !t.paused) {
            m.tweens.remove(&id);
            self.disconnect_all(id);
            self.live.set(self.live.get().saturating_sub(1));
            self.shared.borrow_mut().dom.destroy(id);
        }
    }

    pub fn step_motion(&self, lua: &Lua, dt: f64) {
        let tweens: Vec<Id> = self.motion.borrow().tweens.keys().copied().collect();
        let tracks: Vec<Id> = self.motion.borrow().tracks.keys().copied().collect();
        let results = tweens
            .into_iter()
            .map(|id| self.move_tween(lua, id, false))
            .chain(tracks.into_iter().map(|id| self.move_track(lua, id, dt)));
        results
            .filter_map(Result::err)
            .for_each(|e| self.report(&e));
    }

    pub fn stop_tween_or_track(&self, id: Id) {
        let mut m = self.motion.borrow_mut();
        m.tracks.remove(&id);
        m.tweens.remove(&id);
    }

    pub fn track_playing(&self, id: Id) -> bool {
        self.motion
            .borrow()
            .tracks
            .get(&id)
            .is_some_and(|t| t.playing)
    }

    fn number(&self, id: Id, name: &str, default: f64) -> f64 {
        match self.shared.borrow().dom.prop(id, name) {
            Some(Value::Number(n)) => *n,
            _ => default,
        }
    }

    fn put(&self, id: Id, name: &str, v: f64) {
        self.shared.borrow_mut().dom.set(id, name, Value::Number(v));
    }

    fn move_track(&self, lua: &Lua, id: Id, dt: f64) -> mlua::Result<()> {
        let Some((playing, fade)) = self
            .motion
            .borrow()
            .tracks
            .get(&id)
            .map(|t| (t.playing, t.fade))
        else {
            return Ok(());
        };
        let (old, speed, length) = (
            self.number(id, "TimePosition", 0.0),
            self.number(id, "Speed", 1.0),
            self.number(id, "Length", 0.0),
        );
        let looped = self.shared.borrow().dom.bool(id, "Looped", false);
        let mut new = old + dt * speed;
        let mut ended = false;
        if length > 0.0 {
            let raw = new;
            if looped {
                new = new.rem_euclid(length);
            } else {
                new = new.clamp(0.0, length);
                ended =
                    playing && (speed > 0.0 && raw >= length - 1e-9 || speed < 0.0 && raw <= 1e-9);
            }
            if playing {
                let begun = self
                    .motion
                    .borrow_mut()
                    .tracks
                    .get_mut(&id)
                    .is_none_or(|t| std::mem::replace(&mut t.begun, true));
                // A marker exactly at the starting point fires once as well, when the track has
                // just begun.
                let from = if begun {
                    old
                } else {
                    old - 1e-6 * speed.signum()
                };
                self.fire_markers(lua, id, from, raw, length, looped)?;
                if looped && raw != new {
                    self.fire(id, "DidLoop", || Ok(MultiValue::new()))?;
                }
            }
        }
        self.put(id, "TimePosition", new);
        let (weight, target) = (
            self.number(id, "WeightCurrent", 0.0),
            self.number(id, "WeightTarget", 0.0),
        );
        let step = if fade > 0.0 { dt / fade } else { f64::INFINITY };
        let weight = if (target - weight).abs() <= step {
            target
        } else {
            weight + step * (target - weight).signum()
        };
        self.put(id, "WeightCurrent", weight);
        if ended {
            self.stop_track(id, 0.1)?;
        } else if !playing && weight == 0.0 {
            self.shared
                .borrow_mut()
                .dom
                .set(id, "IsPlaying", Value::Bool(false));
            self.motion.borrow_mut().tracks.remove(&id);
            self.fire(id, "Ended", || Ok(MultiValue::new()))?;
        }
        Ok(())
    }

    fn fire_markers(
        &self,
        lua: &Lua,
        id: Id,
        from: f64,
        to: f64,
        length: f64,
        looped: bool,
    ) -> mlua::Result<()> {
        let key = self.shared.borrow().dom.text(id, "AnimationId").to_string();
        let hits: Vec<(String, String)> = {
            let m = self.motion.borrow();
            let Some(list) = m.markers.get(&key) else {
                return Ok(());
            };
            list.iter()
                .filter(|(at, ..)| {
                    let inside = |at: f64| {
                        if to >= from {
                            at > from + 1e-9 && at <= to + 1e-9
                        } else {
                            at < from - 1e-9 && at >= to - 1e-9
                        }
                    };
                    inside(*at) || looped && (inside(at + length) || inside(at - length))
                })
                .map(|(_, name, value)| (name.clone(), value.clone()))
                .collect()
        };
        for (name, value) in hits {
            self.fire(id, &format!("marker:{name}"), || value.into_lua_multi(lua))?;
        }
        Ok(())
    }

    fn play_track(
        &self,
        lua: &Lua,
        id: Id,
        fade: f64,
        weight: f64,
        speed: f64,
    ) -> mlua::Result<()> {
        if self.dying.borrow().contains(&id) {
            return Err(fail("This AnimationTrack has been destroyed"));
        }
        let fresh = !self.track_playing(id);
        if fresh {
            self.put(id, "TimePosition", 0.0);
        }
        self.put(id, "Speed", speed);
        self.shared
            .borrow_mut()
            .dom
            .set(id, "IsPlaying", Value::Bool(true));
        self.motion.borrow_mut().tracks.insert(
            id,
            Track {
                playing: true,
                fade: 0.0,
                begun: !fresh,
            },
        );
        self.weigh_track(id, weight, fade);
        if !fresh {
            return Ok(());
        }
        // The Animator, or the Humanoid or AnimationController that owns it.
        let owners: Vec<Id> = {
            let dom = &self.shared.borrow().dom;
            let up = |id: &Id| dom.try_get(*id).and_then(|i| i.parent);
            std::iter::successors(up(&id), up).take(2).collect()
        };
        for owner in owners {
            self.fire(owner, "AnimationPlayed", || I(id).into_lua_multi(lua))?;
        }
        Ok(())
    }

    fn weigh_track(&self, id: Id, weight: f64, seconds: f64) {
        let gap = (weight - self.number(id, "WeightCurrent", 0.0)).abs();
        self.put(id, "WeightTarget", weight);
        if seconds <= 0.0 {
            self.put(id, "WeightCurrent", weight);
        }
        if let Some(t) = self.motion.borrow_mut().tracks.get_mut(&id) {
            t.fade = if gap > 0.0 {
                seconds.max(0.0) / gap
            } else {
                0.0
            };
        }
    }

    fn stop_track(&self, id: Id, fade: f64) -> mlua::Result<()> {
        if !self.track_playing(id) {
            return Ok(());
        }
        if let Some(t) = self.motion.borrow_mut().tracks.get_mut(&id) {
            t.playing = false;
        }
        self.weigh_track(id, 0.0, fade);
        if fade <= 0.0 {
            self.shared
                .borrow_mut()
                .dom
                .set(id, "IsPlaying", Value::Bool(false));
        }
        self.fire(id, "Stopped", || Ok(MultiValue::new()))
    }

    /// Register a new clip and return its key for `Animation.AnimationId`.
    pub fn add_clip(&self, name: &str, clip: Clip, mut markers: Vec<Marker>) -> String {
        let mut m = self.motion.borrow_mut();
        m.clips += 1;
        let key = format!("clip:{name}:{}", m.clips);
        markers.sort_by(|a, b| a.0.total_cmp(&b.0));
        m.markers.insert(key.clone(), markers);
        self.shared
            .borrow_mut()
            .assets
            .clips
            .insert(Arc::from(key.as_str()), Arc::new(clip));
        key
    }
}

fn load_track(lua: &Lua, (owner, animation): (I, I)) -> mlua::Result<I> {
    let st = state(lua);
    if st.class_of(animation.0)? != "Animation" {
        return Err(fail(format!(
            "LoadAnimation needs an Animation, got {}",
            st.label(animation.0)
        )));
    }
    let animator = if st.class_of(owner.0)? == "Animator" {
        owner.0
    } else {
        let found = st.shared.borrow().dom.child_of_class(owner.0, "Animator");
        match found {
            Some(a) => a,
            None => {
                let a = st.shared.borrow_mut().dom.create("Animator");
                st.reparent(lua, a, Some(owner.0))?;
                a
            }
        }
    };
    let key = st
        .shared
        .borrow()
        .dom
        .text(animation.0, "AnimationId")
        .to_string();
    let length = st
        .shared
        .borrow()
        .assets
        .clips
        .get(key.as_str())
        .map(|c| c.duration);
    let length = match length {
        Some(l) => l,
        None if key.is_empty() => {
            return Err(fail(
                "AnimationId is empty; set it to a clip key from Stage:Import, Timeline:ToAnimation, or KeyframeSequenceProvider",
            ));
        }
        None => {
            st.warn_once(format!("Animation '{key}' is not available in this tool, so it does not move anything. Online Roblox assets are not downloaded"));
            0.0
        }
    };
    let look = st.motion.borrow().looks.get(&key).cloned();
    let (looped, priority) = match look {
        Some(look) => look,
        None => (
            false,
            meta::enum_by_name("AnimationPriority", "Action").map_err(fail)?,
        ),
    };
    let key = st.fit_clip(&key, animator);
    let track = {
        let dom = &mut st.shared.borrow_mut().dom;
        let track = dom.create("AnimationTrack");
        if let Some(i) = dom.get_mut(track) {
            i.name = "AnimationTrack".into();
        }
        dom.set(track, "Animation", Value::Ref(Some(animation.0)));
        dom.set(track, "AnimationId", Value::String(key));
        dom.set(track, "Length", Value::Number(length as f64));
        dom.set(track, "Looped", Value::Bool(looped));
        dom.set(track, "IsPlaying", Value::Bool(false));
        for (name, v) in [
            ("TimePosition", 0.0),
            ("WeightCurrent", 0.0),
            ("WeightTarget", 0.0),
            ("Speed", 1.0),
        ] {
            dom.set(track, name, Value::Number(v));
        }
        dom.set(track, "Priority", Value::Enum(priority));
        track
    };
    st.reparent(lua, track, Some(animator))?;
    Ok(I(track))
}

/// Build a clip from sampled joint tracks. `joints` = { {name, {seconds...}, {CFrame...}}, ... },
/// `markers` = { {second, name, value}, ... }. `looped` and `priority` become the defaults of a
/// track that loads it.
fn bake_clip(
    lua: &Lua,
    (name, duration, joints, markers, looped, priority): (
        String,
        f64,
        Table,
        Table,
        Option<bool>,
        mlua::Value,
    ),
) -> mlua::Result<String> {
    let mut tracks = vec![];
    for joint in joints.sequence_values::<Table>() {
        let joint = joint?;
        let target: String = joint.get(1)?;
        let times: Vec<f64> = joint.get(2)?;
        let frames: Vec<crate::cframe::CF> = joint.get(3)?;
        let times: Vec<f32> = times.iter().map(|t| *t as f32).collect();
        let mut last = Quat::IDENTITY;
        let turns = frames
            .iter()
            .map(|c| {
                let q = crate::cframe::rotation(c.0);
                last = if q.dot(last) < 0.0 { -q } else { q };
                Vec4::from(last)
            })
            .collect();
        let moves = frames
            .iter()
            .map(|c| crate::cframe::parts(c.0).1.extend(0.0))
            .collect();
        for (channel, values) in [(Channel::Translation, moves), (Channel::Rotation, turns)] {
            tracks.push(ClipTrack {
                target: target.clone(),
                channel,
                times: times.clone(),
                values,
                step: false,
            });
        }
    }
    let markers = markers
        .sequence_values::<Table>()
        .map(|m| m.and_then(|m| Ok((m.get(1)?, m.get(2)?, m.get(3)?))))
        .collect::<mlua::Result<Vec<Marker>>>()?;
    let st = state(lua);
    let duration = duration as f32;
    let key = st.add_clip(&name, Clip { duration, tracks }, markers);
    if !priority.is_nil() {
        let look = (
            looped.unwrap_or(false),
            crate::types::enum_from(&priority, "AnimationPriority")?,
        );
        st.motion.borrow_mut().looks.insert(key.clone(), look);
    }
    Ok(key)
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    r.set("tween", lua.create_function(create_tween)?)?;
    r.set(
        "tweenPlay",
        lua.create_function(|lua, t: I| state(lua).play_tween(lua, t.0))?,
    )?;
    r.set(
        "tweenPause",
        lua.create_function(|lua, t: I| {
            let st = state(lua);
            let mut m = st.motion.borrow_mut();
            if let Some(tween) = m.tweens.get_mut(&t.0).filter(|t| t.playing) {
                tween.clock = st.time.get() - tween.clock;
                (tween.playing, tween.paused) = (false, true);
                drop(m);
                st.set_playback(t.0, "Paused");
            }
            Ok(())
        })?,
    )?;
    r.set(
        "tweenCancel",
        lua.create_function(|lua, t: I| {
            let st = state(lua);
            let active = st
                .motion
                .borrow()
                .tweens
                .get(&t.0)
                .is_some_and(|t| t.playing || t.paused);
            if active {
                st.end_tween(lua, t.0, "Cancelled")
            } else {
                Ok(())
            }
        })?,
    )?;
    r.set("loadTrack", lua.create_function(load_track)?)?;
    type PlayArgs = (I, Option<f64>, Option<f64>, Option<f64>);
    r.set(
        "trackPlay",
        lua.create_function(|lua, (t, fade, weight, speed): PlayArgs| {
            state(lua).play_track(
                lua,
                t.0,
                fade.unwrap_or(0.1),
                weight.unwrap_or(1.0),
                speed.unwrap_or(1.0),
            )
        })?,
    )?;
    r.set(
        "trackStop",
        lua.create_function(|lua, (t, fade): (I, Option<f64>)| {
            state(lua).stop_track(t.0, fade.unwrap_or(0.1))
        })?,
    )?;
    r.set(
        "trackSpeed",
        lua.create_function(|lua, (t, speed): (I, Option<f64>)| {
            state(lua).put(t.0, "Speed", speed.unwrap_or(1.0));
            Ok(())
        })?,
    )?;
    r.set(
        "trackWeight",
        lua.create_function(|lua, (t, weight, fade): (I, Option<f64>, Option<f64>)| {
            state(lua).weigh_track(t.0, weight.unwrap_or(1.0), fade.unwrap_or(0.1));
            Ok(())
        })?,
    )?;
    r.set(
        "playingTracks",
        lua.create_function(|lua, animator: I| {
            let st = state(lua);
            let kids = st
                .shared
                .borrow()
                .dom
                .try_get(animator.0)
                .map(|i| i.children.clone())
                .unwrap_or_default();
            st.list(
                lua,
                kids.into_iter()
                    .filter(|c| st.track_playing(*c))
                    .collect::<Vec<_>>(),
            )
        })?,
    )?;
    r.set("clip", lua.create_function(bake_clip)?)?;
    Ok(())
}
