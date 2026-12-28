//! Turns `FrameScene` into a sorted and culled list of instances and draw batches.
use crate::assets::{Cache, Material, Mesh};
use crate::gpu::Gpu;
use crate::math::{
    Bounds, Cascade, LAMP_LAYERS, View, lamp_faces, lamp_rect, lamp_view, lamp_weight, light_tiles,
    shadow_splits,
};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;
use voidcam_core::glam::{Mat4, Vec3};
use voidcam_core::{AssetKey, Assets, Draw, Error, FrameScene, Light, Pattern, Result};

pub const UNLIT: u32 = 1;
pub const NORMAL_MAP: u32 = 2;
pub const SKINNED: u32 = 4;
pub const MIRRORED: u32 = 8;
/// Rougher surfaces do not mirror the screen.
pub const MIRROR_ROUGH: f32 = 0.35;

type F4 = [f32; 4];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FrameUniform {
    pub view_proj: [F4; 4],
    pub light_view_proj: [[F4; 4]; 2],
    pub camera: F4,
    pub right: F4,
    pub up: F4,
    pub forward: F4,
    pub viewport: F4,
    pub sun_direction: F4,
    pub sun_color: F4,
    pub shadow: F4,
    pub ambient: F4,
    pub sky_top: F4,
    pub sky_horizon: F4,
    pub fog: F4,
    pub lights: [u32; 4],
    pub effects: F4,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Instance {
    pub row_x: F4,
    pub row_y: F4,
    pub row_z: F4,
    pub color: F4,
    pub emissive: F4,
    pub surface: F4,
    pub outline: F4,
    pub fill: F4,
    pub uv: F4,
    pub info: [u32; 4],
}

/// Three rows of an affine matrix.
pub type Bone = [F4; 3];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLight {
    pub position: F4,
    pub color: F4,
    pub direction: F4,
    pub extra: F4,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuSprite {
    place: F4,
    shape: F4,
    color: F4,
    uv: F4,
    stretch: F4,
}
pub const SPRITE: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4
];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RibbonVertex {
    position: [f32; 3],
    uv: [f32; 2],
    color: F4,
    additive: f32,
}
pub const RIBBON: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4, 3 => Float32];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuUi {
    rect: F4,
    uv: F4,
    color: F4,
    extra: [f32; 2],
}
pub const UI: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x2];

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub enum Cull {
    Back,
    /// A mirroring transform flips the triangle winding.
    Front,
    None,
}

pub struct Batch {
    pub mesh: Arc<Mesh>,
    pub material: Arc<Material>,
    pub cull: Cull,
    /// Uses the texture's alpha when drawing shadows.
    pub cutout: bool,
    pub pattern: bool,
    /// Smooth enough to mirror the screen; only set while reflections are on.
    pub glossy: bool,
    /// A slice of `Prepared::order`.
    pub range: Range<u32>,
}

pub enum Blended {
    Mesh(Batch),
    Sprites(Arc<Material>, Range<u32>),
    Ribbon(Arc<Material>, Range<u32>),
}

#[derive(Default)]
pub struct Prepared {
    /// The main camera, then one per active shadow cascade, then one per lamp shadow map.
    pub uniforms: Vec<FrameUniform>,
    pub instances: Vec<Instance>,
    pub bones: Vec<Bone>,
    pub lights: Vec<GpuLight>,
    pub tiles: Vec<u32>,
    /// Instance numbers; each batch uses one contiguous slice.
    pub order: Vec<u32>,
    pub opaque: Vec<Batch>,
    pub blended: Vec<Blended>,
    pub shadows: Vec<Vec<Batch>>,
    /// One list per layer of the lamp shadow maps.
    pub lamps: Vec<Vec<Batch>>,
    /// Light number and screen rectangle of every visible cone.
    pub beams: Vec<(u32, [u32; 4])>,
    pub occlusion: bool,
    pub reflections: bool,
    pub highlights: Vec<Batch>,
    pub sprites: Vec<GpuSprite>,
    pub ribbons: Vec<RibbonVertex>,
    pub ui: Vec<GpuUi>,
    pub ui_batches: Vec<(Arc<Material>, Range<u32>)>,
}

