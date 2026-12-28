//! Post-processing: depth of field, blur, bloom, then tone mapping and color grading.
use crate::gpu::{FLOAT_TEXTURE, Gpu, SAMPLER, Texture};
use crate::pipelines::{HDR, LDR};
use crate::shaders;
use std::collections::HashMap;
use std::mem::size_of;
use voidcam_core::Post;

pub type Params = [[f32; 4]; 8];
/// The distance between parameters in the buffer: a multiple of the default uniform alignment.
const SLOT: u64 = 256;
/// More than the largest number of steps in one frame (about 40).
const SLOTS: u64 = 64;
const MAX_LEVELS: u32 = 7;

/// A chain of half, quarter, and smaller textures.
struct Chain {
    views: Vec<wgpu::TextureView>,
}

pub struct PostStack {
    size: (u32, u32),
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    black: wgpu::TextureView,
    params: wgpu::Buffer,
    groups: wgpu::PipelineLayout,
    dof_groups: wgpu::PipelineLayout,
    module: wgpu::ShaderModule,
    dof_module: Option<wgpu::ShaderModule>,
    multisampled: bool,
    pipelines: HashMap<&'static str, wgpu::RenderPipeline>,
    chains: Option<[Chain; 2]>,
    full: Option<[wgpu::TextureView; 2]>,
}

/// The input images for one frame.
pub struct Input<'a> {
    pub post: &'a Post,
    pub near: f32,
    pub far: f32,
    /// The multiplier for the accumulated motion blur result.
    pub scale: f32,
    pub color: &'a wgpu::TextureView,
    pub depth: &'a wgpu::BindGroup,
    /// Highlight fill and outline.
    pub mask: Option<&'a [wgpu::TextureView; 2]>,
}

struct Steps<'a> {
    gpu: &'a Gpu,
    encoder: &'a mut wgpu::CommandEncoder,
    stack: &'a PostStack,
    params: Vec<u8>,
}

impl PostStack {
    pub fn new(
        gpu: &Gpu,
        size: (u32, u32),
        depth: &wgpu::BindGroupLayout,
        multisampled: bool,
    ) -> Self {
        use wgpu::ShaderStages as S;
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: wgpu::BufferSize::new(size_of::<Params>() as u64),
        };
        let texture = (S::FRAGMENT, FLOAT_TEXTURE);
        let layout = gpu.layout(
            "post-process",
            &[
                (S::FRAGMENT, uniform),
                (S::FRAGMENT, SAMPLER),
                texture,
                texture,
                texture,
                texture,
            ],
        );
        Self {
            size,
            sampler: gpu.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("post-process"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            // A new texture always contains zeros.
            black: gpu
                .texture(Texture::target("black", (1, 1), LDR))
                .create_view(&Default::default()),
            params: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("post-process parameters"),
                size: SLOT * SLOTS,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            groups: gpu.pipeline_layout(&[&layout]),
            dof_groups: gpu.pipeline_layout(&[&layout, depth]),
            layout,
            module: gpu.shader("post-process", shaders::POST.into()),
            dof_module: None,
            multisampled,
            pipelines: HashMap::new(),
            chains: None,
            full: None,
        }
    }

