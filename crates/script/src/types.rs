//! Roblox data types in Luau and their conversion from/to `Value`.

use crate::cframe::CF;
use crate::instance::I;
use crate::meta::{self, Kind};
use crate::state;
use mlua::{FromLua, IntoLua, Lua, MetaMethod, Table, UserData, UserDataFields, UserDataMethods};
use panggung_core::glam::{Vec2, Vec3};
use panggung_core::{Color3, ColorKey, EnumItem, NumberKey, UDim, UDim2, Value};
use rbx_types::BrickColor;
use std::cell::Cell;

mod members;

pub fn type_name(v: &mlua::Value) -> String {
    match v {
        mlua::Value::UserData(u) => u
            .type_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_else(|_| "userdata".into()),
        mlua::Value::Vector(_) => "Vector3".into(),
        mlua::Value::Integer(_) => "number".into(),
        other => other.type_name().into(),
    }
}

pub fn number(v: &mlua::Value) -> Option<f64> {
    match v {
        mlua::Value::Number(n) => Some(*n),
        mlua::Value::Integer(n) => Some(*n as f64),
        _ => None,
    }
}

pub fn wrong(v: &mlua::Value, want: &str) -> mlua::Error {
    mlua::Error::runtime(format!("needs {want}, got {}", type_name(v)))
}

macro_rules! from_lua {
    ($t:ty, $name:literal) => {
        impl mlua::FromLua for $t {
            fn from_lua(v: mlua::Value, _: &mlua::Lua) -> mlua::Result<Self> {
                if let mlua::Value::UserData(u) = &v
                    && let Ok(x) = u.borrow::<$t>()
                {
                    return Ok(x.clone());
                }
                Err($crate::types::wrong(&v, $name))
            }
        }
    };
}
pub(crate) use from_lua;

