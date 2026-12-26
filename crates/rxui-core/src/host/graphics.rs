//! The backend of a host: the CPU, Metal on macOS, or wgpu on Linux, Windows and in browsers.
#[cfg(all(
    any(target_os = "linux", windows, target_arch = "wasm32"),
    feature = "wgpu"
))]
use super::system::gpu::Gpu;
use super::video::Shot;
#[cfg(target_os = "macos")]
use crate::metal::{Metal, MetalError, MetalScene, MetalTarget};
#[cfg(all(
    any(target_os = "linux", windows, target_arch = "wasm32"),
    feature = "wgpu"
))]
use crate::webgpu::{WebGpuError, WebGpuScene};
use crate::{
    app::Rendering,
    cpu::{Area, Cpu, CpuError, CpuScene, CpuTarget},
    scene::{Backend, Counts, Frame, GlyphUpload, Nv12, VideoId},
};
use std::fmt;

/// Why a backend could not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphicsError {
    /// From the GPU on macOS.
    #[cfg(target_os = "macos")]
    Metal(MetalError),
    /// From the GPU on Linux, Windows and in browsers.
    #[cfg(all(
        any(target_os = "linux", windows, target_arch = "wasm32"),
        feature = "wgpu"
    ))]
    Wgpu(WebGpuError),
    /// From the CPU.
    Cpu(CpuError),
    /// This build has no backend for a GPU.
    NoGpu,
}
impl fmt::Display for GraphicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(error) => error.fmt(f),
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Self::Wgpu(error) => error.fmt(f),
            Self::Cpu(error) => error.fmt(f),
            Self::NoGpu => f.write_str("this build has no backend for a GPU"),
        }
    }
}
impl std::error::Error for GraphicsError {}
#[cfg(target_os = "macos")]
impl From<MetalError> for GraphicsError {
    fn from(error: MetalError) -> Self {
        Self::Metal(error)
    }
}
#[cfg(all(
    any(target_os = "linux", windows, target_arch = "wasm32"),
    feature = "wgpu"
))]
impl From<WebGpuError> for GraphicsError {
    fn from(error: WebGpuError) -> Self {
        Self::Wgpu(error)
    }
}
impl From<CpuError> for GraphicsError {
    fn from(error: CpuError) -> Self {
        Self::Cpu(error)
    }
}

/// What a frame is drawn to. It has to belong to the backend.
#[derive(Debug)]
pub enum Target<'a> {
    /// For the GPU on macOS.
    #[cfg(target_os = "macos")]
    Metal(MetalTarget<'a>),
    /// For the GPU on Linux, Windows and in browsers.
    #[cfg(all(
        any(target_os = "linux", windows, target_arch = "wasm32"),
        feature = "wgpu"
    ))]
    Wgpu(&'a wgpu::TextureView),
    /// For the CPU.
    Cpu(CpuTarget<'a>),
}
#[cfg(target_os = "macos")]
impl<'a> From<MetalTarget<'a>> for Target<'a> {
    fn from(target: MetalTarget<'a>) -> Self {
        Self::Metal(target)
    }
}
#[cfg(all(
    any(target_os = "linux", windows, target_arch = "wasm32"),
    feature = "wgpu"
))]
impl<'a> From<&'a wgpu::TextureView> for Target<'a> {
    fn from(target: &'a wgpu::TextureView) -> Self {
        Self::Wgpu(target)
    }
}
impl<'a> From<CpuTarget<'a>> for Target<'a> {
    fn from(target: CpuTarget<'a>) -> Self {
        Self::Cpu(target)
    }
}

