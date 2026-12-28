//! Meshes and textures on the GPU. Uploaded once per key, dropped after not being used for a while.
use crate::gpu::{FLOAT_TEXTURE, Gpu, SAMPLER, Texture};
use crate::shaders;
use panggung_core::glam::Vec3;
use panggung_core::{AssetKey, Assets, Error, ImageData, MeshData, Result};
use std::collections::HashMap;
use std::sync::Arc;

/// Number of unused frames before an asset is dropped (10 seconds at 30 fps).
const KEEP_FRAMES: u64 = 300;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuVertex {
    position: [f32; 3],
    normal: [i16; 4],
    uv: [f32; 2],
    color: [u16; 4],
    joints: [u16; 4],
    weights: [u16; 4],
}

pub const VERTEX: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Snorm16x4, 2 => Float32x2, 3 => Unorm16x4, 4 => Uint16x4, 5 => Unorm16x4
];

pub struct Mesh {
    pub id: u32,
    pub vertices: wgpu::Buffer,
    pub indices: wgpu::Buffer,
    pub count: u32,
    pub min: Vec3,
    pub max: Vec3,
    /// The box of vertices each bone influences; empty for an ordinary mesh.
    pub joints: Vec<Option<(Vec3, Vec3)>>,
    pub translucent: bool,
}

pub struct Material {
    pub id: u32,
    pub bind: wgpu::BindGroup,
    /// Its color texture has transparent pixels.
    pub translucent: bool,
}

struct Image {
    view: wgpu::TextureView,
    translucent: bool,
}

/// Order: color, normal, surface, emissive.
pub type Maps = [Option<AssetKey>; 4];

struct Used<T> {
    item: T,
    at: u64,
}

pub struct Cache {
    meshes: HashMap<AssetKey, Used<Arc<Mesh>>>,
    images: HashMap<AssetKey, Used<Arc<Image>>>,
    /// The key includes how the texture's edges are read (`Material::clamp`).
    materials: HashMap<(Maps, bool), Used<Arc<Material>>>,
    pub layout: wgpu::BindGroupLayout,
    repeat: wgpu::Sampler,
    clamp: wgpu::Sampler,
    white: wgpu::TextureView,
    mip_layout: wgpu::BindGroupLayout,
    mip_color: wgpu::RenderPipeline,
    mip_data: wgpu::RenderPipeline,
    clock: u64,
    next: u32,
}

