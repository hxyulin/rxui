//! A glyph texture in memory that the CPU and the GPU share.
//!
//! The texture is a view of a buffer. A texture in GPU memory needs a blit encoder for its
//! uploads, and the first one makes the driver hold about 140 MB more on an M5 Max.
use super::{Device, MetalError, Texture, buffer::SharedBuffer, linear_texture};
use crate::scene::GlyphUpload;
use objc2_metal::{MTLDevice, MTLPixelFormat};

#[derive(Debug)]
pub(super) struct Glyphs {
    buffer: SharedBuffer,
    texture: Texture,
    format: MTLPixelFormat,
    size: u32,
    stride: usize,
}
impl Glyphs {
    pub fn new(device: &Device, format: MTLPixelFormat, size: u32) -> Result<Self, MetalError> {
        let texel = match format {
            MTLPixelFormat::R8Unorm => 1,
            _ => 4,
        };
        let side = size as usize;
        let alignment = device
            .minimumLinearTextureAlignmentForPixelFormat(format)
            .max(1);
        let stride = (side * texel).next_multiple_of(alignment);
        let buffer = SharedBuffer::new(device, stride * side)?;
        // `check_glyphs` limits the size to what every Mac supports.
        let texture = linear_texture(&buffer, format, [side, side], 0, stride)?;
        Ok(Self {
            buffer,
            texture,
            format,
            size,
            stride,
        })
    }
    pub fn texture(&self) -> &Texture {
        &self.texture
    }
    /// Writes a block that `check_glyphs` accepted. Frames may be running.
    pub fn write(&mut self, device: &Device, upload: &GlyphUpload) -> Result<(), MetalError> {
        let [x, y, width, height] = upload.rect.map(|v| v as usize);
        if width == 0 || height == 0 {
            return Ok(());
        }
        let row = upload.pixels.len() / height;
        let start = y * self.stride + x * (row / width);
        let rows = || upload.pixels.chunks_exact(row);
        // New glyphs go where the texture was empty. If they replace others, because the engine
        // emptied its textures, running frames keep the old texture. A glyph that only fills
        // empty texels of an old one is not noticed, and can show in it for one frame.
        let replaces = (self.buffer.bytes()[start..].chunks(self.stride))
            .zip(rows())
            .any(|(old, new)| {
                old.iter()
                    .zip(new)
                    .any(|(old, new)| old != new && *old != 0)
            });
        if replaces {
            let mut new = Self::new(device, self.format, self.size)?;
            // SAFETY: No command buffer has seen the new buffer.
            unsafe { new.buffer.bytes_mut() }.copy_from_slice(self.buffer.bytes());
            *self = new;
        }
        // SAFETY: Only bytes that change are written. They are zero, so they lie outside of the
        // glyphs of running frames, or the buffer is new. The next frame is committed after this function.
        let bytes = unsafe { self.buffer.bytes_mut() };
        for (to, from) in bytes[start..].chunks_mut(self.stride).zip(rows()) {
            for (to, from) in to.iter_mut().zip(from) {
                if to != from {
                    *to = *from;
                }
            }
        }
        Ok(())
    }
}
