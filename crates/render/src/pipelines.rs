//! The scene pipelines, created when first needed so that startup is fast.
use crate::assets::{GpuVertex, VERTEX};
use crate::frame::{Cull, FrameUniform, GpuSprite, GpuUi, RIBBON, RibbonVertex, SPRITE, UI};
use crate::gpu::{FLOAT_TEXTURE, Gpu, SAMPLER, depth_texture};
use crate::shaders;
use std::collections::HashMap;
use std::mem::size_of;

pub const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub const LDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Color premultiplied by alpha: one equation for glass, fog, and additive light.
const PREMULTIPLIED: wgpu::BlendState = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
/// The instance order is read through an attribute so that all passes share one set of instance
/// data.
const ORDER: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![6 => Uint32];

/// Optional parts of the surface shader; see the switches at the top of mesh.wgsl.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct Extra {
    pub lamp_shadows: bool,
    pub occlusion: bool,
    pub reflections: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Kind {
    Mesh {
        cull: Cull,
        blended: bool,
        pattern: bool,
        extra: Extra,
    },
    Shadow {
        cutout: bool,
    },
    /// Reversed depth only: lamp shadow maps and the half-size scene depth.
    Depth {
        cull: Cull,
        cutout: bool,
    },
    /// Screen reflections added to opaque smooth surfaces.
    Gloss {
        cull: Cull,
        pattern: bool,
        occlusion: bool,
    },
    Beam,
    Mask,
    Sky,
    Sprite,
    Ribbon,
    Ui,
}

/// vertex, fragment, buffers, targets, topology, culling, depth write (`None` = no depth).
type Spec<'a> = (
    &'a str,
    Option<&'a str>,
    &'a [Option<wgpu::VertexBufferLayout<'a>>],
    &'a [Option<wgpu::ColorTargetState>],
    wgpu::PrimitiveTopology,
    Cull,
    Option<bool>,
);

pub struct Pipelines {
    samples: u32,
    pub frame: wgpu::BindGroupLayout,
    /// Everything a surface reads besides its own material: shadow maps and screen data.
    pub scene: wgpu::BindGroupLayout,
    pub depth: wgpu::BindGroupLayout,
    material: wgpu::BindGroupLayout,
    meshes: HashMap<Extra, wgpu::ShaderModule>,
    modules: HashMap<&'static str, wgpu::ShaderModule>,
    made: HashMap<Kind, wgpu::RenderPipeline>,
}

