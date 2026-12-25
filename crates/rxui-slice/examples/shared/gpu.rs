//! Both backends with an offscreen target, and what this process has used so far.
#![allow(unsafe_code)]
use objc2_metal::MTLTexture;
use rxui_slice::{
    engine::Engine,
    metal::{Metal, MetalScene, OffscreenTexture},
    scene::{Backend, Frame, Nv12, VideoId},
    text::TextEngine,
    webgpu::{WebGpu, WebGpuScene},
};

unsafe extern "C" {
    fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut u64) -> i32;
}
/// Instructions so far, and the physical footprint in bytes.
pub fn usage() -> (u64, u64) {
    // More than `rusage_info_v6` has.
    let mut words = [0u64; 128];
    // SAFETY: flavor 6 writes one `rusage_info_v6`, which is smaller than `words`.
    let result = unsafe { proc_pid_rusage(std::process::id() as i32, 6, words.as_mut_ptr()) };
    assert_eq!(result, 0, "cannot read the usage of this process");
    (words[31], words[9])
}

/// A backend with a picture to draw to.
pub enum Gpu {
    Metal(Box<(Metal, MetalScene)>, OffscreenTexture),
    Wgpu(Box<(WebGpu, WebGpuScene)>, wgpu::TextureView),
}
impl Gpu {
    /// Creates a backend that has its pipelines.
    pub fn new(name: &str, size: [u32; 2]) -> Self {
        if name == "Metal" {
            let mut metal = Metal::new().unwrap();
            let texture = OffscreenTexture::new(&metal, size).unwrap();
            let format = texture.target().texture.pixelFormat();
            metal.prepare(format).unwrap();
            return Self::Metal(Box::new((metal, MetalScene::default())), texture);
        }
        // The same device as in 0.2.
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()));
        let descriptor = wgpu::DeviceDescriptor {
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        };
        let (device, queue) =
            pollster::block_on(adapter.unwrap().request_device(&descriptor)).unwrap();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let mut gpu = WebGpu::new(&device, &queue);
        gpu.prepare(wgpu::TextureFormat::Rgba8UnormSrgb).unwrap();
        Self::Wgpu(
            Box::new((gpu, WebGpuScene::default())),
            texture.create_view(&Default::default()),
        )
    }
    /// Takes the new glyph images, which has to come before [`Self::draw`].
    pub fn set_glyphs(&mut self, engine: &mut Engine) {
        let (size, glyphs) = (engine.texture_size(), engine.take_uploads());
        match self {
            Self::Metal(gpu, _) => gpu.0.set_glyphs(size, &glyphs).unwrap(),
            Self::Wgpu(gpu, _) => gpu.0.set_glyphs(size, &glyphs).unwrap(),
        }
    }
    pub fn draw(&mut self, frame: &Frame<'_>) {
        match self {
            Self::Metal(gpu, texture) => {
                let (gpu, scene) = &mut **gpu;
                gpu.draw(scene, frame, texture.target()).unwrap();
            }
            Self::Wgpu(gpu, view) => {
                let (gpu, scene) = &mut **gpu;
                gpu.draw(scene, frame, view).unwrap();
            }
        }
    }
    pub fn set_video(&mut self, picture: &Nv12<'_>) {
        match self {
            Self::Metal(gpu, _) => gpu.0.set_video(VideoId(1), picture).unwrap(),
            Self::Wgpu(gpu, _) => gpu.0.set_video(VideoId(1), picture).unwrap(),
        }
    }
    #[allow(dead_code, reason = "only one of the examples needs it")]
    pub fn ready(&mut self) -> bool {
        match self {
            Self::Metal(gpu, _) => gpu.0.ready(&mut gpu.1),
            Self::Wgpu(gpu, _) => gpu.0.ready(&mut gpu.1),
        }
    }
    pub fn wait(&mut self) {
        match self {
            Self::Metal(gpu, _) => gpu.0.wait(),
            Self::Wgpu(gpu, _) => gpu.0.wait(),
        }
    }
}