#[derive(Debug)]
pub(super) enum AnyBackend {
    #[cfg(target_os = "macos")]
    Metal(Box<Metal>),
    #[cfg(all(
        any(target_os = "linux", windows, target_arch = "wasm32"),
        feature = "wgpu"
    ))]
    Wgpu(Box<Gpu>),
    Cpu(Box<Cpu>),
}
/// Only the one of the backend has content.
#[derive(Debug, Default)]
pub(super) struct AnyScene {
    #[cfg(target_os = "macos")]
    metal: MetalScene,
    #[cfg(all(
        any(target_os = "linux", windows, target_arch = "wasm32"),
        feature = "wgpu"
    ))]
    wgpu: WebGpuScene,
    cpu: CpuScene,
}
impl AnyScene {
    /// Where the last frame changed pixels. Only the CPU backend knows this.
    pub fn damage(&self) -> &[Area] {
        self.cpu.damage()
    }
    /// The pixels of a video that a layer shows.
    pub fn video_area(&self, video: VideoId) -> Option<Area> {
        self.cpu.video_area(video)
    }
}
impl AnyBackend {
    /// Fails without a GPU, unlike [`Self::gpu_or_cpu`].
    pub fn new(rendering: Rendering) -> Result<Self, GraphicsError> {
        match rendering {
            Rendering::Auto | Rendering::Adaptive | Rendering::Cpu => Ok(Self::Cpu(Box::default())),
            #[cfg(target_os = "macos")]
            Rendering::Gpu => Ok(Self::Metal(Box::new(Metal::new()?))),
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Rendering::Gpu => Ok(Self::Wgpu(Box::new(Gpu::new()?))),
            #[cfg(not(any(target_os = "macos", feature = "wgpu")))]
            Rendering::Gpu => Err(GraphicsError::NoGpu),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn gpu_or_cpu() -> Self {
        #[cfg(all(any(target_os = "linux", windows), feature = "wgpu"))]
        let gpu = Gpu::new()
            .map_err(GraphicsError::from)
            .and_then(Self::usable_gpu);
        #[cfg(not(all(any(target_os = "linux", windows), feature = "wgpu")))]
        let gpu = Self::new(Rendering::Gpu);
        gpu.unwrap_or_else(|error| {
            log::warn!("no usable GPU, so the CPU draws: {error}");
            Self::Cpu(Box::default())
        })
    }
    /// Software adapters cost more than our CPU renderer. An explicit adapter name
    /// still permits them for development and testing.
    #[cfg(all(any(target_os = "linux", windows), feature = "wgpu"))]
    pub(super) fn usable_gpu(gpu: Gpu) -> Result<Self, GraphicsError> {
        if gpu.is_real() || std::env::var_os("RXUI_GPU").is_some() {
            Ok(Self::Wgpu(Box::new(gpu)))
        } else {
            Err(WebGpuError::Gpu("only a software GPU is available".into()).into())
        }
    }
    /// Creates a backend in place of a broken one.
    pub fn again(&self) -> Result<Self, GraphicsError> {
        match self {
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Self::Wgpu(gpu) => Ok(Self::Wgpu(Box::new(gpu.again()?))),
            _ => Self::new(self.rendering()),
        }
    }
    /// Replaces the picture of a video, also by one of a decoder.
    pub fn show(&mut self, video: VideoId, picture: Shot<'_>) -> Result<(), GraphicsError> {
        match (self, picture) {
            (this, Shot::Planes(picture)) => this.set_video(video, &picture),
            #[cfg(target_os = "macos")]
            (Self::Metal(metal), Shot::Lent(lent)) => {
                let buffer = &lent.buffer.0;
                Ok(
                    metal.set_video_surface(
                        video,
                        buffer.surface(),
                        buffer.size(),
                        lent.clone(),
                    )?,
                )
            }
            #[cfg(all(target_os = "linux", feature = "wgpu"))]
            (Self::Wgpu(gpu), Shot::Lent(lent)) => Ok(gpu.set_video_buffer(video, lent)?),
            // `import` refuses such a buffer. The name counts as a use where no backend above has one.
            (_, Shot::Lent(_lent)) => Ok(()),
        }
    }
    /// Leaves a hole for a video that a layer shows. Only the CPU backend has such layers.
    pub fn set_video_below(&mut self, video: VideoId, size: [u32; 2]) {
        #[allow(
            irrefutable_let_patterns,
            reason = "some builds have only the CPU backend"
        )]
        if let Self::Cpu(cpu) = self {
            cpu.set_video_below(video, size);
        }
    }
    #[cfg(any(target_os = "macos", feature = "wgpu"))]
    pub fn free_finished(&mut self) {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(metal) => metal.free_finished(),
            #[cfg(all(target_os = "linux", feature = "wgpu"))]
            Self::Wgpu(gpu) => gpu.backend.free_finished(),
            // Nobody lends pictures here.
            #[cfg(all(any(windows, target_arch = "wasm32"), feature = "wgpu"))]
            Self::Wgpu(_) => {}
            Self::Cpu(_) => {}
        }
    }
    /// [`Rendering::Cpu`] or [`Rendering::Gpu`].
    pub fn rendering(&self) -> Rendering {
        match self {
            Self::Cpu(_) => Rendering::Cpu,
            #[cfg(any(target_os = "macos", feature = "wgpu"))]
            _ => Rendering::Gpu,
        }
    }
}
impl Backend for AnyBackend {
    type Scene = AnyScene;
    type Target<'a> = Target<'a>;
    type Error = GraphicsError;

    fn ready(&mut self, scene: &mut AnyScene) -> bool {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(metal) => metal.ready(&mut scene.metal),
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Self::Wgpu(gpu) => gpu.backend.ready(&mut scene.wgpu),
            Self::Cpu(cpu) => cpu.ready(&mut scene.cpu),
        }
    }
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), GraphicsError> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(metal) => metal.set_glyphs(size, glyphs)?,
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Self::Wgpu(gpu) => gpu.backend.set_glyphs(size, glyphs)?,
            Self::Cpu(cpu) => cpu.set_glyphs(size, glyphs)?,
        }
        Ok(())
    }
    fn draw(
        &mut self,
        scene: &mut AnyScene,
        frame: &Frame<'_>,
        target: Target<'_>,
    ) -> Result<Counts, GraphicsError> {
        Ok(match (self, target) {
            #[cfg(target_os = "macos")]
            (Self::Metal(metal), Target::Metal(target)) => {
                metal.draw(&mut scene.metal, frame, target)?
            }
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            (Self::Wgpu(gpu), Target::Wgpu(target)) => {
                gpu.backend.draw(&mut scene.wgpu, frame, target)?
            }
            (Self::Cpu(cpu), Target::Cpu(target)) => cpu.draw(&mut scene.cpu, frame, target)?,
            #[cfg(target_os = "macos")]
            (Self::Metal(_), _) => return Err(MetalError::InvalidTarget.into()),
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            (Self::Wgpu(_), _) => return Err(WebGpuError::InvalidTarget.into()),
            #[cfg(any(target_os = "macos", feature = "wgpu"))]
            (Self::Cpu(_), _) => return Err(CpuError::InvalidTarget.into()),
        })
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), GraphicsError> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(metal) => metal.set_video(video, picture)?,
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Self::Wgpu(gpu) => gpu.backend.set_video(video, picture)?,
            Self::Cpu(cpu) => cpu.set_video(video, picture)?,
        }
        Ok(())
    }
    fn remove_video(&mut self, video: VideoId) {
        match self {
            #[cfg(target_os = "macos")]
            Self::Metal(metal) => metal.remove_video(video),
            #[cfg(all(
                any(target_os = "linux", windows, target_arch = "wasm32"),
                feature = "wgpu"
            ))]
            Self::Wgpu(gpu) => gpu.backend.remove_video(video),
            Self::Cpu(cpu) => cpu.remove_video(video),
        }
    }
}