    /// Add one motion blur sub-frame to `target`.
    pub fn accumulate(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
        weight: f32,
        first: bool,
    ) {
        self.pipeline(gpu, "accumulate");
        let bind = self.bind(gpu, &[source]);
        let load = if first {
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else {
            wgpu::LoadOp::Load
        };
        let mut pass = color_pass(encoder, target, load);
        pass.set_pipeline(&self.pipelines["accumulate"]);
        let w = f64::from(weight);
        pass.set_blend_constant(wgpu::Color {
            r: w,
            g: w,
            b: w,
            a: w,
        });
        pass.set_bind_group(0, &bind, &[0]);
        pass.draw(0..3, 0..1);
    }

    /// Fill a chain of ever smaller copies of `source`.
    pub fn shrink(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        levels: &[wgpu::TextureView],
    ) {
        self.pipeline(gpu, "fs_down");
        let mut source = source;
        for target in levels {
            let bind = self.bind(gpu, &[source]);
            let mut pass = color_pass(encoder, target, wgpu::LoadOp::Load);
            pass.set_pipeline(&self.pipelines["fs_down"]);
            pass.set_bind_group(0, &bind, &[0]);
            pass.draw(0..3, 0..1);
            source = target;
        }
    }

    /// Write the final result (sRGB in rgba8unorm) to `target`.
    pub fn run(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        input: &Input,
        target: &wgpu::TextureView,
    ) {
        let post = input.post;
        let height = self.size.1 as f32;
        let [focus, range, near_blur, far_blur] = post.depth_of_field.to_array();
        let dof = near_blur > 0.0 || far_blur > 0.0;
        let radius = post.blur.clamp(0.0, 1.0) * height;
        let blur = radius >= 0.5;
        let bloom = post.bloom_intensity > 0.0;

        // Everything that might be created is prepared first; after this `self` is only read.
        self.pipeline(gpu, "fs_tonemap");
        let mut need = |names: &[&'static str]| names.iter().for_each(|n| self.pipeline(gpu, n));
        if dof {
            need(&["fs_dof_start", "fs_dof_gather", "fs_dof_mix"]);
        }
        if blur {
            need(&["fs_gauss", "fs_down", "fs_up"]);
        }
        if bloom {
            need(&["fs_bloom_start", "fs_down", "bloom_up"]);
        }
        if (dof || blur) && self.full.is_none() {
            self.full = Some([0, 1].map(|_| {
                gpu.texture(Texture::target("post-process", self.size, HDR))
                    .create_view(&Default::default())
            }));
        }
        if (dof || blur || bloom) && self.chains.is_none() {
            self.chains = Some([0, 1].map(|_| chain(gpu, self.size)));
        }

        let mut steps = Steps {
            gpu,
            encoder,
            stack: self,
            params: vec![],
        };
        let mut color = input.color;
        let mut glow = &self.black;
        let mut glow_scale = 0.0;
        if let (true, Some([a, b]), Some([full, _])) = (dof, &self.chains, &self.full) {
            let p = [
                [
                    focus,
                    range.max(0.0),
                    near_blur.clamp(0.0, 1.0),
                    far_blur.clamp(0.0, 1.0),
                ],
                [input.near, input.far, (height * 0.01).max(1.0), 0.0],
            ];
            let depth = Some(input.depth);
            steps.step("fs_dof_start", &a.views[0], &p, &[color], depth);
            steps.step("fs_dof_gather", &b.views[0], &p, &[&a.views[0]], depth);
            steps.step("fs_dof_mix", full, &p, &[color, &b.views[0]], depth);
            color = full;
        }
        if let (true, Some([a, b]), Some([full, spare])) = (blur, &self.chains, &self.full) {
            let level = blur_level(radius, a.views.len());
            let step = (0.5f32).powi(level as i32);
            let texel = [
                1.0 / (self.size.0 as f32 * step).floor().max(1.0),
                1.0 / (self.size.1 as f32 * step).floor().max(1.0),
            ];
            let across = [[texel[0], 0.0, radius * step, 0.0]];
            let down = [[0.0, texel[1], radius * step, 0.0]];
            if level == 0 {
                steps.step("fs_gauss", spare, &across, &[color], None);
                steps.step("fs_gauss", full, &down, &[spare], None);
            } else {
                steps.step("fs_down", &a.views[0], &[], &[color], None);
                for i in 1..level {
                    steps.step("fs_down", &a.views[i], &[], &[&a.views[i - 1]], None);
                }
                let last = level - 1;
                steps.step("fs_gauss", &b.views[last], &across, &[&a.views[last]], None);
                steps.step("fs_gauss", &a.views[last], &down, &[&b.views[last]], None);
                for i in (0..last).rev() {
                    steps.step("fs_up", &a.views[i], &[], &[&a.views[i + 1]], None);
                }
                steps.step("fs_up", full, &[], &[&a.views[0]], None);
            }
            color = full;
        }
        let exposure = post.exposure.clamp(-20.0, 20.0).exp2() * input.scale;
        if let (true, Some([a, _])) = (bloom, &self.chains) {
            let levels = bloom_levels(post.bloom_size.clamp(0.0, 1.0) * height, a.views.len());
            let p = [[exposure, post.bloom_threshold.max(0.0), 0.0, 0.0]];
            steps.step("fs_bloom_start", &a.views[0], &p, &[color], None);
            for i in 1..levels {
                steps.step("fs_down", &a.views[i], &[], &[&a.views[i - 1]], None);
            }
            for i in (0..levels - 1).rev() {
                steps.step("bloom_up", &a.views[i], &[], &[&a.views[i + 1]], None);
            }
            glow = &a.views[0];
            glow_scale = post.bloom_intensity / levels as f32;
        }
        let tint = encode(post.tint.to_array());
        let outline = if input.mask.is_some() {
            (height / 240.0).max(1.5)
        } else {
            0.0
        };
        let p = [
            [exposure, glow_scale, post.vignette, outline],
            [post.brightness, post.contrast, post.saturation, 0.0],
            [tint[0], tint[1], tint[2], 0.0],
        ];
        let (fill, edge) = input
            .mask
            .map_or((&self.black, &self.black), |[f, o]| (f, o));
        steps.step("fs_tonemap", target, &p, &[color, glow, fill, edge], None);
        let bytes = steps.params;
        gpu.queue.write_buffer(&self.params, 0, &bytes);
    }

    fn bind(&self, gpu: &Gpu, textures: &[&wgpu::TextureView]) -> wgpu::BindGroup {
        let mut resources = vec![
            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.params,
                offset: 0,
                size: wgpu::BufferSize::new(size_of::<Params>() as u64),
            }),
            wgpu::BindingResource::Sampler(&self.sampler),
        ];
        resources.extend((0..4).map(|i| {
            wgpu::BindingResource::TextureView(textures.get(i).copied().unwrap_or(&self.black))
        }));
        gpu.bind(&self.layout, resources)
    }

