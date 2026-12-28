//! Easing, value interpolation, and animation curves. All pure functions.

use crate::cframe;
use crate::meta;
use crate::types::{E, enum_from, from_lua, guess, to_lua, wrong};
use mlua::{Lua, MetaMethod, UserData, UserDataFields, UserDataMethods};
use panggung_core::glam::{Mat3, Quat, Vec2, Vec3};
use panggung_core::{Color3, UDim, UDim2, Value};

const BACK: f64 = 1.70158;

/// `None` when the style is unknown.
pub fn ease(style: &str, direction: &str, t: f64) -> Option<f64> {
    ease_with(style, direction, t, BACK)
}

/// `overshoot` is used only by the Back style: how far the value goes past its goal.
fn ease_with(style: &str, direction: &str, t: f64, overshoot: f64) -> Option<f64> {
    let t = t.clamp(0.0, 1.0);
    // The ends are snapped so that exponential and elastic styles finish exactly at the goal.
    if t == 0.0 || t == 1.0 {
        return curve(style, t, overshoot).map(|_| t);
    }
    let out = |t: f64| curve(style, 1.0 - t, overshoot).map(|v| 1.0 - v);
    match direction {
        "In" => curve(style, t, overshoot),
        "Out" => out(t),
        _ if t < 0.5 => curve(style, t * 2.0, overshoot).map(|v| v / 2.0),
        _ => out(t * 2.0 - 1.0).map(|v| 0.5 + v / 2.0),
    }
}

/// The "In" form of each style.
fn curve(style: &str, t: f64, s: f64) -> Option<f64> {
    use std::f64::consts::{FRAC_PI_2, TAU};
    Some(match style {
        "Linear" => t,
        "Sine" => 1.0 - (t * FRAC_PI_2).cos(),
        "Quad" => t * t,
        "Cubic" => t.powi(3),
        "Quart" => t.powi(4),
        "Quint" => t.powi(5),
        "Exponential" => 2f64.powf(10.0 * (t - 1.0)),
        "Circular" => 1.0 - (1.0 - t * t).max(0.0).sqrt(),
        "Back" => t * t * ((s + 1.0) * t - s),
        "Elastic" => -(2f64.powf(10.0 * (t - 1.0))) * ((t - 1.075) * TAU / 0.3).sin(),
        "Bounce" => {
            let t = 1.0 - t;
            let k = 7.5625;
            1.0 - if t < 1.0 / 2.75 {
                k * t * t
            } else if t < 2.0 / 2.75 {
                k * (t - 1.5 / 2.75).powi(2) + 0.75
            } else if t < 2.5 / 2.75 {
                k * (t - 2.25 / 2.75).powi(2) + 0.9375
            } else {
                k * (t - 2.625 / 2.75).powi(2) + 0.984375
            }
        }
        _ => return None,
    })
}

/// `None` when the types differ or cannot be blended.
pub fn lerp(a: &Value, b: &Value, k: f32) -> Option<Value> {
    let f = |a: f32, b: f32| a + (b - a) * k;
    let dim = |a: UDim, b: UDim| UDim {
        scale: f(a.scale, b.scale),
        offset: f(a.offset, b.offset),
    };
    Some(match (a, b) {
        (Value::Number(a), Value::Number(b)) => Value::Number(a + (b - a) * k as f64),
        (Value::Vector2(a), Value::Vector2(b)) => Value::Vector2(a.lerp(*b, k)),
        (Value::Vector3(a), Value::Vector3(b)) => Value::Vector3(a.lerp(*b, k)),
        (Value::CFrame(a), Value::CFrame(b)) => Value::CFrame(cframe::lerp(*a, *b, k)),
        (Value::Color3(a), Value::Color3(b)) => Value::Color3(a.lerp(*b, k)),
        (Value::UDim(a), Value::UDim(b)) => Value::UDim(dim(*a, *b)),
        (Value::UDim2(a), Value::UDim2(b)) => Value::UDim2(UDim2 {
            x: dim(a.x, b.x),
            y: dim(a.y, b.y),
        }),
        (Value::NumberRange(a, b), Value::NumberRange(c, d)) => {
            Value::NumberRange(f(*a, *c), f(*b, *d))
        }
        _ => return None,
    })
}

