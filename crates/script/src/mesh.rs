//! The `Mesh` global: the `panggung-model` modeling tools for Luau.
//!
//! Face, edge, and point selections can always be written in three ways: a list of indices from
//! another method (starting at 0), a tag name, or conditions `{ Normal=, Angle=, Min=, Max=, Tag=,
//! Indices=, Sharper=, Boundary=, Invert= }`. `nil` means everything, where the tool allows it.

use crate::cframe::{CF, build as place};
use crate::instance::I;
use crate::types::{C3, V2, V3, number, wrong};
use crate::{State, fail, meta, state};
use mlua::{
    FromLua, Lua, MetaMethod, Table, UserData, UserDataFields, UserDataMethods, UserDataRef,
};
use panggung_core::glam::{Affine3A, Mat3, Vec2, Vec3};
use panggung_core::{AssetKey, Id, Value};
use panggung_model::{
    Axis, Boolean, Brush, EditMesh, Falloff, Keep, Loft, Query, Sweep, bezier, catmull_rom,
    resample, shape, shape_names,
};
use std::sync::Arc;

mod tools;

pub struct M(EditMesh);

type Any = mlua::Value;

fn ok<T>(r: panggung_core::Result<T>) -> mlua::Result<T> {
    r.map_err(fail)
}

fn made(r: panggung_core::Result<EditMesh>) -> mlua::Result<M> {
    ok(r).map(M)
}

fn v3s(list: Vec<V3>) -> Vec<Vec3> {
    list.into_iter().map(|v| v.0).collect()
}

fn v2s(list: Vec<V2>) -> Vec<Vec2> {
    list.into_iter().map(|v| v.0).collect()
}

fn query(t: &Table) -> mlua::Result<Query> {
    let mut q = Query::default();
    for pair in t.pairs::<Any, Any>() {
        let (key, v) = pair?;
        let key = key.to_string()?;
        let lua_v3 = |v: Any| match v {
            Any::Vector(v) => Ok(Some(Vec3::new(v.x(), v.y(), v.z()))),
            other => Err(fail(format!(
                "{key} {}",
                crate::errors::message(&wrong(&other, "Vector3"))
            ))),
        };
        let num = |v: &Any| {
            number(v).map(|n| n as f32).ok_or_else(|| {
                fail(format!(
                    "{key} {}",
                    crate::errors::message(&wrong(v, "number"))
                ))
            })
        };
        match key.as_str() {
            "Normal" => q.normal = lua_v3(v)?,
            "Min" => q.min = lua_v3(v)?,
            "Max" => q.max = lua_v3(v)?,
            "Angle" => q.angle = num(&v)?,
            "Sharper" => q.sharper = Some(num(&v)?),
            "Tag" => q.tag = Some(v.to_string()?),
            "Indices" => {
                let Any::Table(list) = &v else {
                    return Err(wrong(&v, "a list of indices"));
                };
                q.indices = Some(list.sequence_values().collect::<mlua::Result<_>>()?);
            }
            "Boundary" => q.boundary = Some(v.as_boolean().ok_or_else(|| wrong(&v, "boolean"))?),
            "Invert" => q.invert = v.as_boolean().ok_or_else(|| wrong(&v, "boolean"))?,
            other => {
                let all = [
                    "Normal", "Angle", "Min", "Max", "Tag", "Indices", "Sharper", "Boundary",
                    "Invert",
                ];
                return Err(fail(format!(
                    "Unknown selection condition '{other}'{}. Available: {}",
                    meta::suggest(other, all.into_iter()),
                    all.join(", ")
                )));
            }
        }
    }
    Ok(q)
}

enum Pick {
    List(Table),
    Where(Query),
}

fn pick(v: &Any) -> mlua::Result<Pick> {
    Ok(match v {
        Any::Table(t) if t.raw_len() > 0 || t.is_empty() => Pick::List(t.clone()),
        Any::Table(t) => Pick::Where(query(t)?),
        Any::String(tag) => Pick::Where(Query {
            tag: Some(tag.to_string_lossy()),
            ..Query::default()
        }),
        other => {
            return Err(wrong(
                other,
                "a list of indices, a tag name, or a table of selection conditions",
            ));
        }
    })
}

