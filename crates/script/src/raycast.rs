//! Segment queries against the live scene, including edits before the next physics tick.
use crate::cframe::{CF, parts};
use crate::instance::I;
use crate::triangle_cast::{self, Contact, Sweep};
use crate::types::{V3, enum_from, enum_item, to_lua};
use crate::{fail, meta, state, virtuals};
use mlua::{
    FromLua, Lua, MetaMethod, Table, UserData, UserDataFields, UserDataMethods, UserDataRef,
};
use voidcam_core::glam::{Affine3A, Vec3, Vec3A};
use voidcam_core::{Dom, Id, MeshData, Value};

#[derive(Default)]
struct Params<const OVERLAP: bool> {
    max_parts: usize,
    roots: Vec<I>,
    include: bool,
    respect_collide: bool,
    ignore_water: bool,
    exact_meshes: bool,
}

impl<const OVERLAP: bool> UserData for Params<OVERLAP> {
    fn add_fields<F: UserDataFields<Self>>(f: &mut F) {
        f.add_meta_field(
            MetaMethod::Type,
            if OVERLAP {
                "OverlapParams"
            } else {
                "RaycastParams"
            },
        );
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
        if OVERLAP {
            f.add_field_method_get("MaxParts", |_, p| Ok(p.max_parts));
            f.add_field_method_set("MaxParts", |_, p, value| {
                p.max_parts = value;
                Ok(())
            });
        } else {
            f.add_field_method_get("ExactMeshes", |_, p| Ok(p.exact_meshes));
            f.add_field_method_set("ExactMeshes", |_, p, value| {
                p.exact_meshes = value;
                Ok(())
            });
            f.add_field_method_get("IgnoreWater", |_, p| Ok(p.ignore_water));
            f.add_field_method_set("IgnoreWater", |_, p, value| {
                p.ignore_water = value;
                Ok(())
            });
        }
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

// In target space the two boxes overlap while their projected intervals overlap
// on all face normals and all pairs of crossed edges.
fn boxes(frame: Affine3A, half: Vec3, target: Vec3, delta: Vec3) -> Option<(f32, Vec3)> {
    let (basis, center) = parts(frame);
    let mut near = f32::NEG_INFINITY;
    let mut far = 1.0_f32;
    let mut normal = Vec3::ZERO;
    let fixed = [Vec3::X, Vec3::Y, Vec3::Z];
    let moving = [basis.x_axis, basis.y_axis, basis.z_axis];
    let crossed = fixed.into_iter().flat_map(|a| moving.map(|b| a.cross(b)));
    for axis in fixed.into_iter().chain(moving).chain(crossed) {
        if axis.length_squared() < 1e-12 {
            continue;
        }
        let axis = axis.normalize();
        let reach = target.dot(axis.abs()) + half.dot((basis.transpose() * axis).abs());
        let at = center.dot(axis);
        let speed = delta.dot(axis);
        if speed == 0.0 {
            if at.abs() > reach {
                return None;
            }
            continue;
        }
        let a = (-reach - at) / speed;
        let b = (reach - at) / speed;
        if a.min(b) > near {
            near = a.min(b);
            normal = -speed.signum() * axis;
        }
        far = far.min(a.max(b));
        if near > far || far < 0.0 {
            return None;
        }
    }
    Some((near, normal))
}

// Clip the edges of each box against the other at first contact. The average
// lies on the common patch even for edge/edge and face/face contacts.
fn contact(frame: Affine3A, half: Vec3, target: Vec3) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut count = 0;
    for (from, size, bounds, back) in [
        (frame, half, target, Affine3A::IDENTITY),
        (frame.inverse(), target, half, frame),
    ] {
        let bounds = bounds + Vec3::splat(1e-5 * (1.0 + size.max_element() + bounds.max_element()));
        for x in [-size.x, size.x] {
            for y in [-size.y, size.y] {
                for z in [-size.z, size.z] {
                    let corner = Vec3::new(x, y, z);
                    let point = from.transform_point3(corner);
                    if point.abs().cmple(bounds).all() {
                        sum += back.transform_point3(point);
                        count += 1;
                    } else {
                        for axis in 0..3 {
                            let mut edge = Vec3::ZERO;
                            edge[axis] = -2.0 * corner[axis];
                            let edge = from.transform_vector3(edge);
                            if let Some((t, _)) = entrance(point, edge, bounds) {
                                sum += back.transform_point3(point + t * edge);
                                count += 1;
                            }
                        }
                    }
                }
            }
        }
    }
    let point = if count > 0 {
        sum / count as f32
    } else {
        frame.translation.into()
    };
    point.clamp(-target, target)
}

// A sphere touches when its center is radius away from the closest point
// on the box. Between face-plane crossings the squared distance is quadratic.
fn sphere(origin: Vec3, delta: Vec3, half: Vec3, radius: f32) -> Option<(f32, Vec3)> {
    let mut times = [1.0; 8];
    times[0] = 0.0;
    let mut n = 1;
    for i in 0..3 {
        if delta[i] == 0.0 {
            continue;
        }
        for plane in [-half[i], half[i]] {
            let t = (plane - origin[i]) / delta[i];
            if t > 0.0 && t < 1.0 {
                times[n] = t;
                n += 1;
            }
        }
    }
    times[..=n].sort_by(f32::total_cmp);
    for pair in times[..=n].windows(2) {
        let start = pair[0];
        let mid = origin + delta * ((start + pair[1]) * 0.5);
        let mask = mid.abs().cmpgt(half);
        let v = Vec3::select(mask, delta, Vec3::ZERO);
        let offset = Vec3::select(
            mask,
            origin + delta * start - mid.signum() * half,
            Vec3::ZERO,
        );
        let a = v.length_squared();
        let b = offset.dot(v);
        let c = offset.length_squared() - radius * radius;
        if start == 0.0 && c < 0.0 {
            return None;
        }
        if a == 0.0 || b >= 0.0 {
            continue;
        }
        let disc = b * b - a * c;
        if disc < 0.0 {
            continue;
        }
        let t = start + c / (-b + disc.sqrt());
        if t >= start && t <= pair[1] {
            let center = origin + delta * t;
            return Some((t, (center - center.clamp(-half, half)).normalize_or_zero()));
        }
    }
    None
}

#[derive(Clone, Copy)]
enum Shape {
    Ray,
    Box(Vec3),
    Sphere(f32),
}

struct Query {
    frame: Affine3A,
    shape: Shape,
    skip: Option<Id>,
}

impl Query {
    fn block(CF(frame): CF, V3(size): V3) -> mlua::Result<Self> {
        if !frame.is_finite() || !size.is_finite() || size.min_element() <= 0.0 {
            return Err(fail("Expected a finite CFrame and positive box size"));
        }
        Ok(Self {
            frame,
            shape: Shape::Box(size * 0.5),
            skip: None,
        })
    }

