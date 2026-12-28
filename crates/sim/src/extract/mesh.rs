//! Part shapes, SpecialMesh, Decal/Texture layers, and bones.

use super::material::Textures;
use crate::space::{Warnings, face_normal, part_place, shape, shape_size, size, world};
use panggung_core::glam::{Affine2, Affine3A, Mat4, Quat, Vec2, Vec3, Vec4};
use panggung_core::{AssetKey, Assets, Color3, Dom, Id, Material, MeshData, Value, Vertex};
use std::collections::HashMap;
use std::sync::Arc;

pub struct Body {
    pub mesh: AssetKey,
    pub transform: Mat4,
    pub skin: Option<Arc<Vec<Mat4>>>,
    /// The decal uses this mesh's UVs, not a projection onto a face.
    pub own_uv: bool,
}

type Bones = (String, Vec<Option<(Id, Affine3A)>>);

#[derive(Default)]
pub struct Meshes {
    shapes: HashMap<&'static str, AssetKey>,
    skins: HashMap<Id, Bones>,
    /// Studs per UV unit for a Texture on a mesh: (mesh, scale, result).
    spans: HashMap<Id, (AssetKey, Vec3, Vec2)>,
}

const HEAD: &str = "sim:kepala";

impl Meshes {
    /// Forget parts that have been destroyed.
    pub fn sweep(&mut self, dom: &Dom) {
        self.skins.retain(|id, _| dom.try_get(*id).is_some());
        self.spans.retain(|id, _| dom.try_get(*id).is_some());
    }

    pub fn shape(&mut self, name: &'static str) -> AssetKey {
        self.shapes
            .entry(name)
            .or_insert_with(|| {
                if name == HEAD {
                    HEAD.into()
                } else {
                    format!("shape:{name}").into()
                }
            })
            .clone()
    }

    pub fn body(
        &mut self,
        dom: &Dom,
        part: Id,
        mesh: Option<Id>,
        assets: &mut Assets,
        warn: &mut Warnings,
    ) -> Body {
        let place = part_place(dom, part);
        let size = size(dom, part);
        if let Some(mesh) = mesh {
            return self.special(dom, mesh, place, size, assets, warn);
        }
        if dom.get(part).class == "MeshPart" {
            if let Some((key, data)) = find(dom, part, "MeshId", assets, warn) {
                if let Some(skin) = self.skin(dom, part, &data, warn) {
                    return Body {
                        mesh: key,
                        transform: Mat4::IDENTITY,
                        skin: Some(skin),
                        own_uv: true,
                    };
                }
                let span = data.max - data.min;
                let fit = Vec3::select(
                    span.cmpgt(Vec3::splat(1e-6)),
                    size / span.max(Vec3::splat(1e-6)),
                    Vec3::ONE,
                );
                return Body {
                    mesh: key,
                    transform: Mat4::from(place)
                        * Mat4::from_scale(fit)
                        * Mat4::from_translation(-(data.min + data.max) * 0.5),
                    skin: None,
                    own_uv: true,
                };
            }
            return self.plain("Block", place, size);
        }
        let name = shape(dom, part);
        self.plain(name, place, shape_size(name, size))
    }

    fn plain(&mut self, name: &'static str, place: Affine3A, size: Vec3) -> Body {
        Body {
            mesh: self.shape(name),
            transform: Mat4::from(place) * Mat4::from_scale(size),
            skin: None,
            own_uv: false,
        }
    }

