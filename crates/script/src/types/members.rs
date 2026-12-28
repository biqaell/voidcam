//! Members and operators of each data type in Luau.

use super::*;

macro_rules! show {
    ($m:ident, |$v:ident| $($arg:tt)*) => {
        $m.add_meta_method(MetaMethod::ToString, |_, $v, ()| Ok(format!($($arg)*)));
    };
}
macro_rules! equal {
    ($m:ident) => {
        $m.add_meta_function(MetaMethod::Eq, |_, (a, b): (Self, Self)| Ok(a == b));
    };
}

impl UserData for V2 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Vector2");
        for n in ["X", "x"] {
            f.add_field_method_get(n, |_, v| Ok(v.0.x));
        }
        for n in ["Y", "y"] {
            f.add_field_method_get(n, |_, v| Ok(v.0.y));
        }
        for n in ["Magnitude", "magnitude"] {
            f.add_field_method_get(n, |_, v| Ok(v.0.length()));
        }
        for n in ["Unit", "unit"] {
            f.add_field_method_get(n, |_, v| Ok(V2(v.0.normalize_or_zero())));
        }
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Dot", |_, v, o: V2| Ok(v.0.dot(o.0)));
        m.add_method("Cross", |_, v, o: V2| Ok(v.0.perp_dot(o.0)));
        m.add_method("Lerp", |_, v, (o, k): (V2, f32)| Ok(V2(v.0.lerp(o.0, k))));
        m.add_method("Max", |_, v, o: V2| Ok(V2(v.0.max(o.0))));
        m.add_method("Min", |_, v, o: V2| Ok(V2(v.0.min(o.0))));
        m.add_method("Abs", |_, v, ()| Ok(V2(v.0.abs())));
        m.add_method("Floor", |_, v, ()| Ok(V2(v.0.floor())));
        m.add_method("Ceil", |_, v, ()| Ok(V2(v.0.ceil())));
        m.add_method("Sign", |_, v, ()| {
            let sign = |n: f32| if n == 0.0 { 0.0 } else { n.signum() };
            Ok(V2(Vec2::new(sign(v.0.x), sign(v.0.y))))
        });
        m.add_method("Angle", |_, v, (o, signed): (V2, Option<bool>)| {
            let a = v.0.angle_to(o.0);
            Ok(if signed == Some(true) { a } else { a.abs() })
        });
        m.add_method("FuzzyEq", |_, v, (o, e): (V2, Option<f32>)| {
            Ok(v.0.abs_diff_eq(o.0, e.unwrap_or(1e-5)))
        });
        m.add_meta_function(MetaMethod::Add, |_, (a, b): (V2, V2)| Ok(V2(a.0 + b.0)));
        m.add_meta_function(MetaMethod::Sub, |_, (a, b): (V2, V2)| Ok(V2(a.0 - b.0)));
        m.add_meta_method(MetaMethod::Unm, |_, v, ()| Ok(V2(-v.0)));
        let scalar = |v: mlua::Value, lua: &Lua| match number(&v) {
            Some(n) => Ok(Vec2::splat(n as f32)),
            None => V2::from_lua(v, lua).map(|v| v.0),
        };
        m.add_meta_function(
            MetaMethod::Mul,
            move |lua, (a, b): (mlua::Value, mlua::Value)| {
                Ok(V2(scalar(a, lua)? * scalar(b, lua)?))
            },
        );
        m.add_meta_function(
            MetaMethod::Div,
            move |lua, (a, b): (mlua::Value, mlua::Value)| {
                Ok(V2(scalar(a, lua)? / scalar(b, lua)?))
            },
        );
        m.add_meta_function(
            MetaMethod::IDiv,
            move |lua, (a, b): (mlua::Value, mlua::Value)| {
                Ok(V2((scalar(a, lua)? / scalar(b, lua)?).floor()))
            },
        );
        equal!(m);
        show!(m, |v| "{}, {}", v.0.x, v.0.y);
    }
}

