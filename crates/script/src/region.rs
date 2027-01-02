//! Region3 is an immutable, axis-aligned region measured in world space.
use crate::{cframe::CF, fail, types::V3};
use mlua::{Lua, MetaMethod, UserData, UserDataFields, UserDataMethods};
use voidcam_core::glam::{Affine3A, Vec3};

#[derive(Clone, Copy, PartialEq)]
struct Region {
    min: Vec3,
    max: Vec3,
}

impl UserData for Region {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_meta_field(MetaMethod::Type, "Region3");
        fields.add_field_method_get("CFrame", |_, r| {
            Ok(CF(Affine3A::from_translation(
                r.min + (r.max - r.min) * 0.5,
            )))
        });
        fields.add_field_method_get("Size", |_, r| Ok(V3(r.max - r.min)));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("ExpandToGrid", |_, r, resolution: f32| {
            if !resolution.is_finite() || resolution <= 0.0 {
                return Err(fail("Expected a positive grid resolution"));
            }
            let min = (r.min / resolution).floor() * resolution;
            let max = (r.max / resolution).ceil() * resolution;
            make(min, max)
        });
        methods.add_meta_method(MetaMethod::Eq, |_, r, other: mlua::AnyUserData| {
            Ok(other.borrow::<Self>().is_ok_and(|other| *r == *other))
        });
    }
}

fn make(min: Vec3, max: Vec3) -> mlua::Result<Region> {
    if !min.is_finite() || !max.is_finite() || !(max - min).is_finite() || !min.cmple(max).all() {
        return Err(fail("Expected finite ordered Region3 bounds"));
    }
    Ok(Region { min, max })
}

pub fn install(lua: &Lua) -> mlua::Result<()> {
    let class = lua.create_table()?;
    class.set(
        "new",
        lua.create_function(|_, (V3(min), V3(max))| make(min, max))?,
    )?;
    class.set_readonly(true);
    lua.globals().set("Region3", class)
}