impl Cache {
    pub fn new(gpu: &Gpu) -> Self {
        use wgpu::ShaderStages as S;
        let layout = gpu.layout(
            "material",
            &[
                (S::FRAGMENT, SAMPLER),
                (S::FRAGMENT, FLOAT_TEXTURE),
                (S::FRAGMENT, FLOAT_TEXTURE),
                (S::FRAGMENT, FLOAT_TEXTURE),
                (S::FRAGMENT, FLOAT_TEXTURE),
            ],
        );
        let sampler = |edge| {
            gpu.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("material"),
                address_mode_u: edge,
                address_mode_v: edge,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            })
        };
        let mip_layout = gpu.layout("mip", &[(S::FRAGMENT, FLOAT_TEXTURE)]);
        let shader = gpu.shader("mip", shaders::MIP.into());
        let groups = gpu.pipeline_layout(&[&mip_layout]);
        let mip =
            |entry, format| crate::post::quad_pipeline(gpu, &groups, &shader, entry, format, None);
        let white = upload(gpu, None, "white", (1, 1), &[255; 4], false);
        Self {
            meshes: HashMap::new(),
            images: HashMap::new(),
            materials: HashMap::new(),
            mip_color: mip("fs_mip_color", wgpu::TextureFormat::Rgba8UnormSrgb),
            mip_data: mip("fs_mip_data", wgpu::TextureFormat::Rgba8Unorm),
            layout,
            repeat: sampler(wgpu::AddressMode::Repeat),
            clamp: sampler(wgpu::AddressMode::ClampToEdge),
            white,
            mip_layout,
            clock: 0,
            next: 0,
        }
    }

    /// Called once per video frame.
    pub fn tick(&mut self) {
        self.clock += 1;
        if self.clock.is_multiple_of(60) {
            let oldest = self.clock.saturating_sub(KEEP_FRAMES);
            self.meshes.retain(|_, m| m.at >= oldest);
            self.images.retain(|_, m| m.at >= oldest);
            self.materials.retain(|_, m| m.at >= oldest);
        }
    }

    /// Release those whose key has been dropped from `Assets`, for example a CanvasGroup baked
    /// every frame.
    pub fn forget_removed(&mut self, assets: &Assets) {
        self.meshes.retain(|k, _| assets.meshes.contains_key(k));
        self.images.retain(|k, _| assets.images.contains_key(k));
        self.materials
            .retain(|(maps, _), _| maps.iter().flatten().all(|k| assets.images.contains_key(k)));
    }

    #[cfg(test)]
    pub fn image_count(&self) -> usize {
        self.images.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty() && self.images.is_empty() && self.materials.is_empty()
    }

    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next
    }

    pub fn mesh(&mut self, gpu: &Gpu, assets: &Assets, key: &AssetKey) -> Result<Arc<Mesh>> {
        if let Some(found) = self.meshes.get_mut(key) {
            found.at = self.clock;
            return Ok(found.item.clone());
        }
        let data = assets.meshes.get(key).ok_or_else(|| {
            Error::new(format!(
                "Mesh \"{key}\" is not loaded. Check the MeshId or load its GLB file first"
            ))
        })?;
        let id = self.id();
        let mesh = Arc::new(upload_mesh(gpu, key, data, id)?);
        let used = Used {
            item: mesh.clone(),
            at: self.clock,
        };
        self.meshes.insert(key.clone(), used);
        Ok(mesh)
    }

    fn image(&mut self, gpu: &Gpu, assets: &Assets, key: &AssetKey) -> Result<Arc<Image>> {
        if let Some(found) = self.images.get_mut(key) {
            found.at = self.clock;
            return Ok(found.item.clone());
        }
        let data = assets.images.get(key).ok_or_else(|| {
            Error::new(format!(
                "Image \"{key}\" is not loaded. Check the texture's file path"
            ))
        })?;
        check_image(key, data, gpu.device.limits().max_texture_dimension_2d)?;
        let pipeline = if data.srgb {
            &self.mip_color
        } else {
            &self.mip_data
        };
        let view = upload(
            gpu,
            Some((&self.mip_layout, pipeline)),
            key,
            (data.width, data.height),
            &data.rgba,
            data.srgb,
        );
        let image = Arc::new(Image {
            view,
            translucent: data.rgba.as_chunks::<4>().0.iter().any(|p| p[3] < 250),
        });
        let used = Used {
            item: image.clone(),
            at: self.clock,
        };
        self.images.insert(key.clone(), used);
        Ok(image)
    }

    pub fn material(
        &mut self,
        gpu: &Gpu,
        assets: &Assets,
        maps: Maps,
        clamp: bool,
    ) -> Result<Arc<Material>> {
        let key = (maps, clamp);
        if let Some(found) = self.materials.get_mut(&key) {
            found.at = self.clock;
            for key in key.0.iter().flatten() {
                if let Some(image) = self.images.get_mut(key) {
                    image.at = self.clock;
                }
            }
            return Ok(found.item.clone());
        }
        let mut images = vec![];
        for key in &key.0 {
            images.push(match key {
                Some(key) => Some(self.image(gpu, assets, key)?),
                None => None,
            });
        }
        let sampler = if clamp { &self.clamp } else { &self.repeat };
        let mut resources = vec![wgpu::BindingResource::Sampler(sampler)];
        resources.extend(images.iter().map(|i| {
            wgpu::BindingResource::TextureView(i.as_ref().map_or(&self.white, |i| &i.view))
        }));
        let bind = gpu.bind(&self.layout, resources);
        let material = Arc::new(Material {
            id: self.id(),
            bind,
            translucent: images[0].as_ref().is_some_and(|i| i.translucent),
        });
        let used = Used {
            item: material.clone(),
            at: self.clock,
        };
        self.materials.insert(key, used);
        Ok(material)
    }
}

