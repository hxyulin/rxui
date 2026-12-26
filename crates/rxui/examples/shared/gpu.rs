//! All backends with an offscreen target. That of the CPU has two pictures in turn, as a window.
//!
//! `RXUI_SLICE_GPU` is a part of the name of the GPU to use. `RXUI_SLICE_BACKENDS` has the names
//! of the backends to measure, with commas between them.
#![allow(dead_code, reason = "not every example needs all of it")]
#[cfg(target_os = "macos")]
use rxui_slice::render::metal::{Metal, MetalScene, OffscreenTexture};
#[cfg(feature = "wgpu")]
use rxui_slice::render::webgpu::{WebGpu, WebGpuScene};
use rxui_slice::{
    render::{
        cpu::{Cpu, CpuScene, CpuTarget, Format},
        engine::Engine,
        scene::{Backend, Frame, Nv12},
        text::TextEngine,
    },
    video::VideoId,
};

/// The pictures of the CPU backend.
pub struct Pictures {
    all: [Vec<u32>; 2],
    width: usize,
    frames: usize,
}
impl Pictures {
    fn next(&mut self) -> CpuTarget<'_> {
        self.all.swap(0, 1);
        self.frames += 1;
        let [target, newest] = &mut self.all;
        CpuTarget {
            pixels: bytemuck::cast_slice_mut(target),
            stride: self.width * 4,
            format: Format::Bgra,
            age: if self.frames > 2 { 2 } else { 0 },
            newest: (self.frames > 1).then_some(bytemuck::cast_slice(newest)),
            is_layer: false,
        }
    }
}
/// A backend with a picture to draw to.
pub enum Gpu {
    Cpu(Box<(Cpu, CpuScene)>, Pictures),
    #[cfg(target_os = "macos")]
    Metal(Box<(Metal, MetalScene)>, OffscreenTexture),
    #[cfg(feature = "wgpu")]
    Wgpu(Box<(WebGpu, WebGpuScene)>, wgpu::TextureView),
}
/// Runs the same code for each backend.
macro_rules! each {
    ($gpu:expr, $pair:ident => $code:expr) => {
        match $gpu {
            Gpu::Cpu($pair, _) => $code,
            #[cfg(target_os = "macos")]
            Gpu::Metal($pair, _) => $code,
            #[cfg(feature = "wgpu")]
            Gpu::Wgpu($pair, _) => $code,
        }
    };
}
impl Gpu {
    /// The names of all backends.
    pub fn names() -> Vec<&'static str> {
        let all = [
            "CPU",
            #[cfg(target_os = "macos")]
            "Metal",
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
            "CPU" => {
                let pictures = Pictures {
                    all: [(); 2].map(|()| vec![0; size[0] as usize * size[1] as usize]),
                    width: size[0] as usize,
                    frames: 0,
                };
                Self::Cpu(Box::default(), pictures)
            }
            #[cfg(target_os = "macos")]
            "Metal" => {
                let mut metal = Metal::new().unwrap();
                let texture = OffscreenTexture::new(&metal, size).unwrap();
                let format = objc2_metal::MTLTexture::pixelFormat(texture.target().texture);
                metal.prepare(format).unwrap();
                Self::Metal(Box::new((metal, MetalScene::default())), texture)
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
        each!(self, gpu => gpu.0.set_glyphs(size, &glyphs).unwrap());
    }
    pub fn draw(&mut self, frame: &Frame<'_>) {
        match self {
            Self::Cpu(cpu, pictures) => {
                let (cpu, scene) = &mut **cpu;
                cpu.draw(scene, frame, pictures.next()).unwrap();
            }
            #[cfg(target_os = "macos")]
            Self::Metal(metal, texture) => {
                let (metal, scene) = &mut **metal;
                metal.draw(scene, frame, texture.target()).unwrap();
            }
            #[cfg(feature = "wgpu")]
            Self::Wgpu(gpu, texture) => {
                let (gpu, scene) = &mut **gpu;
                gpu.draw(scene, frame, texture).unwrap();
            }
        }
    }
    pub fn set_video(&mut self, picture: &Nv12<'_>) {
        each!(self, gpu => gpu.0.set_video(VideoId(1), picture).unwrap());
    }
    pub fn ready(&mut self) -> bool {
        each!(self, gpu => {
            let (gpu, scene) = &mut **gpu;
            gpu.ready(scene)
        })
    }
    /// The time of the GPU for all frames so far, which only Metal knows.
    pub fn gpu_seconds(&mut self) -> f64 {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(gpu, _) => gpu.0.gpu_seconds(),
            _ => 0.,
        }
    }
    pub fn wait(&mut self) {
        match self {
            Self::Cpu(..) => {}
            #[cfg(target_os = "macos")]
            Self::Metal(gpu, _) => gpu.0.wait(),
            #[cfg(feature = "wgpu")]
            Self::Wgpu(gpu, _) => gpu.0.wait(),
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
