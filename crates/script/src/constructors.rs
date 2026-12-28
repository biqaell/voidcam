//! Global tables that create data types: `Vector2.new`, `Color3.fromRGB`, `UDim2.fromScale`, and
//! others.

use crate::meta;
use crate::types::*;
use mlua::{FromLua, Lua, Table, Variadic};
use panggung_core::glam::Vec2;
use panggung_core::{Color3, ColorKey, NumberKey, UDim, UDim2};
use rbx_types::BrickColor;
use std::cell::Cell;

fn check_times(times: impl Iterator<Item = f32> + Clone, what: &str) -> mlua::Result<()> {
    let bad = |why: &str| Err(mlua::Error::runtime(format!("{what}: {why}")));
    if times.clone().count() < 2 {
        return bad("needs at least 2 points");
    }
    if times.clone().next() != Some(0.0) || times.clone().last() != Some(1.0) {
        return bad("the first point must be at time 0 and the last at time 1");
    }
    if times
        .clone()
        .zip(times.skip(1))
        .any(|(a, b)| a > b || a.is_nan() || b.is_nan())
    {
        return bad("point times must be in increasing order");
    }
    Ok(())
}

pub fn install(lua: &Lua) -> mlua::Result<()> {
    let g = lua.globals();
    let table = |name: &str| -> mlua::Result<Table> {
        let t = lua.create_table()?;
        g.set(name, &t)?;
        Ok(t)
    };

    let t = table("Vector2")?;
    t.set(
        "new",
        lua.create_function(|_, (x, y): (Option<f32>, Option<f32>)| {
            Ok(V2(Vec2::new(x.unwrap_or(0.0), y.unwrap_or(0.0))))
        })?,
    )?;
    for (name, v) in [
        ("zero", Vec2::ZERO),
        ("one", Vec2::ONE),
        ("xAxis", Vec2::X),
        ("yAxis", Vec2::Y),
    ] {
        t.set(name, V2(v))?;
    }

    let t = table("Color3")?;
    t.set(
        "new",
        lua.create_function(|_, (r, g, b): (Option<f32>, Option<f32>, Option<f32>)| {
            Ok(C3(Color3::new(
                r.unwrap_or(0.0),
                g.unwrap_or(0.0),
                b.unwrap_or(0.0),
            )))
        })?,
    )?;
    t.set(
        "fromRGB",
        lua.create_function(|_, (r, g, b): (Option<f32>, Option<f32>, Option<f32>)| {
            let f = |v: Option<f32>| v.unwrap_or(0.0) / 255.0;
            Ok(C3(Color3::new(f(r), f(g), f(b))))
        })?,
    )?;
    t.set(
        "fromHSV",
        lua.create_function(|_, (h, s, v): (f32, f32, f32)| Ok(C3(from_hsv(h, s, v))))?,
    )?;
    t.set("toHSV", lua.create_function(|_, c: C3| Ok(hsv(c.0)))?)?;
    t.set(
        "fromHex",
        lua.create_function(|_, text: String| {
            let hex = text.trim_start_matches('#');
            let long: String = if hex.len() == 3 {
                hex.chars().flat_map(|c| [c, c]).collect()
            } else {
                hex.into()
            };
            match u32::from_str_radix(&long, 16) {
                Ok(n) if long.len() == 6 => {
                    let f = |shift: u32| ((n >> shift) & 255) as f32 / 255.0;
                    Ok(C3(Color3::new(f(16), f(8), f(0))))
                }
                _ => Err(mlua::Error::runtime(format!(
                    "'{text}' is not a hex color; a correct example: #FF8800"
                ))),
            }
        })?,
    )?;

    let t = table("UDim")?;
    t.set(
        "new",
        lua.create_function(|_, (s, o): (Option<f32>, Option<f32>)| {
            Ok(Ud(UDim {
                scale: s.unwrap_or(0.0),
                offset: o.unwrap_or(0.0),
            }))
        })?,
    )?;
    let t = table("UDim2")?;
    let d = |scale: f32, offset: f32| UDim { scale, offset };
    t.set(
        "new",
        lua.create_function(move |lua, a: Variadic<mlua::Value>| match a.len() {
            0 => Ok(Ud2(UDim2::default())),
            2 => Ok(Ud2(UDim2 {
                x: Ud::from_lua(a[0].clone(), lua)?.0,
                y: Ud::from_lua(a[1].clone(), lua)?.0,
            })),
            4 => {
                let n =
                    |i: usize| f32::from_lua(a[i].clone(), lua).map_err(|_| wrong(&a[i], "number"));
                Ok(Ud2(UDim2 {
                    x: d(n(0)?, n(1)?),
                    y: d(n(2)?, n(3)?),
                }))
            }
            n => Err(mlua::Error::runtime(format!(
                "UDim2.new takes 0, 2, or 4 values, got {n}"
            ))),
        })?,
    )?;
    t.set(
        "fromScale",
        lua.create_function(move |_, (x, y): (f32, f32)| {
            Ok(Ud2(UDim2 {
                x: d(x, 0.0),
                y: d(y, 0.0),
            }))
        })?,
    )?;
    t.set(
        "fromOffset",
        lua.create_function(move |_, (x, y): (f32, f32)| {
            Ok(Ud2(UDim2 {
                x: d(0.0, x),
                y: d(0.0, y),
            }))
        })?,
    )?;

    table("NumberRange")?.set(
        "new",
        lua.create_function(|_, (a, b): (f32, Option<f32>)| {
            let b = b.unwrap_or(a);
            if a > b {
                return Err(mlua::Error::runtime(
                    "NumberRange.new: the first value must be the smaller one",
                ));
            }
            Ok(Range(a, b))
        })?,
    )?;
    table("NumberSequenceKeypoint")?.set(
        "new",
        lua.create_function(|_, (time, value, envelope): (f32, f32, Option<f32>)| {
            Ok(NKey(NumberKey {
                time,
                value,
                envelope: envelope.unwrap_or(0.0),
            }))
        })?,
    )?;
    table("ColorSequenceKeypoint")?.set(
        "new",
        lua.create_function(|_, (time, c): (f32, C3)| Ok(CKey(ColorKey { time, color: c.0 })))?,
    )?;
    table("NumberSequence")?.set(
        "new",
        lua.create_function(|lua, (a, b): (mlua::Value, Option<f32>)| {
            let key = |time, value| NumberKey {
                time,
                value,
                envelope: 0.0,
            };
            if let mlua::Value::Table(t) = &a {
                let keys = t
                    .sequence_values::<NKey>()
                    .map(|k| Ok(k?.0))
                    .collect::<mlua::Result<Vec<_>>>()?;
                check_times(keys.iter().map(|k| k.time), "NumberSequence.new")?;
                return Ok(Numbers(keys));
            }
            let first = f32::from_lua(a.clone(), lua)
                .map_err(|_| wrong(&a, "number or a table of NumberSequenceKeypoint"))?;
            Ok(Numbers(vec![key(0.0, first), key(1.0, b.unwrap_or(first))]))
        })?,
    )?;
    table("ColorSequence")?.set(
        "new",
        lua.create_function(|lua, (a, b): (mlua::Value, Option<C3>)| {
            if let mlua::Value::Table(t) = &a {
                let keys = t
                    .sequence_values::<CKey>()
                    .map(|k| Ok(k?.0))
                    .collect::<mlua::Result<Vec<_>>>()?;
                check_times(keys.iter().map(|k| k.time), "ColorSequence.new")?;
                return Ok(Colors(keys));
            }
            let first = C3::from_lua(a.clone(), lua)
                .map_err(|_| wrong(&a, "Color3 or a table of ColorSequenceKeypoint"))?
                .0;
            let last = b.map_or(first, |c| c.0);
            Ok(Colors(vec![
                ColorKey {
                    time: 0.0,
                    color: first,
                },
                ColorKey {
                    time: 1.0,
                    color: last,
                },
            ]))
        })?,
    )?;

    let t = table("Rect")?;
    t.set(
        "new",
        lua.create_function(|lua, a: Variadic<mlua::Value>| {
            if a.len() == 2 {
                let v = |i: usize| V2::from_lua(a[i].clone(), lua);
                return Ok(Box2(v(0)?.0, v(1)?.0));
            }
            let n = |i: usize| a.get(i).and_then(number).unwrap_or(0.0) as f32;
            Ok(Box2(Vec2::new(n(0), n(1)), Vec2::new(n(2), n(3))))
        })?,
    )?;
    let t = table("Font")?;
    let face = |family: String, weight: mlua::Value, style: mlua::Value| {
        let weight = match weight {
            mlua::Value::Nil => {
                meta::enum_by_name("FontWeight", "Regular").map_err(mlua::Error::runtime)?
            }
            v => enum_from(&v, "FontWeight")?,
        };
        let italic = !style.is_nil() && enum_from(&style, "FontStyle")?.name == "Italic";
        Ok::<_, mlua::Error>(Face {
            family,
            weight,
            italic,
        })
    };
    type FaceArgs = (String, mlua::Value, mlua::Value);
    for name in ["new", "fromName"] {
        t.set(
            name,
            lua.create_function(move |_, (f, w, s): FaceArgs| face(f, w, s))?,
        )?;
    }
    t.set(
        "fromEnum",
        lua.create_function(move |_, font: mlua::Value| {
            let name = enum_from(&font, "Font")?.name;
            let (name, italic) = match name.strip_suffix("Italic") {
                Some(rest) => (rest.to_string(), true),
                None => (name, false),
            };
            let tails = [
                ("Bold", "Bold"),
                ("Semibold", "SemiBold"),
                ("Medium", "Medium"),
                ("Black", "Heavy"),
                ("Light", "Light"),
            ];
            let (family, weight) = tails
                .iter()
                .find_map(|(tail, w)| Some((name.strip_suffix(tail)?.to_string(), *w)))
                .unwrap_or((name, "Regular"));
            let weight = meta::enum_by_name("FontWeight", weight).map_err(mlua::Error::runtime)?;
            Ok(Face {
                family,
                weight,
                italic,
            })
        })?,
    )?;

    type InfoArgs = (
        Option<f64>,
        mlua::Value,
        mlua::Value,
        Option<f64>,
        Option<bool>,
        Option<f64>,
    );
    table("TweenInfo")?.set("new", lua.create_function(
        |_, (time, style, direction, repeats, reverses, delay): InfoArgs| {
            let pick = |v: &mlua::Value, ty: &str, default: &str| match v {
                mlua::Value::Nil => meta::enum_by_name(ty, default).map_err(mlua::Error::runtime),
                v => enum_from(v, ty),
            };
            let style = pick(&style, "EasingStyle", "Quad")?;
            if crate::ease::ease(&style.name, "In", 0.5).is_none() {
                return Err(mlua::Error::runtime(format!(
                    "EasingStyle.{} is not supported by TweenInfo yet; use Timeline with a bezier curve", style.name
                )));
            }
            let (time, delay) = (time.unwrap_or(1.0), delay.unwrap_or(0.0));
            if !(time >= 0.0 && delay >= 0.0) {
                return Err(mlua::Error::runtime("TweenInfo.new: time and delay cannot be negative"));
            }
            // `math.huge` is commonly used for endless tweens, which Roblox writes as -1.
            let repeats = match repeats.unwrap_or(0.0) {
                n if n.is_nan() => {
                    return Err(mlua::Error::runtime(
                        "TweenInfo.new: the repeat count is not a number; use -1 for endless",
                    ));
                }
                n if n < 0.0 || n >= f64::from(i32::MAX) => -1,
                n => n as i32,
            };
            Ok(TweenInfo {
                time,
                style,
                direction: pick(&direction, "EasingDirection", "Out")?,
                repeats,
                reverses: reverses.unwrap_or(false),
                delay,
            })
        },
    )?)?;

    let count = Cell::new(0u64);
    table("Random")?.set(
        "new",
        lua.create_function(move |_, seed: Option<f64>| {
            // Without a seed: each object differs, but the sequence is the same every time the
            // scene runs.
            count.set(count.get() + 1);
            Ok(Random::new(
                seed.map_or(0x5EED_0000 + count.get(), |s| s as i64 as u64),
            ))
        })?,
    )?;

    let t = table("BrickColor")?;
    t.set(
        "new",
        lua.create_function(|lua, a: Variadic<mlua::Value>| {
            let first = a.first().cloned().unwrap_or(mlua::Value::Nil);
            if a.len() == 3 {
                let n = |i: usize| f32::from_lua(a[i].clone(), lua);
                return Ok(Brick(nearest_brick(Color3::new(n(0)?, n(1)?, n(2)?))));
            }
            match &first {
                mlua::Value::String(s) => {
                    let name = s.to_string_lossy();
                    BrickColor::from_name(&name)
                        .map(Brick)
                        .ok_or_else(|| mlua::Error::runtime(format!("Unknown BrickColor '{name}'")))
                }
                mlua::Value::Number(_) | mlua::Value::Integer(_) => {
                    let n = number(&first).unwrap_or(0.0);
                    BrickColor::from_number(n as u16).map(Brick).ok_or_else(|| {
                        mlua::Error::runtime(format!("There is no BrickColor number {n}"))
                    })
                }
                _ => Ok(Brick(nearest_brick(C3::from_lua(first, lua)?.0))),
            }
        })?,
    )?;
    for (short, name) in [
        ("White", "White"),
        ("Gray", "Medium stone grey"),
        ("DarkGray", "Dark stone grey"),
        ("Black", "Black"),
        ("Red", "Bright red"),
        ("Yellow", "Bright yellow"),
        ("Green", "Dark green"),
        ("Blue", "Bright blue"),
    ] {
        t.set(
            short,
            lua.create_function(move |_, ()| {
                Ok(Brick(
                    BrickColor::from_name(name).unwrap_or_else(|| nearest_brick(Color3::WHITE)),
                ))
            })?,
        )?;
    }
    g.set("Enum", Enums)
}
