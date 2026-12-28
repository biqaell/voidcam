//! The look of particles over their lifetime: size, color, rotation, and flipbook.

use crate::emitter::{between, chance};
use crate::space::range;
use panggung_core::glam::{Vec2, Vec4};
use panggung_core::{Color3, ColorKey, Dom, Id, NumberKey, Value, sample_numbers};
use std::borrow::Cow;

pub type Numbers<'a> = Cow<'a, [NumberKey]>;
pub type Colors<'a> = Cow<'a, [ColorKey]>;

pub fn numbers<'a>(dom: &'a Dom, id: Id, name: &str, default: f32) -> Numbers<'a> {
    let flat = |v: f32| {
        Cow::Owned(vec![NumberKey {
            time: 0.0,
            value: v,
            envelope: 0.0,
        }])
    };
    match dom.prop(id, name) {
        Some(Value::NumberSequence(k)) if !k.is_empty() => Cow::Borrowed(k),
        Some(Value::Number(n)) => flat(*n as f32),
        _ => flat(default),
    }
}

pub fn colors<'a>(dom: &'a Dom, id: Id, name: &str) -> Colors<'a> {
    let flat = |c| {
        Cow::Owned(vec![ColorKey {
            time: 0.0,
            color: c,
        }])
    };
    match dom.prop(id, name) {
        Some(Value::ColorSequence(k)) if !k.is_empty() => Cow::Borrowed(k),
        Some(Value::Color3(c)) => flat(*c),
        _ => flat(Color3::WHITE),
    }
}

fn keys(list: &[(f32, f32, f32)]) -> Numbers<'static> {
    let key = |&(time, value, envelope): &(f32, f32, f32)| NumberKey {
        time,
        value,
        envelope,
    };
    Cow::Owned(list.iter().map(key).collect())
}

/// The sequence value plus an `Envelope` spread that is fixed for one particle.
pub fn spread(keys: &[NumberKey], t: f32, k: f32) -> f32 {
    let value = sample_numbers(keys, t);
    if keys.iter().all(|k| k.envelope == 0.0) {
        return value;
    }
    let envelope: Vec<NumberKey> = keys
        .iter()
        .map(|k| NumberKey {
            value: k.envelope,
            ..*k
        })
        .collect();
    value + sample_numbers(&envelope, t) * (k * 2.0 - 1.0)
}

pub struct Look<'a> {
    pub size: Numbers<'a>,
    pub transparency: Numbers<'a>,
    pub color: Colors<'a>,
    pub squash: Numbers<'a>,
    pub rotation: (f32, f32),
    pub spin: (f32, f32),
    pub emission: f32,
    pub influence: f32,
    pub brightness: f32,
    pub z_offset: f32,
    pub orientation: String,
    pub flipbook: Option<Flipbook>,
}

pub struct Flipbook {
    pub columns: u32,
    pub rows: u32,
    pub mode: String,
    pub rate: (f32, f32),
    pub random_start: bool,
}

