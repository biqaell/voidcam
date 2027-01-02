//! Properties computed from other properties (`Position` from `CFrame`, `WorldPosition`, ...) and
//! spatial operations for Part, Attachment, and Model.

use crate::cframe::{CF, build, look, orientation, parts, rotation, with_orientation};
use crate::instance::I;
use crate::types::V3;
use crate::{State, fail, meta, state};
use mlua::{Lua, Table};
use voidcam_core::glam::{Affine3A, EulerRot, Mat3, Vec2, Vec3};
use voidcam_core::{Color3, Dom, Id, Value};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    None,
    Part,
    Attachment,
    Model,
    Camera,
    Sound,
    Track,
    Gui,
    Lighting,
    Script,
    Humanoid,
    Image,
}

const GROUPS: &[(&str, Group, &[&str])] = &[
    (
        "BasePart",
        Group::Part,
        &[
            "Position",
            "Orientation",
            "Rotation",
            "BrickColor",
            "Size",
            "ExtentsSize",
            "ExtentsCFrame",
            "Velocity",
            "RotVelocity",
            "Mass",
            "AssemblyMass",
        ],
    ),
    (
        "Attachment",
        Group::Attachment,
        &[
            "Position",
            "Orientation",
            "Rotation",
            "Axis",
            "SecondaryAxis",
            "WorldCFrame",
            "WorldPosition",
            "WorldOrientation",
            "WorldRotation",
            "WorldAxis",
            "WorldSecondaryAxis",
            "TransformedCFrame",
            "TransformedWorldCFrame",
        ],
    ),
    ("Model", Group::Model, &["WorldPivot"]),
    ("Camera", Group::Camera, &["ViewportSize", "NearPlaneZ"]),
    (
        "Sound",
        Group::Sound,
        &[
            "TimePosition",
            "IsPlaying",
            "isPlaying",
            "IsPaused",
            "Playing",
            "TimeLength",
            "IsLoaded",
            "Pitch",
        ],
    ),
    ("AnimationTrack", Group::Track, &["IsPlaying"]),
    (
        "GuiObject",
        Group::Gui,
        &["AbsoluteSize", "AbsolutePosition", "TextBounds", "TextFits"],
    ),
    (
        "LayerCollector",
        Group::Gui,
        &["AbsoluteSize", "AbsolutePosition"],
    ),
    ("Lighting", Group::Lighting, &["TimeOfDay"]),
    ("BaseScript", Group::Script, &["Enabled"]),
    ("Humanoid", Group::Humanoid, &["RootPart"]),
    ("ImageLabel", Group::Image, &["IsLoaded"]),
    ("ImageButton", Group::Image, &["IsLoaded"]),
];

pub fn group(class: &str, name: &str) -> Group {
    GROUPS
        .iter()
        .find(|(owner, _, names)| names.contains(&name) && meta::is_a(class, owner))
        .map_or(Group::None, |g| g.1)
}

/// Computed properties that change when `name` changes.
pub fn derived(name: &str) -> &'static [&'static str] {
    match name {
        "CFrame" => &["Position", "Orientation", "Rotation"],
        "Color" => &["BrickColor"],
        "ClockTime" => &["TimeOfDay"],
        "Disabled" => &["Enabled"],
        _ => &[],
    }
}

/// Roblox default names, and defaults that other crates cannot guess from an empty property.
pub fn seed(dom: &mut Dom, id: Id, class: &str) {
    let names: &[&str] = if meta::is_a(class, "BasePart") {
        &["Size"]
    } else if class == "Camera" {
        &["CFrame", "FieldOfView"]
    } else {
        &[]
    };
    let name = if meta::is_a(class, "ValueBase") {
        Some("Value")
    } else if meta::is_a(class, "DataModelMesh") {
        Some("Mesh")
    } else {
        None
    };
    if let (Some(name), Some(i)) = (name, dom.get_mut(id)) {
        i.name = name.into();
    }
    for name in names {
        if let Some(p) = meta::prop(class, name) {
            dom.set(id, name, p.default);
        }
    }
}