    fn ball(V3(center): V3, radius: f32) -> mlua::Result<Self> {
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return Err(fail("Expected a finite center and positive radius"));
        }
        Ok(Self {
            frame: Affine3A::from_translation(center),
            shape: Shape::Sphere(radius),
            skip: None,
        })
    }

    fn part(lua: &Lua, I(id): I) -> mlua::Result<Self> {
        let st = state(lua);
        if !meta::is_a(&st.class_of(id)?, "BasePart") {
            return Err(fail("Expected a BasePart"));
        }
        let dom = &st.shared.borrow().dom;
        let size = dom.vec3(id, "Size", Vec3::ONE);
        let mut q = Self::block(CF(dom.cframe(id, "CFrame")), V3(size))?;
        if dom.enum_name(id, "Shape") == "Ball" {
            q.shape = Shape::Sphere(size.x * 0.5);
        }
        q.skip = Some(id);
        Ok(q)
    }

    fn candidates<const O: bool>(
        &self,
        dom: &Dom,
        workspace: I,
        params: &Params<O>,
    ) -> mlua::Result<impl Iterator<Item = Id>> {
        if dom.get(workspace.0).class != "Workspace" {
            return Err(fail("Expected Workspace"));
        }
        let property = if params.respect_collide {
            "CanCollide"
        } else {
            "CanQuery"
        };
        Ok(virtuals::model_parts(dom, workspace.0)
            .into_iter()
            .filter(move |&id| {
                Some(id) != self.skip
                    && dom.bool(id, property, true)
                    && params
                        .roots
                        .iter()
                        .any(|root| root.0 == id || dom.is_descendant(id, root.0))
                        == params.include
            }))
    }