fn check_image(key: &str, data: &ImageData, limit: u32) -> Result<()> {
    if data.width == 0 || data.height == 0 {
        return Err(Error::new(format!("Image \"{key}\" is empty")));
    }
    if data.width > limit || data.height > limit {
        return Err(Error::new(format!(
            "Image \"{key}\" is {}x{}, the limit of this GPU is {limit} pixels per side. Make the image smaller",
            data.width, data.height
        )));
    }
    let want = data.width as usize * data.height as usize * 4;
    if data.rgba.len() != want {
        return Err(Error::new(format!(
            "Image \"{key}\" is corrupt: it holds {} bytes, expected {want}",
            data.rgba.len()
        )));
    }
    Ok(())
}

fn upload(
    gpu: &Gpu,
    mip: Option<(&wgpu::BindGroupLayout, &wgpu::RenderPipeline)>,
    label: &str,
    size: (u32, u32),
    rgba: &[u8],
    srgb: bool,
) -> wgpu::TextureView {
    let mips = if mip.is_some() {
        size.0.max(size.1).ilog2() + 1
    } else {
        1
    };
    let format = if srgb {
        wgpu::TextureFormat::Rgba8UnormSrgb
    } else {
        wgpu::TextureFormat::Rgba8Unorm
    };
    let mut spec = Texture::target("texture", size, format);
    spec.mips = mips;
    spec.usage |= wgpu::TextureUsages::COPY_DST;
    let texture = gpu.texture(spec);
    gpu.queue.write_texture(
        texture.as_image_copy(),
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 4),
            rows_per_image: None,
        },
        texture.size(),
    );
    if let Some((layout, pipeline)) = mip {
        let views: Vec<_> = (0..mips)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some(label),
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let mut encoder = gpu.encoder();
        for pair in views.windows(2) {
            let bind = gpu.bind(layout, vec![wgpu::BindingResource::TextureView(&pair[0])]);
            let mut pass = crate::post::color_pass(
                &mut encoder,
                &pair[1],
                wgpu::LoadOp::Clear(Default::default()),
            );
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
    }
    texture.create_view(&Default::default())
}

fn upload_mesh(gpu: &Gpu, key: &str, data: &MeshData, id: u32) -> Result<Mesh> {
    let packed = pack_mesh(key, data)?;
    let limit = gpu.device.limits().max_buffer_size;
    let buffer = |bytes: &[u8], usage| -> Result<wgpu::Buffer> {
        if bytes.len() as u64 > limit {
            return Err(Error::new(format!(
                "Mesh \"{key}\" is too large ({} MB, the GPU limit is {} MB). Simplify or split the mesh",
                bytes.len() >> 20,
                limit >> 20
            )));
        }
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(key),
            size: (bytes.len() as u64).max(4),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !bytes.is_empty() {
            gpu.queue.write_buffer(&buffer, 0, bytes);
        }
        Ok(buffer)
    };
    Ok(Mesh {
        id,
        vertices: buffer(
            bytemuck::cast_slice(&packed.vertices),
            wgpu::BufferUsages::VERTEX,
        )?,
        indices: buffer(
            bytemuck::cast_slice(&data.indices),
            wgpu::BufferUsages::INDEX,
        )?,
        count: data.indices.len() as u32,
        min: packed.min,
        max: packed.max,
        joints: packed.joints,
        translucent: data.vertices.iter().any(|v| v.color.w < 0.99),
    })
}

struct Packed {
    vertices: Vec<GpuVertex>,
    min: Vec3,
    max: Vec3,
    joints: Vec<Option<(Vec3, Vec3)>>,
}