    fn special(
        &mut self,
        dom: &Dom,
        mesh: Id,
        place: Affine3A,
        size: Vec3,
        assets: &mut Assets,
        warn: &mut Warnings,
    ) -> Body {
        let scale = dom.vec3(mesh, "Scale", Vec3::ONE);
        let place = place * Affine3A::from_translation(dom.vec3(mesh, "Offset", Vec3::ZERO));
        let full = size * scale;
        // CylinderMesh and heads stand upright, while a Part cylinder lies along the X axis.
        let upright = place * Affine3A::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let class = dom.get(mesh).class.as_str();
        let kind = match class {
            "SpecialMesh" => dom.enum_name(mesh, "MeshType"),
            "FileMesh" => "FileMesh",
            "CylinderMesh" => "Upright",
            _ => "Brick",
        };
        match kind {
            "" | "Head" => {
                if !assets.meshes.contains_key(HEAD) {
                    assets.meshes.insert(HEAD.into(), Arc::new(head()));
                }
                let wide = full.x.abs().min(full.z.abs());
                self.plain(HEAD, place, Vec3::new(wide, full.y, wide))
            }
            "FileMesh" => match find(dom, mesh, "MeshId", assets, warn) {
                Some((key, _)) => Body {
                    mesh: key,
                    transform: Mat4::from(place) * Mat4::from_scale(scale),
                    skin: None,
                    own_uv: true,
                },
                None => self.plain("Block", place, size),
            },
            "Sphere" => self.plain("Ball", place, full),
            "Cylinder" => self.plain("Cylinder", place, full),
            "Upright" => self.plain("Cylinder", upright, Vec3::new(full.y, full.x, full.z)),
            "Wedge" => self.plain("Wedge", place, full),
            "CornerWedge" => self.plain("CornerWedge", place, full),
            "Brick" | "Torso" => self.plain("Block", place, full),
            other => {
                warn.once(format!(
                    "MeshType {other} is not supported yet and is drawn as a box ({})",
                    dom.full_name(mesh)
                ));
                self.plain("Block", place, full)
            }
        }
    }

    fn skin(
        &mut self,
        dom: &Dom,
        part: Id,
        data: &MeshData,
        warn: &mut Warnings,
    ) -> Option<Arc<Vec<Mat4>>> {
        let Some(Value::String(names)) = dom.get(part).attributes.get("Joints") else {
            return None;
        };
        if data.vertices.iter().all(|v| v.weights == Vec4::ZERO) {
            return None;
        }
        let alive = |b: &(Id, Affine3A)| dom.try_get(b.0).is_some_and(|i| i.parent.is_some());
        let old = self.skins.get(&part).filter(|s| s.0 == *names);
        let old: Vec<_> = old.map_or(vec![], |s| {
            s.1.iter().map(|b| b.filter(|b| alive(b))).collect()
        });
        // Bones not found yet are searched again: scripts may add them later.
        if old.is_empty() || old.iter().any(Option::is_none) {
            let mut bones = bones(dom, part, names);
            // Those already found keep their first bind pose.
            for (new, old) in bones.iter_mut().zip(old) {
                *new = old.or(*new);
            }
            if let Some(n) = bones.iter().position(Option::is_none) {
                warn.once(format!(
                    "Bone \"{}\" for {} was not found; that part of the mesh stays still",
                    names.lines().nth(n).unwrap_or(""),
                    dom.full_name(part)
                ));
            }
            self.skins.insert(part, (names.clone(), bones));
        }
        let still = Mat4::from(part_place(dom, part));
        let list = self.skins[&part]
            .1
            .iter()
            .map(|b| {
                let (bone, inverse) = (*b)?;
                let inverse = match dom.get(bone).attributes.get("InverseBind") {
                    Some(Value::CFrame(m)) => *m,
                    _ => inverse,
                };
                Some(Mat4::from(world(dom, bone)? * inverse)).filter(Mat4::is_finite)
            })
            .map(|m| m.unwrap_or(still))
            .collect();
        Some(Arc::new(list))
    }
}

/// Find bones by name: inside the part first, then in the enclosing model. Without the
/// `InverseBind` attribute, the current rest pose is taken as the bind pose.
fn bones(dom: &Dom, part: Id, names: &str) -> Vec<Option<(Id, Affine3A)>> {
    let names: Vec<&str> = names.lines().collect();
    let mut out: Vec<Option<(Id, Affine3A)>> = vec![None; names.len()];
    let mut around = Some(part);
    while let Some(top) =
        around.filter(|t| !matches!(dom.get(*t).class.as_str(), "Workspace" | "DataModel"))
    {
        let mut by_name: HashMap<&str, Id> = HashMap::new();
        for id in dom.descendants(top) {
            let i = dom.get(id);
            if i.class == "Bone" {
                by_name.entry(&i.name).or_insert(id);
            }
        }
        for (slot, name) in out.iter_mut().zip(&names) {
            if slot.is_none()
                && let Some(id) = by_name.get(name)
            {
                *slot = Some((*id, rest(dom, *id).inverse()));
            }
        }
        if out.iter().all(Option::is_some) {
            break;
        }
        around = dom.get(top).parent;
    }
    out
}