/// The numbers that make up a value; `None` for types that can only switch instantly.
fn numbers(v: &Value) -> Option<Vec<f64>> {
    let up = |list: &[f32]| list.iter().map(|n| *n as f64).collect();
    Some(match v {
        Value::Number(n) => vec![*n],
        Value::Vector2(v) => up(&v.to_array()),
        Value::Vector3(v) => up(&v.to_array()),
        Value::CFrame(c) => {
            let q = cframe::rotation(*c);
            let p = cframe::parts(*c).1;
            up(&[p.x, p.y, p.z, q.x, q.y, q.z, q.w])
        }
        Value::Color3(c) => up(&[c.r, c.g, c.b]),
        Value::UDim(u) => up(&[u.scale, u.offset]),
        Value::UDim2(u) => up(&[u.x.scale, u.x.offset, u.y.scale, u.y.offset]),
        Value::NumberRange(a, b) => up(&[*a, *b]),
        _ => return None,
    })
}

fn rebuild(like: &Value, n: &[f64]) -> Value {
    let f = |i: usize| n[i] as f32;
    match like {
        Value::Number(_) => Value::Number(n[0]),
        Value::Vector2(_) => Value::Vector2(Vec2::new(f(0), f(1))),
        Value::Vector3(_) => Value::Vector3(Vec3::new(f(0), f(1), f(2))),
        Value::CFrame(_) => {
            let q = Quat::from_xyzw(f(3), f(4), f(5), f(6)).normalize();
            Value::CFrame(cframe::build(
                Mat3::from_quat(q),
                Vec3::new(f(0), f(1), f(2)),
            ))
        }
        Value::Color3(_) => Value::Color3(Color3::new(f(0), f(1), f(2))),
        Value::UDim(_) => Value::UDim(UDim {
            scale: f(0),
            offset: f(1),
        }),
        Value::UDim2(_) => Value::UDim2(UDim2 {
            x: UDim {
                scale: f(0),
                offset: f(1),
            },
            y: UDim {
                scale: f(2),
                offset: f(3),
            },
        }),
        Value::NumberRange(..) => Value::NumberRange(f(0), f(1)),
        other => other.clone(),
    }
}

/// The shape of the motion from one keyframe to the next, as in Blender.
#[derive(Clone, Debug, PartialEq)]
enum Shape {
    /// An automatic smooth curve that does not go past keyframe values (auto clamped).
    Auto,
    Constant,
    Ease {
        style: String,
        direction: String,
        overshoot: f64,
    },
    /// CSS-style control points; y may be outside 0..1 for anticipation and overshoot.
    Bezier([f64; 4]),
}

fn shape(v: &mlua::Value) -> mlua::Result<Shape> {
    let make = |style: &str, direction: &str, overshoot: f64| {
        if ease(style, direction, 0.5).is_none() {
            return Err(mlua::Error::runtime(format!(
                "EasingStyle.{style} is not supported yet"
            )));
        }
        Ok(Shape::Ease {
            style: style.into(),
            direction: direction.into(),
            overshoot,
        })
    };
    match v {
        mlua::Value::Nil => Ok(Shape::Auto),
        mlua::Value::String(s) => match s.to_string_lossy().as_str() {
            "Auto" => Ok(Shape::Auto),
            "Constant" => Ok(Shape::Constant),
            "Overshoot" => make("Back", "Out", BACK),
            name => {
                let item = meta::enum_by_name("EasingStyle", name).map_err(|e| {
                    mlua::Error::runtime(format!(
                        "{e} Other choices: 'Auto', 'Constant', 'Overshoot', or {{x1, y1, x2, y2}}"
                    ))
                })?;
                make(&item.name, "InOut", BACK)
            }
        },
        mlua::Value::UserData(_) => make(&enum_from(v, "EasingStyle")?.name, "InOut", BACK),
        mlua::Value::Table(t) => {
            if let Ok(n) = t.sequence_values::<f64>().collect::<mlua::Result<Vec<_>>>()
                && !n.is_empty()
            {
                let [x1, y1, x2, y2] = n[..] else {
                    return Err(mlua::Error::runtime(
                        "A bezier curve needs 4 numbers: {x1, y1, x2, y2}",
                    ));
                };
                if !(0.0..=1.0).contains(&x1)
                    || !(0.0..=1.0).contains(&x2)
                    || !(y1 + y2).is_finite()
                {
                    return Err(mlua::Error::runtime(
                        "Bezier curve: x1 and x2 must be between 0 and 1",
                    ));
                }
                return Ok(Shape::Bezier([x1, y1, x2, y2]));
            }
            let pick = |name: &str, index: i64, ty: &str, default: &str| -> mlua::Result<String> {
                let mut v: mlua::Value = t.get(name)?;
                if v.is_nil() {
                    v = t.get(index)?;
                }
                if v.is_nil() {
                    Ok(default.into())
                } else {
                    Ok(enum_from(&v, ty)?.name)
                }
            };
            let overshoot: Option<f64> = t.get("Overshoot")?;
            let style = if overshoot.is_some() {
                "Back"
            } else {
                "Linear"
            };
            let direction = if overshoot.is_some() { "Out" } else { "InOut" };
            make(
                &pick("Style", 1, "EasingStyle", style)?,
                &pick("Direction", 2, "EasingDirection", direction)?,
                overshoot.unwrap_or(BACK),
            )
        }
        other => Err(wrong(
            other,
            "easing (Enum.EasingStyle, a name, or a bezier table)",
        )),
    }
}

