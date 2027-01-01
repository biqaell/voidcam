//! Turns `Sound` into a list of `SoundCue`s. Changing the volume or speed while playing splits a
//! cue into connected pieces, because one cue has only one volume.

use crate::instance::I;
use crate::{State, fail, state};
use mlua::{Lua, MultiValue, Table};
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use voidcam_core::{Id, SoundCue, Value};

struct Playing {
    cue: usize,
    path: PathBuf,
    begun: f64,
    offset: f64,
    volume: f32,
    pan: f32,
    speed: f32,
    looped: bool,
    length: Option<f64>,
    /// Loops already announced through DidLoop.
    turns: f64,
}

impl Playing {
    /// How many times its position has passed the end of the file.
    fn turns(&self, now: f64) -> f64 {
        let at = self.offset + (now - self.begun) * self.speed as f64;
        match self.length {
            Some(l) if self.looped && l > 0.0 => (at / l + 1e-9).floor(),
            _ => 0.0,
        }
    }

    fn position(&self, now: f64) -> f64 {
        let at = self.offset + (now - self.begun) * self.speed as f64;
        match self.length {
            Some(l) if self.looped && l > 0.0 => at % l,
            Some(l) => at.min(l),
            None => at,
        }
    }
}

#[derive(Default)]
pub struct Sounds {
    playing: BTreeMap<Id, Playing>,
    paused: BTreeMap<Id, f64>,
    lengths: HashMap<PathBuf, Option<f64>>,
    /// A Sound whose `Loaded` event is being awaited.
    loading: Vec<Id>,
}

impl State {
    fn sound_path(&self, id: Id) -> mlua::Result<Option<PathBuf>> {
        let text = self.shared.borrow().dom.text(id, "SoundId").to_string();
        if text.is_empty() || crate::assets::is_online(&text) {
            return Ok(None);
        }
        self.resolve_file(&text).map(Some)
    }

    fn sound_length(&self, path: &Path) -> Option<f64> {
        *self
            .sounds
            .borrow_mut()
            .lengths
            .entry(path.into())
            .or_insert_with(|| audio_length(path))
    }

    /// The volume, speed, and looping that apply now.
    fn sound_mix(&self, id: Id) -> (f32, f32, bool, f32) {
        let dom = &self.shared.borrow().dom;
        let mut volume = dom.number(id, "Volume", 0.5);
        let mut group = dom.reference(id, "SoundGroup");
        // Groups can be nested; limited so that circular references do not hang.
        for _ in 0..16 {
            let Some(g) = group else { break };
            volume *= dom.number(g, "Volume", 0.5);
            group = dom
                .try_get(g)
                .and_then(|i| i.parent)
                .filter(|p| dom.get(*p).class == "SoundGroup");
        }
        let (gain, pan) = spatial_mix(dom, id);
        (
            (volume * gain).max(0.0),
            dom.number(id, "PlaybackSpeed", 1.0).max(0.0),
            dom.bool(id, "Looped", false),
            pan,
        )
    }

    fn start_cue(&self, id: Id, path: PathBuf, offset: f64) {
        let now = self.time.get();
        let (volume, speed, looped, pan) = self.sound_mix(id);
        let length = self.sound_length(&path);
        let cue = {
            let sounds = &mut self.shared.borrow_mut().sounds;
            sounds.push(SoundCue {
                path: path.clone(),
                start: now,
                stop: None,
                offset,
                volume,
                pan,
                speed,
                looped,
            });
            sounds.len() - 1
        };
        let mut state = Playing {
            turns: 0.0,
            cue,
            path,
            begun: now,
            offset,
            volume,
            pan,
            speed,
            looped,
            length,
        };
        state.turns = state.turns(now);
        self.sounds.borrow_mut().playing.insert(id, state);
    }

    /// Close the running cue and return its position.
    fn end_cue(&self, id: Id) -> Option<f64> {
        let p = self.sounds.borrow_mut().playing.remove(&id)?;
        let now = self.time.get();
        if let Some(cue) = self.shared.borrow_mut().sounds.get_mut(p.cue) {
            cue.stop = Some(now);
        }
        Some(p.position(now))
    }