/// The bone's rest position relative to its owning part.
fn rest(dom: &Dom, bone: Id) -> Affine3A {
    let mut m = Affine3A::IDENTITY;
    let mut at = Some(bone);
    while let Some(id) = at.filter(|i| dom.get(*i).class == "Bone") {
        m = dom.cframe(id, "CFrame") * m;
        at = dom.get(id).parent;
    }
    m
}

fn find(
    dom: &Dom,
    id: Id,
    name: &str,
    assets: &Assets,
    warn: &mut Warnings,
) -> Option<(AssetKey, Arc<MeshData>)> {
    let text = dom.text(id, name);
    if let Some((key, data)) = assets.meshes.get_key_value(text) {
        return Some((key.clone(), data.clone()));
    }
    let place = dom.full_name(id);
    warn.once(if text.is_empty() {
        format!("{place} has no {name} yet; drawn as a box")
    } else if text.contains("://") {
        format!("Mesh \"{text}\" is not downloaded ({place}); drawn as a box. Export the model to GLB and import it")
    } else {
        format!("Mesh \"{text}\" is not in the assets ({place}); drawn as a box")
    });
    None
}

/// The classic head: an upright cylinder with rounded edges, size 1x1x1.
fn head() -> MeshData {
    const AROUND: u32 = 40;
    const ROUND: u32 = 8;
    let bevel = 0.2;
    let mut profile = vec![(Vec2::new(0.0, 0.5), Vec2::Y)];
    let arc = |low: bool| {
        (0..=ROUND).map(move |i| {
            let a = i as f32 / ROUND as f32 * std::f32::consts::FRAC_PI_2;
            let n = if low {
                Vec2::new(a.cos(), -a.sin())
            } else {
                Vec2::new(a.sin(), a.cos())
            };
            let center = Vec2::new(0.5 - bevel, if low { bevel - 0.5 } else { 0.5 - bevel });
            (center + n * bevel, n)
        })
    };
    profile.extend(arc(false));
    profile.extend(arc(true));
    profile.push((Vec2::new(0.0, -0.5), Vec2::NEG_Y));
    let mut vertices = vec![];
    for (p, n) in &profile {
        for i in 0..=AROUND {
            let u = i as f32 / AROUND as f32;
            let (s, c) = (u * std::f32::consts::TAU).sin_cos();
            vertices.push(Vertex {
                position: Vec3::new(p.x * s, p.y, p.x * c),
                normal: Vec3::new(n.x * s, n.y, n.x * c),
                uv: Vec2::new(u, 0.5 - p.y),
                color: Vec4::ONE,
                ..Vertex::default()
            });
        }
    }
    let mut indices = vec![];
    let row = AROUND + 1;
    for y in 0..profile.len() as u32 - 1 {
        for i in 0..AROUND {
            let a = y * row + i;
            indices.extend([a, a + row, a + 1, a + 1, a + row, a + row + 1]);
        }
    }
    MeshData {
        vertices,
        indices,
        min: Vec3::splat(-0.5),
        max: Vec3::splat(0.5),
    }
}

/// The right and up directions of an image on a face, seen from outside.
fn face_axes(face: &str) -> (Vec3, Vec3, Vec3) {
    let n = face_normal(face);
    let up = if n.y != 0.0 { Vec3::NEG_Z } else { Vec3::Y };
    (n, up.cross(n), up)
}