impl M {
    fn faces(&self, v: &Any) -> mlua::Result<Vec<u32>> {
        match pick(v)? {
            Pick::List(t) => t.sequence_values().collect(),
            Pick::Where(q) => ok(self.0.faces(&q)),
        }
    }
    fn points(&self, v: &Any) -> mlua::Result<Vec<u32>> {
        match pick(v)? {
            Pick::List(t) => t.sequence_values().collect(),
            Pick::Where(q) => ok(self.0.points(&q)),
        }
    }
    fn edges(&self, v: &Any) -> mlua::Result<Vec<[u32; 2]>> {
        match pick(v)? {
            Pick::List(t) => t.sequence_values().collect(),
            Pick::Where(q) => ok(self.0.edges(&q)),
        }
    }
    fn some_faces(&self, v: &Any) -> mlua::Result<Option<Vec<u32>>> {
        if v.is_nil() {
            Ok(None)
        } else {
            self.faces(v).map(Some)
        }
    }
    fn some_points(&self, v: &Any) -> mlua::Result<Option<Vec<u32>>> {
        if v.is_nil() {
            Ok(None)
        } else {
            self.points(v).map(Some)
        }
    }
}

/// A choice name (`Axis`, `Falloff`, ...); Enum.Axis is accepted too.
fn named<T>(v: Any, default: &str, from: fn(&str) -> panggung_core::Result<T>) -> mlua::Result<T> {
    match &v {
        Any::Nil => ok(from(default)),
        Any::String(s) => ok(from(&s.to_string_lossy())),
        Any::UserData(u) if u.is::<crate::types::E>() => {
            ok(from(&u.borrow::<crate::types::E>()?.0.name))
        }
        other => Err(wrong(other, "choice name")),
    }
}

/// Number of segments: one number for all axes, or a Vector3.
fn segments(v: &Any) -> mlua::Result<[u32; 3]> {
    match v {
        Any::Nil => Ok([1; 3]),
        Any::Vector(v) => Ok([v.x() as u32, v.y() as u32, v.z() as u32]),
        v => number(v)
            .map(|n| [n as u32; 3])
            .ok_or_else(|| wrong(v, "number or Vector3")),
    }
}

fn option<T: FromLua>(t: &Option<Table>, name: &str, default: T) -> mlua::Result<T> {
    match t {
        Some(t) => Ok(t.get::<Option<T>>(name)?.unwrap_or(default)),
        None => Ok(default),
    }
}

/// A mistyped option name must not pass silently.
fn check_options(t: &Option<Table>, known: &[&str]) -> mlua::Result<()> {
    for pair in t.iter().flat_map(|t| t.pairs::<String, Any>()) {
        let name = pair?.0;
        if !known.contains(&name.as_str()) {
            return Err(fail(format!(
                "Unknown choice '{name}'. Available: {}",
                known.join(", ")
            )));
        }
    }
    Ok(())
}

/// A new mesh for a script; its size is recorded because Luau's GC does not see it.
fn counted(lua: &Lua, mesh: M) -> mlua::Result<M> {
    let bytes = mesh.0.point_count() * 64 + mesh.0.face_count() * 256;
    state(lua).grew(lua, bytes)?;
    Ok(mesh)
}

impl State {
    fn store_mesh(&self, lua: &Lua, mesh: &EditMesh) -> mlua::Result<(String, Vec3, Vec3)> {
        let data = mesh.build();
        if data.indices.is_empty() {
            return Err(fail("Empty mesh: there are no faces to turn into a part"));
        }
        let (min, max) = (data.min, data.max);
        self.grew(lua, data.vertices.len() * 96 + data.indices.len() * 4)?;
        let assets = &mut self.shared.borrow_mut().assets;
        let key = format!("edit:{}", self.edits.replace(self.edits.get() + 1));
        assets
            .meshes
            .insert(AssetKey::from(key.as_str()), Arc::new(data));
        Ok((key, (min + max) / 2.0, max - min))
    }
}

fn put(lua: &Lua, id: Id, name: &str, v: Value) -> mlua::Result<()> {
    state(lua).write(lua, id, name, v, &Value::Nil)
}