/// Position in the world; bones and attachments are computed through their parents.
pub fn world(dom: &Dom, id: Id) -> Affine3A {
    let Some(i) = dom.try_get(id) else {
        return Affine3A::IDENTITY;
    };
    if meta::is_a(&i.class, "BasePart") || i.class == "Camera" {
        dom.cframe(id, "CFrame")
    } else if meta::is_a(&i.class, "Attachment") {
        frame(dom, id) * dom.cframe(id, "CFrame") * dom.cframe(id, "Transform")
    } else if meta::is_a(&i.class, "Model") {
        pivot(dom, id)
    } else {
        Affine3A::IDENTITY
    }
}

/// The space in which an attachment's `CFrame` is measured.
fn frame(dom: &Dom, id: Id) -> Affine3A {
    dom.try_get(id)
        .and_then(|i| i.parent)
        .map_or(Affine3A::IDENTITY, |p| world(dom, p))
}

/// The new name for the old velocity properties.
fn modern(name: &str) -> &'static str {
    if name == "Velocity" {
        "AssemblyLinearVelocity"
    } else {
        "AssemblyAngularVelocity"
    }
}

/// Density per material; must match `substance` in `sim/src/physics/mod.rs`.
fn density(material: &str) -> f32 {
    match material {
        "Wood" | "WoodPlanks" => 0.35,
        "Marble" => 2.56,
        "Slate" | "Granite" | "Basalt" | "Rock" => 2.69,
        "Concrete" | "Asphalt" | "Pavement" | "Pebble" | "Cobblestone" | "Limestone" | "Glass"
        | "ForceField" => 2.4,
        "Brick" => 1.92,
        "CorrodedMetal" | "DiamondPlate" | "Metal" => 7.85,
        "Foil" => 2.7,
        "Grass" | "LeafyGrass" | "Ground" | "Mud" => 0.9,
        "Sand" | "Snow" | "Salt" => 1.6,
        "Ice" | "Glacier" => 0.92,
        "Rubber" => 1.3,
        _ => 0.7,
    }
}

// shortcut: only the part itself, without the parts welded to it. Take the assembly mass from `sim`
// when impulses on compound objects need to be exact.
fn mass(dom: &Dom, id: Id) -> f32 {
    let s = dom.vec3(id, "Size", Vec3::ONE);
    let class = dom.try_get(id).map_or("", |i| i.class.as_str());
    let shape = match class {
        "WedgePart" => "Wedge",
        "CornerWedgePart" => "CornerWedge",
        "Part" => dom.enum_name(id, "Shape"),
        _ => "",
    };
    let volume = match shape {
        "Ball" => s.min_element().powi(3) * std::f32::consts::PI / 6.0,
        "Cylinder" => s.x * s.y.min(s.z).powi(2) * std::f32::consts::FRAC_PI_4,
        "Wedge" => s.element_product() / 2.0,
        "CornerWedge" => s.element_product() / 3.0,
        _ => s.element_product(),
    };
    density(dom.enum_name(id, "Material")) * volume
}

fn axes(m: Mat3) -> (Vec3, Vec3) {
    (m.x_axis, m.y_axis)
}

