//! The `CFrame` type for Luau.

use crate::types::{E, V3, wrong};
use mlua::{FromLua, Lua, MetaMethod, UserData, UserDataFields, UserDataMethods, Variadic};
use panggung_core::glam::{Affine3A, EulerRot, Mat3, Quat, Vec3};

#[derive(Clone, Copy, PartialEq)]
pub struct CF(pub Affine3A);

crate::types::from_lua!(CF, "CFrame");

pub fn parts(cf: Affine3A) -> (Mat3, Vec3) {
    (cf.matrix3.into(), cf.translation.into())
}

pub fn build(rotation: Mat3, position: Vec3) -> Affine3A {
    Affine3A::from_mat3_translation(rotation, position)
}

/// Pure rotation: removes scale and accumulated rounding errors.
pub fn rotation(cf: Affine3A) -> Quat {
    let m = parts(cf).0;
    let x = m.x_axis.normalize_or(Vec3::X);
    let y = (m.y_axis - x * x.dot(m.y_axis))
        .try_normalize()
        .unwrap_or_else(|| x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize()
}

pub fn lerp(a: Affine3A, b: Affine3A, k: f32) -> Affine3A {
    let turn = rotation(a).slerp(rotation(b), k);
    build(Mat3::from_quat(turn), parts(a).1.lerp(parts(b).1, k))
}

/// Forward (-Z) faces `direction`; a zero direction yields the identity rotation.
pub fn look(position: Vec3, direction: Vec3, up: Vec3) -> Affine3A {
    let Some(forward) = direction.try_normalize() else {
        return Affine3A::from_translation(position);
    };
    let right = forward.cross(up).try_normalize().unwrap_or_else(|| {
        // Facing straight up or down: the world X axis is used so the result is stable.
        (Vec3::X - forward * forward.x)
            .try_normalize()
            .unwrap_or(Vec3::Z)
    });
    build(
        Mat3::from_cols(right, right.cross(forward), -forward),
        position,
    )
}

/// Degrees, YXZ order, same as `Orientation` in Roblox.
pub fn orientation(cf: Affine3A) -> Vec3 {
    let (y, x, z) = parts(cf).0.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

pub fn with_orientation(cf: Affine3A, degrees: Vec3) -> Affine3A {
    let r = degrees * std::f32::consts::PI / 180.0;
    build(Mat3::from_euler(EulerRot::YXZ, r.y, r.x, r.z), parts(cf).1)
}

fn row_major(m: Mat3) -> [f32; 9] {
    m.transpose().to_cols_array()
}

fn order(name: Option<E>) -> mlua::Result<EulerRot> {
    Ok(match name.as_ref().map_or("XYZ", |e| e.0.name.as_str()) {
        "XYZ" => EulerRot::XYZ,
        "XZY" => EulerRot::XZY,
        "YZX" => EulerRot::YZX,
        "YXZ" => EulerRot::YXZ,
        "ZXY" => EulerRot::ZXY,
        "ZYX" => EulerRot::ZYX,
        other => {
            return Err(mlua::Error::runtime(format!(
                "Unknown RotationOrder '{other}'"
            )));
        }
    })
}

fn euler(o: EulerRot, x: f32, y: f32, z: f32) -> Mat3 {
    let (a, b, c) = match o {
        EulerRot::XZY => (x, z, y),
        EulerRot::YZX => (y, z, x),
        EulerRot::YXZ => (y, x, z),
        EulerRot::ZXY => (z, x, y),
        EulerRot::ZYX => (z, y, x),
        _ => (x, y, z),
    };
    Mat3::from_euler(o, a, b, c)
}

fn to_euler(o: EulerRot, m: Mat3) -> (f32, f32, f32) {
    let (a, b, c) = m.to_euler(o);
    match o {
        EulerRot::XZY => (a, c, b),
        EulerRot::YZX => (c, a, b),
        EulerRot::YXZ => (b, a, c),
        EulerRot::ZXY => (b, c, a),
        EulerRot::ZYX => (c, b, a),
        _ => (a, b, c),
    }
}

fn new(lua: &Lua, args: Variadic<mlua::Value>) -> mlua::Result<CF> {
    let v3 = |i: usize| V3::from_lua(args[i].clone(), lua).map(|v| v.0);
    let mut n = [0f32; 12];
    match args.len() {
        0 => return Ok(CF(Affine3A::IDENTITY)),
        1 => return Ok(CF(Affine3A::from_translation(v3(0)?))),
        2 => return Ok(CF(look(v3(0)?, v3(1)? - v3(0)?, Vec3::Y))),
        3 | 7 | 12 => {
            for (slot, v) in n.iter_mut().zip(args.iter()) {
                *slot = f64::from_lua(v.clone(), lua).map_err(|_| wrong(v, "number"))? as f32;
            }
        }
        count => {
            return Err(mlua::Error::runtime(format!(
                "CFrame.new takes 0, 1, 2, 3, 7, or 12 values, got {count}"
            )));
        }
    }
    let position = Vec3::new(n[0], n[1], n[2]);
    Ok(CF(match args.len() {
        3 => Affine3A::from_translation(position),
        7 => {
            let q = Quat::from_xyzw(n[3], n[4], n[5], n[6]);
            let q = if q.length_squared() > 0.0 {
                q.normalize()
            } else {
                Quat::IDENTITY
            };
            build(Mat3::from_quat(q), position)
        }
        _ => build(Mat3::from_cols_slice(&n[3..]).transpose(), position),
    }))
}

pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    let turn = |m: Mat3| CF(build(m, Vec3::ZERO));
    t.set("new", lua.create_function(new)?)?;
    t.set("identity", CF(Affine3A::IDENTITY))?;
    let xyz = lua.create_function(move |_, (x, y, z): (f32, f32, f32)| {
        Ok(turn(euler(EulerRot::XYZ, x, y, z)))
    })?;
    t.set("Angles", &xyz)?;
    t.set("fromEulerAnglesXYZ", xyz)?;
    let yxz = lua.create_function(move |_, (x, y, z): (f32, f32, f32)| {
        Ok(turn(euler(EulerRot::YXZ, x, y, z)))
    })?;
    t.set("fromOrientation", &yxz)?;
    t.set("fromEulerAnglesYXZ", yxz)?;
    t.set(
        "fromEulerAngles",
        lua.create_function(move |_, (x, y, z, o): (f32, f32, f32, Option<E>)| {
            Ok(turn(euler(order(o)?, x, y, z)))
        })?,
    )?;
    t.set(
        "fromAxisAngle",
        lua.create_function(move |_, (axis, angle): (V3, f32)| {
            Ok(turn(Mat3::from_axis_angle(
                axis.0.normalize_or(Vec3::X),
                angle,
            )))
        })?,
    )?;
    t.set(
        "fromRotationBetweenVectors",
        lua.create_function(move |_, (a, b): (V3, V3)| {
            let (a, b) = (a.0.normalize_or(Vec3::X), b.0.normalize_or(Vec3::X));
            Ok(turn(Mat3::from_quat(Quat::from_rotation_arc(a, b))))
        })?,
    )?;
    t.set(
        "lookAt",
        lua.create_function(|_, (at, target, up): (V3, V3, Option<V3>)| {
            Ok(CF(look(at.0, target.0 - at.0, up.map_or(Vec3::Y, |u| u.0))))
        })?,
    )?;
    t.set(
        "lookAlong",
        lua.create_function(|_, (at, direction, up): (V3, V3, Option<V3>)| {
            Ok(CF(look(at.0, direction.0, up.map_or(Vec3::Y, |u| u.0))))
        })?,
    )?;
    t.set(
        "fromMatrix",
        lua.create_function(|_, (p, x, y, z): (V3, V3, V3, Option<V3>)| {
            let z = z.map_or_else(|| x.0.cross(y.0).normalize_or(Vec3::Z), |z| z.0);
            Ok(CF(build(Mat3::from_cols(x.0, y.0, z), p.0)))
        })?,
    )?;
    lua.globals().set("CFrame", t)
}

impl UserData for CF {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "CFrame");
        f.add_field_method_get("Position", |_, c| Ok(V3(parts(c.0).1)));
        f.add_field_method_get("p", |_, c| Ok(V3(parts(c.0).1)));
        f.add_field_method_get("Rotation", |_, c| Ok(CF(build(parts(c.0).0, Vec3::ZERO))));
        f.add_field_method_get("X", |_, c| Ok(c.0.translation.x));
        f.add_field_method_get("Y", |_, c| Ok(c.0.translation.y));
        f.add_field_method_get("Z", |_, c| Ok(c.0.translation.z));
        f.add_field_method_get("LookVector", |_, c| Ok(V3(-parts(c.0).0.z_axis)));
        f.add_field_method_get("RightVector", |_, c| Ok(V3(parts(c.0).0.x_axis)));
        f.add_field_method_get("UpVector", |_, c| Ok(V3(parts(c.0).0.y_axis)));
        f.add_field_method_get("XVector", |_, c| Ok(V3(parts(c.0).0.x_axis)));
        f.add_field_method_get("YVector", |_, c| Ok(V3(parts(c.0).0.y_axis)));
        f.add_field_method_get("ZVector", |_, c| Ok(V3(parts(c.0).0.z_axis)));
    }

    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method("Inverse", |_, c, ()| Ok(CF(c.0.inverse())));
        m.add_method("Lerp", |_, c, (to, k): (CF, f32)| {
            Ok(CF(lerp(c.0, to.0, k)))
        });
        m.add_method("Orthonormalize", |_, c, ()| {
            Ok(CF(build(Mat3::from_quat(rotation(c.0)), parts(c.0).1)))
        });
        m.add_method("ToWorldSpace", |_, c, list: Variadic<CF>| {
            Ok(list.iter().map(|o| CF(c.0 * o.0)).collect::<Variadic<_>>())
        });
        m.add_method("ToObjectSpace", |_, c, list: Variadic<CF>| {
            let inverse = c.0.inverse();
            Ok(list
                .iter()
                .map(|o| CF(inverse * o.0))
                .collect::<Variadic<_>>())
        });
        m.add_method("PointToWorldSpace", |_, c, list: Variadic<V3>| {
            Ok(list
                .iter()
                .map(|v| V3(c.0.transform_point3(v.0)))
                .collect::<Variadic<_>>())
        });
        m.add_method("PointToObjectSpace", |_, c, list: Variadic<V3>| {
            let i = c.0.inverse();
            Ok(list
                .iter()
                .map(|v| V3(i.transform_point3(v.0)))
                .collect::<Variadic<_>>())
        });
        m.add_method("VectorToWorldSpace", |_, c, list: Variadic<V3>| {
            Ok(list
                .iter()
                .map(|v| V3(c.0.transform_vector3(v.0)))
                .collect::<Variadic<_>>())
        });
        m.add_method("VectorToObjectSpace", |_, c, list: Variadic<V3>| {
            let i = c.0.inverse();
            Ok(list
                .iter()
                .map(|v| V3(i.transform_vector3(v.0)))
                .collect::<Variadic<_>>())
        });
        let components = |_: &Lua, c: &CF, ()| {
            let (r, p) = parts(c.0);
            Ok(p.to_array()
                .into_iter()
                .chain(row_major(r))
                .collect::<Variadic<f32>>())
        };
        m.add_method("GetComponents", components);
        m.add_method("components", components);
        m.add_method("ToEulerAnglesXYZ", |_, c, ()| {
            Ok(to_euler(EulerRot::XYZ, parts(c.0).0))
        });
        m.add_method("ToEulerAnglesYXZ", |_, c, ()| {
            Ok(to_euler(EulerRot::YXZ, parts(c.0).0))
        });
        m.add_method("ToOrientation", |_, c, ()| {
            Ok(to_euler(EulerRot::YXZ, parts(c.0).0))
        });
        m.add_method("ToEulerAngles", |_, c, o: Option<E>| {
            Ok(to_euler(order(o)?, parts(c.0).0))
        });
        m.add_method("ToAxisAngle", |_, c, ()| {
            let (axis, angle) = rotation(c.0).to_axis_angle();
            Ok((V3(axis), angle))
        });
        m.add_method("AngleBetween", |_, c, o: CF| {
            Ok(rotation(c.0).angle_between(rotation(o.0)))
        });
        m.add_method("FuzzyEq", |_, c, (o, e): (CF, Option<f32>)| {
            Ok(c.0.abs_diff_eq(o.0, e.unwrap_or(1e-5)))
        });
        m.add_meta_method(MetaMethod::Mul, |lua, c, other: mlua::Value| match other {
            mlua::Value::Vector(v) => {
                let v = c.0.transform_point3(Vec3::new(v.x(), v.y(), v.z()));
                mlua::IntoLua::into_lua(V3(v), lua)
            }
            other => {
                let o = CF::from_lua(other.clone(), lua)
                    .map_err(|_| wrong(&other, "CFrame or Vector3 on the right of *"))?;
                mlua::IntoLua::into_lua(CF(c.0 * o.0), lua)
            }
        });
        m.add_meta_function(MetaMethod::Add, |_, (c, v): (CF, V3)| {
            Ok(CF(build(parts(c.0).0, parts(c.0).1 + v.0)))
        });
        m.add_meta_function(MetaMethod::Sub, |_, (c, v): (CF, V3)| {
            Ok(CF(build(parts(c.0).0, parts(c.0).1 - v.0)))
        });
        m.add_meta_function(MetaMethod::Eq, |_, (a, b): (CF, CF)| Ok(a == b));
        m.add_meta_method(MetaMethod::ToString, |_, c, ()| {
            let (r, p) = parts(c.0);
            let all: Vec<String> = p
                .to_array()
                .iter()
                .chain(row_major(r).iter())
                .map(f32::to_string)
                .collect();
            Ok(all.join(", "))
        });
    }
}
