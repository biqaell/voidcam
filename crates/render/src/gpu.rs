//! A headless GPU device and small wrappers around it.
use panggung_core::{Error, Result};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: wgpu::AdapterInfo,
    failure: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    pub fn new() -> Result<Self> {
        // The WGPU_BACKEND variable (dx12 or vulkan) is still respected for troublesome drivers.
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(descriptor.with_env());
        let mut reasons = vec![];
        // Second: a software adapter (WARP on Windows, lavapipe on Linux).
        for software in [false, true] {
            match pollster::block_on(Self::open(&instance, software)) {
                Ok(gpu) => return Ok(gpu),
                Err(e) => reasons.push(e),
            }
        }
        Err(Error::new(format!(
            "No usable GPU, not even the software fallback (WARP). Update the graphics driver, or try the environment variable WGPU_BACKEND=dx12 or WGPU_BACKEND=vulkan. Details: {}",
            reasons.join("; ")
        )))
    }

    async fn open(instance: &wgpu::Instance, software: bool) -> Result<Self, String> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: software,
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let info = adapter.get_info();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("panggung"),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("{}: {e}", info.name))?;
        Ok(Self::watch(device, queue, info))
    }

    fn watch(device: wgpu::Device, queue: wgpu::Queue, info: wgpu::AdapterInfo) -> Self {
        let failure = Arc::new(Mutex::new(None));
        // Without this wgpu would panic; errors are kept and then returned by `check`.
        let slot = failure.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            keep(&slot, format!("GPU error: {e}"));
        }));
        let slot = failure.clone();
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                keep(&slot, format!("The GPU stopped responding ({message}). Lower the resolution or msaa, then try again"));
            }
        });
        Self {
            device,
            queue,
            info,
            failure,
        }
    }

    /// The wgpu mock backend with limits as strict as a real GPU's.
    #[cfg(test)]
    pub fn noop() -> Self {
        let (device, queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults(),
            ..Default::default()
        });
        let info = wgpu::AdapterInfo::new(wgpu::DeviceType::Other, wgpu::Backend::Noop);
        Self::watch(device, queue, info)
    }

    /// The first error the GPU reported since it was created. Deliberately never cleared: results
    /// after it cannot be trusted.
    pub fn check(&self) -> Result<()> {
        match &*self.failure.lock().unwrap_or_else(|e| e.into_inner()) {
            Some(message) => Err(Error::new(message)),
            None => Ok(()),
        }
    }

    pub fn wait(&self, index: Option<wgpu::SubmissionIndex>) -> Result<()> {
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: index,
                timeout: Some(Duration::from_secs(120)),
            })
            .map_err(|e| {
                Error::new(format!(
                    "The GPU did not finish the frame within 120 seconds: {e}"
                ))
            })?;
        self.check()
    }

    pub fn encoder(&self) -> wgpu::CommandEncoder {
        self.device.create_command_encoder(&Default::default())
    }

    pub fn shader(&self, label: &str, source: String) -> wgpu::ShaderModule {
        self.device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
    }

    pub fn texture(&self, spec: Texture) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(spec.label),
            size: wgpu::Extent3d {
                width: spec.size.0.max(1),
                height: spec.size.1.max(1),
                depth_or_array_layers: spec.layers,
            },
            mip_level_count: spec.mips,
            sample_count: spec.samples,
            dimension: wgpu::TextureDimension::D2,
            format: spec.format,
            usage: spec.usage,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }

    pub fn layout(
        &self,
        label: &str,
        entries: &[(wgpu::ShaderStages, wgpu::BindingType)],
    ) -> wgpu::BindGroupLayout {
        let entries: Vec<_> = (0..)
            .zip(entries)
            .map(|(binding, (visibility, ty))| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: *visibility,
                ty: *ty,
                count: None,
            })
            .collect();
        self.device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
    }

    /// Group entries in the order of their `@binding` numbers.
    pub fn bind(
        &self,
        layout: &wgpu::BindGroupLayout,
        resources: Vec<wgpu::BindingResource>,
    ) -> wgpu::BindGroup {
        let entries: Vec<_> = (0..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &entries,
        })
    }

    pub fn pipeline_layout(&self, groups: &[&wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
        let groups: Vec<_> = groups.iter().copied().map(Some).collect();
        self.device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &groups,
                immediate_size: 0,
            })
    }
}

fn keep(slot: &Mutex<Option<String>>, message: String) {
    slot.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert(message);
}

pub struct Texture {
    pub label: &'static str,
    pub size: (u32, u32),
    pub layers: u32,
    pub mips: u32,
    pub samples: u32,
    pub format: wgpu::TextureFormat,
    pub usage: wgpu::TextureUsages,
}

impl Texture {
    /// A render target that a shader reads later.
    pub fn target(label: &'static str, size: (u32, u32), format: wgpu::TextureFormat) -> Self {
        Self {
            label,
            size,
            layers: 1,
            mips: 1,
            samples: 1,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        }
    }
}

/// Textures whose values may be filtered.
pub const FLOAT_TEXTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: true },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};
pub const SAMPLER: wgpu::BindingType =
    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);

pub fn depth_texture(multisampled: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Depth,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled,
    }
}

/// A buffer that grows by itself and is rewritten for every draw.
pub struct Stream {
    label: &'static str,
    usage: wgpu::BufferUsages,
    pub buffer: wgpu::Buffer,
}

impl Stream {
    pub fn new(gpu: &Gpu, label: &'static str, usage: wgpu::BufferUsages) -> Self {
        let usage = usage | wgpu::BufferUsages::COPY_DST;
        Self {
            label,
            usage,
            buffer: Self::allocate(gpu, label, usage, 256),
        }
    }

    fn allocate(gpu: &Gpu, label: &str, usage: wgpu::BufferUsages, size: u64) -> wgpu::Buffer {
        gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    pub fn write<T: bytemuck::Pod>(&mut self, gpu: &Gpu, data: &[T]) -> Result<()> {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        let size = bytes.len() as u64;
        if size > self.buffer.size() {
            let limits = gpu.device.limits();
            let limit = if self.usage.contains(wgpu::BufferUsages::STORAGE) {
                limits.max_storage_buffer_binding_size
            } else {
                limits.max_buffer_size
            };
            if size > limit {
                return Err(Error::new(format!(
                    "The {} data of one frame is too large ({} MB, the GPU limit is {} MB). Reduce the number of objects or particles",
                    self.label,
                    size >> 20,
                    limit >> 20
                )));
            }
            self.buffer = Self::allocate(
                gpu,
                self.label,
                self.usage,
                size.next_power_of_two().min(limit),
            );
        }
        if !bytes.is_empty() {
            gpu.queue.write_buffer(&self.buffer, 0, bytes);
        }
        Ok(())
    }
}
