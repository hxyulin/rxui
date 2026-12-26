//! Pictures of video streams, in memory that the GPU reads without a copy.
use super::{Device, MetalError, Texture, buffer::SharedBuffer, linear_texture};
use crate::scene::Nv12;
use objc2_metal::{MTLDevice, MTLPixelFormat};
use std::{any::Any, fmt, sync::Arc};

#[derive(Debug)]
struct Picture {
    buffer: SharedBuffer,
    planes: [Texture; 2],
    /// The last frame that draws it, or zero.
    frame: u64,
}
/// What keeps the memory of a picture that somebody else owns.
pub(super) type Keep = Arc<dyn Any + Send + Sync>;
/// A picture that somebody else owns.
pub(super) struct Lent {
    pub size: [u32; 2],
    pub planes: [Texture; 2],
    pub keep: Keep,
}
impl fmt::Debug for Lent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Lent").field("size", &self.size).finish()
    }
}
/// One stream. A new picture goes into memory that no running frame reads.
#[derive(Debug)]
pub(super) struct Video {
    size: [u32; 2],
    pictures: Vec<Picture>,
    current: usize,
    /// In place of the current picture.
    lent: Option<Lent>,
}

/// One plane in the buffer of a picture.
#[derive(Clone, Copy)]
struct Plane {
    format: MTLPixelFormat,
    width: usize,
    height: usize,
    /// Bytes per row in the source and in the buffer.
    row: usize,
    stride: usize,
    offset: usize,
}
fn planes(device: &Device, [width, height]: [u32; 2]) -> [Plane; 2] {
    let (width, height) = (width as usize, height as usize);
    let plane = |format, width, height, row: usize, offset| {
        let alignment = device
            .minimumLinearTextureAlignmentForPixelFormat(format)
            .max(1);
        Plane {
            format,
            width,
            height,
            row,
            stride: row.next_multiple_of(alignment),
            offset,
        }
    };
    let luma = plane(MTLPixelFormat::R8Unorm, width, height, width, 0);
    // Offsets need the same alignment as rows, which is at most 256 bytes.
    let offset = (luma.stride * height).next_multiple_of(256);
    let chroma = (width / 2, height / 2);
    [
        luma,
        plane(MTLPixelFormat::RG8Unorm, chroma.0, chroma.1, width, offset),
    ]
}
impl Picture {
    fn new(device: &Device, size: [u32; 2]) -> Result<Self, MetalError> {
        let planes = planes(device, size);
        let [_, last] = planes;
        let buffer = SharedBuffer::new(device, last.offset + last.stride * last.height)?;
        // `check` limits the size to what every Mac supports.
        let texture = |plane: Plane| {
            let size = [plane.width, plane.height];
            linear_texture(&buffer, plane.format, size, plane.offset, plane.stride)
        };
        let planes = [texture(planes[0])?, texture(planes[1])?];
        Ok(Self {
            buffer,
            planes,
            frame: 0,
        })
    }
}
fn check(picture: &Nv12<'_>) -> Result<(), MetalError> {
    let [width, height] = picture.size;
    let valid = |side: u32| side > 0 && side.is_multiple_of(2) && side <= 16384;
    let bytes = width as usize * height as usize;
    if !valid(width)
        || !valid(height)
        || picture.luma.len() != bytes
        || picture.chroma.len() != bytes / 2
    {
        return Err(MetalError::InvalidPicture);
    }
    Ok(())
}
impl Video {
    pub fn new(device: &Device, picture: &Nv12<'_>) -> Result<Self, MetalError> {
        check(picture)?;
        let mut video = Self {
            size: picture.size,
            pictures: vec![Picture::new(device, picture.size)?],
            current: 0,
            lent: None,
        };
        video.set(device, picture, 0)?;
        Ok(video)
    }
    /// A stream with a picture of somebody else.
    #[cfg(feature = "native")]
    pub fn with(lent: Lent) -> Self {
        Self {
            size: lent.size,
            pictures: Vec::new(),
            current: 0,
            lent: Some(lent),
        }
    }
    /// Replaces the picture. All frames up to `finished` have ended.
    pub fn set(
        &mut self,
        device: &Device,
        picture: &Nv12<'_>,
        finished: u64,
    ) -> Result<(), MetalError> {
        check(picture)?;
        if picture.size != self.size {
            // Running frames keep the old textures alive.
            *self = Self::new(device, picture)?;
            return Ok(());
        }
        let free = self.pictures.iter().position(|p| p.frame <= finished);
        let index = match free {
            Some(index) => index,
            None => {
                self.pictures.push(Picture::new(device, self.size)?);
                self.pictures.len() - 1
            }
        };
        let planes = planes(device, self.size);
        // SAFETY: The last frame that reads this picture has ended, and the next one is
        // committed after this function.
        let bytes = unsafe { self.pictures[index].buffer.bytes_mut() };
        for (plane, source) in planes.into_iter().zip([picture.luma, picture.chroma]) {
            let target = &mut bytes[plane.offset..];
            if plane.row == plane.stride {
                target[..source.len()].copy_from_slice(source);
            } else {
                let rows = target.chunks_mut(plane.stride);
                for (to, from) in rows.zip(source.chunks_exact(plane.row)) {
                    to[..plane.row].copy_from_slice(from);
                }
            }
        }
        self.current = index;
        self.lent = None;
        Ok(())
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    /// The planes for a frame, which the GPU reads until that frame has ended. The frame has to
    /// keep the second value until then.
    pub fn planes(&mut self, frame: u64) -> (&[Texture; 2], Option<&Keep>) {
        if let Some(lent) = &self.lent {
            return (&lent.planes, Some(&lent.keep));
        }
        let picture = &mut self.pictures[self.current];
        picture.frame = frame;
        (&picture.planes, None)
    }
}
