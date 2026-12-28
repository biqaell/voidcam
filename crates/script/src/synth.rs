//! The `Synth` global: sound effects made by `panggung-video::synth` for `Sound.SoundId`.

use crate::types::{number, wrong};
use crate::{State, fail, meta, state};
use mlua::{Lua, Table, Value as Any};
use panggung_video::synth::{Envelope, Filter, Layer, Pass, Reverb, Sound, Wave};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// A dedicated folder inside the project, so scripts can never overwrite the user's assets.
const FOLDER: &str = "synth";
/// Scripts are not trusted: the total size of the files is limited so the disk does not fill up.
const MAX_BYTES: u64 = if cfg!(test) { 1 << 20 } else { 1 << 30 };

#[derive(Default)]
pub struct Made {
    sounds: RefCell<HashMap<String, Sound>>,
    bytes: Cell<u64>,
}

/// Read a table and refuse unknown names, so typos are not silently ignored.
fn read(
    t: &Table,
    known: &[&'static str],
    mut take: impl FnMut(&str, &Any) -> mlua::Result<()>,
) -> mlua::Result<()> {
    for pair in t.pairs::<Any, Any>() {
        let (key, v) = pair?;
        let key = key.to_string()?;
        if !known.contains(&key.as_str()) {
            return Err(fail(format!(
                "Unknown '{key}'{}. Available: {}",
                meta::suggest(&key, known.iter().copied()),
                known.join(", ")
            )));
        }
        take(&key, &v).map_err(|e| fail(format!("{key}: {}", crate::errors::message(&e))))?;
    }
    Ok(())
}

fn num(v: &Any) -> mlua::Result<f32> {
    number(v)
        .map(|n| n as f32)
        .ok_or_else(|| wrong(v, "number"))
}

fn table(v: &Any) -> mlua::Result<&Table> {
    v.as_table().ok_or_else(|| wrong(v, "table"))
}

/// A single number, or `{start, end}` for a sweep.
fn sweep(v: &Any) -> mlua::Result<(f32, f32)> {
    match v {
        Any::Table(t) if t.raw_len() == 2 => Ok((num(&t.get(1)?)?, num(&t.get(2)?)?)),
        v => num(v)
            .map(|n| (n, n))
            .map_err(|_| wrong(v, "number or {start, end}")),
    }
}

fn choice<T: Copy>(v: &Any, all: &[(&'static str, T)]) -> mlua::Result<T> {
    let name = v
        .as_string()
        .map(|s| s.to_string_lossy())
        .ok_or_else(|| wrong(v, "string"))?;
    all.iter()
        .find(|(n, _)| *n == name)
        .map(|(_, x)| *x)
        .ok_or_else(|| {
            let names: Vec<_> = all.iter().map(|a| a.0).collect();
            fail(format!("Unknown '{name}'. Choices: {}", names.join(", ")))
        })
}

fn filter(v: &Any) -> mlua::Result<Filter> {
    let mut f = Filter {
        pass: Pass::Low,
        cutoff: (1000.0, 1000.0),
        resonance: 0.707,
    };
    read(table(v)?, &["Pass", "Cutoff", "Resonance"], |key, v| {
        match key {
            "Pass" => {
                let all = [
                    ("Low", Pass::Low),
                    ("High", Pass::High),
                    ("Band", Pass::Band),
                ];
                f.pass = choice(v, &all)?;
            }
            "Cutoff" => f.cutoff = sweep(v)?,
            _ => f.resonance = num(v)?,
        }
        Ok(())
    })?;
    Ok(f)
}

fn layer(v: &Any) -> mlua::Result<Layer> {
    let mut l = Layer::default();
    let Envelope {
        mut attack,
        mut decay,
        mut sustain,
        mut release,
    } = l.envelope;
    let known = [
        "Wave",
        "Frequency",
        "Start",
        "Duration",
        "Volume",
        "Pan",
        "Attack",
        "Decay",
        "Sustain",
        "Release",
        "Filter",
    ];
    read(table(v)?, &known, |key, v| {
        match key {
            "Wave" => {
                let all = [
                    ("Sine", Wave::Sine),
                    ("Triangle", Wave::Triangle),
                    ("Square", Wave::Square),
                    ("Saw", Wave::Saw),
                    ("Noise", Wave::Noise),
                ];
                l.wave = choice(v, &all)?;
            }
            "Frequency" => l.frequency = sweep(v)?,
            "Start" => l.start = num(v)?,
            "Duration" => l.duration = num(v)?,
            "Volume" => l.volume = num(v)?,
            "Pan" => l.pan = num(v)?,
            "Attack" => attack = num(v)?,
            "Decay" => decay = num(v)?,
            "Sustain" => sustain = num(v)?,
            "Release" => release = num(v)?,
            _ => l.filter = Some(filter(v)?),
        }
        Ok(())
    })?;
    l.envelope = Envelope {
        attack,
        decay,
        sustain,
        release,
    };
    Ok(l)
}

fn sound(t: &Table) -> mlua::Result<Sound> {
    let mut s = Sound::default();
    read(t, &["Layers", "Reverb", "Seed"], |key, v| {
        match key {
            "Layers" => {
                for (i, v) in table(v)?.sequence_values::<Any>().enumerate() {
                    s.layers.push(layer(&v?).map_err(|e| {
                        fail(format!("layer {}: {}", i + 1, crate::errors::message(&e)))
                    })?);
                }
            }
            "Reverb" => {
                let mut r = Reverb {
                    mix: 0.25,
                    decay: 1.0,
                };
                read(table(v)?, &["Mix", "Decay"], |key, v| {
                    *(if key == "Mix" {
                        &mut r.mix
                    } else {
                        &mut r.decay
                    }) = num(v)?;
                    Ok(())
                })?;
                s.reverb = Some(r);
            }
            _ => s.seed = number(v).ok_or_else(|| wrong(v, "number"))? as i64 as u64,
        }
        Ok(())
    })?;
    Ok(s)
}

impl State {
    /// Write `synth/<name>.wav` and return its path for `SoundId`.
    fn save_sound(&self, name: &str, sound: Sound) -> mlua::Result<String> {
        let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        if name.is_empty() || name.len() > 64 || !name.chars().all(safe) {
            return Err(fail(format!(
                "The sound name '{name}' must be 1 to 64 letters, digits, '-' or '_', without a folder or extension"
            )));
        }
        let path = format!("{FOLDER}/{name}.wav");
        // Windows does not distinguish upper and lower case.
        let key = name.to_ascii_lowercase();
        if let Some(old) = self.synth.sounds.borrow().get(&key) {
            // Files are read at the end of the recording, so their content must not change
            // mid-scene.
            return if *old == sound {
                Ok(path)
            } else {
                Err(fail(format!(
                    "The sound name '{name}' is already used for another sound; use a different name"
                )))
            };
        }
        if self.synth.bytes.get() >= MAX_BYTES {
            return Err(fail(format!(
                "Synthesized sounds exceed {} MB. Reuse the sounds you already have",
                MAX_BYTES >> 20
            )));
        }
        let folder = self.shared.borrow().folder.clone();
        let folder = std::path::absolute(folder.join("."))
            .and_then(|f| f.canonicalize())
            .map_err(|e| fail(format!("The project folder could not be opened: {e}")))?;
        let out = folder.join(FOLDER);
        std::fs::create_dir_all(&out)
            .map_err(|e| fail(format!("The folder {FOLDER} could not be created: {e}")))?;
        // A symbolic link must not carry writes outside the project.
        if !out.canonicalize().is_ok_and(|o| o.starts_with(&folder)) {
            return Err(fail(format!(
                "The folder {FOLDER} points outside the project folder"
            )));
        }
        let file = out.join(format!("{name}.wav"));
        sound.save(&file).map_err(fail)?;
        let size = file.metadata().map_or(0, |m| m.len());
        self.synth.bytes.set(self.synth.bytes.get() + size);
        self.synth.sounds.borrow_mut().insert(key, sound);
        Ok(path)
    }
}

pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    t.set(
        "Save",
        lua.create_function(|lua, (name, spec): (Any, Any)| {
            let (Any::String(name), Any::Table(spec)) = (&name, &spec) else {
                return Err(fail(
                    "Use a dot: Synth.Save(\"name\", { Layers = { { Wave = \"Sine\", Frequency = 440, Duration = 0.5 } } })",
                ));
            };
            let sound =
                sound(spec).map_err(|e| fail(format!("Synth.Save: {}", crate::errors::message(&e))))?;
            state(lua).save_sound(&name.to_string_lossy(), sound)
        })?,
    )?;
    lua.globals().set("Synth", t)
}