fn to_part(lua: &Lua, mesh: &M, bones: Option<Vec<I>>) -> mlua::Result<I> {
    let st = state(lua);
    let (key, center, size) = st.store_mesh(lua, &mesh.0)?;
    st.count_new(1)?;
    let part = st.shared.borrow_mut().dom.create("MeshPart");
    put(lua, part, "MeshId", Value::String(key))?;
    put(
        lua,
        part,
        "Size",
        Value::Vector3(size.max(Vec3::splat(0.001))),
    )?;
    let Some(bones) = bones else {
        put(
            lua,
            part,
            "CFrame",
            Value::CFrame(Affine3A::from_translation(center)),
        )?;
        return Ok(I(part));
    };
    // A skinned mesh uses mesh space as it is, so its part stays at the origin.
    let mut names = vec![];
    for bone in &bones {
        let parent = {
            let dom = &st.shared.borrow().dom;
            let i = dom.try_get(bone.0).filter(|i| i.class == "Bone");
            let i = i.ok_or_else(|| fail("Mesh:ToPart needs a list of Bones"))?;
            if names.contains(&i.name) || i.name.contains('\n') {
                return Err(fail(format!(
                    "The Bone name '{}' must be unique within one mesh",
                    i.name
                )));
            }
            names.push(i.name.clone());
            i.parent
        };
        if parent.is_none() {
            st.reparent(lua, bone.0, Some(part))?;
        }
    }
    let dom = &mut st.shared.borrow_mut().dom;
    for bone in &bones {
        let rest = crate::scale::rest(dom, bone.0);
        if let Some(i) = dom.get_mut(bone.0) {
            i.attributes
                .insert("InverseBind".into(), Value::CFrame(rest.inverse()));
        }
    }
    if let Some(i) = dom.get_mut(part) {
        i.attributes
            .insert("Joints".into(), Value::String(names.join("\n")));
    }
    Ok(I(part))
}

/// Replace the shape of an existing MeshPart without moving the mesh origin in the world.
fn update_part(lua: &Lua, mesh: &M, part: I) -> mlua::Result<()> {
    let st = state(lua);
    if st.class_of(part.0)? != "MeshPart" {
        return Err(fail(format!(
            "Mesh:UpdatePart needs a MeshPart, got {}",
            st.label(part.0)
        )));
    }
    let (skinned, old, origin) = {
        let shared = st.shared.borrow();
        let skinned = shared.dom.get(part.0).attributes.contains_key("Joints");
        let old = shared.assets.meshes.get(shared.dom.text(part.0, "MeshId"));
        (
            skinned,
            old.map_or(Vec3::ZERO, |m| (m.min + m.max) / 2.0),
            shared.dom.cframe(part.0, "CFrame"),
        )
    };
    let (key, center, size) = st.store_mesh(lua, &mesh.0)?;
    let before = st.shared.borrow().dom.text(part.0, "MeshId").to_string();
    put(lua, part.0, "MeshId", Value::String(key))?;
    if before.starts_with("edit:") {
        // A mesh that changes every frame must not pile up in memory.
        st.drop_meshes([before].into());
    }
    put(
        lua,
        part.0,
        "Size",
        Value::Vector3(size.max(Vec3::splat(0.001))),
    )?;
    if !skinned {
        let moved = origin * Affine3A::from_translation(center - old);
        put(lua, part.0, "CFrame", Value::CFrame(moved))?;
    }
    Ok(())
}

fn from_part(lua: &Lua, part: I) -> mlua::Result<M> {
    let st = state(lua);
    let class = st.class_of(part.0)?;
    if !meta::is_a(&class, "BasePart") {
        return Err(fail(format!(
            "Mesh.fromPart needs a Part or MeshPart, got {class}"
        )));
    }
    let shared = st.shared.borrow();
    let (dom, size) = (&shared.dom, shared.dom.vec3(part.0, "Size", Vec3::ONE));
    if let Some(shape) = dom
        .get(part.0)
        .children
        .iter()
        .find(|c| meta::is_a(&dom.get(**c).class, "DataModelMesh"))
    {
        return Err(fail(format!(
            "Mesh.fromPart cannot read the {} inside a part yet. Remove it first, or build the shape with Mesh",
            dom.get(*shape).class
        )));
    }
    let mesh_id = dom.text(part.0, "MeshId");
    let (data, exact) = if class == "MeshPart" && !mesh_id.is_empty() {
        let data = shared.assets.meshes.get(mesh_id);
        let data =
            data.ok_or_else(|| fail(format!("Mesh '{mesh_id}' is not available in this tool")))?;
        (
            (**data).clone(),
            dom.get(part.0).attributes.contains_key("Joints"),
        )
    } else {
        let name = match (class.as_str(), dom.enum_name(part.0, "Shape")) {
            ("WedgePart", _) => "Wedge",
            ("CornerWedgePart", _) => "CornerWedge",
            ("Part", name) if !name.is_empty() => name,
            ("Part" | "MeshPart" | "SpawnLocation" | "Seat" | "VehicleSeat", _) => "Block",
            _ => {
                return Err(fail(format!(
                    "Mesh.fromPart cannot read the shape of {class} yet. Export the object to GLB, or build it from Parts and Mesh:Boolean"
                )));
            }
        };
        let data =
            shape(name).ok_or_else(|| fail(format!("Shape '{name}' is not supported yet")))?;
        (data, false)
    };
    let mut mesh = EditMesh::from_mesh(&data);
    if !exact {
        // Balls and cylinders are always round, just as `sim` draws them.
        let size = match (class.as_str(), dom.enum_name(part.0, "Shape")) {
            ("Part", "Ball") => Vec3::splat(size.min_element()),
            ("Part", "Cylinder") => Vec3::new(size.x, size.y.min(size.z), size.y.min(size.z)),
            _ => size,
        };
        // A part shows the mesh's bounding box at the size of `Size`, centered on `CFrame`.
        let (low, high) = (data.min, data.max);
        let span = (high - low).max(Vec3::splat(1e-6));
        let fit =
            Affine3A::from_scale(size / span) * Affine3A::from_translation(-(low + high) / 2.0);
        ok(mesh.transform(None, fit))?;
    }
    drop(shared);
    counted(lua, M(mesh))
}

