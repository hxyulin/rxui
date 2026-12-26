//! A canvas that wgpu draws, with WebGPU or WebGL2.
use crate::webgpu::{WebGpu, WebGpuError};
use wasm_bindgen::JsCast;
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext, WebGlContextAttributes};

/// A device with the backend on it, for one canvas. With WebGL2, a device belongs to its canvas.
#[derive(Debug)]
pub struct Gpu {
    pub backend: WebGpu,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    /// The first image needs a size.
    is_configured: bool,
}
fn failed(error: impl std::fmt::Display) -> WebGpuError {
    WebGpuError::Gpu(error.to_string())
}
impl Gpu {
    /// Asks the browser for a device. If this fails with WebGPU, the canvas is still free.
    pub async fn for_canvas(element: &HtmlCanvasElement, webgl: bool) -> Result<Self, WebGpuError> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = match webgl {
            true => wgpu::Backends::GL,
            false => wgpu::Backends::BROWSER_WEBGPU,
        };
        let instance = wgpu::Instance::new(descriptor);
        let surface = || {
            let target = wgpu::SurfaceTarget::Canvas(element.clone());
            instance.create_surface(target).map_err(failed)
        };
        // WebGL2 has a device only for a canvas.
        let early = match webgl {
            true => {
                claim_webgl(element)?;
                Some(surface()?)
            }
            false => None,
        };
        let options = wgpu::RequestAdapterOptions {
            compatible_surface: early.as_ref(),
            ..Default::default()
        };
        let adapter = instance.request_adapter(&options).await.map_err(failed)?;
        let limits = match webgl {
            true => wgpu::Limits::downlevel_webgl2_defaults(),
            false => wgpu::Limits::default(),
        };
        let descriptor = wgpu::DeviceDescriptor {
            required_limits: limits.using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) = adapter.request_device(&descriptor).await.map_err(failed)?;
        let surface = match early {
            Some(surface) => surface,
            None => surface()?,
        };
        let mut config = surface
            .get_default_config(&adapter, 1, 1)
            .ok_or_else(|| failed("the gpu cannot draw to this canvas"))?;
        let formats = surface.get_capabilities(&adapter).formats;
        let find =
            |is_wanted: fn(&wgpu::TextureFormat) -> bool| formats.iter().copied().find(is_wanted);
        use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
        // WebGPU has sRGB only as a view, and WebGL2 has no views.
        config.format = find(|f| matches!(f, Rgba8UnormSrgb | Bgra8UnormSrgb))
            .or_else(|| find(|f| matches!(f, Rgba8Unorm | Bgra8Unorm)))
            .ok_or_else(|| failed("the canvas has no format with 8 bits"))?;
        let view_format = config.format.add_srgb_suffix();
        if view_format != config.format {
            config.view_formats = vec![view_format];
        }
        let mut backend = WebGpu::new(&device, &queue);
        backend.prepare(view_format)?;
        Ok(Self {
            backend,
            device,
            queue,
            surface,
            config,
            view_format,
            is_configured: false,
        })
    }
    /// A browser gives a device only later, so this always fails. See [`Self::for_canvas`].
    pub fn new() -> Result<Self, WebGpuError> {
        Err(failed("a canvas is needed"))
    }
    /// Always fails too. The host asks for a new device.
    pub fn again(&self) -> Result<Self, WebGpuError> {
        Err(WebGpuError::DeviceLost("a new device is needed".into()))
    }
    /// The largest side of the canvas.
    pub fn limit(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }
    /// The image for the next frame.
    pub fn image(
        &mut self,
        [width, height]: [u32; 2],
    ) -> Result<(wgpu::SurfaceTexture, wgpu::TextureView), WebGpuError> {
        use wgpu::CurrentSurfaceTexture as Current;
        let is_same = [self.config.width, self.config.height] == [width, height];
        if !is_same || !self.is_configured {
            (self.config.width, self.config.height) = (width, height);
            self.surface.configure(&self.device, &self.config);
            self.is_configured = true;
        }
        match self.surface.get_current_texture() {
            Current::Success(image) | Current::Suboptimal(image) => {
                let view = image.texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(self.view_format),
                    ..Default::default()
                });
                Ok((image, view))
            }
            _ => {
                self.is_configured = false;
                Err(failed("the canvas gives no image"))
            }
        }
    }
    pub fn present(&self, image: wgpu::SurfaceTexture) {
        self.queue.present(image);
    }
}
/// Creates the context that wgpu then finds. wgpu itself would ask for one with alpha, through
/// which the page shows, and it panics on one that is lost.
fn claim_webgl(element: &HtmlCanvasElement) -> Result<(), WebGpuError> {
    let attributes = WebGlContextAttributes::new();
    attributes.set_alpha(false);
    attributes.set_antialias(false);
    let context = element
        .get_context_with_context_options("webgl2", &attributes)
        .map_err(|error| failed(format!("{error:?}")))?
        .ok_or_else(|| failed("the browser has no WebGL2"))?
        .unchecked_into::<WebGl2RenderingContext>();
    match context.is_context_lost() {
        true => Err(failed("the WebGL2 context is lost")),
        false => Ok(()),
    }
}