fn bezier([x1, y1, x2, y2]: [f64; 4], x: f64) -> f64 {
    let at = |a: f64, b: f64, s: f64| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    // x always increases with s, so bisection always finds the answer.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = (low + high) / 2.0;
        if at(x1, x2, mid) < x {
            low = mid
        } else {
            high = mid
        }
    }
    at(y1, y2, (low + high) / 2.0)
}

#[derive(Clone)]
struct Key {
    time: f64,
    value: Value,
    parts: Option<Vec<f64>>,
    shape: Shape,
}

/// One F-curve: the list of keyframes for one property.
#[derive(Clone, Default)]
pub struct Curve {
    keys: Vec<Key>,
}
from_lua!(Curve, "Curve");

impl Curve {
    fn add(&mut self, time: f64, value: Value, shape: Shape) {
        let key = Key {
            parts: numbers(&value),
            time,
            value,
            shape,
        };
        let at = self.keys.partition_point(|k| k.time < time);
        if self.keys.get(at).is_some_and(|k| k.time == time) {
            self.keys[at] = key;
        } else {
            self.keys.insert(at, key);
        }
        // Quaternions q and -q are equal; pick the one that agrees so the rotation takes the
        // shortest path.
        for i in 1..self.keys.len() {
            let (before, after) = self.keys.split_at_mut(i);
            if let (Value::CFrame(_), Some(a), Some(b)) =
                (&after[0].value, &before[i - 1].parts, &mut after[0].parts)
                && a.len() == 7
                && (3..7).map(|j| a[j] * b[j]).sum::<f64>() < 0.0
            {
                b[3..].iter_mut().for_each(|n| *n = -*n);
            }
        }
    }

    pub fn at(&self, time: f64) -> Option<Value> {
        let i = self.keys.partition_point(|k| k.time <= time);
        let Some(a) = i.checked_sub(1).map(|i| &self.keys[i]) else {
            return self.keys.first().map(|k| k.value.clone());
        };
        let Some(b) = self.keys.get(i) else {
            return Some(a.value.clone());
        };
        let (Some(x), Some(y)) = (&a.parts, &b.parts) else {
            return Some(a.value.clone());
        };
        if x.len() != y.len() {
            return Some(a.value.clone());
        }
        let k = (time - a.time) / (b.time - a.time);
        let mix = |k: f64| {
            x.iter()
                .zip(y)
                .map(|(x, y)| x + (y - x) * k)
                .collect::<Vec<_>>()
        };
        let parts = match &a.shape {
            Shape::Constant => return Some(a.value.clone()),
            Shape::Bezier(points) => mix(bezier(*points, k)),
            Shape::Ease {
                style,
                direction,
                overshoot,
            } => mix(ease_with(style, direction, k, *overshoot).unwrap_or(k)),
            Shape::Auto => (0..x.len()).map(|c| self.hermite(i - 1, c, k)).collect(),
        };
        // Rotations use slerp so their speed is even; slerp is also right outside 0..1.
        if let (Value::CFrame(_), false) = (&a.value, a.shape == Shape::Auto) {
            let q = |n: &[f64]| Quat::from_xyzw(n[3] as f32, n[4] as f32, n[5] as f32, n[6] as f32);
            let turn = match &a.shape {
                Shape::Bezier(points) => bezier(*points, k),
                Shape::Ease {
                    style,
                    direction,
                    overshoot,
                } => ease_with(style, direction, k, *overshoot).unwrap_or(k),
                _ => k,
            };
            let spin = Mat3::from_quat(q(x).slerp(q(y), turn as f32).normalize());
            let p = Vec3::new(parts[0] as f32, parts[1] as f32, parts[2] as f32);
            return Some(Value::CFrame(cframe::build(spin, p)));
        }
        Some(rebuild(&a.value, &parts))
    }

