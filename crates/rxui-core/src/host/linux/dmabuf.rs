//! Pictures from VA-API, V4L2, or any other owner of a dmabuf.
use super::display::Display;
#[cfg(feature = "wgpu")]
use super::gpu_import::{GpuBuffer, GpuImporter};
use crate::host::hardware::{Image, VideoError};
use std::{
    os::fd::BorrowedFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::{
    Proxy as _,
    protocol::{wl_buffer::WlBuffer, wl_surface::WlSurface},
};

/// What [`VideoWriter::import`](crate::video::VideoWriter::import) takes.
pub type HardwarePicture<'a> = &'a Dmabuf<'a>;

/// How the pixels of a dmabuf lie in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DmabufFormat {
    /// Four letters as in `drm_fourcc.h`, the first one in the lowest byte.
    pub format: u32,
    /// The modifier as in `drm_fourcc.h`. Zero means rows without tiles.
    pub modifier: u64,
}
impl DmabufFormat {
    /// A plane of brightness and one of colors with 8 bits, [`Self::format`] of most videos.
    pub const NV12: u32 = u32::from_le_bytes(*b"NV12");
    /// As [`Self::NV12`], with 10 bits in the upper part of 16. No part of RXUI is tested with it.
    pub const P010: u32 = u32::from_le_bytes(*b"P010");

    /// Planes that a decoder gives, without those that a modifier can add.
    fn planes(self) -> usize {
        match self.format {
            Self::NV12 | Self::P010 => 2,
            _ => 1,
        }
    }
}
/// One plane of a dmabuf.
#[derive(Clone, Copy, Debug)]
pub struct DmabufPlane<'a> {
    /// The memory. Planes can share it. It can be closed after the import.
    pub file: BorrowedFd<'a>,
    /// Bytes before the plane.
    pub offset: u32,
    /// Bytes from one row to the next, or what the modifier says instead.
    pub stride: u32,
}
/// How brightness and color differences become red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Matrix {
    /// Old and small videos.
    Bt601,
    /// Most videos from 720 rows on.
    Bt709,
    /// Videos with more colors.
    Bt2020,
}
/// What the numbers of a picture mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// How brightness and color differences become red, green and blue.
    pub matrix: Matrix,
    /// The values use all 256 steps. Most videos do not.
    pub is_full_range: bool,
}
impl Colors {
    /// What [`Picture`](crate::video::Picture) has.
    pub const BT709: Self = Self::limited(Matrix::Bt709);
    /// What compositors take if nobody tells them more.
    pub const BT601: Self = Self::limited(Matrix::Bt601);

    const fn limited(matrix: Matrix) -> Self {
        Self {
            matrix,
            is_full_range: false,
        }
    }
}
/// A picture in memory that the kernel shares between programs and devices.
///
/// The memory has to hold what this says. The kernel keeps readers inside of it, but a wrong offset
/// or stride shows other content of the same memory.
///
/// Compositors wait for the fences that the kernel keeps with the memory. RXUI does so for a GPU
/// backend, on the thread that calls [`VideoWriter::show`](crate::video::VideoWriter::show). A driver
/// without such fences, as that of NVIDIA, needs a picture that is finished before that call.
///
/// With a GPU backend, the memory has to be of the GPU that draws. A dmabuf does not tell its GPU.
/// A driver may accept memory of another one and lose the device when it draws.
#[derive(Clone, Copy, Debug)]
pub struct Dmabuf<'a> {
    /// Width and height in pixels, both even. This can be less than what the memory has room for.
    pub size: [u32; 2],
    /// The layout of all planes.
    pub format: DmabufFormat,
    /// The planes, at most four.
    pub planes: &'a [DmabufPlane<'a>],
    /// The meaning of the values. With `None`, the picture is shown also if the system assumes
    /// other colors. Strong colors can then be wrong by up to a tenth.
    pub colors: Option<Colors>,
}
impl Dmabuf<'_> {
    pub(super) fn check(&self) -> Result<(), VideoError> {
        const LIMIT: u32 = 16384;
        let is_valid = |side: u32| side > 0 && side.is_multiple_of(2) && side <= LIMIT;
        let planes = self.format.planes()..=4;
        match self.size.into_iter().all(is_valid) && planes.contains(&self.planes.len()) {
            true => Ok(()),
            false => Err(VideoError::Invalid),
        }
    }
}

