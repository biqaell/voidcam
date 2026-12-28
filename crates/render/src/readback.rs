//! Fetches frames from the GPU. A compute shader writes tightly packed bytes, so the mapped buffer
//! can be handed to the caller without copying.
use crate::gpu::{FLOAT_TEXTURE, Gpu};
use crate::{Pixels, shaders};
use panggung_core::{Error, Result};
use std::collections::VecDeque;
use std::sync::mpsc;

/// Frames that may wait on the GPU before the oldest is taken.
pub const DEPTH: usize = 2;
const GROUP: u32 = 256;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ConvertInfo {
    pub width: u32,
    pub height: u32,
    pub words: u32,
    pub stride: u32,
}

struct Pending {
    buffer: wgpu::Buffer,
    /// `None` when the GPU is gone; waiting will give its error.
    index: Option<wgpu::SubmissionIndex>,
    mapped: mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

pub struct Readback {
    size: (u32, u32),
    layout: wgpu::BindGroupLayout,
    module: wgpu::ShaderModule,
    pipelines: [Option<wgpu::ComputePipeline>; 2],
    info: wgpu::Buffer,
    /// The compute shader's destination; its size follows the last format.
    storage: Option<wgpu::Buffer>,
    pending: VecDeque<Pending>,
    free: Vec<wgpu::Buffer>,
    /// Borrowed by the caller until the next fetch.
    current: Option<(wgpu::Buffer, wgpu::BufferView)>,
}

pub fn byte_size(size: (u32, u32), format: Pixels) -> u64 {
    let pixels = u64::from(size.0) * u64::from(size.1);
    match format {
        Pixels::Nv12 => pixels * 3 / 2,
        Pixels::Rgba => pixels * 4,
    }
}

/// (number of x, y groups) that covers all words without exceeding the limit of 65535 groups per
/// axis.
fn dispatch(words: u32) -> (u32, u32) {
    let groups = words.div_ceil(GROUP);
    let x = groups.min(32768);
    (x, groups.div_ceil(x))
}

impl Readback {
    pub fn new(gpu: &Gpu, size: (u32, u32)) -> Self {
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let c = wgpu::ShaderStages::COMPUTE;
        Self {
            size,
            layout: gpu.layout(
                "conversion",
                &[
                    (c, buffer(wgpu::BufferBindingType::Uniform)),
                    (c, FLOAT_TEXTURE),
                    (
                        c,
                        buffer(wgpu::BufferBindingType::Storage { read_only: false }),
                    ),
                ],
            ),
            module: gpu.shader("conversion", shaders::CONVERT.into()),
            pipelines: [None, None],
            info: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("conversion info"),
                size: size_of::<ConvertInfo>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            storage: None,
            pending: VecDeque::new(),
            free: vec![],
            current: None,
        }
    }

    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// Finish `encoder` with the conversion of `image`, then send it to the GPU.
    pub fn submit(
        &mut self,
        gpu: &Gpu,
        mut encoder: wgpu::CommandEncoder,
        image: &wgpu::TextureView,
        format: Pixels,
    ) {
        // The buffer length must be a multiple of 4; NV12 with an even size can leave 2 bytes over.
        let size = byte_size(self.size, format).next_multiple_of(4);
        let words = (size / 4) as u32;
        let (x, y) = dispatch(words);
        let info = ConvertInfo {
            width: self.size.0,
            height: self.size.1,
            words,
            stride: x * GROUP,
        };
        gpu.queue
            .write_buffer(&self.info, 0, bytemuck::bytes_of(&info));
        let make = |label, usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        if self.storage.as_ref().is_none_or(|b| b.size() != size) {
            self.storage = Some(make(
                "conversion",
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ));
        }
        let storage = self.storage.as_ref().expect("just created");
        let entry = match format {
            Pixels::Nv12 => "cs_nv12",
            Pixels::Rgba => "cs_rgba",
        };
        let pipeline = self.pipelines[format as usize].get_or_insert_with(|| {
            gpu.device
                .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(&gpu.pipeline_layout(&[&self.layout])),
                    module: &self.module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                })
        });
        let bind = gpu.bind(
            &self.layout,
            vec![
                self.info.as_entire_binding(),
                wgpu::BindingResource::TextureView(image),
                storage.as_entire_binding(),
            ],
        );
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
        self.free.retain(|b| b.size() == size);
        let buffer = self.free.pop().unwrap_or_else(|| {
            make(
                "fetch",
                wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            )
        });
        encoder.copy_buffer_to_buffer(storage, 0, &buffer, 0, size);
        let index = gpu.queue.submit([encoder.finish()]);
        let (send, mapped) = mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = send.send(result);
        });
        self.pending.push_back(Pending {
            buffer,
            index,
            mapped,
        });
    }

    /// Wait for the oldest frame and lend out its contents until the next call.
    pub fn take(&mut self, gpu: &Gpu, format: Pixels) -> Result<Option<&[u8]>> {
        self.release();
        let Some(pending) = self.pending.pop_front() else {
            return Ok(None);
        };
        gpu.wait(pending.index)?;
        match pending.mapped.try_recv() {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                return Err(Error::new(format!(
                    "Failed to read the frame from the GPU: {e}"
                )));
            }
            Err(_) => {
                return Err(Error::new(
                    "Failed to read the frame from the GPU: the mapping never completed",
                ));
            }
        }
        let view = pending
            .buffer
            .get_mapped_range(..)
            .map_err(|e| Error::new(format!("Failed to read the frame from the GPU: {e}")))?;
        let length = byte_size(self.size, format) as usize;
        let (_, view) = self.current.insert((pending.buffer, view));
        Ok(view.get(..length))
    }

    /// Return the lent buffer so it can be used again.
    pub fn release(&mut self) {
        if let Some((buffer, view)) = self.current.take() {
            drop(view);
            buffer.unmap();
            self.free.push(buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(byte_size((1280, 720), Pixels::Nv12), 1_382_400);
        assert_eq!(byte_size((7680, 4320), Pixels::Rgba), 132_710_400);
    }

    #[test]
    fn dispatch_covers_all_words_within_limits() {
        for size in [(2, 2), (1280, 720), (3840, 2160), (7680, 4320)] {
            for format in [Pixels::Nv12, Pixels::Rgba] {
                let words = byte_size(size, format).div_ceil(4) as u32;
                let (x, y) = dispatch(words);
                assert!(x <= 65535 && y <= 65535 && x * y * GROUP >= words);
            }
        }
    }
}