impl Meshes {
    /// A Decal or Texture as a thin layer on top of the part's body.
    #[allow(clippy::too_many_arguments)]
    pub fn sticker(
        &mut self,
        dom: &Dom,
        id: Id,
        body: &Body,
        under: &Material,
        textures: &Textures,
        assets: &mut Assets,
        warn: &mut Warnings,
    ) -> Option<(AssetKey, Mat4, Material)> {
        let map = textures.image(dom, id, "Texture", assets, warn)?;
        let n = |name, d| {
            Some(dom.number(id, name, d))
                .filter(|v| v.is_finite())
                .unwrap_or(d)
        };
        let alpha = (1.0 - n("Transparency", 0.0).clamp(0.0, 1.0))
            * (1.0 - n("LocalTransparencyModifier", 0.0).clamp(0.0, 1.0));
        if alpha <= 0.0 {
            return None;
        }
        let vec2 = |name, d| match dom.prop(id, name) {
            Some(Value::Vector2(v)) if v.is_finite() => *v,
            _ => d,
        };
        let face = match dom.enum_name(id, "Face") {
            "" => "Front",
            f => f,
        };
        let (normal, right, up) = face_axes(face);
        let column = |i: usize| body.transform.col(i).truncate().length().max(1e-6);
        let size = Vec3::new(column(0), column(1), column(2));
        let (mut scale, mut shift) = (vec2("UVScale", Vec2::ONE), vec2("UVOffset", Vec2::ZERO));
        if dom.get(id).class == "Texture" {
            let span = if body.own_uv {
                self.studs_per_uv(id, body, size, assets)
            } else {
                Vec2::new((right * size).length(), (up * size).length())
            };
            let tile =
                Vec2::new(n("StudsPerTileU", 2.0), n("StudsPerTileV", 2.0)).max(Vec2::splat(0.01));
            scale *= span / tile;
            shift += Vec2::new(n("OffsetStudsU", 0.0), n("OffsetStudsV", 0.0)) / tile;
        }
        let spin = n("Rotation", 0.0).rem_euclid(360.0);
        let fits = scale == Vec2::ONE && shift == Vec2::ZERO && spin % 90.0 == 0.0;
        let material = Material {
            color: dom
                .color(id, "Color3", Color3::WHITE)
                .linear()
                .extend(alpha),
            color_map: Some(map),
            roughness: under.roughness,
            metalness: under.metalness,
            double_sided: under.double_sided,
            unlit: under.unlit || dom.bool(id, "Unlit", false),
            uv: Affine2::from_scale_angle_translation(scale, 0.0, scale * 0.5 - shift.fract())
                * Affine2::from_angle(-spin.to_radians())
                * Affine2::from_translation(Vec2::splat(-0.5)),
            // Mesh UVs may deliberately leave 0..1, so only the projection onto a face is clamped.
            clamp: fits && !body.own_uv,
            ..Material::default()
        };
        if body.own_uv {
            if face != "Front" {
                warn.once(format!(
                    "{}: Face does not apply to a mesh; the image follows the mesh's UVs",
                    dom.full_name(id)
                ));
            }
            return Some((body.mesh.clone(), body.transform, material));
        }
        // One mesh per shape and face; the texture's size and offset are in `Material::uv`.
        let key: AssetKey = format!("sim:decal:{}:{face}", body.mesh).into();
        if !assets.meshes.contains_key(&key) {
            let uv = |p: Vec3| Vec2::new(p.dot(right), -p.dot(up)) + 0.5;
            let shape = assets
                .meshes
                .get(&body.mesh)
                .filter(|_| &*body.mesh != "shape:Block")
                .cloned();
            let mesh = shape.map_or_else(|| quad(normal, right, up, uv), |m| patch(&m, normal, uv));
            assets.meshes.insert(key.clone(), Arc::new(mesh));
        }
        let lift = 0.002 * (1.0 + n("ZIndex", 1.0).clamp(0.0, 100.0));
        let grown = Mat4::from_scale((size + 2.0 * lift) / size);
        Some((key, body.transform * grown, material))
    }

    /// The length of one mesh UV unit in studs, so that `StudsPerTile` is meaningful on a mesh too.
    fn studs_per_uv(&mut self, id: Id, body: &Body, size: Vec3, assets: &Assets) -> Vec2 {
        if let Some((mesh, old, span)) = self.spans.get(&id)
            && (mesh, *old) == (&body.mesh, size)
        {
            return *span;
        }
        let span = assets
            .meshes
            .get(&body.mesh)
            .map_or(Vec2::ONE, |m| uv_span(m, size));
        self.spans.insert(id, (body.mesh.clone(), size, span));
        span
    }
}

