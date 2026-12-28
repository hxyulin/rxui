//! Windows that wgpu draws.
#[cfg(target_os = "linux")]
use super::{dmabuf::Buffer, gpu_import::GpuImporter};
use crate::{
    host::GraphicsError,
    webgpu::{WebGpu, WebGpuError},
};
#[cfg(target_os = "linux")]
use crate::{host::hardware::Lent, scene::VideoId};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};
use winit::window::Window;

type Shared = (wgpu::Device, wgpu::Queue);
thread_local! {
    // A host can be dropped without ever running. Never prolong its device's life.
    static ACTIVE: RefCell<Weak<Shared>> = const { RefCell::new(Weak::new()) };
}

pub(in crate::host) fn active() -> Option<Shared> {
    ACTIVE.with_borrow(|weak| weak.upgrade().map(|pair| (*pair).clone()))
}

/// Device discovery may take many frames. It can run before handing the device to the UI.
#[derive(Debug)]
pub(in crate::host) struct Prepared {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    resources: crate::webgpu::Resources,
    #[cfg(target_os = "linux")]
    importer: GpuImporter,
}
impl Prepared {
    #[cfg(target_os = "linux")]
    pub fn new(rounds: Option<bool>) -> Result<Self, WebGpuError> {
        Self::with_instance(wgpu::Instance::default(), rounds)
    }
    #[cfg(windows)]
    pub fn new(rounds: Option<bool>) -> Result<Self, WebGpuError> {
        let mut options = wgpu::InstanceDescriptor::new_without_display_handle();
        // Others would load the drivers of Vulkan too, which takes time and memory.
        options.backends = wgpu::Backends::DX12;
        // The clock already paces the frames. Waiting here would stop the thread of the windows.
        options.backend_options.dx12.latency_waitable_object =
            wgpu::Dx12UseFrameLatencyWaitableObject::None;
        Self::with_instance(wgpu::Instance::new(options), rounds)
    }
    fn with_instance(instance: wgpu::Instance, rounds: Option<bool>) -> Result<Self, WebGpuError> {
        let no_gpu = |error: &dyn std::fmt::Display| WebGpuError::Gpu(error.to_string());
        let adapter = match std::env::var("RXUI_GPU") {
            Ok(name) => pollster::block_on(instance.enumerate_adapters(wgpu::Backends::PRIMARY))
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
        let mut backend = WebGpu::new(&device, &queue);
        if let Some(rounds) = rounds {
            backend.prepare_switch(rounds)?;
        }
        Ok(Self {
            resources: backend.into_resources(),
            #[cfg(target_os = "linux")]
            importer: GpuImporter::new(&adapter, &device),
            instance,
            adapter,
            device,
            queue,
        })
    }
    pub fn finish(self) -> Gpu {
        let Self {
            instance,
            adapter,
            device,
            queue,
            resources,
            #[cfg(target_os = "linux")]
            importer,
        } = self;
        let backend = WebGpu::from_resources(&device, &queue, resources);
        Gpu {
            shared: Rc::new((device.clone(), queue.clone())),
            #[cfg(target_os = "linux")]
            importer,
            instance,
            adapter,
            device,
            queue,
            backend,
        }
    }
}

/// A device with the backend on it.
#[derive(Debug)]
pub(in crate::host) struct Gpu {
    shared: Rc<Shared>,
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    #[cfg(target_os = "linux")]
    importer: GpuImporter,
    pub backend: WebGpu,
}
impl Gpu {
    pub fn publish(&self) {
        ACTIVE.with_borrow_mut(|slot| *slot = Rc::downgrade(&self.shared));
    }
    pub fn new() -> Result<Self, WebGpuError> {
        Ok(Prepared::new(None)?.finish())
    }
    /// Releasing the last device reference can block for several frames. Drop window
    /// resources on the UI thread and let the driver finish with the device off that thread.
    pub fn retire(self) {
        let Self {
            instance,
            adapter,
            device,
            queue,
            backend,
            shared,
            #[cfg(target_os = "linux")]
            importer,
        } = self;
        drop(shared);
        drop(backend);
        #[cfg(target_os = "linux")]
        drop(importer);
        let _ = std::thread::Builder::new()
            .name("rxui-gpu-drop".into())
            .spawn(move || drop((queue, device, adapter, instance)));
    }

    /// Creates a new device after this one was lost. Surfaces of the instance stay valid.
    pub fn again(&self) -> Result<Self, WebGpuError> {
        let new = Prepared::with_instance(self.instance.clone(), None)?.finish();
        #[cfg(target_os = "linux")]
        let new = {
            // Writers have the old one, and its formats are those of the same GPU.
            self.importer.set_device(&new.device);
            Self {
                importer: self.importer.clone(),
                ..new
            }
        };
        if ACTIVE.with_borrow(|slot| slot.ptr_eq(&Rc::downgrade(&self.shared))) {
            new.publish();
        }
        Ok(new)
    }
    pub fn is_real(&self) -> bool {
        self.adapter.get_info().device_type != wgpu::DeviceType::Cpu
    }
    #[cfg(target_os = "linux")]
    pub fn importer(&self) -> &GpuImporter {
        &self.importer
    }
    /// Shows a picture of a decoder. It returns after the last frame that reads it.
    #[cfg(target_os = "linux")]
    pub fn set_video_buffer(
        &mut self,
        video: VideoId,
        lent: &Arc<Lent>,
    ) -> Result<(), WebGpuError> {
        let Buffer::Gpu(buffer) = &*lent.buffer.0 else {
            return Err(WebGpuError::InvalidPicture);
        };
        let planes = buffer
            .textures(&self.device)
            .ok_or(WebGpuError::InvalidPicture)?;
        (self.backend).set_video_textures(video, buffer.size(), planes, lent.clone());
        Ok(())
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
    pub fn configure(&mut self, gpu: &mut Gpu, size: [u32; 2]) -> Result<(), WebGpuError> {
        let all = self.surface.get_capabilities(&gpu.adapter);
        let format = (all.formats.iter().copied())
            .find(|format| {
                use wgpu::TextureFormat::{Bgra8UnormSrgb, Rgba8UnormSrgb};
                matches!(format, Bgra8UnormSrgb | Rgba8UnormSrgb)
            })
            .ok_or_else(|| WebGpuError::Gpu("this gpu cannot show the window".into()))?;
        // The compositor paces the frames, so no more than one waits. With Fifo, the driver
        // would wait for the compositor too, and then in the UI thread.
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
        gpu.backend.prepare(format)?;
        self.surface.configure(&gpu.device, &config);
        // configure reports allocation and device errors through the callbacks.
        // Reject this output before replacing any of the current windows.
        gpu.backend.check()?;
        self.config = Some(config);
        Ok(())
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

#[cfg(all(test, target_os = "linux"))]
#[path = "linux/gpu_tests.rs"]
mod tests;