    fn overlap(self, lua: &Lua, workspace: I, params: Overlap) -> mlua::Result<Table> {
        let st = state(lua);
        let dom = &st.shared.borrow().dom;
        let defaults = Params::default();
        let p = params.as_deref().unwrap_or(&defaults);
        let limit = if p.max_parts == 0 {
            usize::MAX
        } else {
            p.max_parts
        };
        let ids = self
            .candidates(dom, workspace, p)?
            .filter(|&id| {
                let frame = dom.cframe(id, "CFrame").inverse() * self.frame;
                let half = dom.vec3(id, "Size", Vec3::ONE) * 0.5;
                match self.shape {
                    Shape::Box(size) => boxes(frame, size, half, Vec3::ZERO).is_some(),
                    Shape::Sphere(r) => {
                        let center = Vec3::from(frame.translation);
                        center.distance_squared(center.clamp(-half, half)) <= r * r
                    }
                    Shape::Ray => unreachable!(),
                }
            })
            .take(limit);
        st.list(lua, ids)
    }

    fn cast(
        self,
        lua: &Lua,
        workspace: I,
        V3(delta): V3,
        params: Cast,
    ) -> mlua::Result<Option<Hit>> {
        let length = delta.length();
        if length == 0.0 || !length.is_finite() || !self.frame.is_finite() {
            return Ok(None);
        }
        let st = state(lua);
        let shared = st.shared.borrow();
        let dom = &shared.dom;
        let defaults = Params::default();
        let params = params.as_deref().unwrap_or(&defaults);
        let mut skinning = st.ray_skin.borrow_mut();
        if params.exact_meshes {
            skinning.sweep(dom);
        }
        let mut closest = f32::INFINITY;
        let mut best = None;
        for id in self.candidates(dom, workspace, params)? {
            if params.ignore_water
                && dom.enum_name(id, "Material") == "Water"
                && std::iter::successors(dom.get(id).parent, |&parent| dom.get(parent).parent)
                    .any(|parent| dom.get(parent).class == "Terrain")
            {
                continue;
            }
            let mesh = (params.exact_meshes && dom.get(id).class == "MeshPart")
                .then(|| shared.assets.meshes.get(dom.text(id, "MeshId")))
                .flatten();
            let morphed = mesh.and_then(|mesh| {
                let targets = shared.assets.morphs.get(dom.text(id, "MeshId"))?;
                let weights = voidcam_core::morph_weights(dom, id, targets);
                weights
                    .iter()
                    .any(|w| *w != 0.0)
                    .then(|| voidcam_core::morph_mesh(mesh, targets, &weights))
            });
            let mesh = morphed.as_ref().or(mesh.map(|data| data.as_ref()));
            let skin = mesh.and_then(|mesh| skinning.matrices(dom, id, mesh));
            let target = if skin.is_some() {
                Affine3A::IDENTITY
            } else {
                dom.cframe(id, "CFrame")
            };
            let inverse = target.inverse();
            let frame = inverse * self.frame;
            let origin = Vec3::from(frame.translation);
            let d = inverse.transform_vector3(delta);
            let half = dom.vec3(id, "Size", Vec3::ONE) * 0.5;
            if let Some(mesh) = mesh {
                if let Some(Sweep { t, point, normal }) = mesh_cast(
                    self.shape,
                    mesh,
                    frame,
                    d,
                    half,
                    skin.as_ref().map(|(m, _)| m.as_slice()),
                    morphed.is_some(),
                ) && t < closest
                {
                    closest = t;
                    best = Some((
                        id,
                        target.transform_point3(point),
                        target.transform_vector3(normal),
                    ));
                }
                continue;
            }
            let hit = match self.shape {
                Shape::Ray => entrance(origin, d, half),
                Shape::Box(size) => boxes(frame, size, half, d),
                Shape::Sphere(r) => sphere(origin, d, half, r),
            };
            if let Some((t, normal)) = hit
                && t >= 0.0
                && t < closest
            {
                closest = t;
                let center = origin + d * t;
                let point = match self.shape {
                    Shape::Ray => center,
                    Shape::Sphere(_) => center.clamp(-half, half),
                    Shape::Box(size) => {
                        let at = Affine3A {
                            translation: Vec3A::from(center),
                            ..frame
                        };
                        contact(at, size, half)
                    }
                };
                best = Some((
                    id,
                    target.transform_point3(point),
                    target.transform_vector3(normal),
                ));
            }
        }
        let Some((id, position, normal)) = best else {
            return Ok(None);
        };
        let material = dom
            .prop(id, "Material")
            .cloned()
            .or_else(|| meta::prop(&dom.get(id).class, "Material").map(|p| p.default))
            .ok_or_else(|| fail("Missing BasePart.Material"))?;
        let mut object = id;
        let mut parent = dom.get(id).parent;
        while let Some(ancestor) = parent {
            let node = dom.get(ancestor);
            if node.class == "Terrain" {
                object = ancestor;
                break;
            }
            parent = node.parent;
        }
        Ok(Some(Hit {
            instance: I(object),
            position,
            normal: normal.normalize(),
            distance: length * closest,
            material,
        }))
    }
}