pub fn get(st: &State, id: Id, name: &str, group: Group) -> mlua::Result<Option<Value>> {
    let shared = st.shared.borrow();
    let dom = &shared.dom;
    let cf = dom.cframe(id, "CFrame");
    let place = |c: Affine3A| Value::Vector3(parts(c).1);
    let turn = |c: Affine3A| Value::Vector3(orientation(c));
    Ok(Some(match group {
        Group::None => return Ok(None),
        Group::Part => match name {
            "Position" => place(cf),
            "Orientation" => turn(cf),
            "Rotation" => {
                let (x, y, z) = parts(cf).0.to_euler(EulerRot::XYZ);
                Value::Vector3(Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees()))
            }
            "BrickColor" => {
                let c = 163.0 / 255.0;
                Value::Color3(dom.color(id, "Color", Color3::new(c, 162.0 / 255.0, 165.0 / 255.0)))
            }
            "Velocity" | "RotVelocity" => Value::Vector3(dom.vec3(id, modern(name), Vec3::ZERO)),
            "Mass" | "AssemblyMass" => Value::Number(mass(dom, id) as f64),
            "ExtentsSize" => Value::Vector3(dom.vec3(id, "Size", Vec3::ONE)),
            "ExtentsCFrame" => Value::CFrame(cf),
            _ => return Ok(None),
        },
        Group::Attachment => {
            let animated = cf * dom.cframe(id, "Transform");
            let at = |c| frame(dom, id) * c;
            match name {
                "Position" => place(cf),
                "Orientation" | "Rotation" => turn(cf),
                "Axis" => Value::Vector3(axes(parts(cf).0).0),
                "SecondaryAxis" => Value::Vector3(axes(parts(cf).0).1),
                "WorldCFrame" => Value::CFrame(at(cf)),
                "WorldPosition" => place(at(cf)),
                "WorldOrientation" | "WorldRotation" => turn(at(cf)),
                "WorldAxis" => Value::Vector3(axes(parts(at(cf)).0).0),
                "WorldSecondaryAxis" => Value::Vector3(axes(parts(at(cf)).0).1),
                "TransformedCFrame" => Value::CFrame(animated),
                _ => Value::CFrame(at(animated)),
            }
        }
        Group::Model => Value::CFrame(pivot(dom, id)),
        Group::Camera if name == "NearPlaneZ" => Value::Number(-0.1),
        Group::Camera => {
            let (w, h) = st.options.size;
            Value::Vector2(Vec2::new(w as f32, h as f32))
        }
        Group::Gui => {
            let Some((position, size)) =
                gui_rect(st, dom, id).filter(|_| !name.starts_with("Text"))
            else {
                return Err(fail(format!(
                    "{name} cannot be read by scripts for this object yet; compute it from Size, Position, and Stage.Size"
                )));
            };
            Value::Vector2(if name == "AbsoluteSize" {
                size
            } else {
                position
            })
        }
        Group::Lighting => {
            let seconds = (dom.number(id, "ClockTime", 14.0) as f64 * 3600.0).round() as i64;
            Value::String(format!(
                "{:02}:{:02}:{:02}",
                seconds / 3600 % 24,
                seconds / 60 % 60,
                seconds % 60
            ))
        }
        Group::Script => Value::Bool(!dom.bool(id, "Disabled", false)),
        Group::Humanoid => {
            let model = dom.try_get(id).and_then(|i| i.parent);
            Value::Ref(model.and_then(|m| dom.find_child(m, "HumanoidRootPart")))
        }
        Group::Image => Value::Bool(shared.assets.images.contains_key(dom.text(id, "Image"))),
        Group::Sound | Group::Track => {
            drop(shared);
            return st.media_get(id, name);
        }
    }))
}