struct Item {
    instance: u32,
    mesh: Arc<Mesh>,
    material: Arc<Material>,
    cull: Cull,
    bounds: Bounds,
    cutout: bool,
    pattern: bool,
    glossy: bool,
}

pub struct Builder<'a> {
    pub gpu: &'a Gpu,
    pub cache: &'a mut Cache,
    pub assets: &'a Assets,
    pub warnings: &'a mut BTreeSet<&'static str>,
}

fn rows(m: &Mat4) -> Bone {
    let t = m.transpose();
    [t.x_axis.into(), t.y_axis.into(), t.z_axis.into()]
}

fn bad(what: &str) -> Error {
    Error::new(format!(
        "{what} contains invalid numbers (NaN or infinity). Check for division by zero or CFrame.lookAt with two identical points"
    ))
}

impl Builder<'_> {
    pub fn build(&mut self, scene: &FrameScene, size: (u32, u32)) -> Result<Prepared> {
        let view = View::new(&scene.camera, size.0 as f32 / size.1 as f32)?;
        let mut out = Prepared::default();
        let env = &scene.environment;
        let colors = [
            env.sun_color,
            env.ambient,
            env.sky_top,
            env.sky_horizon,
            env.fog_color,
            scene.post.tint,
        ];
        if !colors.iter().all(|c| c.is_finite()) {
            return Err(bad(
                "A color of Lighting, Atmosphere, or ColorCorrectionEffect",
            ));
        }
        if !env.ambient_occlusion.is_finite() || !env.reflections.is_finite() {
            return Err(bad("The AmbientOcclusion or Reflections attribute"));
        }
        out.occlusion = env.ambient_occlusion > 0.0;
        out.reflections = env.reflections > 0.0;
        let sun = env.sun_direction.normalize_or(Vec3::Y);
        let shadows = env.shadows && env.sun_color.max_element() > 1e-3;
        let lamp_shadows = env.shadows && scene.lights.iter().any(|l| l.shadows);

        let (mut opaque, mut see_through, mut casters, mut marked) =
            (vec![], vec![], vec![], vec![]);
        let mut skins = HashMap::new();
        let mut content = 0.0f32;
        let mut base_blended = true;
        for draw in &scene.draws {
            let layer = draw.material.layer;
            let Some((item, blended)) = self.item(draw, &mut out, &mut skins)? else {
                base_blended |= !layer;
                continue;
            };
            if !layer {
                base_blended = blended;
            }
            let item = Arc::new(item);
            let casts =
                (shadows || lamp_shadows) && draw.cast_shadow && draw.material.color.w >= 0.5;
            if casts {
                casters.push(item.clone());
            }
            if !view.sees(&item.bounds) {
                continue;
            }
            if draw.outline.w > 0.0 || draw.fill.w > 0.0 {
                marked.push(item.clone());
            }
            let depth = view.forward.dot(item.bounds.center - view.position);
            content = content.max(depth + item.bounds.reach(view.forward));
            if blended || layer {
                // Layers on an opaque body are drawn before all transparent objects. The depth test
                // only lets through those whose surface is visible, so their distance does not
                // matter.
                let distance = if layer && !base_blended {
                    f32::INFINITY
                } else {
                    item.bounds.center.distance_squared(view.position)
                };
                see_through.push((distance, item));
            } else {
                opaque.push((depth, item));
            }
        }

        // Equal batches sit next to each other; within them the near ones come first so that
        // covered pixels are not computed.
        opaque.sort_by(|a, b| {
            batch_key(&a.1)
                .cmp(&batch_key(&b.1))
                .then(a.0.total_cmp(&b.0))
        });
        out.opaque = group(opaque.iter().map(|o| &o.1), &mut out.order, batch_key);
        // Highlights are always in front, so only their batch matters.
        marked.sort_by_key(|i| batch_key(i));
        out.highlights = group(marked.iter(), &mut out.order, batch_key);

        let mut uniform = uniform(scene, &view, sun, size);
        let maps = self.lights(scene, &view, size, &mut uniform, &mut out)?;
        if shadows && !casters.is_empty() && content > 0.0 {
            self.cascades(&view, sun, content, &casters, &mut uniform, &mut out);
        }
        out.uniforms.insert(0, uniform);
        // The cascade matrix goes through `view_proj` so that the vertex shader is the same.
        for (i, slot) in out.uniforms.iter_mut().enumerate().skip(1) {
            slot.view_proj = uniform.light_view_proj[i - 1];
        }
        let key = |i: &Item| {
            (
                i.cutout,
                i.cull,
                if i.cutout { i.material.id } else { 0 },
                i.mesh.id,
            )
        };
        for map in maps {
            let mut hit: Vec<_> = casters.iter().filter(|i| map.sees(&i.bounds)).collect();
            hit.sort_by_key(|i| key(i));
            out.lamps.push(group(hit.into_iter(), &mut out.order, key));
            out.uniforms.push(FrameUniform {
                view_proj: map.view_proj.to_cols_array_2d(),
                ..uniform
            });
        }

        self.blended(scene, &view, see_through, &mut out)?;
        self.ui(scene, &mut out)?;
        Ok(out)
    }

    fn item(
        &mut self,
        draw: &Draw,
        out: &mut Prepared,
        skins: &mut HashMap<*const Vec<Mat4>, u32>,
    ) -> Result<Option<(Item, bool)>> {
        let m = &draw.material;
        let numbers = [m.roughness, m.metalness, m.alpha_cutoff];
        if !m.color.is_finite()
            || !m.emissive.is_finite()
            || !m.uv.is_finite()
            || !numbers.iter().all(|n| n.is_finite())
            || !draw.outline.is_finite()
            || !draw.fill.is_finite()
        {
            return Err(bad(&format!(
                "The Transparency, color, or material of the object with mesh \"{}\"",
                draw.mesh
            )));
        }
        if m.color.w <= 0.0 {
            return Ok(None);
        }
        let mesh = self.cache.mesh(self.gpu, self.assets, &draw.mesh)?;
        if mesh.count == 0 {
            return Ok(None);
        }
        let maps = [&m.color_map, &m.normal_map, &m.surface_map, &m.emissive_map].map(Clone::clone);
        let material = self.cache.material(self.gpu, self.assets, maps, m.clamp)?;
        let skin = draw.skin.as_ref().filter(|_| !mesh.joints.is_empty());
        let (bounds, first_bone) = if let Some(skin) = skin {
            if skin.len() < mesh.joints.len() {
                return Err(Error::new(format!(
                    "Mesh \"{}\" uses {} bones but only {} were given. Check its Joints attribute and Bones",
                    draw.mesh,
                    mesh.joints.len(),
                    skin.len()
                )));
            }
            if skin.iter().any(|b| !b.is_finite()) {
                return Err(bad(&format!("A bone of mesh \"{}\"", draw.mesh)));
            }
            let first = *skins.entry(Arc::as_ptr(skin)).or_insert_with(|| {
                let first = out.bones.len() as u32;
                out.bones.extend(skin.iter().map(rows));
                first
            });
            (Bounds::skinned(&mesh.joints, skin), first)
        } else {
            if !draw.transform.is_finite() {
                return Err(bad(&format!(
                    "The CFrame or Size of the object with mesh \"{}\"",
                    draw.mesh
                )));
            }
            (Bounds::new(mesh.min, mesh.max, &draw.transform), 0)
        };
        let mirrored = skin.is_none() && draw.transform.determinant() < 0.0;
        let mut flags = 0;
        for (on, flag) in [
            (m.unlit, UNLIT),
            (m.normal_map.is_some(), NORMAL_MAP),
            (skin.is_some(), SKINNED),
            (mirrored, MIRRORED),
        ] {
            flags |= if on { flag } else { 0 };
        }
        let [row_x, row_y, row_z] = rows(&draw.transform);
        let soft_alpha = m.alpha_cutoff <= 0.0 && (material.translucent || mesh.translucent);
        let instance = out.instances.len() as u32;
        out.instances.push(Instance {
            row_x,
            row_y,
            row_z,
            color: m.color.into(),
            emissive: m.emissive.extend(m.alpha_cutoff.max(0.0)).into(),
            surface: [
                m.roughness,
                m.metalness,
                m.uv.translation.x,
                m.uv.translation.y,
            ],
            outline: draw.outline.into(),
            fill: draw.fill.into(),
            uv: m.uv.matrix2.to_cols_array(),
            info: [first_bone, m.pattern as u32, flags, 0],
        });
        let cull = match (m.double_sided, mirrored) {
            (true, _) => Cull::None,
            (_, true) => Cull::Front,
            _ => Cull::Back,
        };
        let item = Item {
            instance,
            cutout: m.alpha_cutoff > 0.0 || soft_alpha,
            pattern: m.pattern != Pattern::None,
            glossy: out.reflections
                && !m.unlit
                && (m.roughness < MIRROR_ROUGH || m.surface_map.is_some()),
            mesh,
            material,
            cull,
            bounds,
        };
        Ok(Some((item, m.color.w < 0.999 || soft_alpha)))
    }

    /// Returns the cameras of the lamp shadow maps.
    fn lights(
        &mut self,
        scene: &FrameScene,
        view: &View,
        size: (u32, u32),
        uniform: &mut FrameUniform,
        out: &mut Prepared,
    ) -> Result<Vec<View>> {
        let mut seen: Vec<Light> = vec![];
        for light in &scene.lights {
            if !light.position.is_finite()
                || !light.range.is_finite()
                || !light.color.is_finite()
                || !light.beam.is_finite()
            {
                return Err(bad("Light"));
            }
            if light.range <= 0.0 || light.color.max_element() <= 0.0 {
                continue;
            }
            if !view.sees_sphere(light.position, light.range) {
                continue;
            }
            seen.push(*light);
        }
        let (tiles, words) = light_tiles(view, &seen);
        uniform.lights = [words, seen.len() as u32, 0, 0];
        out.tiles = tiles;
        let mut extra = vec![[0.0; 4]; seen.len()];
        let mut maps = vec![];
        let mut order: Vec<usize> = (0..seen.len())
            .filter(|i| scene.environment.shadows && seen[*i].shadows)
            .collect();
        order.sort_by(|a, b| lamp_weight(view, &seen[*b]).total_cmp(&lamp_weight(view, &seen[*a])));
        for index in order {
            let (tan, faces) = lamp_faces(&seen[index]);
            if maps.len() + faces.len() > LAMP_LAYERS {
                self.warnings.insert(
                    "Too many lamps with Shadows = true on screen: the weakest ones are drawn without shadows. One frame has room for 24 maps; a SpotLight uses 1, a PointLight or a SpotLight wider than 120 degrees uses 6",
                );
                continue;
            }
            let first = (maps.len() + 1) as f32;
            extra[index] = [if faces.len() > 1 { -first } else { first }, tan, 0.0, 0.0];
            for face in faces {
                maps.push(lamp_view(&seen[index], tan, face)?);
            }
        }
        for (index, light) in seen.iter().enumerate() {
            // A cone of 180 degrees or more has no visible edge.
            if light.beam > 0.0 && light.cone > 0.01 {
                extra[index][2] = light.beam.min(1.0);
                out.beams.push((index as u32, lamp_rect(view, light, size)));
            }
        }
        out.lights = seen
            .iter()
            .zip(extra)
            .map(|(l, extra)| GpuLight {
                position: l.position.extend(l.range).into(),
                color: l.color.extend(l.cone.max(-1.0)).into(),
                direction: l.direction.normalize_or(Vec3::NEG_Y).extend(0.0).into(),
                extra,
            })
            .collect();
        Ok(maps)
    }

    fn cascades(
        &self,
        view: &View,
        sun: Vec3,
        content: f32,
        casters: &[Arc<Item>],
        uniform: &mut FrameUniform,
        out: &mut Prepared,
    ) {
        let key = |i: &Item| {
            (
                i.cutout,
                if i.cutout { i.material.id } else { 0 },
                i.mesh.id,
            )
        };
        let mut near = view.near;
        for (index, far) in shadow_splits(content).into_iter().enumerate() {
            let cascade = Cascade::fit(view, near, far, sun);
            let mut top = f32::MIN;
            let mut hit: Vec<&Arc<Item>> = vec![];
            for item in casters {
                if let Some(z) = cascade.casts(&item.bounds) {
                    top = top.max(z);
                    hit.push(item);
                }
            }
            hit.sort_by_key(|i| key(i));
            uniform.light_view_proj[index] = cascade.matrix(top).to_cols_array_2d();
            uniform.shadow[index] = far;
            uniform.shadow[2 + index] = cascade.texel();
            uniform.sun_direction[3] = (index + 1) as f32;
            out.shadows
                .push(group(hit.into_iter(), &mut out.order, key));
            near = far;
        }
        for _ in 0..out.shadows.len() {
            out.uniforms.push(*uniform);
        }
    }

    fn blended(
        &mut self,
        scene: &FrameScene,
        view: &View,
        meshes: Vec<(f32, Arc<Item>)>,
        out: &mut Prepared,
    ) -> Result<()> {
        enum Layer {
            Mesh(Arc<Item>),
            Other(Blended),
        }
        let mut layers: Vec<(f32, Layer)> = meshes
            .into_iter()
            .map(|(d, i)| (d, Layer::Mesh(i)))
            .collect();
        for batch in &scene.sprites {
            let mut seen = vec![];
            for s in &batch.sprites {
                if !s.position.is_finite()
                    || !s.size.is_finite()
                    || !s.stretch.is_finite()
                    || !s.rotation.is_finite()
                    || !s.color.is_finite()
                {
                    return Err(bad("Particle"));
                }
                if s.color.w > 0.0 && view.sees_sphere(s.position, s.size.length() * 0.5) {
                    seen.push((s.position.distance_squared(view.position), s));
                }
            }
            if seen.is_empty() {
                continue;
            }
            if batch.additive < 1.0 {
                seen.sort_by(|a, b| b.0.total_cmp(&a.0));
            }
            let first = out.sprites.len() as u32;
            let glow = if batch.texture.is_none() { 1.0 } else { 0.0 };
            out.sprites.extend(seen.iter().map(|(_, s)| GpuSprite {
                place: s.position.extend(s.rotation).into(),
                shape: [
                    s.size.x,
                    s.size.y,
                    batch.additive.clamp(0.0, 1.0),
                    batch.lit.clamp(0.0, 1.0),
                ],
                color: s.color.into(),
                uv: s.uv.into(),
                stretch: s.stretch.extend(glow).into(),
            }));
            let distance = seen.iter().map(|s| s.0).sum::<f32>() / seen.len() as f32;
            let material = self.color_only(&batch.texture)?;
            let range = first..out.sprites.len() as u32;
            layers.push((distance, Layer::Other(Blended::Sprites(material, range))));
        }
        for ribbon in &scene.ribbons {
            if ribbon.points.len() < 3 {
                continue;
            }
            let first = out.ribbons.len() as u32;
            let mut center = Vec3::ZERO;
            for (position, uv, color) in &ribbon.points {
                if !position.is_finite() || !uv.is_finite() || !color.is_finite() {
                    return Err(bad("A Trail or Beam"));
                }
                center += *position;
                out.ribbons.push(RibbonVertex {
                    position: (*position).into(),
                    uv: (*uv).into(),
                    color: (*color).into(),
                    additive: ribbon.additive.clamp(0.0, 1.0),
                });
            }
            center /= ribbon.points.len() as f32;
            let material = self.color_only(&ribbon.texture)?;
            let range = first..out.ribbons.len() as u32;
            layers.push((
                center.distance_squared(view.position),
                Layer::Other(Blended::Ribbon(material, range)),
            ));
        }
        // Farthest first; `sort_by` is stable, so items at equal distance keep their order.
        layers.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut run: Vec<Arc<Item>> = vec![];
        for (_, layer) in layers {
            match layer {
                Layer::Mesh(item) => run.push(item),
                Layer::Other(other) => {
                    out.blended.extend(
                        group(run.iter(), &mut out.order, batch_key)
                            .into_iter()
                            .map(Blended::Mesh),
                    );
                    run.clear();
                    out.blended.push(other);
                }
            }
        }
        out.blended.extend(
            group(run.iter(), &mut out.order, batch_key)
                .into_iter()
                .map(Blended::Mesh),
        );
        Ok(())
    }

    fn ui(&mut self, scene: &FrameScene, out: &mut Prepared) -> Result<()> {
        for quad in &scene.ui {
            if !quad.position.is_finite()
                || !quad.size.is_finite()
                || !quad.rotation.is_finite()
                || !quad.color.is_finite()
            {
                return Err(bad("A ScreenGui element"));
            }
            if quad.color.w <= 0.0 || quad.size.x <= 0.0 || quad.size.y <= 0.0 {
                continue;
            }
            let material = self.color_only(&quad.texture)?;
            let at = out.ui.len() as u32;
            out.ui.push(GpuUi {
                rect: [quad.position.x, quad.position.y, quad.size.x, quad.size.y],
                uv: quad.uv.into(),
                color: quad.color.into(),
                extra: [quad.rotation, quad.corner_radius.max(0.0)],
            });
            match out.ui_batches.last_mut() {
                Some((last, range)) if last.id == material.id => range.end = at + 1,
                _ => out.ui_batches.push((material, at..at + 1)),
            }
        }
        Ok(())
    }

    fn color_only(&mut self, texture: &Option<AssetKey>) -> Result<Arc<Material>> {
        self.cache.material(
            self.gpu,
            self.assets,
            [texture.clone(), None, None, None],
            false,
        )
    }
}