    fn pipeline(&mut self, gpu: &Gpu, name: &'static str) {
        if self.pipelines.contains_key(name) {
            return;
        }
        let add = |factor| wgpu::BlendComponent {
            src_factor: factor,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let both = |c| Some(wgpu::BlendState { color: c, alpha: c });
        let (entry, format, blend) = match name {
            "accumulate" => ("fs_copy", HDR, both(add(wgpu::BlendFactor::Constant))),
            "bloom_up" => ("fs_up", HDR, both(add(wgpu::BlendFactor::One))),
            "fs_tonemap" => (name, LDR, None),
            _ => (name, HDR, None),
        };
        let (module, groups) = if name.starts_with("fs_dof") {
            let multisampled = self.multisampled;
            let module = self
                .dof_module
                .get_or_insert_with(|| gpu.shader("dof", shaders::dof(multisampled)));
            (&*module, &self.dof_groups)
        } else {
            (&self.module, &self.groups)
        };
        let made = quad_pipeline(gpu, groups, module, entry, format, blend);
        self.pipelines.insert(name, made);
    }
}

impl Steps<'_> {
    fn step(
        &mut self,
        name: &str,
        target: &wgpu::TextureView,
        params: &[[f32; 4]],
        textures: &[&wgpu::TextureView],
        depth: Option<&wgpu::BindGroup>,
    ) {
        let offset = self.params.len();
        debug_assert!((offset as u64) < SLOT * SLOTS);
        self.params.extend_from_slice(bytemuck::cast_slice(params));
        self.params.resize(offset + SLOT as usize, 0);
        let bind = self.stack.bind(self.gpu, textures);
        let mut pass = color_pass(self.encoder, target, wgpu::LoadOp::Load);
        pass.set_pipeline(&self.stack.pipelines[name]);
        pass.set_bind_group(0, &bind, &[offset as u32]);
        if let Some(depth) = depth {
            pass.set_bind_group(1, depth, &[]);
        }
        pass.draw(0..3, 0..1);
    }
}

fn chain(gpu: &Gpu, size: (u32, u32)) -> Chain {
    let half = ((size.0 / 2).max(1), (size.1 / 2).max(1));
    let mut spec = Texture::target("chain", half, HDR);
    // The smallest level is about 4 pixels; below that the bloom looks boxy.
    spec.mips = (half.0.min(half.1) / 4)
        .max(1)
        .ilog2()
        .clamp(0, MAX_LEVELS - 1)
        + 1;
    let mips = spec.mips;
    let texture = gpu.texture(spec);
    Chain {
        views: (0..mips)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect(),
    }
}

/// The downscale level at which the gaussian reaches at most 8 texels to each side. 0 = full size.
fn blur_level(radius: f32, available: usize) -> usize {
    ((radius / 8.0).max(1.0).log2().ceil() as usize).min(available)
}

fn bloom_levels(radius: f32, available: usize) -> usize {
    ((radius / 2.0).max(1.0).log2().round() as usize).clamp(1, available)
}

fn encode(linear: [f32; 3]) -> [f32; 3] {
    linear.map(|c| {
        if c <= 0.003_130_8 {
            c.max(0.0) * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
    })
}

pub fn color_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    })
}

/// A full-screen triangle pipeline with `vs_quad`.
pub fn quad_pipeline(
    gpu: &Gpu,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    entry: &str,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    gpu.device
        .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_quad"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use voidcam_core::Color3;

    #[test]
    fn blur_stays_within_kernel() {
        for radius in [0.5f32, 8.0, 9.0, 36.0, 200.0] {
            let level = blur_level(radius, 7);
            assert!(radius * 0.5f32.powi(level as i32) <= 8.0, "{radius}");
        }
        assert_eq!(blur_level(8.0, 7), 0);
        assert_eq!(blur_level(1e6, 3), 3);
    }

    #[test]
    fn bloom_has_at_least_one_level() {
        assert_eq!(bloom_levels(0.0, 7), 1);
        assert_eq!(bloom_levels(36.0, 7), 4);
        assert_eq!(bloom_levels(1e6, 5), 5);
    }

    #[test]
    fn tint_encoding_inverts_color3() {
        let c = Color3::new(0.2, 0.5, 0.9);
        let back = encode(c.linear().to_array());
        assert!((back[0] - 0.2).abs() < 1e-4 && (back[2] - 0.9).abs() < 1e-4);
        const { assert!(size_of::<Params>() as u64 <= SLOT) };
    }
}
