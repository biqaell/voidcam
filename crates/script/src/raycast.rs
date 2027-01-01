//! Segment queries against the live scene, including edits before the next physics tick.
use crate::instance::I;
use crate::types::{V3, enum_from, enum_item, to_lua};
use crate::{fail, meta, state, virtuals};
use mlua::{
    FromLua, Lua, MetaMethod, Table, UserData, UserDataFields, UserDataMethods, UserDataRef,
};
use voidcam_core::Value;
use voidcam_core::glam::Vec3;

#[derive(Default)]
struct Params {
    roots: Vec<I>,
    include: bool,
    respect_collide: bool,
    ignore_water: bool,
}

impl UserData for Params {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "RaycastParams");
        f.add_field_method_get("FilterDescendantsInstances", |_, p| Ok(p.roots.clone()));
        f.add_field_method_set("FilterDescendantsInstances", |_, p, roots: Vec<I>| {
            p.roots = roots;
            Ok(())
        });
        f.add_field_method_get("FilterType", |lua, p| {
            let name = if p.include { "Include" } else { "Exclude" };
            enum_item(
                lua,
                &meta::enum_by_name("RaycastFilterType", name).map_err(fail)?,
            )
        });
        f.add_field_method_set("FilterType", |_, p, value| {
            p.include = enum_from(&value, "RaycastFilterType")?.value == 1;
            Ok(())
        });
        f.add_field_method_get("RespectCanCollide", |_, p| Ok(p.respect_collide));
        f.add_field_method_set("RespectCanCollide", |_, p, value| {
            p.respect_collide = value;
            Ok(())
        });
        f.add_field_method_get("IgnoreWater", |_, p| Ok(p.ignore_water));
        f.add_field_method_set("IgnoreWater", |_, p, value| {
            p.ignore_water = value;
            Ok(())
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(m: &mut M) {
        m.add_method_mut("AddToFilter", |lua, p, value| {
            if let mlua::Value::Table(t) = value {
                p.roots
                    .extend(Vec::<I>::from_lua(mlua::Value::Table(t), lua)?);
            } else {
                p.roots.push(I::from_lua(value, lua)?);
            }
            Ok(())
        });
    }
}

struct Hit {
    instance: I,
    position: Vec3,
    normal: Vec3,
    distance: f32,
    material: Value,
}

impl UserData for Hit {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "RaycastResult");
        f.add_field_method_get("Instance", |_, h| Ok(h.instance));
        f.add_field_method_get("Position", |_, h| Ok(V3(h.position)));
        f.add_field_method_get("Normal", |_, h| Ok(V3(h.normal)));
        f.add_field_method_get("Distance", |_, h| Ok(h.distance));
        f.add_field_method_get("Material", |lua, h| to_lua(lua, &h.material));
    }
}

// Intersect three slabs in object space. A negative entrance starts inside the box.
fn entrance(origin: Vec3, delta: Vec3, half: Vec3) -> Option<(f32, Vec3)> {
    let mut near = f32::NEG_INFINITY;
    let mut far = 1.0_f32;
    let mut normal = Vec3::ZERO;
    for axis in 0..3 {
        let d = delta[axis];
        if d == 0.0 {
            if origin[axis].abs() > half[axis] {
                return None;
            }
            continue;
        }
        let a = (-half[axis] - origin[axis]) / d;
        let b = (half[axis] - origin[axis]) / d;
        if a.min(b) > near {
            near = a.min(b);
            normal = Vec3::ZERO;
            normal[axis] = -d.signum();
        }
        far = far.min(a.max(b));
        if near > far {
            return None;
        }
    }
    (near >= 0.0).then_some((near, normal))
}

type Args = (I, V3, V3, Option<UserDataRef<Params>>);

fn raycast(
    lua: &Lua,
    (workspace, V3(origin), V3(delta), params): Args,
) -> mlua::Result<Option<Hit>> {
    let st = state(lua);
    let dom = &st.shared.borrow().dom;
    if dom.get(workspace.0).class != "Workspace" {
        return Err(fail("Raycast needs Workspace"));
    }
    let length = delta.length();
    if length == 0.0 || !length.is_finite() || !origin.is_finite() {
        return Ok(None);
    }
    let defaults = Params::default();
    let p = params.as_deref().unwrap_or(&defaults);
    let mut best = None;
    let mut closest = f32::INFINITY;
    for id in virtuals::model_parts(dom, workspace.0) {
        if !dom.bool(
            id,
            if p.respect_collide {
                "CanCollide"
            } else {
                "CanQuery"
            },
            true,
        ) {
            continue;
        }
        if p.roots
            .iter()
            .any(|root| root.0 == id || dom.is_descendant(id, root.0))
            != p.include
        {
            continue;
        }
        // shortcut: use oriented bounds for all shapes until exact mesh or primitive hits are needed.
        let frame = dom.cframe(id, "CFrame");
        let inv = frame.inverse();
        let half = dom.vec3(id, "Size", Vec3::ONE) * 0.5;
        if let Some((t, normal)) = entrance(
            inv.transform_point3(origin),
            inv.transform_vector3(delta),
            half,
        ) && t < closest
        {
            closest = t;
            best = Some((id, frame.transform_vector3(normal).normalize()));
        }
    }
    let Some((id, normal)) = best else {
        return Ok(None);
    };
    let material = dom
        .prop(id, "Material")
        .cloned()
        .or_else(|| meta::prop(&dom.get(id).class, "Material").map(|p| p.default))
        .ok_or_else(|| fail("Missing BasePart.Material"))?;
    Ok(Some(Hit {
        instance: I(id),
        position: origin + delta * closest,
        normal,
        distance: length * closest,
        material,
    }))
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    let params = lua.create_table()?;
    params.set("new", lua.create_function(|_, ()| Ok(Params::default()))?)?;
    lua.globals().set("RaycastParams", params)?;
    r.set("raycast", lua.create_function(raycast)?)
}