/// Precise casts against the same space, scale and pose as the renderer.
fn mesh_cast(
    shape: Shape,
    data: &MeshData,
    frame: Affine3A,
    delta: Vec3,
    half: Vec3,
    skin: Option<&[voidcam_core::glam::Mat4]>,
    deformed: bool,
) -> Option<Sweep> {
    let origin = Vec3::from(frame.translation);
    if skin.is_none() && !deformed {
        let half = half.max(Vec3::splat(1e-5));
        let hit = match shape {
            Shape::Ray => bounds_intersect(origin, delta, half),
            Shape::Sphere(r) => bounds_intersect(origin, delta, half + Vec3::splat(r)),
            Shape::Box(size) => boxes(frame, size, half, delta).is_some(),
        };
        if !hit {
            return None;
        }
    }
    let span = data.max - data.min;
    let fit = Vec3::select(
        span.cmpgt(Vec3::splat(1e-6)),
        (2.0 * half) / span.max(Vec3::splat(1e-6)),
        Vec3::ONE,
    );
    let center = (data.min + data.max) * 0.5;
    let posed = skin.map(|matrices| {
        data.vertices
            .iter()
            .map(|v| voidcam_sim::skin_position(v, matrices))
            .collect::<Vec<_>>()
    });
    let point = |i| match &posed {
        Some(p) => p.get(i).copied(),
        None => data
            .vertices
            .get(i)
            .map(|v: &voidcam_core::Vertex| (v.position - center) * fit),
    };
    if matches!(shape, Shape::Ray) {
        let (t, normal) = triangle_ray(data, origin, delta, point)?;
        return Some(Sweep {
            t,
            normal,
            point: origin + delta * t,
        });
    }
    let mut best: Option<Sweep> = None;
    for indices in data.indices.as_chunks::<3>().0 {
        let [Some(a), Some(b), Some(c)] = indices.map(|i| point(i as usize)) else {
            continue;
        };
        let tri = [a, b, c];
        let contact = match shape {
            Shape::Box(size) => triangle_cast::block(frame, delta, size, tri),
            Shape::Sphere(r) => triangle_cast::sphere(origin, delta, r, tri),
            Shape::Ray => unreachable!(),
        };
        match contact {
            Contact::Overlapping => return None,
            Contact::Hit(hit) if best.as_ref().is_none_or(|old| hit.t < old.t) => best = Some(hit),
            _ => {}
        }
    }
    best
}