    /// The slope at keyframe `i`; zero at peaks and valleys so the curve does not overshoot.
    fn slope(&self, i: usize, c: usize) -> f64 {
        let part = |i: usize| self.keys[i].parts.as_ref().and_then(|p| p.get(c)).copied();
        let (Some(a), Some(b), Some(d)) = (
            i.checked_sub(1).and_then(part),
            part(i),
            (i + 1 < self.keys.len()).then(|| part(i + 1)).flatten(),
        ) else {
            return 0.0;
        };
        let (h0, h1) = (
            self.keys[i].time - self.keys[i - 1].time,
            self.keys[i + 1].time - self.keys[i].time,
        );
        let (s0, s1) = ((b - a) / h0, (d - b) / h1);
        if s0 * s1 <= 0.0 {
            return 0.0;
        }
        // Weighted harmonic mean (Fritsch-Carlson): guaranteed to stay between the keyframes.
        let (w0, w1) = (2.0 * h1 + h0, h1 + 2.0 * h0);
        (w0 + w1) / (w0 / s0 + w1 / s1)
    }

    fn hermite(&self, i: usize, c: usize, k: f64) -> f64 {
        let part = |i: usize| self.keys[i].parts.as_ref().map_or(0.0, |p| p[c]);
        let h = self.keys[i + 1].time - self.keys[i].time;
        let (k2, k3) = (k * k, k * k * k);
        (2.0 * k3 - 3.0 * k2 + 1.0) * part(i)
            + (k3 - 2.0 * k2 + k) * h * self.slope(i, c)
            + (3.0 * k2 - 2.0 * k3) * part(i + 1)
            + (k3 - k2) * h * self.slope(i + 1, c)
    }
}

impl UserData for Curve {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Curve");
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        type KeyArgs = (f64, mlua::Value, mlua::Value);
        m.add_method_mut("Key", |lua, c, (time, value, easing): KeyArgs| {
            if !time.is_finite() {
                return Err(mlua::Error::runtime(
                    "A keyframe time must be an ordinary number",
                ));
            }
            let v = guess(&value, lua).ok_or_else(|| wrong(&value, "property value"))?;
            if let Some(first) = c.keys.first()
                && std::mem::discriminant(&first.value) != std::mem::discriminant(&v)
            {
                return Err(mlua::Error::runtime(format!(
                    "its value type differs from the other keyframes on this track ({})",
                    crate::types::type_name(&value)
                )));
            }
            c.add(time, v, shape(&easing)?);
            Ok(())
        });
        m.add_method("At", |lua, c, time: f64| match c.at(time) {
            Some(v) => to_lua(lua, &v),
            None => Ok(mlua::Value::Nil),
        });
        m.add_method("Length", |_, c, ()| {
            Ok(c.keys.last().map_or(0.0, |k| k.time))
        });
        m.add_method("Times", |_, c, ()| {
            Ok(c.keys.iter().map(|k| k.time).collect::<Vec<_>>())
        });
    }
}

/// `TweenService:GetValue(alpha, style, direction)`.
fn get_value(
    _: &Lua,
    (alpha, style, direction): (f64, mlua::Value, mlua::Value),
) -> mlua::Result<f64> {
    let style = enum_from(&style, "EasingStyle")?;
    let direction = enum_from(&direction, "EasingDirection")?;
    ease(&style.name, &direction.name, alpha)
        .ok_or_else(|| mlua::Error::runtime(format!("{} is not supported yet", E(style).0.name)))
}

pub fn install(lua: &Lua, r: &mlua::Table) -> mlua::Result<()> {
    r.set("easeValue", lua.create_function(get_value)?)?;
    // Unknown styles become linear.
    r.set(
        "ease",
        lua.create_function(|_, (style, direction, t): (String, String, f64)| {
            Ok(ease(&style, &direction, t).unwrap_or(t))
        })?,
    )?;
    r.set("curve", lua.create_function(|_, ()| Ok(Curve::default()))?)?;
    Ok(())
}