fn uniform(scene: &FrameScene, view: &View, sun: Vec3, size: (u32, u32)) -> FrameUniform {
    let env = &scene.environment;
    let (w, h) = (size.0 as f32, size.1 as f32);
    FrameUniform {
        view_proj: view.view_proj.to_cols_array_2d(),
        light_view_proj: [[[0.0; 4]; 4]; 2],
        camera: view.position.extend(view.near).into(),
        right: (view.right * view.tan.x).extend(view.far).into(),
        up: (view.up * view.tan.y).extend(0.0).into(),
        forward: view.forward.extend(0.0).into(),
        viewport: [w, h, 1.0 / w, 1.0 / h],
        sun_direction: sun.extend(0.0).into(),
        sun_color: env.sun_color.extend(0.0).into(),
        shadow: [0.0; 4],
        ambient: env.ambient.extend(0.0).into(),
        sky_top: env.sky_top.extend(env.stars.max(0.0)).into(),
        sky_horizon: env.sky_horizon.extend(0.0).into(),
        fog: env.fog_color.extend(env.fog_density.max(0.0)).into(),
        lights: [0; 4],
        effects: [
            env.ambient_occlusion.clamp(0.0, 1.0),
            env.reflections.clamp(0.0, 1.0),
            0.0,
            0.0,
        ],
    }
}

fn batch_key(i: &Item) -> (bool, bool, Cull, u32, u32) {
    (i.glossy, i.pattern, i.cull, i.material.id, i.mesh.id)
}

/// Merge consecutive items with the same key into one instanced draw.
fn group<'a, K: PartialEq>(
    items: impl Iterator<Item = &'a Arc<Item>>,
    order: &mut Vec<u32>,
    key: impl Fn(&Item) -> K,
) -> Vec<Batch> {
    let mut out: Vec<Batch> = vec![];
    let mut last = None;
    for item in items {
        let at = order.len() as u32;
        order.push(item.instance);
        let k = Some(key(item));
        if k == last {
            out.last_mut()
                .expect("an equal key means the group already exists")
                .range
                .end = at + 1;
            continue;
        }
        last = k;
        out.push(Batch {
            mesh: item.mesh.clone(),
            material: item.material.clone(),
            cull: item.cull,
            cutout: item.cutout,
            pattern: item.pattern,
            glossy: item.glossy,
            range: at..at + 1,
        });
    }
    out
}