/// Where pictures go.
#[derive(Clone, Debug)]
pub(in crate::host) enum Importer {
    /// To the compositor, for a surface below the content.
    Wayland(Arc<Display>),
    /// Into the content, which wgpu draws.
    #[cfg(feature = "wgpu")]
    Gpu(GpuImporter),
}
impl Importer {
    /// Can wait for the compositor.
    pub fn import(&self, source: HardwarePicture<'_>) -> Result<Buffer, VideoError> {
        source.check()?;
        if !self.formats().contains(&source.format) {
            return Err(match self.formats() {
                [] => VideoError::NoPlace,
                _ => VideoError::Format,
            });
        }
        match self {
            Self::Wayland(display) => {
                if source.colors.is_some_and(|colors| !display.takes(colors)) {
                    return Err(VideoError::Colors);
                }
                let buffer = display.import(source).ok_or(VideoError::Memory)?;
                let is_busy = buffer.data::<Arc<AtomicBool>>();
                Ok(Buffer::Wayland(LayerBuffer {
                    is_busy: is_busy.expect("each buffer has one").clone(),
                    display: display.clone(),
                    buffer,
                    size: source.size,
                    colors: source.colors,
                }))
            }
            #[cfg(feature = "wgpu")]
            Self::Gpu(gpu) => gpu.import(source).map(Buffer::Gpu),
        }
    }
    pub fn formats(&self) -> &[DmabufFormat] {
        match self {
            Self::Wayland(display) => &display.formats,
            #[cfg(feature = "wgpu")]
            Self::Gpu(gpu) => gpu.formats(),
        }
    }
}

/// A buffer that the compositor knows.
#[derive(Debug)]
pub(in crate::host) struct LayerBuffer {
    display: Arc<Display>,
    buffer: WlBuffer,
    size: [u32; 2],
    colors: Option<Colors>,
    is_busy: Arc<AtomicBool>,
}
impl Drop for LayerBuffer {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}
/// A picture of somebody else. RXUI only reads it.
#[derive(Debug)]
pub(in crate::host) enum Buffer {
    Wayland(LayerBuffer),
    #[cfg(feature = "wgpu")]
    Gpu(GpuBuffer),
}
impl Buffer {
    pub fn size(&self) -> [u32; 2] {
        match self {
            Self::Wayland(layer) => layer.size,
            #[cfg(feature = "wgpu")]
            Self::Gpu(gpu) => gpu.size(),
        }
    }
    /// Waits until the decoder has finished, if nobody else does that. The decoder has to have
    /// started.
    pub fn wait_until_written(&self) -> Result<(), VideoError> {
        match self {
            Self::Wayland(_) => Ok(()),
            #[cfg(feature = "wgpu")]
            Self::Gpu(gpu) => gpu.wait_until_written(),
        }
    }
    /// Whether the compositor may still read the memory.
    pub fn is_in_use(&self) -> bool {
        match self {
            Self::Wayland(layer) => {
                if layer.is_busy.load(Ordering::Acquire) {
                    drop(layer.display.dispatch());
                }
                layer.is_busy.load(Ordering::Acquire)
            }
            #[cfg(feature = "wgpu")]
            Self::Gpu(_) => false,
        }
    }
}
impl Image {
    /// Makes this the next content of a surface.
    pub(super) fn attach(&self, surface: &WlSurface) {
        match self {
            Self::Copy(copy) => copy.attach(surface),
            Self::Lent(lent) => match &*lent.buffer.0 {
                Buffer::Wayland(layer) => {
                    layer.is_busy.store(true, Ordering::Release);
                    surface.attach(Some(&layer.buffer), 0, 0);
                }
                #[cfg(feature = "wgpu")]
                Buffer::Gpu(_) => unreachable!("only the content shows such a buffer"),
            },
        }
    }
    /// What the compositor has to know about the values.
    pub(super) fn colors(&self) -> Option<Colors> {
        match self {
            Self::Copy(copy) => copy.colors(),
            Self::Lent(lent) => match &*lent.buffer.0 {
                Buffer::Wayland(layer) => layer.colors,
                #[cfg(feature = "wgpu")]
                Buffer::Gpu(_) => None,
            },
        }
    }
}