fn triangle_ray(
    data: &MeshData,
    origin: Vec3,
    delta: Vec3,
    point: impl Fn(usize) -> Option<Vec3>,
) -> Option<(f32, Vec3)> {
    let mut best = None;
    for triangle in data.indices.chunks_exact(3) {
        let (Some(a), Some(b), Some(c)) = (
            point(triangle[0] as usize),
            point(triangle[1] as usize),
            point(triangle[2] as usize),
        ) else {
            continue;
        };
        let edge_a = b - a;
        let edge_b = c - a;
        let perpendicular = delta.cross(edge_b);
        let determinant = edge_a.dot(perpendicular);
        if determinant.abs() <= 1e-7 * edge_a.length() * perpendicular.length() {
            continue;
        }
        let from_a = origin - a;
        let u = from_a.dot(perpendicular) / determinant;
        if !(0.0..=1.0).contains(&u) {
            continue;
        }
        let across = from_a.cross(edge_a);
        let v = delta.dot(across) / determinant;
        let t = edge_b.dot(across) / determinant;
        if v >= 0.0
            && u + v <= 1.0
            && (0.0..=1.0).contains(&t)
            && best.is_none_or(|(last, _)| t < last)
        {
            let normal = edge_a.cross(edge_b).normalize_or_zero();
            best = Some((
                t,
                if normal.dot(delta) > 0.0 {
                    -normal
                } else {
                    normal
                },
            ));
        }
    }
    best
}

fn bounds_intersect(origin: Vec3, delta: Vec3, half: Vec3) -> bool {
    origin.abs().cmple(half).all() || entrance(origin, delta, half).is_some()
}

type Cast = Option<UserDataRef<Params<false>>>;
type Overlap = Option<UserDataRef<Params<true>>>;

pub fn install(lua: &Lua, r: &Table) -> mlua::Result<()> {
    let params = lua.create_table()?;
    params.set(
        "new",
        lua.create_function(|_, ()| Ok(Params::<false>::default()))?,
    )?;
    lua.globals().set("RaycastParams", params)?;
    let overlap = lua.create_table()?;
    overlap.set(
        "new",
        lua.create_function(|_, ()| Ok(Params::<true>::default()))?,
    )?;
    lua.globals().set("OverlapParams", overlap)?;
    r.set(
        "raycast",
        lua.create_function(|lua, (w, V3(origin), d, p): (I, V3, V3, Cast)| {
            Query {
                frame: Affine3A::from_translation(origin),
                shape: Shape::Ray,
                skip: None,
            }
            .cast(lua, w, d, p)
        })?,
    )?;
    r.set(
        "blockcast",
        lua.create_function(|lua, (w, c, s, d, p): (I, CF, V3, V3, Cast)| {
            Query::block(c, s)?.cast(lua, w, d, p)
        })?,
    )?;
    r.set(
        "spherecast",
        lua.create_function(|lua, (w, c, r, d, p): (I, V3, f32, V3, Cast)| {
            Query::ball(c, r)?.cast(lua, w, d, p)
        })?,
    )?;
    r.set(
        "shapecast",
        lua.create_function(|lua, (w, i, d, p): (I, I, V3, Cast)| {
            Query::part(lua, i)?.cast(lua, w, d, p)
        })?,
    )?;
    r.set(
        "boundsInBox",
        lua.create_function(|lua, (w, c, s, p): (I, CF, V3, Overlap)| {
            Query::block(c, s)?.overlap(lua, w, p)
        })?,
    )?;
    r.set(
        "boundsInRadius",
        lua.create_function(|lua, (w, c, r, p): (I, V3, f32, Overlap)| {
            Query::ball(c, r)?.overlap(lua, w, p)
        })?,
    )?;
    r.set(
        "partsInPart",
        lua.create_function(|lua, (w, i, p): (I, I, Overlap)| {
            Query::part(lua, i)?.overlap(lua, w, p)
        })?,
    )
}