pub fn look(dom: &Dom, id: Id) -> Look<'_> {
    let n = |name, d| {
        Some(dom.number(id, name, d))
            .filter(|v| v.is_finite())
            .unwrap_or(d)
    };
    let base = Look {
        size: keys(&[(0.0, 1.0, 0.0)]),
        transparency: keys(&[(0.0, 0.0, 0.0)]),
        color: colors(dom, id, "Color"),
        squash: keys(&[(0.0, 0.0, 0.0)]),
        rotation: (0.0, 0.0),
        spin: (0.0, 0.0),
        emission: 0.0,
        influence: 0.0,
        brightness: 1.0,
        z_offset: 0.0,
        orientation: String::new(),
        flipbook: None,
    };
    let two = |a, b| {
        Cow::Owned(vec![
            ColorKey {
                time: 0.0,
                color: a,
            },
            ColorKey {
                time: 1.0,
                color: b,
            },
        ])
    };
    match dom.get(id).class.as_str() {
        "Fire" => {
            let s = n("Size", 5.0).clamp(2.0, 30.0);
            Look {
                size: keys(&[
                    (0.0, s * 0.5, s * 0.1),
                    (0.3, s * 0.6, s * 0.1),
                    (1.0, 0.0, 0.0),
                ]),
                transparency: keys(&[(0.0, 1.0, 0.0), (0.15, 0.4, 0.0), (1.0, 1.0, 0.0)]),
                color: two(
                    dom.color(id, "Color", Color3::new(0.925, 0.545, 0.275)),
                    dom.color(id, "SecondaryColor", Color3::new(0.545, 0.314, 0.216)),
                ),
                emission: 1.0,
                brightness: 2.0,
                ..base
            }
        }
        "Smoke" => {
            let s = n("Size", 1.0).clamp(0.1, 100.0);
            let clear = 1.0 - n("Opacity", 0.5).clamp(0.0, 1.0);
            let c = dom.color(id, "Color", Color3::WHITE);
            Look {
                size: keys(&[(0.0, s, 0.0), (1.0, s * 5.0, s)]),
                transparency: keys(&[(0.0, 1.0, 0.0), (0.1, clear, 0.0), (1.0, 1.0, 0.0)]),
                color: two(c, c),
                influence: 1.0,
                ..base
            }
        }
        "Sparkles" => {
            let c = dom.color(id, "SparkleColor", Color3::new(0.565, 0.098, 1.0));
            Look {
                size: keys(&[(0.0, 0.5, 0.2), (1.0, 0.0, 0.0)]),
                color: two(c, c),
                emission: 1.0,
                brightness: 2.0,
                ..base
            }
        }
        _ => {
            let grid = match dom.enum_name(id, "FlipbookLayout") {
                "Grid2x2" => Some((2, 2)),
                "Grid4x4" => Some((4, 4)),
                "Grid8x8" => Some((8, 8)),
                "Custom" => Some((
                    n("FlipbookSizeX", 1.0).clamp(1.0, 256.0) as u32,
                    n("FlipbookSizeY", 1.0).clamp(1.0, 256.0) as u32,
                )),
                _ => None,
            };
            Look {
                size: numbers(dom, id, "Size", 1.0),
                transparency: numbers(dom, id, "Transparency", 0.0),
                squash: numbers(dom, id, "Squash", 0.0),
                rotation: range(dom, id, "Rotation", (0.0, 0.0)),
                spin: range(dom, id, "RotSpeed", (0.0, 0.0)),
                emission: n("LightEmission", 0.0).clamp(0.0, 1.0),
                influence: n("LightInfluence", 0.0).clamp(0.0, 1.0),
                brightness: n("Brightness", 1.0).max(0.0),
                z_offset: n("ZOffset", 0.0),
                orientation: dom.enum_name(id, "Orientation").into(),
                flipbook: grid.map(|(columns, rows)| Flipbook {
                    columns,
                    rows,
                    mode: dom.enum_name(id, "FlipbookMode").into(),
                    rate: range(dom, id, "FlipbookFramerate", (1.0, 1.0)),
                    random_start: dom.bool(id, "FlipbookStartRandom", false),
                }),
                ..base
            }
        }
    }
}

impl Flipbook {
    /// The texture region for a particle aged `age` seconds (`t` = fraction of its lifetime, 0..1).
    pub fn cell(&self, seed: u64, age: f32, t: f32) -> Vec4 {
        let n = self.columns * self.rows;
        let played = (age * between(self.rate, chance(seed, 7)).max(0.0)) as u32;
        let first = if self.random_start {
            (chance(seed, 11) * n as f32) as u32
        } else {
            0
        };
        let frame = match self.mode.as_str() {
            "OneShot" => ((t * n as f32) as u32).min(n - 1),
            "PingPong" if n > 1 => {
                let k = (played + first) % (2 * n - 2);
                if k < n { k } else { 2 * n - 2 - k }
            }
            "Random" => (chance(seed, 100 + played as u64) * n as f32) as u32,
            _ => (played + first) % n,
        }
        .min(n - 1);
        let cell = Vec2::new(1.0 / self.columns as f32, 1.0 / self.rows as f32);
        Vec4::new(
            (frame % self.columns) as f32 * cell.x,
            (frame / self.columns) as f32 * cell.y,
            cell.x,
            cell.y,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_flipbook_ends_on_last_cell() {
        let f = Flipbook {
            columns: 4,
            rows: 4,
            mode: "OneShot".into(),
            rate: (1.0, 1.0),
            random_start: false,
        };
        assert_eq!(f.cell(1, 0.0, 0.5), Vec4::new(0.0, 0.5, 0.25, 0.25));
        assert_eq!(f.cell(1, 0.0, 1.0), Vec4::new(0.75, 0.75, 0.25, 0.25));
    }
}