    pub fn play_sound(&self, id: Id, resume: bool) -> mlua::Result<()> {
        let Some(path) = self.sound_path(id)? else {
            self.warn_once(format!(
                "{} makes no sound: SoundId must be a file path in the project folder",
                self.label(id)
            ));
            return Ok(());
        };
        let effects = {
            let dom = &self.shared.borrow().dom;
            dom.get(id)
                .children
                .iter()
                .any(|c| crate::meta::is_a(&dom.get(*c).class, "SoundEffect"))
        };
        if effects {
            self.warn_once("SoundEffects (reverb, echo, equalizer, and the like) are not supported yet and are ignored".into());
        }
        let was_paused = self.sounds.borrow_mut().paused.remove(&id);
        self.end_cue(id);
        let offset = match (resume, was_paused) {
            (true, Some(at)) => at,
            _ => self
                .shared
                .borrow()
                .dom
                .number(id, "TimePosition", 0.0)
                .max(0.0) as f64,
        };
        self.start_cue(id, path, offset);
        let event = if resume && was_paused.is_some() {
            "Resumed"
        } else {
            "Played"
        };
        self.fire(id, event, || Ok(MultiValue::new()))
    }

    fn halt_sound(&self, id: Id, pause: bool) -> mlua::Result<()> {
        let at = self.end_cue(id);
        let mut s = self.sounds.borrow_mut();
        if pause {
            if let Some(at) = at {
                s.paused.insert(id, at);
            }
        } else {
            s.paused.remove(&id);
        }
        drop(s);
        match at {
            Some(_) => self.fire(id, if pause { "Paused" } else { "Stopped" }, || {
                Ok(MultiValue::new())
            }),
            None => Ok(()),
        }
    }

    pub fn stop_media(&self, id: Id) {
        self.end_cue(id);
        self.sounds.borrow_mut().paused.remove(&id);
        self.stop_tween_or_track(id);
    }

    pub fn media_get(&self, id: Id, name: &str) -> mlua::Result<Option<Value>> {
        let class = self.class_of(id)?;
        if class == "AnimationTrack" {
            return Ok(Some(Value::Bool(self.track_playing(id))));
        }
        let now = self.time.get();
        let (playing, paused) = {
            let s = self.sounds.borrow();
            (
                s.playing.get(&id).map(|p| p.position(now)),
                s.paused.get(&id).copied(),
            )
        };
        Ok(Some(match name {
            "TimePosition" => match playing.or(paused) {
                Some(at) => Value::Number(at),
                None => return Ok(None),
            },
            "IsPlaying" | "isPlaying" | "Playing" => Value::Bool(playing.is_some()),
            "IsPaused" => Value::Bool(playing.is_none()),
            "Pitch" => {
                Value::Number(self.shared.borrow().dom.number(id, "PlaybackSpeed", 1.0) as f64)
            }
            "IsLoaded" => Value::Bool(self.sound_path(id)?.is_some()),
            _ => {
                let length = match self.sound_path(id)? {
                    Some(path) => {
                        let length = self.sound_length(&path);
                        if length.is_none() {
                            self.warn_once(format!("The length of {} could not be read; Sound.Ended will not fire. Use wav, mp3, ogg, or flac", path.display()));
                        }
                        length
                    }
                    None => None,
                };
                Value::Number(length.unwrap_or(0.0))
            }
        }))
    }

    pub fn media_set(&self, lua: &Lua, id: Id, name: &str, v: &Value) -> mlua::Result<bool> {
        match (name, v) {
            ("Playing", Value::Bool(on)) => {
                let playing = self.sounds.borrow().playing.contains_key(&id);
                match (playing, on) {
                    (false, true) => self.play_sound(id, true)?,
                    (true, false) => self.halt_sound(id, true)?,
                    _ => {}
                }
                Ok(true)
            }
            ("TimePosition", Value::Number(at)) => {
                let path = self
                    .sounds
                    .borrow()
                    .playing
                    .get(&id)
                    .map(|p| p.path.clone());
                if let Some(path) = path {
                    self.end_cue(id);
                    self.start_cue(id, path, at.max(0.0));
                    return Ok(true);
                }
                if let Some(p) = self.sounds.borrow_mut().paused.get_mut(&id) {
                    *p = at.max(0.0);
                }
                Ok(false)
            }
            ("Pitch", v) => self
                .write(lua, id, "PlaybackSpeed", v.clone(), &Value::Number(1.0))
                .map(|()| true),
            _ => Ok(false),
        }
    }

    pub fn expect_loaded(&self, id: Id) {
        self.sounds.borrow_mut().loading.push(id);
    }