/// The average length of the derivative of position with respect to U and V, weighted by each
/// triangle's UV area.
fn uv_span(mesh: &MeshData, size: Vec3) -> Vec2 {
    let (mut span, mut area) = (Vec2::ZERO, 0.0);
    for t in mesh.indices.as_chunks::<3>().0 {
        let corner = |i: usize| {
            let v = mesh.vertices.get(t[i] as usize)?;
            Some((v.position * size, v.uv))
        };
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
            continue;
        };
        let (e1, e2, d1, d2) = (b.0 - a.0, c.0 - a.0, b.1 - a.1, c.1 - a.1);
        span += Vec2::new(
            (e1 * d2.y - e2 * d1.y).length(),
            (e2 * d1.x - e1 * d2.x).length(),
        );
        area += d1.perp_dot(d2).abs();
    }
    let span = span / area;
    // A mesh without UVs has no texture size.
    if area > 1e-9 && span.is_finite() {
        span
    } else {
        Vec2::ONE
    }
}

fn quad(n: Vec3, right: Vec3, up: Vec3, uv: impl Fn(Vec3) -> Vec2) -> MeshData {
    let corner = |x: f32, y: f32| {
        let position = (n + right * x + up * y) * 0.5;
        Vertex {
            position,
            normal: n,
            uv: uv(position),
            color: Vec4::ONE,
            ..Vertex::default()
        }
    };
    MeshData {
        vertices: vec![
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        min: Vec3::splat(-0.5),
        max: Vec3::splat(0.5),
    }
}

/// The triangles that face a face's direction, with flat projected UVs.
fn patch(mesh: &MeshData, n: Vec3, uv: impl Fn(Vec3) -> Vec2) -> MeshData {
    let facing = |t: &[u32; 3]| {
        let p = |i: usize| mesh.vertices.get(t[i] as usize).map(|v| v.position);
        let (Some(a), Some(b), Some(c)) = (p(0), p(1), p(2)) else {
            return false;
        };
        (b - a).cross(c - a).normalize_or_zero().dot(n) > 0.15
    };
    MeshData {
        vertices: mesh
            .vertices
            .iter()
            .map(|v| Vertex {
                uv: uv(v.position),
                color: Vec4::ONE,
                ..*v
            })
            .collect(),
        indices: mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| facing(t))
            .flatten()
            .copied()
            .collect(),
        min: mesh.min,
        max: mesh.max,
    }
}

/// The light direction and center point of a face of a part or Attachment.
pub fn face_place(place: &Affine3A, size: Vec3, face: &str) -> (Vec3, Vec3) {
    let n = face_normal(face);
    let q: Quat = crate::space::turn(place);
    (place.transform_point3(n * size * 0.5), q * n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn head_and_quads_face_outward() {
        let m = head();
        let (_, right, up) = face_axes("Front");
        let q = quad(Vec3::NEG_Z, right, up, |p| {
            Vec2::new(p.dot(right), -p.dot(up)) + 0.5
        });
        for m in [&m, &q] {
            for t in m.indices.as_chunks::<3>().0 {
                let v = |i: usize| m.vertices[t[i] as usize];
                let n = (v(1).position - v(0).position).cross(v(2).position - v(0).position);
                assert!(n.length() < 1e-6 || n.dot(v(0).normal + v(1).normal + v(2).normal) > 0.0);
            }
        }
        // A 1x1 plane with UV 0..1 stretched to 6x4.
        let span = uv_span(&q, Vec3::new(6.0, 4.0, 1.0));
        assert!(span.abs_diff_eq(Vec2::new(6.0, 4.0), 1e-5), "{span}");
        assert_eq!(uv_span(&MeshData::default(), Vec3::ONE), Vec2::ONE);
        // Seen from the front (-Z), the left of the screen is +X.
        let top_left = q.vertices.iter().find(|v| v.uv.length() < 1e-6).unwrap();
        assert!(top_left.position.x > 0.0 && top_left.position.y > 0.0);
    }
}