/// True when it was handled here.
pub fn set(
    st: &State,
    lua: &Lua,
    id: Id,
    name: &str,
    group: Group,
    v: &Value,
) -> mlua::Result<bool> {
    let (cf, space) = {
        let dom = &st.shared.borrow().dom;
        (
            dom.cframe(id, "CFrame"),
            if group == Group::Attachment {
                frame(dom, id)
            } else {
                Affine3A::IDENTITY
            },
        )
    };
    let write = |c: Affine3A| {
        st.write(
            lua,
            id,
            "CFrame",
            Value::CFrame(c),
            &Value::CFrame(Affine3A::IDENTITY),
        )
        .map(|()| true)
    };
    match (group, name, v) {
        (Group::Part, "Size", Value::Vector3(size)) => {
            let size = Value::Vector3(size.max(Vec3::splat(0.001)));
            st.write(lua, id, "Size", size, &Value::Nil).map(|()| true)
        }
        (Group::Part, "BrickColor", v) => st
            .write(lua, id, "Color", v.clone(), &Value::Nil)
            .map(|()| true),
        (Group::Part, "Rotation", Value::Vector3(d)) => {
            let r = *d * std::f32::consts::PI / 180.0;
            write(build(
                Mat3::from_euler(EulerRot::XYZ, r.x, r.y, r.z),
                parts(cf).1,
            ))
        }
        (Group::Part | Group::Attachment, "Position", Value::Vector3(p)) => {
            write(build(parts(cf).0, *p))
        }
        (Group::Part | Group::Attachment, "Orientation" | "Rotation", Value::Vector3(d)) => {
            write(with_orientation(cf, *d))
        }
        (Group::Part, "Velocity" | "RotVelocity", v) => st
            .write(lua, id, modern(name), v.clone(), &Value::Nil)
            .map(|()| true),
        (Group::Attachment, _, v) => {
            let now = space * cf;
            let place = |c: Affine3A| write(space.inverse() * c);
            let turned = |m: Mat3, x: Vec3, y: Vec3| {
                let x = x.normalize_or(m.x_axis);
                let z = x
                    .cross(y)
                    .try_normalize()
                    .unwrap_or_else(|| x.any_orthonormal_vector());
                Mat3::from_cols(x, z.cross(x), z)
            };
            let (local, (x, y)) = (parts(cf), axes(parts(cf).0));
            let (wx, wy) = axes(parts(now).0);
            match (name, v) {
                ("WorldCFrame", Value::CFrame(c)) => place(*c),
                ("WorldPosition", Value::Vector3(p)) => place(build(parts(now).0, *p)),
                ("WorldOrientation", Value::Vector3(d)) => place(with_orientation(now, *d)),
                ("Axis", Value::Vector3(a)) => write(build(turned(local.0, *a, y), local.1)),
                ("SecondaryAxis", Value::Vector3(a)) => {
                    write(build(turned(local.0, x, *a), local.1))
                }
                ("WorldAxis", Value::Vector3(a)) => {
                    place(build(turned(parts(now).0, *a, wy), parts(now).1))
                }
                ("WorldSecondaryAxis", Value::Vector3(a)) => {
                    place(build(turned(parts(now).0, wx, *a), parts(now).1))
                }
                _ => Err(fail(format!("{name} is read-only"))),
            }
        }
        (Group::Lighting, _, Value::String(text)) => {
            let hour = text
                .split(':')
                .map(|n| n.trim().parse::<f64>().ok())
                .collect::<Option<Vec<_>>>()
                .filter(|n| n.len() <= 3)
                .map(|n| n.iter().rev().fold(0.0, |rest, n| rest / 60.0 + n))
                .ok_or_else(|| {
                    fail(format!(
                        "Invalid TimeOfDay '{text}'; a correct example: \"14:30:00\""
                    ))
                })?;
            st.write(
                lua,
                id,
                "ClockTime",
                Value::Number(hour.rem_euclid(24.0)),
                &Value::Nil,
            )
            .map(|()| true)
        }
        (Group::Script, _, Value::Bool(on)) => st
            .write(lua, id, "Disabled", Value::Bool(!on), &Value::Bool(false))
            .map(|()| true),
        (Group::Sound, ..) => st.media_set(lua, id, name, v),
        _ => Ok(false),
    }
}

