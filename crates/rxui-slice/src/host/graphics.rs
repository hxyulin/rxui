//! The backend of a host: Metal or the CPU.
use crate::{
    cpu::{Cpu, CpuError, CpuScene, CpuTarget},
    metal::{Metal, MetalError, MetalScene, MetalTarget},
    scene::{Backend, Counts, Frame, GlyphUpload, Nv12, VideoId},
};
use std::fmt;

/// What draws the windows of a host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Graphics {
    /// The GPU.
    Metal,
    /// The CPU, which needs much less memory. Nothing in the process uses Metal then.
    Cpu,
}

/// Why a backend could not draw.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum GraphicsError {
    /// From [`Graphics::Metal`].
    Metal(MetalError),
    /// From [`Graphics::Cpu`].
    Cpu(CpuError),
}
impl fmt::Display for GraphicsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Metal(error) => error.fmt(f),
            Self::Cpu(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for GraphicsError {}
impl From<MetalError> for GraphicsError {
    fn from(error: MetalError) -> Self {
        Self::Metal(error)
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
    /// For [`Graphics::Metal`].
    Metal(MetalTarget<'a>),
    /// For [`Graphics::Cpu`].
    Cpu(CpuTarget<'a>),
}
impl<'a> From<MetalTarget<'a>> for Target<'a> {
    fn from(target: MetalTarget<'a>) -> Self {
        Self::Metal(target)
    }
}
impl<'a> From<CpuTarget<'a>> for Target<'a> {
    fn from(target: CpuTarget<'a>) -> Self {
        Self::Cpu(target)
    }
}

#[derive(Debug)]
pub(super) enum AnyBackend {
    Metal(Box<Metal>),
    Cpu(Box<Cpu>),
}
/// One of the two stays empty.
#[derive(Debug, Default)]
pub(super) struct AnyScene {
    metal: MetalScene,
    cpu: CpuScene,
}
impl AnyScene {
    /// Whether the last frame changed no pixel. Only the CPU backend knows this.
    pub fn is_unchanged(&self) -> bool {
        self.cpu.damage().is_empty()
    }
}
impl AnyBackend {
    pub fn new(graphics: Graphics) -> Result<Self, GraphicsError> {
        Ok(match graphics {
            Graphics::Metal => Self::Metal(Box::new(Metal::new()?)),
            Graphics::Cpu => Self::Cpu(Box::default()),
        })
    }
    pub fn graphics(&self) -> Graphics {
        match self {
            Self::Metal(_) => Graphics::Metal,
            Self::Cpu(_) => Graphics::Cpu,
        }
    }
}
impl Backend for AnyBackend {
    type Scene = AnyScene;
    type Target<'a> = Target<'a>;
    type Error = GraphicsError;

    fn ready(&mut self, scene: &mut AnyScene) -> bool {
        match self {
            Self::Metal(metal) => metal.ready(&mut scene.metal),
            Self::Cpu(cpu) => cpu.ready(&mut scene.cpu),
        }
    }
    fn set_glyphs(&mut self, size: u32, glyphs: &[GlyphUpload]) -> Result<(), GraphicsError> {
        match self {
            Self::Metal(metal) => metal.set_glyphs(size, glyphs)?,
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
            (Self::Metal(metal), Target::Metal(target)) => {
                metal.draw(&mut scene.metal, frame, target)?
            }
            (Self::Cpu(cpu), Target::Cpu(target)) => cpu.draw(&mut scene.cpu, frame, target)?,
            (Self::Metal(_), Target::Cpu(_)) => return Err(MetalError::InvalidTarget.into()),
            (Self::Cpu(_), Target::Metal(_)) => return Err(CpuError::InvalidTarget.into()),
        })
    }
    fn set_video(&mut self, video: VideoId, picture: &Nv12<'_>) -> Result<(), GraphicsError> {
        match self {
            Self::Metal(metal) => metal.set_video(video, picture)?,
            Self::Cpu(cpu) => cpu.set_video(video, picture)?,
        }
        Ok(())
    }
}
