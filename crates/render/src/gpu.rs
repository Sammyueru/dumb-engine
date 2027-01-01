use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

/// The device everything renders with.
#[derive(Clone)]
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

/// Native wgpu futures are ready after at most a few polls, so no async runtime is needed.
pub fn block_on<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    loop {
        match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

pub fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let base = if adapter.get_info().backend == wgpu::Backend::Gl && cfg!(target_family = "wasm") {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::downlevel_defaults()
    };
    base.using_resolution(adapter.limits())
}

pub fn instance() -> wgpu::Instance {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    // WGPU_BACKEND=vulkan|gl|metal|dx12 overrides the default order. On the web, a build with `gles` is the
    // one for browsers without WebGPU, or whose WebXR cannot use it.
    d.backends = if cfg!(target_family = "wasm") {
        if cfg!(feature = "gles") { wgpu::Backends::GL } else { wgpu::Backends::BROWSER_WEBGPU }
    } else {
        wgpu::Backends::from_env().unwrap_or(wgpu::Backends::all())
    };
    if !cfg!(debug_assertions) {
        d.flags = wgpu::InstanceFlags::empty();
    }
    wgpu::Instance::new(d)
}

impl Gpu {
    pub fn new(instance: wgpu::Instance, surface: Option<&wgpu::Surface>) -> Result<Gpu, String> {
        block_on(Self::request(instance, surface))
    }

    /// On the web, where nothing can wait, this is awaited instead of [`Gpu::new`].
    pub async fn request(instance: wgpu::Instance, surface: Option<&wgpu::Surface<'_>>) -> Result<Gpu, String> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance),
                compatible_surface: surface,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("no usable GPU: {e}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: None,
                required_limits: limits(&adapter),
                // Smaller allocator blocks: a few percent slower to load, far less idle memory.
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                ..Default::default()
            })
            .await
            .map_err(|e| format!("cannot open GPU: {e}"))?;
        Ok(Gpu { instance, adapter, device, queue })
    }

    pub fn headless() -> Result<Gpu, String> {
        Self::new(instance(), None)
    }

    /// Reads an RGBA8 texture back as tightly packed rows. Slow; for screenshots and tests.
    pub fn read_texture(&self, t: &wgpu::Texture) -> Vec<u8> {
        let (w, h) = (t.width(), t.height());
        let stride = (w * 4).next_multiple_of(256);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (stride * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            t.size(),
        );
        self.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |r| r.expect("map failed"));
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let data = buf.get_mapped_range(..).expect("mapped");
        data.chunks_exact(stride as usize).flat_map(|r| &r[..w as usize * 4]).copied().collect()
    }
}

/// A window's swapchain, presented through an sRGB view for games. User interfaces blend in gamma
/// space, as every other UI does, and so want a plain view.
pub struct WindowSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pub format: wgpu::TextureFormat,
}
impl WindowSurface {
    pub fn new(gpu: &Gpu, surface: wgpu::Surface<'static>, size: (u32, u32), vsync: bool, ui: bool) -> Result<Self, String> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let base = caps.formats.iter().copied().find(|f| f.is_srgb()).or(caps.formats.first().copied()).ok_or("GPU cannot draw to this window")?;
        let mut config = surface.get_default_config(&gpu.adapter, size.0.max(1), size.1.max(1)).ok_or("GPU cannot draw to this window")?;
        let format = if ui { base.remove_srgb_suffix() } else { base.add_srgb_suffix() };
        // Many phones cannot show an image in another format than its own, but offer both.
        let base = if caps.formats.contains(&format) { format } else { base };
        config.format = base;
        config.present_mode = if vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        config.view_formats = if format == base { vec![] } else { vec![format] };
        surface.configure(&gpu.device, &config);
        Ok(WindowSurface { surface, config, format })
    }
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }
    pub fn resize(&mut self, gpu: &Gpu, size: (u32, u32)) {
        if size.0 > 0 && size.1 > 0 && size != self.size() {
            (self.config.width, self.config.height) = size;
            self.surface.configure(&gpu.device, &self.config);
        }
    }
    /// The next image to draw, or `None` if this frame should be skipped.
    pub fn acquire(&mut self, gpu: &Gpu) -> Option<(wgpu::SurfaceTexture, wgpu::TextureView)> {
        use wgpu::CurrentSurfaceTexture::*;
        let t = match self.surface.get_current_texture() {
            Success(t) | Suboptimal(t) => t,
            Outdated | Lost => {
                self.surface.configure(&gpu.device, &self.config);
                match self.surface.get_current_texture() {
                    Success(t) | Suboptimal(t) => t,
                    _ => return None,
                }
            }
            Timeout | Occluded | Validation => return None,
        };
        let view = t.texture.create_view(&wgpu::TextureViewDescriptor { format: Some(self.format), ..Default::default() });
        Some((t, view))
    }
}