impl Pipelines {
    pub fn new(gpu: &Gpu, material: &wgpu::BindGroupLayout, samples: u32) -> Self {
        use wgpu::ShaderStages as S;
        let storage = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(size_of::<FrameUniform>() as u64),
        };
        let shadow_maps = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let comparison = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison);
        Self {
            samples,
            frame: gpu.layout(
                "frame",
                &[
                    (S::VERTEX_FRAGMENT, uniform),
                    (S::VERTEX_FRAGMENT, storage),
                    (S::VERTEX, storage),
                    (S::VERTEX_FRAGMENT, storage),
                    (S::FRAGMENT, storage),
                ],
            ),
            scene: gpu.layout(
                "shadows and screen",
                &[
                    (S::FRAGMENT, shadow_maps),
                    (S::FRAGMENT, comparison),
                    (S::FRAGMENT, shadow_maps),
                    (S::FRAGMENT, comparison),
                    (S::FRAGMENT, FLOAT_TEXTURE),
                    (S::FRAGMENT, depth_texture(false)),
                    (S::FRAGMENT, FLOAT_TEXTURE),
                    (S::FRAGMENT, SAMPLER),
                ],
            ),
            depth: gpu.layout("depth", &[(S::FRAGMENT, depth_texture(samples > 1))]),
            material: material.clone(),
            meshes: HashMap::new(),
            modules: HashMap::new(),
            made: HashMap::new(),
        }
    }

    pub fn prepare(&mut self, gpu: &Gpu, kind: Kind) {
        if !self.made.contains_key(&kind) {
            let pipeline = self.build(gpu, kind);
            self.made.insert(kind, pipeline);
        }
    }

    /// Must have been prepared with [`Pipelines::prepare`].
    pub fn get(&self, kind: Kind) -> &wgpu::RenderPipeline {
        &self.made[&kind]
    }

    fn build(&mut self, gpu: &Gpu, kind: Kind) -> wgpu::RenderPipeline {
        let per_instance = wgpu::VertexStepMode::Instance;
        let mesh_buffers = [
            Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<GpuVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &VERTEX,
            }),
            Some(wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: per_instance,
                attributes: &ORDER,
            }),
        ];
        let single = |stride: usize, step_mode, attributes| {
            [Some(wgpu::VertexBufferLayout {
                array_stride: stride as u64,
                step_mode,
                attributes,
            })]
        };
        let sprite_buffers = single(size_of::<GpuSprite>(), per_instance, &SPRITE);
        let ribbon_buffers = single(
            size_of::<RibbonVertex>(),
            wgpu::VertexStepMode::Vertex,
            &RIBBON,
        );
        let ui_buffers = single(size_of::<GpuUi>(), per_instance, &UI);

        let hdr = |blend| {
            Some(wgpu::ColorTargetState {
                format: HDR,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let ldr = |blend| {
            Some(wgpu::ColorTargetState {
                format: LDR,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let opaque = [hdr(None)];
        let blend = [hdr(Some(PREMULTIPLIED))];
        let mask = [ldr(None), ldr(None)];
        let ui = [ldr(Some(wgpu::BlendState::ALPHA_BLENDING))];

        let mut groups = vec![&self.frame, &self.material];
        let samples = self.samples;
        let multisampled = samples > 1;
        let extra = match kind {
            Kind::Mesh { extra, .. } => extra,
            Kind::Gloss { occlusion, .. } => Extra {
                occlusion,
                ..Default::default()
            },
            _ => Extra::default(),
        };
        let module = match kind {
            Kind::Mesh { .. }
            | Kind::Gloss { .. }
            | Kind::Shadow { .. }
            | Kind::Depth { .. }
            | Kind::Mask => self
                .meshes
                .entry(extra)
                .or_insert_with(|| gpu.shader("mesh", shaders::mesh(extra))),
            Kind::Beam => self
                .modules
                .entry("beam")
                .or_insert_with(|| gpu.shader("beam", shaders::beam(samples))),
            Kind::Sky => self
                .modules
                .entry("sky")
                .or_insert_with(|| gpu.shader("sky", shaders::SKY.into())),
            Kind::Ui => self
                .modules
                .entry("ui")
                .or_insert_with(|| gpu.shader("ui", shaders::UI.into())),
            Kind::Sprite | Kind::Ribbon => self
                .modules
                .entry("sprite")
                .or_insert_with(|| gpu.shader("sprite", shaders::sprite(multisampled))),
        };
        let strip = wgpu::PrimitiveTopology::TriangleStrip;
        let list = wgpu::PrimitiveTopology::TriangleList;
        let (vertex, fragment, buffers, targets, topology, cull, depth): Spec = match kind {
            Kind::Mesh {
                cull,
                blended,
                pattern,
                ..
            } => {
                groups.push(&self.scene);
                let targets = if blended { &blend } else { &opaque };
                let fragment = if pattern { "fs_pattern" } else { "fs_main" };
                (
                    "vs_main",
                    Some(fragment),
                    &mesh_buffers,
                    targets,
                    list,
                    cull,
                    Some(!blended),
                )
            }
            Kind::Shadow { cutout } => {
                let fragment = cutout.then_some("fs_shadow");
                (
                    "vs_depth",
                    fragment,
                    &mesh_buffers,
                    &[],
                    list,
                    Cull::None,
                    Some(true),
                )
            }
            Kind::Depth { cull, cutout } => (
                "vs_depth",
                cutout.then_some("fs_shadow"),
                &mesh_buffers,
                &[],
                list,
                cull,
                Some(true),
            ),
            Kind::Gloss { cull, pattern, .. } => {
                groups.push(&self.scene);
                let fragment = if pattern {
                    "fs_gloss_pattern"
                } else {
                    "fs_gloss"
                };
                (
                    "vs_main",
                    Some(fragment),
                    &mesh_buffers,
                    &blend,
                    list,
                    cull,
                    Some(false),
                )
            }
            Kind::Beam => {
                groups = vec![&self.frame, &self.depth, &self.scene];
                (
                    "vs_beam",
                    Some("fs_beam"),
                    &[],
                    &blend,
                    list,
                    Cull::None,
                    Some(false),
                )
            }
            Kind::Mask => (
                "vs_depth",
                Some("fs_mask"),
                &mesh_buffers,
                &mask,
                list,
                Cull::None,
                None,
            ),
            Kind::Sky => {
                groups.pop();
                (
                    "vs_sky",
                    Some("fs_sky"),
                    &[],
                    &opaque,
                    list,
                    Cull::None,
                    Some(false),
                )
            }
            Kind::Sprite => {
                groups.push(&self.depth);
                (
                    "vs_sprite",
                    Some("fs_sprite"),
                    &sprite_buffers,
                    &blend,
                    strip,
                    Cull::None,
                    Some(false),
                )
            }
            Kind::Ribbon => {
                groups.push(&self.depth);
                (
                    "vs_ribbon",
                    Some("fs_sprite"),
                    &ribbon_buffers,
                    &blend,
                    strip,
                    Cull::None,
                    Some(false),
                )
            }
            Kind::Ui => (
                "vs_ui",
                Some("fs_ui"),
                &ui_buffers,
                &ui,
                strip,
                Cull::None,
                None,
            ),
        };
        let is_shadow = matches!(kind, Kind::Shadow { .. });
        let on_scene = depth.is_some() && !is_shadow && !matches!(kind, Kind::Depth { .. });
        gpu.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(vertex),
                layout: Some(&gpu.pipeline_layout(&groups)),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some(vertex),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    cull_mode: match cull {
                        Cull::Back => Some(wgpu::Face::Back),
                        Cull::Front => Some(wgpu::Face::Front),
                        Cull::None => None,
                    },
                    ..Default::default()
                },
                depth_stencil: depth.map(|write| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    // The scene uses reversed depth, shadows do not.
                    depth_compare: Some(if is_shadow {
                        wgpu::CompareFunction::Less
                    } else {
                        wgpu::CompareFunction::GreaterEqual
                    }),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: if on_scene { self.samples } else { 1 },
                    ..Default::default()
                },
                fragment: fragment.map(|entry| wgpu::FragmentState {
                    module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
    }
}
