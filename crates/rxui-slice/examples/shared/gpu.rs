//! All backends with an offscreen target.
//!
//! `RXUI_SLICE_GPU` is a part of the name of the GPU to use. `RXUI_SLICE_BACKENDS` has the names
//! of the backends to measure, with commas between them.
#![allow(dead_code, reason = "not every example needs all of it")]
#[cfg(feature = "hal")]
use rxui_slice::hal::{Hal, HalOptions, HalScene, HalTexture, Memory};
#[cfg(target_os = "macos")]
use rxui_slice::metal::{Metal, MetalScene, OffscreenTexture};
#[cfg(feature = "wgpu")]
use rxui_slice::webgpu::{WebGpu, WebGpuScene};
use rxui_slice::{
    engine::Engine,
    scene::{Backend, Frame, Nv12, VideoId},
    text::TextEngine,
};

/// A backend with a picture to draw to.
pub enum Gpu {
    #[cfg(target_os = "macos")]
    Metal(Box<(Metal, MetalScene)>, OffscreenTexture),
    #[cfg(feature = "wgpu")]
    Wgpu(Box<(WebGpu, WebGpuScene)>, wgpu::TextureView),
    #[cfg(feature = "hal")]
    Hal(Box<(Hal, HalScene)>, HalTexture),
}
/// Runs the same code for each backend.
macro_rules! each {
    ($gpu:expr, $pair:ident, $target:ident => $code:expr) => {
        match $gpu {
            #[cfg(target_os = "macos")]
            Gpu::Metal($pair, $target) => {
                let $target = $target.target();
                $code
            }
            #[cfg(feature = "wgpu")]
            Gpu::Wgpu($pair, $target) => $code,
            #[cfg(feature = "hal")]
            Gpu::Hal($pair, $target) => {
                let $target = $target.target();
                $code
            }
        }
    };
}
impl Gpu {
    /// The names of all backends. `hal-up` is `hal` with upload buffers for all changes.
    pub fn names() -> Vec<&'static str> {
        let all = [
            #[cfg(target_os = "macos")]
            "Metal",
            #[cfg(feature = "hal")]
            "hal",
            #[cfg(feature = "hal")]
            "hal-up",
            #[cfg(feature = "wgpu")]
            "wgpu",
        ];
        let chosen = std::env::var("RXUI_SLICE_BACKENDS").ok();
        let is_chosen =
            |name: &&str| (chosen.as_ref()).is_none_or(|c| c.split(',').any(|c| c == *name));
        all.into_iter().filter(is_chosen).collect()
    }
    /// Creates a backend that has its pipelines.
    pub fn new(name: &str, size: [u32; 2]) -> Self {
        match name {
            #[cfg(target_os = "macos")]
            "Metal" => {
                let mut metal = Metal::new().unwrap();
                let texture = OffscreenTexture::new(&metal, size).unwrap();
                let format = objc2_metal::MTLTexture::pixelFormat(texture.target().texture);
                metal.prepare(format).unwrap();
                Self::Metal(Box::new((metal, MetalScene::default())), texture)
            }
            #[cfg(feature = "hal")]
            "hal" | "hal-up" => {
                let options = HalOptions {
                    gpu: std::env::var("RXUI_SLICE_GPU").ok(),
                    memory: match name {
                        "hal" => Memory::Automatic,
                        _ => Memory::Upload,
                    },
                    validate: false,
                };
                let mut hal = Hal::new(&options).unwrap();
                let texture = HalTexture::new(&mut hal, size).unwrap();
                hal.prepare(texture.target()).unwrap();
                Self::Hal(Box::new((hal, HalScene::default())), texture)
            }
            #[cfg(feature = "wgpu")]
            "wgpu" => {
                let (device, queue) = device();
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
            _ => panic!("no backend with the name {name}"),
        }
    }
    /// Takes the new glyph images, which has to come before [`Self::draw`].
    pub fn set_glyphs(&mut self, engine: &mut Engine) {
        let (size, glyphs) = (engine.texture_size(), engine.take_uploads());
        each!(self, gpu, _target => gpu.0.set_glyphs(size, &glyphs).unwrap());
    }
    pub fn draw(&mut self, frame: &Frame<'_>) {
        each!(self, gpu, target => {
            let (gpu, scene) = &mut **gpu;
            gpu.draw(scene, frame, target).unwrap();
        });
    }
    pub fn set_video(&mut self, picture: &Nv12<'_>) {
        each!(self, gpu, _target => gpu.0.set_video(VideoId(1), picture).unwrap());
    }
    pub fn ready(&mut self) -> bool {
        each!(self, gpu, _target => {
            let (gpu, scene) = &mut **gpu;
            gpu.ready(scene)
        })
    }
    pub fn wait(&mut self) {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(gpu, _) => gpu.0.wait(),
            #[cfg(feature = "wgpu")]
            Self::Wgpu(gpu, _) => gpu.0.wait(),
            #[cfg(feature = "hal")]
            Self::Hal(gpu, _) => gpu.0.wait().unwrap(),
        }
    }
}

/// The same device as in 0.2, or the one in `RXUI_SLICE_GPU`.
#[cfg(feature = "wgpu")]
fn device() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::default();
    let adapter = match std::env::var("RXUI_SLICE_GPU") {
        Ok(name) => {
            let all = instance.enumerate_adapters(wgpu::Backends::PRIMARY);
            (pollster::block_on(all).into_iter())
                .find(|adapter| adapter.get_info().name.contains(&name))
                .expect("no gpu with this name")
        }
        Err(_) => pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .unwrap(),
    };
    let descriptor = wgpu::DeviceDescriptor {
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        ..Default::default()
    };
    pollster::block_on(adapter.request_device(&descriptor)).unwrap()
}
