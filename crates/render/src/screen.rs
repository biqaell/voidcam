//! Half-size screen data the surface shader reads: depth, ambient occlusion, and a blurred copy of
//! the opaque scene for reflections. Created the first time a scene asks for either effect.
use crate::gpu::{FLOAT_TEXTURE, Gpu, Texture, depth_texture};
use crate::pipelines::{DEPTH, HDR};
use crate::post::{color_pass, quad_pipeline};
use crate::shaders;

pub struct Screen {
    pub depth: wgpu::TextureView,
    noisy: wgpu::TextureView,
    pub occlusion: wgpu::TextureView,
    /// Each level on its own, for drawing.
    pub levels: Vec<wgpu::TextureView>,
    /// All levels at once, for reading.
    pub color: wgpu::TextureView,
    steps: [(wgpu::RenderPipeline, wgpu::BindGroup); 2],
}

impl Screen {
    pub fn new(gpu: &Gpu, frame: &wgpu::BindGroupLayout, size: (u32, u32)) -> Self {
        let half = ((size.0 / 2).max(1), (size.1 / 2).max(1));
        let view = |label, format| {
            gpu.texture(Texture::target(label, half, format))
                .create_view(&Default::default())
        };
        let depth = view("half depth", DEPTH);
        let noisy = view("raw occlusion", HDR);
        let occlusion = view("occlusion", HDR);
        let mut spec = Texture::target("mirrored scene", half, HDR);
        spec.mips = (half.0.min(half.1) / 8).max(1).ilog2().min(5) + 1;
        let mips = spec.mips;
        let color = gpu.texture(spec);
        let levels = (0..mips)
            .map(|level| {
                color.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();

        let layout = gpu.layout(
            "occlusion",
            &[
                (wgpu::ShaderStages::FRAGMENT, depth_texture(false)),
                (wgpu::ShaderStages::FRAGMENT, FLOAT_TEXTURE),
            ],
        );
        let module = gpu.shader("occlusion", shaders::OCCLUSION.into());
        let groups = gpu.pipeline_layout(&[frame, &layout]);
        // The first step must not have its own target bound, so it gets the other one.
        let step = |entry, input| {
            let bind = gpu.bind(
                &layout,
                vec![
                    wgpu::BindingResource::TextureView(&depth),
                    wgpu::BindingResource::TextureView(input),
                ],
            );
            (quad_pipeline(gpu, &groups, &module, entry, HDR, None), bind)
        };
        let steps = [
            step("fs_occlusion", &occlusion),
            step("fs_occlusion_blur", &noisy),
        ];
        Self {
            depth,
            noisy,
            occlusion,
            levels,
            color: color.create_view(&Default::default()),
            steps,
        }
    }

    /// Needs `depth` to be filled for the same camera as the first uniform of `frame`.
    pub fn occlusion_passes(&self, encoder: &mut wgpu::CommandEncoder, frame: &wgpu::BindGroup) {
        for ((pipeline, bind), target) in self.steps.iter().zip([&self.noisy, &self.occlusion]) {
            let mut pass = color_pass(encoder, target, wgpu::LoadOp::Clear(wgpu::Color::BLACK));
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, frame, &[0]);
            pass.set_bind_group(1, bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