fn pack_mesh(key: &str, data: &MeshData) -> Result<Packed> {
    if !data.indices.len().is_multiple_of(3) {
        return Err(Error::new(format!(
            "Mesh \"{key}\" is corrupt: the index count is not a multiple of three"
        )));
    }
    let count = data.vertices.len();
    if data.indices.iter().any(|i| *i as usize >= count) {
        return Err(Error::new(format!(
            "Mesh \"{key}\" is corrupt: some indices exceed {count} vertices"
        )));
    }
    // The bounds are recomputed because culling must be exact even when `min`/`max` have not been
    // updated.
    let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let mut joints: Vec<Option<(Vec3, Vec3)>> = vec![];
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let mut vertices = Vec::with_capacity(count);
    for v in &data.vertices {
        if !v.position.is_finite() {
            return Err(Error::new(format!(
                "Mesh \"{key}\" is corrupt: some vertex positions are not numbers"
            )));
        }
        min = min.min(v.position);
        max = max.max(v.position);
        for (joint, weight) in v.joints.into_iter().zip(v.weights.to_array()) {
            if weight > 0.0 {
                let at = joint as usize;
                if joints.len() <= at {
                    joints.resize(at + 1, None);
                }
                let b = joints[at].get_or_insert((v.position, v.position));
                *b = (b.0.min(v.position), b.1.max(v.position));
            }
        }
        let n = v
            .normal
            .normalize_or(Vec3::Y)
            .to_array()
            .map(|c| (c * 32767.0).round() as i16);
        vertices.push(GpuVertex {
            position: v.position.into(),
            normal: [n[0], n[1], n[2], 0],
            uv: v.uv.into(),
            color: v.color.to_array().map(unorm),
            joints: v.joints,
            weights: v.weights.to_array().map(unorm),
        });
    }
    if count == 0 {
        (min, max) = (Vec3::ZERO, Vec3::ZERO);
    }
    Ok(Packed {
        vertices,
        min,
        max,
        joints,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use panggung_core::Vertex;
    use panggung_core::glam::Vec4;

    fn triangle() -> MeshData {
        let vertex = |x: f32| Vertex {
            position: Vec3::X * x,
            normal: Vec3::Y,
            color: Vec4::ONE,
            joints: [0, 2, 0, 0],
            weights: if x > 1.0 {
                Vec4::new(0.0, 1.0, 0.0, 0.0)
            } else {
                Vec4::X
            },
            ..Default::default()
        };
        MeshData {
            vertices: vec![vertex(0.0), vertex(1.0), vertex(2.0)],
            indices: vec![0, 1, 2],
            ..Default::default()
        }
    }

    #[test]
    fn vertex_layout_is_packed() {
        let size: u64 = VERTEX.iter().map(|a| a.format.size()).sum();
        assert_eq!(size as usize, std::mem::size_of::<GpuVertex>());
    }

    #[test]
    fn packs_bounds_per_joint() {
        let p = pack_mesh("test", &triangle()).unwrap();
        assert_eq!((p.min, p.max), (Vec3::ZERO, Vec3::X * 2.0));
        assert_eq!(
            p.joints,
            [
                Some((Vec3::ZERO, Vec3::X)),
                None,
                Some((Vec3::X * 2.0, Vec3::X * 2.0))
            ]
        );
        assert_eq!(p.vertices[0].normal, [0, 32767, 0, 0]);
        assert!(pack_mesh("empty", &MeshData::default()).is_ok());
    }

    #[test]
    fn broken_assets_are_errors() {
        let mut mesh = triangle();
        mesh.indices[0] = 9;
        assert!(pack_mesh("test", &mesh).is_err());
        let mut mesh = triangle();
        mesh.vertices[1].position.x = f32::NAN;
        assert!(pack_mesh("test", &mesh).is_err());
        let image = |width, bytes| ImageData {
            width,
            height: 1,
            rgba: vec![0; bytes],
            srgb: true,
        };
        assert!(check_image("test", &image(2, 8), 16).is_ok());
        assert!(check_image("test", &image(2, 7), 16).is_err());
        assert!(check_image("test", &image(0, 0), 16).is_err());
        assert!(check_image("test", &image(32, 128), 16).is_err());
    }
}