/// Screen position and size of a GUI object that uses only Size, Position, and AnchorPoint.
fn gui_rect(st: &State, dom: &Dom, id: Id) -> Option<(Vec2, Vec2)> {
    let i = dom.try_get(id)?;
    if i.class == "ScreenGui" {
        return Some((
            Vec2::ZERO,
            Vec2::new(st.options.size.0 as f32, st.options.size.1 as f32),
        ));
    }
    let parent = i.parent.filter(|_| meta::is_a(&i.class, "GuiObject"))?;
    let shifts = |id: Id, names: &[&str]| {
        dom.get(id)
            .children
            .iter()
            .any(|c| names.iter().any(|n| meta::is_a(&dom.get(*c).class, n)))
    };
    if shifts(parent, &["UILayout", "UIPadding", "UIScale"])
        || shifts(id, &["UIConstraint", "UIScale"])
        || !matches!(dom.enum_name(id, "AutomaticSize"), "" | "None")
        || dom.get(parent).class == "ScrollingFrame"
    {
        return None;
    }
    let (origin, space) = gui_rect(st, dom, parent)?;
    let read = |name| match dom.prop(id, name) {
        Some(Value::UDim2(u)) => {
            Vec2::new(u.x.scale, u.y.scale) * space + Vec2::new(u.x.offset, u.y.offset)
        }
        _ => Vec2::ZERO,
    };
    let size = read("Size");
    let anchor = match dom.prop(id, "AnchorPoint") {
        Some(Value::Vector2(a)) => *a,
        _ => Vec2::ZERO,
    };
    Some((origin + read("Position") - anchor * size, size))
}

pub(crate) fn model_parts(dom: &Dom, id: Id) -> Vec<Id> {
    dom.descendants(id)
        .into_iter()
        .filter(|d| {
            let class = dom.get(*d).class.as_str();
            class != "Terrain" && meta::is_a(class, "BasePart")
        })
        .collect()
}

pub fn pivot(dom: &Dom, id: Id) -> Affine3A {
    let Some(i) = dom.try_get(id) else {
        return Affine3A::IDENTITY;
    };
    if meta::is_a(&i.class, "BasePart") || i.class == "Camera" {
        return dom.cframe(id, "CFrame") * dom.cframe(id, "PivotOffset");
    }
    if let Some(primary) = dom
        .reference(id, "PrimaryPart")
        .filter(|p| dom.is_descendant(*p, id))
    {
        return pivot(dom, primary);
    }
    if let Some(Value::CFrame(c)) = dom.prop(id, "WorldPivot") {
        return *c;
    }
    bounds(dom, id).0
}

/// A model's bounding box: (center with the PrimaryPart's orientation, size).
fn bounds(dom: &Dom, id: Id) -> (Affine3A, Vec3) {
    let facing = dom
        .reference(id, "PrimaryPart")
        .map_or(Mat3::IDENTITY, |p| {
            Mat3::from_quat(rotation(dom.cframe(p, "CFrame")))
        });
    let back = facing.transpose();
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for p in model_parts(dom, id) {
        let (turn, at) = parts(dom.cframe(p, "CFrame"));
        let half = dom.vec3(p, "Size", Vec3::ONE) / 2.0;
        let m = back * turn;
        let reach = m.x_axis.abs() * half.x + m.y_axis.abs() * half.y + m.z_axis.abs() * half.z;
        min = min.min(back * at - reach);
        max = max.max(back * at + reach);
    }
    if min.x > max.x {
        return (Affine3A::IDENTITY, Vec3::ZERO);
    }
    (build(facing, facing * ((min + max) / 2.0)), max - min)
}

fn rigid(c: Affine3A) -> Affine3A {
    build(Mat3::from_quat(rotation(c)), parts(c).1)
}