impl UserData for C3 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Color3");
        for n in ["R", "r"] {
            f.add_field_method_get(n, |_, c| Ok(c.0.r));
        }
        for n in ["G", "g"] {
            f.add_field_method_get(n, |_, c| Ok(c.0.g));
        }
        for n in ["B", "b"] {
            f.add_field_method_get(n, |_, c| Ok(c.0.b));
        }
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Lerp", |_, c, (o, k): (C3, f32)| Ok(C3(c.0.lerp(o.0, k))));
        m.add_method("ToHSV", |_, c, ()| Ok(hsv(c.0)));
        m.add_method("ToHex", |_, c, ()| {
            let f = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            Ok(format!("{:02X}{:02X}{:02X}", f(c.0.r), f(c.0.g), f(c.0.b)))
        });
        equal!(m);
        show!(m, |c| "{}, {}, {}", c.0.r, c.0.g, c.0.b);
    }
}

fn add_dim(a: UDim, b: UDim, sign: f32) -> UDim {
    UDim {
        scale: a.scale + b.scale * sign,
        offset: a.offset + b.offset * sign,
    }
}

impl UserData for Ud {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "UDim");
        f.add_field_method_get("Scale", |_, u| Ok(u.0.scale));
        f.add_field_method_get("Offset", |_, u| Ok(u.0.offset));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_function(MetaMethod::Add, |_, (a, b): (Ud, Ud)| {
            Ok(Ud(add_dim(a.0, b.0, 1.0)))
        });
        m.add_meta_function(MetaMethod::Sub, |_, (a, b): (Ud, Ud)| {
            Ok(Ud(add_dim(a.0, b.0, -1.0)))
        });
        m.add_meta_method(MetaMethod::Unm, |_, a, ()| {
            Ok(Ud(add_dim(UDim::default(), a.0, -1.0)))
        });
        equal!(m);
        show!(m, |u| "{}, {}", u.0.scale, u.0.offset);
    }
}

impl UserData for Ud2 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "UDim2");
        for n in ["X", "Width"] {
            f.add_field_method_get(n, |_, u| Ok(Ud(u.0.x)));
        }
        for n in ["Y", "Height"] {
            f.add_field_method_get(n, |_, u| Ok(Ud(u.0.y)));
        }
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        let add = |a: UDim2, b: UDim2, s| {
            Ud2(UDim2 {
                x: add_dim(a.x, b.x, s),
                y: add_dim(a.y, b.y, s),
            })
        };
        m.add_method("Lerp", |_, a, (b, k): (Ud2, f32)| {
            let mix = |a: UDim, b: UDim| UDim {
                scale: a.scale + (b.scale - a.scale) * k,
                offset: a.offset + (b.offset - a.offset) * k,
            };
            Ok(Ud2(UDim2 {
                x: mix(a.0.x, b.0.x),
                y: mix(a.0.y, b.0.y),
            }))
        });
        m.add_meta_function(MetaMethod::Add, move |_, (a, b): (Ud2, Ud2)| {
            Ok(add(a.0, b.0, 1.0))
        });
        m.add_meta_function(MetaMethod::Sub, move |_, (a, b): (Ud2, Ud2)| {
            Ok(add(a.0, b.0, -1.0))
        });
        m.add_meta_method(MetaMethod::Unm, move |_, a, ()| {
            Ok(add(UDim2::default(), a.0, -1.0))
        });
        equal!(m);
        show!(
            m,
            |u| "{{{}, {}}}, {{{}, {}}}",
            u.0.x.scale,
            u.0.x.offset,
            u.0.y.scale,
            u.0.y.offset
        );
    }
}

impl UserData for Range {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "NumberRange");
        f.add_field_method_get("Min", |_, r| Ok(r.0));
        f.add_field_method_get("Max", |_, r| Ok(r.1));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        show!(m, |r| "{} {}", r.0, r.1);
    }
}

