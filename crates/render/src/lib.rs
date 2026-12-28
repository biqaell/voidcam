//! A headless wgpu renderer: `FrameScene` in, NV12 or RGBA bytes out.
//!
//! One video frame = `samples.motion_blur` times [`Renderer::draw`], then one [`Renderer::finish`].
//! Textures, meshes, and pipelines are created on first use and reused in later frames.

mod assets;
mod frame;
mod gpu;
mod math;
mod pipelines;
mod post;
mod readback;
mod screen;
mod shaders;

use assets::Cache;
use frame::{Batch, Blended, Builder, FrameUniform, Prepared};
use gpu::{Gpu, Stream, Texture};
use math::{LAMP_LAYERS, LAMP_SIZE, SHADOW_SIZE};
use pipelines::{DEPTH, Extra, HDR, Kind, LDR, Pipelines};
use post::{Input, PostStack};
use readback::Readback;
use screen::Screen;
use std::collections::BTreeSet;
use std::sync::Arc;
use voidcam_core::{Assets, Camera, Error, FrameScene, Post, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Samples {
    /// Edge smoothing: 1 (off) or 4.
    pub msaa: u32,
    /// Number of `draw` calls per video frame; 1 = no motion blur.
    pub motion_blur: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pixels {
    /// A Y plane followed by interleaved UV, BT.709 limited range. Needs an even width and height.
    Nv12,
    /// sRGB, first row at the top, alpha always 255.
    Rgba,
}

/// The distance between `FrameUniform`s in the buffer, a multiple of the uniform alignment.
const UNIFORM_STRIDE: usize = size_of::<FrameUniform>().next_multiple_of(256);

struct Streams {
    uniform: Stream,
    instances: Stream,
    bones: Stream,
    lights: Stream,
    tiles: Stream,
    order: Stream,
    sprites: Stream,
    ribbons: Stream,
    ui: Stream,
}

struct Targets {
    /// MSAA color; `None` when msaa = 1.
    multisampled: Option<wgpu::TextureView>,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    depth_bind: wgpu::BindGroup,
    shadow_layers: [wgpu::TextureView; 2],
    shadow_array: wgpu::TextureView,
    /// Lamp shadow maps: every layer on its own, then all of them. Created on first use.
    lamps: Option<(Vec<wgpu::TextureView>, wgpu::TextureView)>,
    screen: Option<Screen>,
    scene_bind: wgpu::BindGroup,
    result: wgpu::TextureView,
    /// Motion blur accumulator and Highlight mask; created on first use.
    sum: Option<wgpu::TextureView>,
    mask: Option<[wgpu::TextureView; 2]>,
}

/// What `draw` remembers for `finish` to use.
#[derive(Default)]
struct Drawn {
    count: u32,
    weight: f32,
    post: Post,
    near: f32,
    far: f32,
    highlight: bool,
    ui: Vec<(Arc<assets::Material>, std::ops::Range<u32>)>,
    frame_bind: Option<wgpu::BindGroup>,
    camera: Camera,
}

/// A jump this large between two sub-frames is a cut, not camera motion.
fn cut(from: &Camera, to: &Camera) -> bool {
    from.position.distance(to.position) > 3.0
        || from.rotation.angle_between(to.rotation).to_degrees() > 10.0
}

pub struct Renderer {
    size: (u32, u32),
    samples: Samples,
    cache: Cache,
    pipelines: Pipelines,
    post: PostStack,
    readback: Readback,
    streams: Streams,
    targets: Targets,
    drawn: Drawn,
    warned: BTreeSet<&'static str>,
    told: BTreeSet<&'static str>,
    gpu: Gpu,
}

impl Renderer {
    pub fn new(width: u32, height: u32, samples: Samples) -> Result<Self> {
        check_options(width, height, samples)?;
        Self::with_gpu(Gpu::new()?, width, height, samples)
    }

    fn with_gpu(gpu: Gpu, width: u32, height: u32, samples: Samples) -> Result<Self> {
        let limit = gpu.device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            return Err(Error::new(format!(
                "The resolution {width}x{height} exceeds the limit of this GPU ({limit} pixels per side)"
            )));
        }
        let size = (width, height);
        let cache = Cache::new(&gpu);
        let pipelines = Pipelines::new(&gpu, &cache.layout, samples.msaa);
        let post = PostStack::new(&gpu, size, &pipelines.depth, samples.msaa > 1);
        let renderer = Self {
            size,
            samples,
            readback: Readback::new(&gpu, size),
            streams: Streams::new(&gpu),
            targets: Targets::new(&gpu, &pipelines, size, samples.msaa),
            cache,
            pipelines,
            post,
            drawn: Drawn::default(),
            warned: BTreeSet::new(),
            told: BTreeSet::new(),
            gpu,
        };
        renderer.gpu.check()?;
        Ok(renderer)
    }

    /// The name of the GPU in use, for example `Intel(R) HD Graphics 620 (Dx12)`.
    pub fn adapter(&self) -> String {
        let kind = if self.gpu.info.device_type == wgpu::DeviceType::Cpu {
            ", software"
        } else {
            ""
        };
        format!("{} ({:?}{kind})", self.gpu.info.name, self.gpu.info.backend)
    }

    /// Warnings about scene content that is not supported yet; each message only once.
    pub fn warnings(&mut self) -> Vec<String> {
        let new: Vec<_> = self.warned.difference(&self.told).copied().collect();
        self.told.extend(&new);
        new.into_iter().map(Into::into).collect()
    }

    /// Draw one sub-frame. Called `motion_blur` times per frame with `weight` summing to 1.
    /// Post-processing and UI are taken from the last call.
    pub fn draw(&mut self, scene: &FrameScene, assets: &Assets, weight: f32) -> Result<()> {
        if !weight.is_finite() || weight <= 0.0 {
            return Err(Error::new(format!(
                "The motion blur weight must be above 0, not {weight}"
            )));
        }
        // Sub-frames before a cut are dropped, so that two shots do not overlap in one image.
        if self.drawn.count > 0 && cut(&self.drawn.camera, &scene.camera) {
            self.drawn = Drawn::default();
        }
        self.cache.forget_removed(assets);
        let prepared = Builder {
            gpu: &self.gpu,
            cache: &mut self.cache,
            assets,
            warnings: &mut self.warned,
        }
        .build(scene, self.size)?;
        self.streams.write(&self.gpu, &prepared)?;
        self.prepare_pipelines(&prepared);
        self.targets
            .prepare(&self.gpu, &self.pipelines, self.size, &prepared);
        let frame_bind = self.streams.bind(&self.gpu, &self.pipelines.frame);

        let mut encoder = self.gpu.encoder();
        self.shadow_passes(&mut encoder, &prepared, &frame_bind);
        self.screen_passes(&mut encoder, &prepared, &frame_bind);
        self.scene_passes(&mut encoder, &prepared, &frame_bind);
        // The mask is only read by `finish`, so the last sub-frame decides.
        let highlight = !prepared.highlights.is_empty();
        if highlight {
            self.mask_pass(&mut encoder, &prepared, &frame_bind);
        }
        if self.samples.motion_blur > 1 {
            let sum = self.targets.sum.get_or_insert_with(|| {
                self.gpu
                    .texture(Texture::target("motion blur", self.size, HDR))
                    .create_view(&Default::default())
            });
            let first = self.drawn.count == 0;
            self.post.accumulate(
                &self.gpu,
                &mut encoder,
                &self.targets.color,
                sum,
                weight,
                first,
            );
        }
        self.gpu.queue.submit([encoder.finish()]);

        self.drawn = Drawn {
            count: self.drawn.count + 1,
            weight: self.drawn.weight + weight,
            post: scene.post.clone(),
            near: scene.camera.near.max(0.001),
            far: scene.camera.far.max(scene.camera.near.max(0.001) * 10.0),
            highlight,
            ui: prepared.ui_batches,
            frame_bind: Some(frame_bind),
            camera: scene.camera,
        };
        self.gpu.check()
    }

    /// Finish the frame and wait for the result. The slice is valid until the next call.
    pub fn finish(&mut self, format: Pixels) -> Result<&[u8]> {
        if self.readback.waiting() > 0 {
            return Err(Error::new(
                "There are frames from finish_queued that have not been taken yet. Call flush until it is empty before finish",
            ));
        }
        self.submit(format)?;
        self.readback
            .take(&self.gpu, format)?
            .ok_or_else(|| Error::new("The frame that was just sent was not found"))
    }

    /// Like [`Renderer::finish`], but the GPU works while the CPU prepares the next frame. What is
    /// returned is the frame from two steps earlier: the first two calls give `None`, and after the
    /// last frame call [`Renderer::flush`] until `None`. The format must not change midway.
    pub fn finish_queued(&mut self, format: Pixels) -> Result<Option<&[u8]>> {
        self.submit(format)?;
        if self.readback.waiting() <= readback::DEPTH {
            return Ok(None);
        }
        self.readback.take(&self.gpu, format)
    }

    /// Take the oldest frame still waiting; `None` = none are left.
    pub fn flush(&mut self, format: Pixels) -> Result<Option<&[u8]>> {
        self.readback.take(&self.gpu, format)
    }

    fn submit(&mut self, format: Pixels) -> Result<()> {
        if format == Pixels::Nv12
            && !(self.size.0.is_multiple_of(2) && self.size.1.is_multiple_of(2))
        {
            return Err(Error::new(format!(
                "Video needs an even width and height, not {}x{}",
                self.size.0, self.size.1
            )));
        }
        let drawn = std::mem::take(&mut self.drawn);
        let Some(frame_bind) = &drawn.frame_bind else {
            return Err(Error::new("finish was called before draw"));
        };
        let mut encoder = self.gpu.encoder();
        let (color, scale) = match &self.targets.sum {
            Some(sum) if self.samples.motion_blur > 1 => (sum, 1.0 / drawn.weight),
            _ => (&self.targets.color, 1.0),
        };
        let input = Input {
            post: &drawn.post,
            near: drawn.near,
            far: drawn.far,
            scale,
            color,
            depth: &self.targets.depth_bind,
            mask: self.targets.mask.as_ref().filter(|_| drawn.highlight),
        };
        self.post
            .run(&self.gpu, &mut encoder, &input, &self.targets.result);
        if !drawn.ui.is_empty() {
            self.pipelines.prepare(&self.gpu, Kind::Ui);
            let mut pass = post::color_pass(&mut encoder, &self.targets.result, wgpu::LoadOp::Load);
            pass.set_pipeline(self.pipelines.get(Kind::Ui));
            pass.set_bind_group(0, frame_bind, &[0]);
            pass.set_vertex_buffer(0, self.streams.ui.buffer.slice(..));
            for (material, range) in &drawn.ui {
                pass.set_bind_group(1, &material.bind, &[]);
                pass.draw(0..4, range.clone());
            }
        }
        self.readback.release();
        self.readback
            .submit(&self.gpu, encoder, &self.targets.result, format);
        self.cache.tick();
        self.gpu.check()
    }

    fn prepare_pipelines(&mut self, prepared: &Prepared) {
        let mut kinds = vec![Kind::Sky];
        kinds.extend(
            prepared
                .opaque
                .iter()
                .map(|b| mesh_kind(b, false, prepared)),
        );
        kinds.extend(prepared.lamps.iter().flatten().map(depth_kind));
        if prepared.occlusion || prepared.reflections {
            kinds.extend(prepared.opaque.iter().map(depth_kind));
        }
        let glossy = prepared.opaque.iter().filter(|b| b.glossy);
        kinds.extend(glossy.map(|b| gloss_kind(b, prepared)));
        if !prepared.beams.is_empty() {
            kinds.push(Kind::Beam);
        }
        kinds.extend(
            prepared
                .shadows
                .iter()
                .flatten()
                .map(|b| Kind::Shadow { cutout: b.cutout }),
        );
        kinds.extend(prepared.blended.iter().map(|b| blended_kind(b, prepared)));
        if !prepared.highlights.is_empty() {
            kinds.push(Kind::Mask);
        }
        for kind in kinds {
            self.pipelines.prepare(&self.gpu, kind);
        }
    }

    fn shadow_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        prepared: &Prepared,
        frame: &wgpu::BindGroup,
    ) {
        for (index, batches) in prepared.shadows.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow"),
                depth_stencil_attachment: Some(depth_attachment(
                    &self.targets.shadow_layers[index],
                    Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                )),
                ..Default::default()
            });
            pass.set_bind_group(0, frame, &[((index + 1) * UNIFORM_STRIDE) as u32]);
            pass.set_vertex_buffer(1, self.streams.order.buffer.slice(..));
            for batch in batches {
                pass.set_pipeline(self.pipelines.get(Kind::Shadow {
                    cutout: batch.cutout,
                }));
                draw_batch(&mut pass, batch);
            }
        }
        let layers = self.targets.lamps.iter().flat_map(|l| &l.0);
        for ((layer, batches), slot) in layers
            .zip(&prepared.lamps)
            .zip(1 + prepared.shadows.len()..)
        {
            self.depth_pass(encoder, layer, batches, frame, slot);
        }
    }

    /// Reversed depth, seen by the camera in uniform `slot`.
    fn depth_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        batches: &[Batch],
        frame: &wgpu::BindGroup,
        slot: usize,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("depth"),
            depth_stencil_attachment: Some(depth_attachment(
                target,
                Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Store,
                }),
            )),
            ..Default::default()
        });
        pass.set_bind_group(0, frame, &[(slot * UNIFORM_STRIDE) as u32]);
        pass.set_vertex_buffer(1, self.streams.order.buffer.slice(..));
        for batch in batches {
            pass.set_pipeline(self.pipelines.get(depth_kind(batch)));
            draw_batch(&mut pass, batch);
        }
    }

    fn screen_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        prepared: &Prepared,
        frame: &wgpu::BindGroup,
    ) {
        let Some(screen) = &self.targets.screen else {
            return;
        };
        if prepared.occlusion || prepared.reflections {
            self.depth_pass(encoder, &screen.depth, &prepared.opaque, frame, 0);
        }
        if prepared.occlusion {
            screen.occlusion_passes(encoder, frame);
        }
    }

    fn scene_passes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        prepared: &Prepared,
        frame: &wgpu::BindGroup,
    ) {
        let t = &self.targets;
        let view = t.multisampled.as_ref().unwrap_or(&t.color);
        let resolve = t.multisampled.as_ref().map(|_| &t.color);
        let split =
            !prepared.blended.is_empty() || !prepared.beams.is_empty() || prepared.reflections;
        let store = |last: bool| {
            if last && resolve.is_some() {
                wgpu::StoreOp::Discard
            } else {
                wgpu::StoreOp::Store
            }
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: resolve.filter(|_| !split || prepared.reflections),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: store(!split),
                    },
                })],
                depth_stencil_attachment: Some(depth_attachment(
                    &t.depth,
                    Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                )),
                ..Default::default()
            });
            pass.set_bind_group(0, frame, &[0]);
            pass.set_bind_group(2, &t.scene_bind, &[]);
            pass.set_vertex_buffer(1, self.streams.order.buffer.slice(..));
            for batch in &prepared.opaque {
                pass.set_pipeline(self.pipelines.get(mesh_kind(batch, false, prepared)));
                draw_batch(&mut pass, batch);
            }
            // The sky last: only pixels that are not covered yet.
            pass.set_pipeline(self.pipelines.get(Kind::Sky));
            pass.draw(0..3, 0..1);
        }
        if !split {
            return;
        }
        if let (true, Some(screen)) = (prepared.reflections, &t.screen) {
            self.post
                .shrink(&self.gpu, encoder, &t.color, &screen.levels);
        }
        // Depth is only read, so the soft particle shader may use it at the same time.
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("transparent"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: store(true),
                },
            })],
            depth_stencil_attachment: Some(depth_attachment(&t.depth, None)),
            ..Default::default()
        });
        pass.set_bind_group(0, frame, &[0]);
        pass.set_bind_group(2, &t.scene_bind, &[]);
        for batch in prepared.opaque.iter().filter(|b| b.glossy) {
            pass.set_vertex_buffer(1, self.streams.order.buffer.slice(..));
            pass.set_pipeline(self.pipelines.get(gloss_kind(batch, prepared)));
            draw_batch(&mut pass, batch);
        }
        for (light, [x, y, w, h]) in &prepared.beams {
            pass.set_pipeline(self.pipelines.get(Kind::Beam));
            pass.set_bind_group(1, &t.depth_bind, &[]);
            pass.set_scissor_rect(*x, *y, *w, *h);
            pass.draw(0..3, *light..light + 1);
        }
        pass.set_scissor_rect(0, 0, self.size.0, self.size.1);
        for layer in &prepared.blended {
            pass.set_pipeline(self.pipelines.get(blended_kind(layer, prepared)));
            match layer {
                Blended::Mesh(batch) => {
                    pass.set_bind_group(2, &t.scene_bind, &[]);
                    pass.set_vertex_buffer(1, self.streams.order.buffer.slice(..));
                    draw_batch(&mut pass, batch);
                }
                Blended::Sprites(material, range) => {
                    pass.set_bind_group(1, &material.bind, &[]);
                    pass.set_bind_group(2, &t.depth_bind, &[]);
                    pass.set_vertex_buffer(0, self.streams.sprites.buffer.slice(..));
                    pass.draw(0..4, range.clone());
                }
                Blended::Ribbon(material, range) => {
                    pass.set_bind_group(1, &material.bind, &[]);
                    pass.set_bind_group(2, &t.depth_bind, &[]);
                    pass.set_vertex_buffer(0, self.streams.ribbons.buffer.slice(..));
                    pass.draw(range.clone(), 0..1);
                }
            }
        }
    }

    fn mask_pass(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        prepared: &Prepared,
        frame: &wgpu::BindGroup,
    ) {
        let views = self.targets.mask.get_or_insert_with(|| {
            [0, 1].map(|_| {
                self.gpu
                    .texture(Texture::target("highlight", self.size, LDR))
                    .create_view(&Default::default())
            })
        });
        let clear = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("highlight"),
            color_attachments: &[clear(&views[0]), clear(&views[1])],
            ..Default::default()
        });
        pass.set_pipeline(self.pipelines.get(Kind::Mask));
        pass.set_bind_group(0, frame, &[0]);
        pass.set_vertex_buffer(1, self.streams.order.buffer.slice(..));
        for batch in &prepared.highlights {
            draw_batch(&mut pass, batch);
        }
    }
}