    /// Sound files are always ready, so `Loaded` fires in the frame after someone listens and the
    /// SoundId is valid.
    pub fn settle_loading(&self) -> mlua::Result<()> {
        let mut list = std::mem::take(&mut self.sounds.borrow_mut().loading);
        list.sort_unstable();
        list.dedup();
        for id in list {
            if !self.has_listener(id, "Loaded") || self.class_of(id)? != "Sound" {
                continue;
            }
            if matches!(self.sound_path(id), Ok(Some(_))) {
                self.fire(id, "Loaded", || Ok(MultiValue::new()))?;
            } else {
                self.expect_loaded(id);
            }
        }
        Ok(())
    }

    /// Called at the end of a frame, after all scripts have finished changing volumes.
    pub fn step_sounds(&self) -> mlua::Result<()> {
        let now = self.time.get();
        let ids: Vec<Id> = self.sounds.borrow().playing.keys().copied().collect();
        for id in ids {
            let mix = self.sound_mix(id);
            let (at, over, changed, fresh, cue, path, loops) = {
                let s = &mut *self.sounds.borrow_mut();
                let Some(p) = s.playing.get_mut(&id) else {
                    continue;
                };
                let turns = p.turns(now);
                let loops = turns - std::mem::replace(&mut p.turns, turns);
                let at = p.position(now);
                let over = !p.looped && p.length.is_some_and(|l| at >= l - 1e-6);
                let changed = (mix.0 - p.volume).abs() > 0.004
                    || mix.1 != p.speed
                    || mix.2 != p.looped
                    || (mix.3 - p.pan).abs() > 0.01
                    || (mix.0 == 0.0) != (p.volume == 0.0);
                (
                    at,
                    over,
                    changed,
                    p.begun == now,
                    p.cue,
                    p.path.clone(),
                    loops,
                )
            };
            // A sound much shorter than one frame need not flood the queue.
            for _ in 0..loops.clamp(0.0, 1000.0) as u32 {
                self.fire(id, "DidLoop", || Ok(MultiValue::new()))?;
            }
            if over {
                self.sounds.borrow_mut().playing.remove(&id);
                self.fire(id, "Ended", || Ok(MultiValue::new()))?;
            } else if changed && fresh {
                if let Some(p) = self.sounds.borrow_mut().playing.get_mut(&id) {
                    (p.volume, p.speed, p.looped, p.pan) = mix;
                }
                if let Some(c) = self.shared.borrow_mut().sounds.get_mut(cue) {
                    (c.volume, c.speed, c.looped, c.pan) = mix;
                }
            } else if changed {
                self.end_cue(id);
                self.start_cue(id, path, at);
            }
        }
        Ok(())
    }
}

/// Camera-relative balance and smooth distance falloff for explicitly placed Foley.
fn spatial_mix(dom: &voidcam_core::Dom, sound: Id) -> (f32, f32) {
    use voidcam_core::glam::Vec3;

    let instance = dom.get(sound);
    if instance.attributes.get("SpatialSound") != Some(&Value::Bool(true)) {
        return (1.0, 0.0);
    }
    let Some(parent) = instance.parent else {
        return (1.0, 0.0);
    };
    let class = &dom.get(parent).class;
    if !crate::meta::is_a(class, "BasePart") && !crate::meta::is_a(class, "Attachment") {
        return (1.0, 0.0);
    }
    let camera = dom
        .find_child(dom.root(), "Workspace")
        .and_then(|workspace| dom.reference(workspace, "CurrentCamera"));
    let Some(camera) = camera else {
        return (1.0, 0.0);
    };
    let position = crate::virtuals::world(dom, parent).translation;
    let relative = dom
        .cframe(camera, "CFrame")
        .inverse()
        .transform_point3(position.into());
    let distance = relative.length();
    if !distance.is_finite() {
        return (1.0, 0.0);
    }
    let near = dom.number(sound, "RollOffMinDistance", 10.0).max(0.01);
    let far = dom
        .number(sound, "RollOffMaxDistance", 10000.0)
        .max(near + 0.01);
    let t = ((distance - near) / (far - near)).clamp(0.0, 1.0);
    let gain = (near / distance.max(near)) * (1.0 - t * t * (3.0 - 2.0 * t));
    (gain, relative.normalize_or_zero().dot(Vec3::X))
}

