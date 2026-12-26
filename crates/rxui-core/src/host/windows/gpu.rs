//! Windows that wgpu draws with Direct3D 12.
use crate::{
    host::GraphicsError,
    webgpu::{WebGpu, WebGpuError},
};
use std::sync::Arc;
use winit::window::Window;

/// A device with the backend on it.
#[derive(Debug)]
pub(in crate::host) struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pub backend: WebGpu,
}
impl Gpu {
    /// Uses the GPU whose name contains `RXUI_GPU`, or the one that the system prefers.
    pub fn new() -> Result<Self, WebGpuError> {
        let mut options = wgpu::InstanceDescriptor::new_without_display_handle();
        // Others would load the drivers of Vulkan too, which takes time and memory.
        options.backends = wgpu::Backends::DX12;
        // The clock already paces the frames. Waiting here would stop the thread of the windows.
        options.backend_options.dx12.latency_waitable_object =
            wgpu::Dx12UseFrameLatencyWaitableObject::None;
        Self::with_instance(wgpu::Instance::new(options))
    }
    /// Creates a new device after this one was lost. Surfaces of the instance stay valid.
    pub fn again(&self) -> Result<Self, WebGpuError> {
        Self::with_instance(self.instance.clone())
    }
    /// Whether this is not the driver of Windows that draws with the CPU.
    pub fn is_real(&self) -> bool {
        self.adapter.get_info().device_type != wgpu::DeviceType::Cpu
    }
    fn with_instance(instance: wgpu::Instance) -> Result<Self, WebGpuError> {
        let no_gpu = |error: &dyn std::fmt::Display| WebGpuError::Gpu(error.to_string());
        let adapter = match std::env::var("RXUI_GPU") {
            Ok(name) => pollster::block_on(instance.enumerate_adapters(wgpu::Backends::DX12))
                .into_iter()
                .find(|adapter| adapter.get_info().name.contains(&name))
                .ok_or_else(|| no_gpu(&"no gpu with this name"))?,
            Err(_) => pollster::block_on(instance.request_adapter(&Default::default()))
                .map_err(|error| no_gpu(&error))?,
        };
        let descriptor = wgpu::DeviceDescriptor {
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor))
            .map_err(|error| no_gpu(&error))?;
        let backend = WebGpu::new(&device, &queue);
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            backend,
        })
    }
}

/// The images of a window.
pub(super) struct Screen {
    surface: wgpu::Surface<'static>,
    window: Arc<Window>,
    config: Option<wgpu::SurfaceConfiguration>,
    /// An image that was not used. The driver does not take it back.
    spare: Option<wgpu::SurfaceTexture>,
}
impl Screen {
    pub fn new(gpu: &Gpu, window: Arc<Window>) -> Result<Self, WebGpuError> {
        Ok(Self {
            surface: Self::surface(gpu, &window)?,
            window,
            config: None,
            spare: None,
        })
    }
    fn surface(gpu: &Gpu, window: &Arc<Window>) -> Result<wgpu::Surface<'static>, WebGpuError> {
        (gpu.instance.create_surface(window.clone()))
            .map_err(|error| WebGpuError::Gpu(error.to_string()))
    }
    /// Uses a new device from the next image on.
    pub fn reset(&mut self) {
        self.spare = None;
        self.config = None;
    }
    fn configure(&mut self, gpu: &mut Gpu, size: [u32; 2]) -> Result<(), WebGpuError> {
        let all = self.surface.get_capabilities(&gpu.adapter);
        let format = (all.formats.iter().copied())
            .find(|format| {
                use wgpu::TextureFormat::{Bgra8UnormSrgb, Rgba8UnormSrgb};
                matches!(format, Bgra8UnormSrgb | Rgba8UnormSrgb)
            })
            .ok_or_else(|| WebGpuError::Gpu("this gpu cannot show the window".into()))?;
        // The clock paces the frames, so no more than one waits. With Fifo, the driver would wait
        // for the display too, and then in the thread of the windows.
        let present_mode = match all.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            true => wgpu::PresentMode::Mailbox,
            false => wgpu::PresentMode::Fifo,
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size[0],
            height: size[1],
            present_mode,
            alpha_mode: all.alpha_modes.first().copied().unwrap_or_default(),
            view_formats: Vec::new(),
            desired_maximum_frame_latency: 2,
            ..self
                .surface
                .get_default_config(&gpu.adapter, size[0], size[1])
                .ok_or_else(|| WebGpuError::Gpu("this gpu cannot show the window".into()))?
        };
        self.spare = None;
        self.surface.configure(&gpu.device, &config);
        self.config = Some(config);
        gpu.backend.prepare(format)
    }
    /// The next image of a size. Returns `None` if there is none now.
    pub fn take(
        &mut self,
        gpu: &mut Gpu,
        size: [u32; 2],
    ) -> Result<Option<wgpu::SurfaceTexture>, GraphicsError> {
        use wgpu::CurrentSurfaceTexture as Current;
        if (self.config.as_ref()).is_none_or(|c| [c.width, c.height] != size) {
            self.configure(gpu, size)?;
        }
        if let Some(spare) = self.spare.take() {
            return Ok(Some(spare));
        }
        for _ in 0..2 {
            match self.surface.get_current_texture() {
                Current::Success(image) | Current::Suboptimal(image) => return Ok(Some(image)),
                Current::Timeout | Current::Occluded => return Ok(None),
                Current::Lost => {
                    self.surface = Self::surface(gpu, &self.window)?;
                    self.configure(gpu, size)?;
                }
                Current::Outdated => self.configure(gpu, size)?,
                Current::Validation => break,
            }
        }
        Err(WebGpuError::Gpu("the window gives no image".into()).into())
    }
    pub fn give_back(&mut self, image: wgpu::SurfaceTexture) {
        self.spare = Some(image);
    }
    pub fn present(&self, gpu: &Gpu, image: wgpu::SurfaceTexture) {
        gpu.queue.present(image);
    }
}