pub fn install(lua: &Lua) -> mlua::Result<()> {
    let t = lua.create_table()?;
    macro_rules! make {
        ($name:literal, |$($arg:pat_param),*| : $ty:ty => $body:expr) => {
            t.set(
                $name,
                lua.create_function(|lua, ($($arg,)*): $ty| {
                    let made: mlua::Result<M> = $body;
                    counted(lua, made?)
                })?,
            )?;
        };
    }
    type N = Option<u32>;
    make!("Block", |size, s| : (V3, Any) => made(EditMesh::block(size.0, segments(&s)?)));
    make!("Wedge", |size| : (V3,) => made(EditMesh::wedge(size.0)));
    make!("CornerWedge", |size| : (V3,) => made(EditMesh::corner_wedge(size.0)));
    make!("Plane", |size, s| : (V2, Any) => {
        let [x, _, z] = match &s {
            Any::UserData(u) if u.is::<V2>() => {
                let v = u.borrow::<V2>()?.0;
                [v.x as u32, 1, v.y as u32]
            }
            s => segments(s)?,
        };
        made(EditMesh::plane(size.0, [x, z]))
    });
    make!("Ball", |r, s, rings| : (f32, N, N) => made(EditMesh::ball(r, s.unwrap_or(32), rings.unwrap_or(16))));
    make!("Icosphere", |r, levels| : (f32, N) => made(EditMesh::icosphere(r, levels.unwrap_or(3))));
    make!("Cylinder", |r, h, s| : (f32, f32, N) => made(EditMesh::cylinder(r, h, s.unwrap_or(32))));
    make!("Cone", |bottom, top, h, s| : (f32, f32, f32, N) => {
        made(EditMesh::cone(bottom, top, h, s.unwrap_or(32)))
    });
    make!("Tube", |outer, inner, h, s| : (f32, f32, f32, N) => {
        made(EditMesh::tube(outer, inner, h, s.unwrap_or(32)))
    });
    make!("Torus", |r, thickness, s, sides| : (f32, f32, N, N) => {
        made(EditMesh::torus(r, thickness, s.unwrap_or(48), sides.unwrap_or(16)))
    });
    make!("Capsule", |r, h, s, rings| : (f32, f32, N, N) => {
        made(EditMesh::capsule(r, h, s.unwrap_or(32), rings.unwrap_or(8)))
    });
    make!("Polygon", |points| : (Vec<V3>,) => made(EditMesh::polygon(&v3s(points))));
    make!("Prism", |outline, height, holes| : (Vec<V2>, f32, Option<Vec<Vec<V2>>>) => {
        let holes: Vec<_> = holes.unwrap_or_default().into_iter().map(v2s).collect();
        made(EditMesh::prism(&v2s(outline), &holes, height))
    });
    make!("Lathe", |profile, s, degrees, closed| : (Vec<V2>, N, Option<f32>, Option<bool>) => {
        made(EditMesh::lathe(&v2s(profile), s.unwrap_or(32), degrees.unwrap_or(360.0), closed.unwrap_or(false)))
    });
    make!("Sweep", |profile, path, o| : (Vec<V2>, Vec<V3>, Option<Table>) => {
        check_options(&o, &["ClosedProfile", "ClosedPath", "Caps", "Scale", "Twist"])?;
        let d = Sweep::default();
        let options = Sweep {
            closed_profile: option(&o, "ClosedProfile", d.closed_profile)?,
            closed_path: option(&o, "ClosedPath", d.closed_path)?,
            caps: option(&o, "Caps", d.caps)?,
            scale: option(&o, "Scale", d.scale)?,
            twist: option(&o, "Twist", d.twist)?,
        };
        made(EditMesh::sweep(&v2s(profile), &v3s(path), &options))
    });
    make!("Loft", |sections, o| : (Vec<Vec<V3>>, Option<Table>) => {
        check_options(&o, &["ClosedSections", "Closed", "Caps", "Segments"])?;
        let d = Loft::default();
        let options = Loft {
            closed_sections: option(&o, "ClosedSections", d.closed_sections)?,
            closed: option(&o, "Closed", d.closed)?,
            caps: option(&o, "Caps", d.caps)?,
            segments: option(&o, "Segments", d.segments)?,
        };
        let sections: Vec<_> = sections.into_iter().map(v3s).collect();
        made(EditMesh::loft(&sections, &options))
    });
    make!("FromPolygons", |points, faces| : (Vec<V3>, Vec<Vec<u32>>) => {
        made(EditMesh::from_polygons(&v3s(points), &faces))
    });
    make!("Shape", |name| : (String,) => match shape(&name) {
        Some(data) => Ok(M(EditMesh::from_mesh(&data))),
        None => Err(fail(format!("Unknown shape '{name}'. Choices: {}", shape_names().join(", ")))),
    });
    let points = |list: Vec<Vec3>| list.into_iter().map(V3).collect::<Vec<_>>();
    t.set(
        "Bezier",
        lua.create_function(move |_, (p, s): (Vec<V3>, N)| {
            ok(bezier(&v3s(p), s.unwrap_or(16))).map(points)
        })?,
    )?;
    t.set(
        "CatmullRom",
        lua.create_function(move |_, (p, closed, s): (Vec<V3>, Option<bool>, N)| {
            ok(catmull_rom(
                &v3s(p),
                closed.unwrap_or(false),
                s.unwrap_or(8),
            ))
            .map(points)
        })?,
    )?;
    t.set(
        "Resample",
        lua.create_function(move |_, (p, closed, count): (Vec<V3>, bool, u32)| {
            ok(resample(&v3s(p), closed, count)).map(points)
        })?,
    )?;
    for name in ["fromPart", "FromPart"] {
        t.set(name, lua.create_function(from_part)?)?;
    }
    lua.globals().set("Mesh", t)
}