fn check_options(width: u32, height: u32, samples: Samples) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(Error::new(format!("Invalid resolution {width}x{height}")));
    }
    // One RGBA frame must fit into a single 128 MB storage buffer.
    if u64::from(width) * u64::from(height) * 4 > 128 << 20 {
        return Err(Error::new(format!(
            "The resolution {width}x{height} is too large; the maximum is 7680x4320"
        )));
    }
    if ![1, 4].contains(&samples.msaa) {
        return Err(Error::new(format!(
            "msaa must be 1 or 4, not {}",
            samples.msaa
        )));
    }
    if samples.motion_blur == 0 {
        return Err(Error::new("motion_blur must be at least 1 (1 = off)"));
    }
    Ok(())
}

fn mesh_kind(batch: &Batch, blended: bool, prepared: &Prepared) -> Kind {
    Kind::Mesh {
        cull: batch.cull,
        blended,
        pattern: batch.pattern,
        extra: Extra {
            lamp_shadows: !prepared.lamps.is_empty(),
            occlusion: prepared.occlusion,
            // Opaque surfaces get theirs afterwards from `gloss_kind`: the scene must be complete.
            reflections: blended && batch.glossy,
        },
    }
}

fn gloss_kind(batch: &Batch, prepared: &Prepared) -> Kind {
    Kind::Gloss {
        cull: batch.cull,
        pattern: batch.pattern,
        occlusion: prepared.occlusion,
    }
}