/// `Vector3` uses Luau's built-in vector so it is fast and `==` compares its contents.
#[derive(Clone, Copy)]
pub struct V3(pub Vec3);
impl IntoLua for V3 {
    fn into_lua(self, _: &Lua) -> mlua::Result<mlua::Value> {
        Ok(mlua::Value::Vector(mlua::Vector::new(
            self.0.x, self.0.y, self.0.z,
        )))
    }
}
impl FromLua for V3 {
    fn from_lua(v: mlua::Value, _: &Lua) -> mlua::Result<Self> {
        match v {
            mlua::Value::Vector(v) => Ok(V3(Vec3::new(v.x(), v.y(), v.z()))),
            other => Err(wrong(&other, "Vector3")),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct V2(pub Vec2);
from_lua!(V2, "Vector2");
#[derive(Clone, Copy, PartialEq)]
pub struct C3(pub Color3);
from_lua!(C3, "Color3");
#[derive(Clone, Copy, PartialEq)]
pub struct Ud(pub UDim);
from_lua!(Ud, "UDim");
#[derive(Clone, Copy, PartialEq)]
pub struct Ud2(pub UDim2);
from_lua!(Ud2, "UDim2");
#[derive(Clone, Copy, PartialEq)]
pub struct Range(pub f32, pub f32);
from_lua!(Range, "NumberRange");
#[derive(Clone, PartialEq)]
pub struct Numbers(pub Vec<NumberKey>);
from_lua!(Numbers, "NumberSequence");
#[derive(Clone, PartialEq)]
pub struct Colors(pub Vec<ColorKey>);
from_lua!(Colors, "ColorSequence");
#[derive(Clone, Copy, PartialEq)]
pub struct NKey(pub NumberKey);
from_lua!(NKey, "NumberSequenceKeypoint");
#[derive(Clone, Copy, PartialEq)]
pub struct CKey(pub ColorKey);
from_lua!(CKey, "ColorSequenceKeypoint");
#[derive(Clone, PartialEq)]
pub struct E(pub EnumItem);
from_lua!(E, "EnumItem");
#[derive(Clone, Copy, PartialEq)]
pub struct Brick(pub BrickColor);
from_lua!(Brick, "BrickColor");
/// `Font.new(...)`; stored as text that the `gui` crate reads.
#[derive(Clone, PartialEq)]
pub struct Face {
    pub family: String,
    pub weight: EnumItem,
    pub italic: bool,
}
from_lua!(Face, "Font");

impl Face {
    pub fn text(&self) -> String {
        let italic = if self.italic { ", Italic" } else { "" };
        format!("{}, {}{italic}", self.family, self.weight.name)
    }
    pub fn parse(text: &str) -> Self {
        let mut parts = text.split(',').map(str::trim);
        let family = parts.next().unwrap_or("").into();
        let rest: Vec<&str> = parts.collect();
        let weight = rest
            .iter()
            .find_map(|p| meta::enum_by_name("FontWeight", p).ok());
        let regular = || EnumItem {
            ty: "FontWeight".into(),
            name: "Regular".into(),
            value: 400,
        };
        Self {
            family,
            weight: weight.unwrap_or_else(regular),
            italic: rest.contains(&"Italic"),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Box2(pub Vec2, pub Vec2);
from_lua!(Box2, "Rect");

struct EnumType(&'static str);
pub struct Enums;

#[derive(Clone, PartialEq)]
pub struct TweenInfo {
    pub time: f64,
    pub style: EnumItem,
    pub direction: EnumItem,
    pub repeats: i32,
    pub reverses: bool,
    pub delay: f64,
}
from_lua!(TweenInfo, "TweenInfo");

/// PCG32; the same seed always gives the same sequence.
#[derive(Clone)]
pub struct Random(Cell<u64>);
from_lua!(Random, "Random");

impl Random {
    pub fn new(seed: u64) -> Self {
        let r = Self(Cell::new(0));
        r.next();
        r.0.set(r.0.get().wrapping_add(seed));
        r.next();
        r
    }
    fn next(&self) -> u32 {
        let old = self.0.get();
        self.0
            .set(old.wrapping_mul(6364136223846793005).wrapping_add(105));
        let x = (((old >> 18) ^ old) >> 27) as u32;
        x.rotate_right((old >> 59) as u32)
    }
    fn unit(&self) -> f64 {
        let bits = (u64::from(self.next()) << 32) | u64::from(self.next());
        (bits >> 11) as f64 / (1u64 << 53) as f64
    }
    /// An integer min..=max.
    fn integer(&self, min: i64, max: i64) -> i64 {
        let span = max.wrapping_sub(min) as u64 as f64 + 1.0;
        min.saturating_add((self.unit() * span) as i64).min(max)
    }
}

pub fn to_lua(lua: &Lua, v: &Value) -> mlua::Result<mlua::Value> {
    match v {
        Value::Nil | Value::Ref(None) => Ok(mlua::Value::Nil),
        Value::Bool(v) => v.into_lua(lua),
        Value::Number(v) => v.into_lua(lua),
        Value::String(v) => v.as_str().into_lua(lua),
        Value::Vector2(v) => V2(*v).into_lua(lua),
        Value::Vector3(v) => V3(*v).into_lua(lua),
        Value::CFrame(v) => CF(*v).into_lua(lua),
        Value::Color3(v) => C3(*v).into_lua(lua),
        Value::UDim(v) => Ud(*v).into_lua(lua),
        Value::UDim2(v) => Ud2(*v).into_lua(lua),
        Value::NumberRange(a, b) => Range(*a, *b).into_lua(lua),
        Value::NumberSequence(v) => Numbers(v.clone()).into_lua(lua),
        Value::ColorSequence(v) => Colors(v.clone()).into_lua(lua),
        Value::Enum(v) => enum_item(lua, v),
        Value::Ref(Some(id)) => state(lua).instance(lua, *id),
    }
}

/// The same enum member is always the same userdata, so `==` and table keys work.
pub fn enum_item(lua: &Lua, v: &EnumItem) -> mlua::Result<mlua::Value> {
    let st = state(lua);
    if let Some(u) = st.enums.borrow().get(&v.ty).and_then(|t| t.get(&v.name)) {
        return Ok(mlua::Value::UserData(u.clone()));
    }
    let u = lua.create_userdata(E(v.clone()))?;
    st.enums
        .borrow_mut()
        .entry(v.ty.clone())
        .or_default()
        .insert(v.name.clone(), u.clone());
    Ok(mlua::Value::UserData(u))
}

/// Guess the type from the value, for attributes and Timeline.
pub fn guess(v: &mlua::Value, lua: &Lua) -> Option<Value> {
    let kinds = match v {
        mlua::Value::Nil => return Some(Value::Nil),
        mlua::Value::Boolean(b) => return Some(Value::Bool(*b)),
        mlua::Value::Number(n) => return Some(Value::Number(*n)),
        mlua::Value::Integer(n) => return Some(Value::Number(*n as f64)),
        mlua::Value::String(_) => &[Kind::String][..],
        mlua::Value::UserData(u) => {
            if let Ok(e) = u.borrow::<E>() {
                return Some(Value::Enum(e.0.clone()));
            }
            &[
                Kind::CFrame,
                Kind::Color3,
                Kind::Vector2,
                Kind::UDim2,
                Kind::UDim,
                Kind::NumberRange,
                Kind::NumberSequence,
                Kind::ColorSequence,
                Kind::Ref,
            ][..]
        }
        mlua::Value::Vector(_) => &[Kind::Vector3][..],
        _ => return None,
    };
    kinds.iter().find_map(|k| from_lua_as(v, *k, lua).ok())
}

const MAX_TEXT: usize = 1 << 20;

pub fn from_lua_as(v: &mlua::Value, kind: Kind, lua: &Lua) -> mlua::Result<Value> {
    fn get<T: FromLua>(v: &mlua::Value, lua: &Lua) -> mlua::Result<T> {
        T::from_lua(v.clone(), lua)
    }
    Ok(match kind {
        Kind::Bool => match v {
            mlua::Value::Boolean(b) => Value::Bool(*b),
            _ => return Err(wrong(v, "boolean")),
        },
        Kind::Number | Kind::Int => {
            let n = get::<f64>(v, lua).map_err(|_| wrong(v, "number"))?;
            Value::Number(if kind == Kind::Int { n.trunc() } else { n })
        }
        Kind::String | Kind::Content => match v {
            mlua::Value::String(s) if s.as_bytes().len() > MAX_TEXT => {
                return Err(mlua::Error::runtime(
                    "text longer than 1 MB cannot be stored in a property",
                ));
            }
            mlua::Value::String(s) => Value::String(s.to_string_lossy()),
            mlua::Value::Number(_) | mlua::Value::Integer(_) => Value::String(v.to_string()?),
            _ => return Err(wrong(v, "string")),
        },
        Kind::Vector2 => Value::Vector2(get::<V2>(v, lua)?.0),
        Kind::Vector3 => Value::Vector3(get::<V3>(v, lua)?.0),
        Kind::CFrame => Value::CFrame(get::<CF>(v, lua)?.0),
        Kind::Color3 | Kind::BrickColor => {
            if let Ok(b) = get::<Brick>(v, lua) {
                Value::Color3(brick_color(b.0))
            } else {
                let want = if kind == Kind::Color3 {
                    "Color3"
                } else {
                    "BrickColor"
                };
                Value::Color3(get::<C3>(v, lua).map_err(|_| wrong(v, want))?.0)
            }
        }
        Kind::UDim => Value::UDim(get::<Ud>(v, lua)?.0),
        Kind::UDim2 => Value::UDim2(get::<Ud2>(v, lua)?.0),
        Kind::NumberRange => {
            let r = get::<Range>(v, lua)?;
            Value::NumberRange(r.0, r.1)
        }
        Kind::NumberSequence => Value::NumberSequence(get::<Numbers>(v, lua)?.0),
        Kind::ColorSequence => Value::ColorSequence(get::<Colors>(v, lua)?.0),
        Kind::Enum(ty) => Value::Enum(enum_from(v, ty)?),
        Kind::Font => Value::String(match v {
            mlua::Value::String(s) => Face::parse(&s.to_string_lossy()).text(),
            _ => get::<Face>(v, lua)?.text(),
        }),
        Kind::Rect => {
            let r = get::<Box2>(v, lua)?;
            Value::String(format!("{}, {}, {}, {}", r.0.x, r.0.y, r.1.x, r.1.y))
        }
        Kind::Ref => match v {
            mlua::Value::Nil => Value::Ref(None),
            _ => Value::Ref(Some(get::<I>(v, lua)?.0)),
        },
        Kind::Unsupported(why) => {
            return Err(mlua::Error::runtime(format!("not supported yet: {why}")));
        }
    })
}

/// Like Roblox: an EnumItem, its name, or its number are all accepted.
pub fn enum_from(v: &mlua::Value, ty: &str) -> mlua::Result<EnumItem> {
    let bad = |e: panggung_core::Error| mlua::Error::runtime(e);
    match v {
        mlua::Value::UserData(u) if u.is::<E>() => {
            let e = u.borrow::<E>()?;
            if e.0.ty == ty {
                Ok(e.0.clone())
            } else {
                Err(mlua::Error::runtime(format!(
                    "needs Enum.{ty}, got Enum.{}.{}",
                    e.0.ty, e.0.name
                )))
            }
        }
        mlua::Value::String(s) => meta::enum_by_name(ty, &s.to_string_lossy()).map_err(bad),
        mlua::Value::Number(_) | mlua::Value::Integer(_) => {
            let n = number(v).unwrap_or(-1.0);
            meta::enum_by_value(ty, n as u32)
                .filter(|_| n >= 0.0)
                .ok_or_else(|| mlua::Error::runtime(format!("Enum.{ty} has no value {n}")))
        }
        _ => Err(wrong(v, &format!("Enum.{ty}"))),
    }
}

pub fn brick_color(b: BrickColor) -> Color3 {
    let c: rbx_types::Color3 = b.to_color3uint8().into();
    Color3::new(c.r, c.g, c.b)
}

/// The BrickColor closest to this color.
pub fn nearest_brick(c: Color3) -> BrickColor {
    let far = |b: &BrickColor| {
        let d = brick_color(*b);
        (d.r - c.r).powi(2) + (d.g - c.g).powi(2) + (d.b - c.b).powi(2)
    };
    (1..=1032)
        .filter_map(BrickColor::from_number)
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .expect("the BrickColor palette is not empty")
}

pub fn hsv(c: Color3) -> (f32, f32, f32) {
    let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == c.r {
        ((c.g - c.b) / d).rem_euclid(6.0)
    } else if max == c.g {
        (c.b - c.r) / d + 2.0
    } else {
        (c.r - c.g) / d + 4.0
    };
    (h / 6.0, if max == 0.0 { 0.0 } else { d / max }, max)
}

pub fn from_hsv(h: f32, s: f32, v: f32) -> Color3 {
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    Color3::new(f(5.0), f(3.0), f(1.0))
}