impl UserData for Face {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Font");
        f.add_field_method_get("Family", |_, v| Ok(v.family.clone()));
        f.add_field_method_get("Weight", |lua, v| enum_item(lua, &v.weight));
        f.add_field_method_get("Bold", |_, v| Ok(v.weight.value >= 600));
        f.add_field_method_get("Style", |lua, v| {
            let name = if v.italic { "Italic" } else { "Normal" };
            enum_item(
                lua,
                &meta::enum_by_name("FontStyle", name).map_err(mlua::Error::runtime)?,
            )
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        show!(m, |v| "{}", v.text());
    }
}

impl UserData for Box2 {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Rect");
        f.add_field_method_get("Min", |_, r| Ok(V2(r.0)));
        f.add_field_method_get("Max", |_, r| Ok(V2(r.1)));
        f.add_field_method_get("Width", |_, r| Ok(r.1.x - r.0.x));
        f.add_field_method_get("Height", |_, r| Ok(r.1.y - r.0.y));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        show!(m, |r| "{}, {}, {}, {}", r.0.x, r.0.y, r.1.x, r.1.y);
    }
}

impl UserData for NKey {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "NumberSequenceKeypoint");
        f.add_field_method_get("Time", |_, k| Ok(k.0.time));
        f.add_field_method_get("Value", |_, k| Ok(k.0.value));
        f.add_field_method_get("Envelope", |_, k| Ok(k.0.envelope));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        show!(m, |k| "{} {} {}", k.0.time, k.0.value, k.0.envelope);
    }
}

impl UserData for CKey {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "ColorSequenceKeypoint");
        f.add_field_method_get("Time", |_, k| Ok(k.0.time));
        f.add_field_method_get("Value", |_, k| Ok(C3(k.0.color)));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        show!(
            m,
            |k| "{} {} {} {}",
            k.0.time,
            k.0.color.r,
            k.0.color.g,
            k.0.color.b
        );
    }
}

impl UserData for Numbers {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "NumberSequence");
        f.add_field_method_get("Keypoints", |lua, s| {
            lua.create_sequence_from(s.0.iter().map(|k| NKey(*k)))
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        m.add_meta_method(MetaMethod::ToString, |_, s, ()| {
            Ok(s.0
                .iter()
                .map(|k| format!("{} {} {} ", k.time, k.value, k.envelope))
                .collect::<String>())
        });
    }
}

impl UserData for Colors {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "ColorSequence");
        f.add_field_method_get("Keypoints", |lua, s| {
            lua.create_sequence_from(s.0.iter().map(|k| CKey(*k)))
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        m.add_meta_method(MetaMethod::ToString, |_, s, ()| {
            Ok(s.0
                .iter()
                .map(|k| format!("{} {} {} {} ", k.time, k.color.r, k.color.g, k.color.b))
                .collect::<String>())
        });
    }
}

impl UserData for Brick {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "BrickColor");
        f.add_field_method_get("Color", |_, b| Ok(C3(brick_color(b.0))));
        f.add_field_method_get("Name", |_, b| Ok(b.0.to_string()));
        f.add_field_method_get("Number", |_, b| Ok(b.0 as u16));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
        show!(m, |b| "{}", b.0);
    }
}

impl UserData for TweenInfo {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "TweenInfo");
        f.add_field_method_get("Time", |_, i| Ok(i.time));
        f.add_field_method_get("EasingStyle", |lua, i| enum_item(lua, &i.style));
        f.add_field_method_get("EasingDirection", |lua, i| enum_item(lua, &i.direction));
        f.add_field_method_get("RepeatCount", |_, i| Ok(i.repeats));
        f.add_field_method_get("Reverses", |_, i| Ok(i.reverses));
        f.add_field_method_get("DelayTime", |_, i| Ok(i.delay));
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        equal!(m);
    }
}