fn depth_kind(batch: &Batch) -> Kind {
    Kind::Depth {
        cull: batch.cull,
        cutout: batch.cutout,
    }
}

fn blended_kind(layer: &Blended, prepared: &Prepared) -> Kind {
    match layer {
        Blended::Mesh(b) => mesh_kind(b, true, prepared),
        Blended::Sprites(..) => Kind::Sprite,
        Blended::Ribbon(..) => Kind::Ribbon,
    }
}

fn draw_batch(pass: &mut wgpu::RenderPass, batch: &Batch) {
    pass.set_bind_group(1, &batch.material.bind, &[]);
    pass.set_vertex_buffer(0, batch.mesh.vertices.slice(..));
    pass.set_index_buffer(batch.mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
    pass.draw_indexed(0..batch.mesh.count, 0, batch.range.clone());
}

fn depth_attachment(
    view: &wgpu::TextureView,
    depth_ops: Option<wgpu::Operations<f32>>,
) -> wgpu::RenderPassDepthStencilAttachment<'_> {
    wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops,
        stencil_ops: None,
    }
}

impl Streams {
    fn new(gpu: &Gpu) -> Self {
        use wgpu::BufferUsages as U;
        let make = |label, usage| Stream::new(gpu, label, usage);
        Self {
            uniform: make("camera", U::UNIFORM),
            instances: make("object", U::STORAGE),
            bones: make("bone", U::STORAGE),
            lights: make("light", U::STORAGE),
            tiles: make("light tiles", U::STORAGE),
            order: make("object order", U::VERTEX),
            sprites: make("particles", U::VERTEX),
            ribbons: make("trail", U::VERTEX),
            ui: make("interface", U::VERTEX),
        }
    }