fn pivot_to(st: &State, lua: &Lua, id: Id, target: Affine3A) -> mlua::Result<()> {
    let (from, moved, models) = {
        let dom = &st.shared.borrow().dom;
        let class = &dom
            .try_get(id)
            .ok_or_else(|| fail("This instance has been removed"))?
            .class;
        // Part and Camera have their own position; their contents move along like a Model's.
        let own = meta::is_a(class, "BasePart") || class == "Camera";
        let mut moved = if own { vec![id] } else { vec![] };
        moved.extend(model_parts(dom, id));
        let models: Vec<Id> = dom
            .descendants(id)
            .into_iter()
            .filter(|d| dom.prop(*d, "WorldPivot").is_some())
            .collect();
        (pivot(dom, id), moved, models)
    };
    let delta = target * from.inverse();
    for (list, name) in [(&moved, "CFrame"), (&models, "WorldPivot")] {
        for p in list {
            let old = st.shared.borrow().dom.cframe(*p, name);
            // Tidied every time so that calls per frame do not accumulate errors.
            st.write(
                lua,
                *p,
                name,
                Value::CFrame(rigid(delta * old)),
                &Value::Nil,
            )?;
        }
    }
    if moved.first() != Some(&id) {
        st.write(
            lua,
            id,
            "WorldPivot",
            Value::CFrame(rigid(target)),
            &Value::Nil,
        )?;
    }
    Ok(())
}

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    r.set(
        "getPivot",
        lua.create_function(|lua, i: I| Ok(CF(pivot(&state(lua).shared.borrow().dom, i.0))))?,
    )?;
    r.set(
        "pivotTo",
        lua.create_function(|lua, (i, c): (I, CF)| pivot_to(&state(lua), lua, i.0, c.0))?,
    )?;
    r.set(
        "bounds",
        lua.create_function(|lua, i: I| {
            let (c, size) = bounds(&state(lua).shared.borrow().dom, i.0);
            Ok((CF(c), V3(size)))
        })?,
    )?;
    r.set(
        "scaleTo",
        lua.create_function(|lua, (i, k): (I, f64)| {
            crate::scale::scale_model(&state(lua), lua, i.0, k)
        })?,
    )?;
    r.set(
        "impulse",
        lua.create_function(|lua, (i, push, spin): (I, V3, bool)| {
            let st = state(lua);
            let (name, v) = {
                let dom = &st.shared.borrow().dom;
                let name = if spin {
                    "AssemblyAngularVelocity"
                } else {
                    "AssemblyLinearVelocity"
                };
                (
                    name,
                    dom.vec3(i.0, name, Vec3::ZERO) + push.0 / mass(dom, i.0).max(1e-6),
                )
            };
            st.write(lua, i.0, name, Value::Vector3(v), &Value::Nil)
        })?,
    )?;
    r.set(
        "world",
        lua.create_function(|lua, i: I| Ok(CF(world(&state(lua).shared.borrow().dom, i.0))))?,
    )?;
    r.set(
        "toScreen",
        lua.create_function(|lua, (camera, point): (I, V3)| {
            let st = state(lua);
            let dom = &st.shared.borrow().dom;
            let local = dom
                .cframe(camera.0, "CFrame")
                .inverse()
                .transform_point3(point.0);
            let (w, h) = (st.options.size.0 as f32, st.options.size.1 as f32);
            let focal =
                h / 2.0 / (dom.number(camera.0, "FieldOfView", 70.0).to_radians() / 2.0).tan();
            let depth = -local.z;
            let safe = if depth.abs() < 1e-4 { 1e-4 } else { depth };
            let at = Vec3::new(
                w / 2.0 + local.x * focal / safe,
                h / 2.0 - local.y * focal / safe,
                depth,
            );
            let seen = depth > 0.0 && (0.0..=w).contains(&at.x) && (0.0..=h).contains(&at.y);
            Ok((V3(at), seen))
        })?,
    )?;
    r.set(
        "fromScreen",
        lua.create_function(|lua, (camera, x, y): (I, f32, f32)| {
            let st = state(lua);
            let cf = st.shared.borrow().dom.cframe(camera.0, "CFrame");
            let fov = st.shared.borrow().dom.number(camera.0, "FieldOfView", 70.0);
            let (w, h) = (st.options.size.0 as f32, st.options.size.1 as f32);
            let focal = h / 2.0 / (fov.to_radians() / 2.0).tan();
            let ray = cf.transform_vector3(Vec3::new(x - w / 2.0, h / 2.0 - y, -focal));
            Ok(CF(look(parts(cf).1, ray, parts(cf).0.y_axis)))
        })?,
    )?;
    Ok(())
}