impl UserData for M {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(MetaMethod::Type, "Mesh");
        f.add_field_method_get("FaceCount", |_, m| Ok(m.0.face_count()));
        f.add_field_method_get("PointCount", |_, m| Ok(m.0.point_count()));
        f.add_field_method_get("TriangleCount", |_, m| Ok(m.0.triangle_count()));
        f.add_field_method_get("Area", |_, m| Ok(m.0.area()));
        f.add_field_method_get("Volume", |_, m| Ok(m.0.volume()));
        f.add_field_method_get("IsClosed", |_, m| Ok(m.0.is_closed()));
        f.add_field_method_get("Euler", |_, m| Ok(m.0.euler()));
    }

    fn add_methods<T: UserDataMethods<Self>>(m: &mut T) {
        m.add_method("Clone", |lua, m, ()| counted(lua, M(m.0.clone())));
        m.add_method("ToPart", to_part);
        m.add_method("UpdatePart", update_part);
        m.add_method("Bounds", |_, m, ()| {
            let (low, high) = m.0.bounds();
            Ok((V3(low), V3(high)))
        });
        m.add_method("Point", |_, m, i: u32| ok(m.0.point(i)).map(V3));
        m.add_method("Face", |lua, m, i: u32| {
            let face = ok(m.0.face(i))?;
            let t = lua.create_table()?;
            t.set("Points", face.points)?;
            t.set("Center", V3(face.center))?;
            t.set("Normal", V3(face.normal))?;
            t.set("Area", face.area)?;
            Ok(t)
        });
        tools::selecting(m);
        tools::shaping(m);
        tools::whole(m);
        tools::moving(m);
        tools::surface(m);
        m.add_meta_method(MetaMethod::ToString, |_, m, ()| {
            Ok(format!(
                "Mesh ({} points, {} faces)",
                m.0.point_count(),
                m.0.face_count()
            ))
        });
        m.add_meta_method(MetaMethod::Index, |_, _, key: String| -> mlua::Result<()> {
            Err(fail(format!(
                "'{key}' is not a Mesh tool{}. Call it with a colon, for example mesh:Bevel(edges, 0.1, 3)",
                meta::suggest(&key, tools::METHODS.iter().copied())
            )))
        });
    }
}