    fn write(&mut self, gpu: &Gpu, p: &Prepared) -> Result<()> {
        // At least three slots so the size of the buffer rarely changes.
        let mut uniforms = vec![0u8; UNIFORM_STRIDE * p.uniforms.len().max(3)];
        for (slot, uniform) in uniforms
            .as_chunks_mut::<UNIFORM_STRIDE>()
            .0
            .iter_mut()
            .zip(&p.uniforms)
        {
            slot[..size_of::<FrameUniform>()].copy_from_slice(bytemuck::bytes_of(uniform));
        }
        self.uniform.write(gpu, &uniforms)?;
        self.instances.write(gpu, &p.instances)?;
        self.bones.write(gpu, &p.bones)?;
        self.lights.write(gpu, &p.lights)?;
        self.tiles.write(gpu, &p.tiles)?;
        self.order.write(gpu, &p.order)?;
        self.sprites.write(gpu, &p.sprites)?;
        self.ribbons.write(gpu, &p.ribbons)?;
        self.ui.write(gpu, &p.ui)
    }

    fn bind(&self, gpu: &Gpu, layout: &wgpu::BindGroupLayout) -> wgpu::BindGroup {
        gpu.bind(
            layout,
            vec![
                wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.uniform.buffer,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<FrameUniform>() as u64),
                }),
                self.instances.buffer.as_entire_binding(),
                self.bones.buffer.as_entire_binding(),
                self.lights.buffer.as_entire_binding(),
                self.tiles.buffer.as_entire_binding(),
            ],
        )
    }
}