/// The length of a file in seconds, read from its header alone.
fn audio_length(path: &Path) -> Option<f64> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut head = vec![];
    file.by_ref().take(256 * 1024).read_to_end(&mut head).ok()?;
    let le32 = |b: &[u8], i: usize| Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?));
    if head.starts_with(b"RIFF") {
        let (mut at, mut rate) = (12, 0);
        while let Some(length) = le32(&head, at + 4) {
            match head.get(at..at + 4)? {
                b"fmt " => rate = le32(&head, at + 16)?,
                b"data" => {
                    let bytes = u64::from(length).min(size.saturating_sub(at as u64 + 8));
                    return (rate > 0).then_some(bytes as f64 / rate as f64);
                }
                _ => {}
            }
            at += 8 + length as usize + (length as usize & 1);
        }
        return None;
    }
    if head.starts_with(b"fLaC") {
        let b = head.get(18..26)?;
        let rate = u32::from(b[0]) << 12 | u32::from(b[1]) << 4 | u32::from(b[2]) >> 4;
        let low = u32::from_be_bytes(b[4..8].try_into().ok()?);
        let samples = u64::from(b[3] & 15) << 32 | u64::from(low);
        return (rate > 0 && samples > 0).then_some(samples as f64 / rate as f64);
    }
    if head.starts_with(b"OggS") {
        let find = |what: &[u8]| head.windows(what.len()).position(|w| w == what);
        let (rate, skip) = if let Some(i) = find(b"\x01vorbis") {
            (le32(&head, i + 12)?, 0)
        } else {
            let i = find(b"OpusHead")?;
            (
                48000,
                u16::from_le_bytes(head.get(i + 10..i + 12)?.try_into().ok()?),
            )
        };
        let tail_size = size.min(128 * 1024);
        file.seek(SeekFrom::Start(size - tail_size)).ok()?;
        let mut tail = vec![];
        file.read_to_end(&mut tail).ok()?;
        let page = tail.windows(4).rposition(|w| w == b"OggS")?;
        let samples = u64::from_le_bytes(tail.get(page + 6..page + 14)?.try_into().ok()?);
        return (rate > 0).then_some(samples.saturating_sub(skip.into()) as f64 / rate as f64);
    }
    let start = if head.starts_with(b"ID3") {
        10 + head
            .get(6..10)?
            .iter()
            .fold(0u64, |n, b| n << 7 | u64::from(b & 127))
    } else {
        0
    };
    // Cover art in ID3 tags can be larger than the chunk that has been read.
    file.seek(SeekFrom::Start(start)).ok()?;
    head.clear();
    file.take(64 * 1024).read_to_end(&mut head).ok()?;
    mp3_length(&head, size.saturating_sub(start))
}

fn mp3_length(head: &[u8], size: u64) -> Option<f64> {
    let i = head
        .windows(2)
        .position(|w| w[0] == 0xFF && w[1] & 0xE6 == 0xE2)?;
    let h = head.get(i..i + 4)?;
    let v1 = h[1] & 0x18 == 0x18;
    let kbps = if v1 {
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ]
    } else {
        [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ]
    }[(h[2] >> 4) as usize];
    let mut rate = *[44100, 48000, 32000].get((h[2] >> 2 & 3) as usize)?;
    if !v1 {
        rate /= if h[1] & 0x18 == 0x10 { 2 } else { 4 };
    }
    let per_frame = if v1 { 1152.0 } else { 576.0 };
    // VBR files store the number of frames in a Xing/Info header.
    let near = head.get(i..(i + 200).min(head.len()))?;
    if let Some(x) = near.windows(4).position(|w| w == b"Xing" || w == b"Info")
        && near.get(x + 7)? & 1 == 1
    {
        let frames = u32::from_be_bytes(near.get(x + 8..x + 12)?.try_into().ok()?);
        return Some(frames as f64 * per_frame / rate as f64);
    }
    (kbps > 0).then(|| size.saturating_sub(i as u64) as f64 * 8.0 / (kbps as f64 * 1000.0))
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    let sound = |lua: &Lua, id: Id| -> mlua::Result<()> {
        let class = state(lua).class_of(id)?;
        if class == "Sound" {
            Ok(())
        } else {
            Err(fail(format!("needs a Sound, got {class}")))
        }
    };
    r.set(
        "soundPlay",
        lua.create_function(move |lua, s: I| {
            sound(lua, s.0)?;
            state(lua).play_sound(s.0, false)
        })?,
    )?;
    r.set(
        "soundResume",
        lua.create_function(move |lua, s: I| {
            sound(lua, s.0)?;
            let st = state(lua);
            if st.sounds.borrow().playing.contains_key(&s.0) {
                Ok(())
            } else {
                st.play_sound(s.0, true)
            }
        })?,
    )?;
    r.set(
        "soundPause",
        lua.create_function(|lua, s: I| state(lua).halt_sound(s.0, true))?,
    )?;
    r.set(
        "soundStop",
        lua.create_function(|lua, s: I| state(lua).halt_sound(s.0, false))?,
    )?;
    Ok(())
}
