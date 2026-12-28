//! BillboardGui: position in the world -> rectangle on screen.

use crate::canvas::Rect;
use crate::tree::{finite, resolve, udim2, vec2};
use panggung_core::glam::{Affine3A, Mat3, Quat, Vec2, Vec3};
use panggung_core::{Camera, Dom, Id, UDim2};

/// The active camera, by the same rules as `extract` in the sim crate.
pub fn camera(dom: &Dom) -> Camera {
    let mut out = Camera::default();
    let Some(ws) = dom.child_of_class(dom.root(), "Workspace") else {
        return out;
    };
    let id = dom
        .reference(ws, "CurrentCamera")
        .filter(|c| dom.get(*c).class == "Camera")
        .or_else(|| dom.child_of_class(ws, "Camera"));
    if let Some(id) = id {
        let place = dom.cframe(id, "CFrame");
        if place.is_finite() {
            out.position = place.translation.into();
            out.rotation = rotation(&place);
        }
        out.fov = finite(dom, id, "FieldOfView", 70.0)
            .clamp(1.0, 120.0)
            .to_radians();
    }
    out
}

fn rotation(place: &Affine3A) -> Quat {
    let m = Mat3::from(place.matrix3);
    let x = m.x_axis.normalize_or(Vec3::X);
    let y = (m.y_axis - x * x.dot(m.y_axis)).normalize_or(Vec3::Y);
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize()
}

fn is_part(dom: &Dom, id: Id) -> bool {
    dom.get(id).props.contains_key("Size") || dom.get(id).class.ends_with("Part")
}

/// World position and half size of a Part, Attachment, Bone, or Model.
fn world(dom: &Dom, id: Id) -> Option<(Affine3A, Vec3)> {
    let mut local = Affine3A::IDENTITY;
    let mut at = Some(id);
    while let Some(i) = at {
        let item = dom.try_get(i)?;
        match item.class.as_str() {
            "Attachment" => local = dom.cframe(i, "CFrame") * local,
            "Bone" => local = dom.cframe(i, "CFrame") * dom.cframe(i, "Transform") * local,
            "Model" => return model(dom, i),
            _ if is_part(dom, i) => {
                let half = if i == id {
                    dom.vec3(i, "Size", Vec3::new(4.0, 1.2, 2.0)) * 0.5
                } else {
                    Vec3::ZERO
                };
                return Some((dom.cframe(i, "CFrame") * local, half));
            }
            _ => return None,
        }
        at = item.parent;
    }
    None
}

/// The world box of all parts; aligned with the world axes.
fn model(dom: &Dom, id: Id) -> Option<(Affine3A, Vec3)> {
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for part in dom.descendants(id) {
        if is_part(dom, part) {
            let c = dom.cframe(part, "CFrame");
            let half = dom.vec3(part, "Size", Vec3::new(4.0, 1.2, 2.0)) * 0.5;
            let m = Mat3::from(c.matrix3);
            let reach = m.x_axis.abs() * half.x + m.y_axis.abs() * half.y + m.z_axis.abs() * half.z;
            let center = Vec3::from(c.translation);
            min = min.min(center - reach);
            max = max.max(center + reach);
        }
    }
    (min.x <= max.x).then(|| {
        (
            Affine3A::from_translation((min + max) * 0.5),
            (max - min) * 0.5,
        )
    })
}

/// The rectangle on screen and the distance from the camera; `None` when not visible.
pub fn project(dom: &Dom, id: Id, camera: &Camera, screen: Vec2) -> Option<(Rect, f32)> {
    let target = dom
        .reference(id, "Adornee")
        .or(dom.get(id).parent)
        .filter(|t| dom.try_get(*t).is_some())?;
    let (place, half) = world(dom, target)?;
    let read = |name| dom.vec3(id, name, Vec3::ZERO);
    let in_object = read("StudsOffsetWorldSpace") + read("ExtentsOffsetWorldSpace") * half;
    let in_view = read("StudsOffset") + read("ExtentsOffset") * half;
    let point = place.transform_point3(in_object);
    let view = camera.rotation.inverse() * (point - camera.position) + in_view;
    let depth = -view.z;
    if !view.is_finite() || depth < camera.near {
        return None;
    }
    let most = dom.number(id, "MaxDistance", f32::INFINITY);
    if most > 0.0 && view.length() > most {
        return None;
    }
    let per_stud = screen.y * 0.5 / ((camera.fov * 0.5).tan() * depth);
    let size = resolve(
        udim2(dom, id, "Size", UDim2::default()),
        Vec2::splat(per_stud),
        1.0,
    );
    let shift = vec2(dom, id, "SizeOffset", Vec2::ZERO) * Vec2::new(1.0, -1.0);
    let center = screen * 0.5 + Vec2::new(view.x, -view.y) * per_stud + shift * size;
    let rect = Rect::new(center - size * 0.5, size);
    (rect.min.is_finite() && rect.max.is_finite() && !rect.is_empty()).then_some((rect, depth))
}