impl Targets {
    fn new(gpu: &Gpu, pipelines: &Pipelines, size: (u32, u32), msaa: u32) -> Self {
        let make = |label, format, samples| {
            let mut spec = Texture::target(label, size, format);
            spec.samples = samples;
            gpu.texture(spec).create_view(&Default::default())
        };
        let depth = make("depth", DEPTH, msaa);
        let mut spec = Texture::target("shadow", (SHADOW_SIZE, SHADOW_SIZE), DEPTH);
        spec.layers = 2;
        let shadow = gpu.texture(spec);
        let shadow_array = array_view(&shadow);
        Self {
            multisampled: (msaa > 1).then(|| make("msaa color", HDR, msaa)),
            color: make("color", HDR, 1),
            depth_bind: gpu.bind(
                &pipelines.depth,
                vec![wgpu::BindingResource::TextureView(&depth)],
            ),
            depth,
            shadow_layers: [0, 1].map(|layer| layer_view(&shadow, layer)),
            scene_bind: scene_bind(gpu, pipelines, &shadow_array, None, None),
            shadow_array,
            lamps: None,
            screen: None,
            result: make("output", LDR, 1),
            sum: None,
            mask: None,
        }
    }

    /// Create what this frame needs for the first time.
    fn prepare(&mut self, gpu: &Gpu, pipelines: &Pipelines, size: (u32, u32), p: &Prepared) {
        let lamps = !p.lamps.is_empty() && self.lamps.is_none();
        if lamps {
            let mut spec = Texture::target("lamp shadows", (LAMP_SIZE, LAMP_SIZE), DEPTH);
            spec.layers = LAMP_LAYERS as u32;
            let maps = gpu.texture(spec);
            let layers = (0..LAMP_LAYERS as u32).map(|layer| layer_view(&maps, layer));
            self.lamps = Some((layers.collect(), array_view(&maps)));
        }
        let screen = (p.occlusion || p.reflections) && self.screen.is_none();
        if screen {
            self.screen = Some(Screen::new(gpu, &pipelines.frame, size));
        }
        if lamps || screen {
            self.scene_bind = scene_bind(
                gpu,
                pipelines,
                &self.shadow_array,
                self.lamps.as_ref().map(|l| &l.1),
                self.screen.as_ref(),
            );
        }
    }
}