impl UserData for Random {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Random");
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("NextNumber", |_, r, (a, b): (Option<f64>, Option<f64>)| {
            let (a, b) = (a.unwrap_or(0.0), b.unwrap_or(1.0));
            Ok(a + (b - a) * r.unit())
        });
        m.add_method("NextInteger", |_, r, (a, b): (f64, f64)| {
            let (a, b) = (a as i64, b as i64);
            if a > b {
                return Err(mlua::Error::runtime(
                    "Random:NextInteger: the lower bound is greater than the upper bound",
                ));
            }
            Ok(r.integer(a, b) as f64)
        });
        m.add_method("NextUnitVector", |_, r, ()| {
            let z = r.unit() * 2.0 - 1.0;
            let (sin, cos) = (r.unit() * std::f64::consts::TAU).sin_cos();
            let ring = (1.0 - z * z).sqrt();
            Ok(V3(Vec3::new(
                (ring * cos) as f32,
                (ring * sin) as f32,
                z as f32,
            )))
        });
        m.add_method("Shuffle", |_, r, t: Table| {
            for i in (2..=t.raw_len()).rev() {
                let j = r.integer(1, i as i64);
                let (a, b): (mlua::Value, mlua::Value) = (t.get(i)?, t.get(j)?);
                t.set(i, b)?;
                t.set(j, a)?;
            }
            Ok(())
        });
        m.add_method("Clone", |_, r, ()| Ok(r.clone()));
    }
}

impl UserData for E {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "EnumItem");
        f.add_field_method_get("Name", |_, e| Ok(e.0.name.clone()));
        f.add_field_method_get("Value", |_, e| Ok(e.0.value));
        f.add_field_method_get("EnumType", |_, e| {
            Ok(meta::db()
                .enums
                .get_key_value(e.0.ty.as_str())
                .map(|(k, _)| EnumType(k)))
        });
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("IsA", |_, e, ty: String| Ok(e.0.ty == ty));
        show!(m, |e| "Enum.{}.{}", e.0.ty, e.0.name);
    }
}

impl UserData for EnumType {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Enum");
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("GetEnumItems", |lua, e, ()| {
            let mut items: Vec<_> = meta::db().enums[e.0].items.iter().collect();
            items.sort_by_key(|(n, v)| (**v, **n));
            let list = lua.create_table()?;
            for (n, _) in items {
                list.push(enum_item(
                    lua,
                    &meta::enum_by_name(e.0, n).map_err(mlua::Error::runtime)?,
                )?)?;
            }
            Ok(list)
        });
        m.add_method("FromName", |lua, e, n: String| {
            match meta::enum_by_name(e.0, &n) {
                Ok(item) => enum_item(lua, &item),
                Err(_) => Ok(mlua::Value::Nil),
            }
        });
        m.add_method("FromValue", |lua, e, n: u32| {
            match meta::enum_by_value(e.0, n) {
                Some(item) => enum_item(lua, &item),
                None => Ok(mlua::Value::Nil),
            }
        });
        m.add_meta_method(MetaMethod::Index, |lua, e, key: String| {
            enum_item(
                lua,
                &meta::enum_by_name(e.0, &key).map_err(mlua::Error::runtime)?,
            )
        });
        m.add_meta_function(
            MetaMethod::Eq,
            |_, (a, b): (mlua::AnyUserData, mlua::AnyUserData)| {
                Ok(a.borrow::<EnumType>()?.0 == b.borrow::<EnumType>()?.0)
            },
        );
        show!(m, |e| "{}", e.0);
    }
}

impl UserData for Enums {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Enums");
    }
    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_meta_method(MetaMethod::Index, |_, _, key: String| {
            match meta::db().enums.get_key_value(key.as_str()) {
                Some((k, _)) => Ok(EnumType(k)),
                None => Err(mlua::Error::runtime(format!(
                    "Unknown Enum.{key}{}",
                    meta::suggest(&key, meta::db().enums.keys().copied())
                ))),
            }
        });
    }
}
