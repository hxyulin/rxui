//! A glyph texture in memory that the CPU and the GPU share.
//!
//! The texture is a view of a buffer. A texture in GPU memory needs a blit encoder for its
//! uploads, and the first one makes the driver hold about 140 MB more on an M5 Max.
use super::{Device, MetalError, Texture, buffer::SharedBuffer, linear_texture};
use crate::scene::GlyphUpload;
use objc2_metal::{MTLDevice, MTLPixelFormat};

#[derive(Debug)]
pub(super) struct Glyphs {
    current: Atlas,
    spare: Vec<Atlas>,
    // Untouched bytes outside this box are zero even in a fresh buffer.
    used: Option<[usize; 4]>,
    frames_since_write: usize,
    size: u32,
    format: MTLPixelFormat,
}

#[derive(Debug)]
struct Atlas {
    last_read: u64,
    // Bounding box of missed uploads, with horizontal coordinates in bytes.
    dirty: Option<[usize; 4]>,
    buffer: SharedBuffer,
    texture: Texture,
    stride: usize,
}
impl Atlas {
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
        // `glyphs_are_valid` limits the size to what every Mac supports.
        let texture = linear_texture(&buffer, format, [side, side], 0, stride)?;
        Ok(Self {
            last_read: 0,
            dirty: None,
            buffer,
            texture,
            stride,
        })
    }
}
impl Glyphs {
    pub fn new(device: &Device, format: MTLPixelFormat, size: u32) -> Result<Self, MetalError> {
        Ok(Self {
            current: Atlas::new(device, format, size)?,
            spare: Vec::new(),
            used: None,
            frames_since_write: 0,
            size,
            format,
        })
    }
    pub fn texture(&self) -> &Texture {
        &self.current.texture
    }
    pub fn submitted(&mut self, frame: u64) {
        self.current.last_read = frame;
        if !self.spare.is_empty() {
            self.frames_since_write += 1;
            // Let the command buffers own any remaining in-flight references.
            if self.frames_since_write > super::BUFFERS {
                self.spare.clear();
            }
        }
    }

    fn rotate(&mut self, device: &Device, finished: u64) -> Result<(), MetalError> {
        let mut next = if let Some(at) = self.spare.iter().position(|a| a.last_read <= finished) {
            self.spare.swap_remove(at)
        } else {
            let mut new = Atlas::new(device, self.format, self.size)?;
            new.dirty = self.used;
            new
        };
        if let Some([left, top, right, bottom]) = next.dirty.take() {
            let src = self.current.buffer.bytes();
            // SAFETY: This atlas is new or its last reader has completed.
            let dst = unsafe { next.buffer.bytes_mut() };
            for y in top..bottom {
                let start = y * next.stride;
                let range = start + left..start + right;
                dst[range.clone()].copy_from_slice(&src[range]);
            }
        }
        let old = std::mem::replace(&mut self.current, next);
        // Commands retain their resources even when several windows exceed the pool.
        if self.spare.len() < super::BUFFERS - 1 {
            self.spare.push(old);
        }
        Ok(())
    }
    /// Writes a validated block after the last submission using this atlas has ended.
    pub fn write(
        &mut self,
        device: &Device,
        finished: u64,
        upload: &GlyphUpload,
    ) -> Result<(), MetalError> {
        if self.current.last_read > finished {
            self.rotate(device, finished)?;
        }
        let [x, y, width, height] = upload.rect.map(|v| v as usize);
        let row = upload.pixels.len() / height;
        let left = x * (row / width);
        self.frames_since_write = 0;
        let include = |bounds: Option<[usize; 4]>| {
            Some(match bounds {
                None => [left, y, left + row, y + height],
                Some([l, t, r, b]) => [l.min(left), t.min(y), r.max(left + row), b.max(y + height)],
            })
        };
        self.used = include(self.used);
        for atlas in &mut self.spare {
            atlas.dirty = include(atlas.dirty);
        }
        let stride = self.current.stride;
        let start = y * stride + left;
        // SAFETY: rotate replaces a busy atlas before any write. Submission needs exclusive access.
        let bytes = unsafe { self.current.buffer.bytes_mut() };
        for (to, from) in bytes[start..]
            .chunks_mut(stride)
            .zip(upload.pixels.chunks_exact(row))
        {
            to[..row].copy_from_slice(from);
        }
        Ok(())
    }
}

#[test]
#[ignore = "requires a native GPU"]
fn sparse_rotation_releases_spares_after_a_burst() {
    use crate::scene::GlyphTexture;
    let metal = super::Metal::new().unwrap();
    for (format, texture, texel) in [
        (MTLPixelFormat::R8Unorm, GlyphTexture::Mask, 1),
        (MTLPixelFormat::RGBA8Unorm_sRGB, GlyphTexture::Color, 4),
    ] {
        let mut glyphs = Glyphs::new(metal.device(), format, 4096).unwrap();
        let bytes = |glyphs: &Glyphs| {
            glyphs.current.buffer.len() + glyphs.spare.iter().map(|a| a.buffer.len()).sum::<usize>()
        };
        let single = bytes(&glyphs);
        let mut upload = GlyphUpload {
            texture,
            rect: [16, 32, 16, 16],
            pixels: vec![1; 256 * texel],
        };
        for frame in 1..=3 {
            glyphs.write(metal.device(), 0, &upload).unwrap();
            // A second upload before the draw uses the same buffer.
            glyphs.write(metal.device(), 0, &upload).unwrap();
            assert_eq!(bytes(&glyphs), frame as usize * single);
            glyphs.submitted(frame);
            upload.rect[0] += 16;
        }
        let start = 32 * glyphs.current.stride + 16 * texel;
        assert!(
            glyphs.current.buffer.bytes()[start..start + 48 * texel]
                .iter()
                .all(|v| *v == 1)
        );
        let peak = bytes(&glyphs);
        for frame in 4..=6 {
            glyphs.submitted(frame);
        }
        assert_eq!(bytes(&glyphs), single);
        println!("{texture:?} peak {peak}, idle {single} bytes");
    }
}