fn layer_view(texture: &wgpu::Texture, layer: u32) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_array_layer: layer,
        array_layer_count: Some(1),
        ..Default::default()
    })
}

fn array_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

/// Tiny empty textures stand in for whatever does not exist.
fn scene_bind(
    gpu: &Gpu,
    pipelines: &Pipelines,
    shadows: &wgpu::TextureView,
    lamps: Option<&wgpu::TextureView>,
    screen: Option<&Screen>,
) -> wgpu::BindGroup {
    use wgpu::BindingResource as R;
    let sampler = |label, compare| {
        gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some(label),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            compare,
            ..Default::default()
        })
    };
    let empty = |format| gpu.texture(Texture::target("empty", (1, 1), format));
    let (depth, color) = (empty(DEPTH), empty(LDR));
    let (depth_array, depth, color) = (
        array_view(&depth),
        depth.create_view(&Default::default()),
        color.create_view(&Default::default()),
    );
    gpu.bind(
        &pipelines.scene,
        vec![
            R::TextureView(shadows),
            R::Sampler(&sampler("shadow", Some(wgpu::CompareFunction::LessEqual))),
            R::TextureView(lamps.unwrap_or(&depth_array)),
            R::Sampler(&sampler(
                "lamp shadow",
                Some(wgpu::CompareFunction::GreaterEqual),
            )),
            R::TextureView(screen.map_or(&color, |s| &s.occlusion)),
            R::TextureView(screen.map_or(&depth, |s| &s.depth)),
            R::TextureView(screen.map_or(&color, |s| &s.color)),
            R::Sampler(&sampler("mirrored scene", None)),
        ],
    )
}

#[cfg(test)]
mod tests;
