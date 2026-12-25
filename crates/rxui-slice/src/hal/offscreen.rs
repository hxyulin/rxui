//! A target without a window.
use super::{
    Hal, HalError, HalTarget,
    device::{Buffer, Texture, extent},
};
use wgpu_hal::{self as hal, CommandEncoder as _};
use wgpu_types::{self as wt, BufferUses, TextureUses};

/// A picture that the program can read.
#[derive(Debug)]
pub struct HalTexture {
    texture: Texture,
}
impl HalTexture {
    /// Creates a texture for frames.
    ///
    /// # Errors
    ///
    /// Fails if the size is not supported or if there is no memory.
    pub fn new(gpu: &mut Hal, size: [u32; 2]) -> Result<Self, HalError> {
        let texture = Texture::new(
            &gpu.gpu,
            wt::TextureFormat::Rgba8UnormSrgb,
            size,
            TextureUses::COLOR_TARGET | TextureUses::COPY_SRC,
        )?;
        // So that `read` finds a picture also without a frame.
        gpu.clear(&texture, TextureUses::COLOR_TARGET)?;
        Ok(Self { texture })
    }
    /// The target for a frame.
    pub fn target(&self) -> HalTarget<'_> {
        HalTarget {
            texture: &self.texture,
        }
    }
    /// Waits for all frames of the backend and returns red, green, blue and alpha of each
    /// pixel, premultiplied and as sRGB.
    ///
    /// # Errors
    ///
    /// Fails if there is no memory or if the device is lost.
    pub fn read(&self, gpu: &mut Hal) -> Result<Vec<u8>, HalError> {
        let [width, height] = self.texture.size;
        // Some devices want whole multiples of 256 bytes.
        let stride = (width * 4).next_multiple_of(256);
        let len = u64::from(stride) * u64::from(height);
        let usage = BufferUses::MAP_READ | BufferUses::COPY_DST;
        let buffer = Buffer::new(&gpu.gpu, len, usage)?;
        let mut recording = gpu.begin()?;
        let barrier = |from, to| super::texture_barrier(&self.texture, from, to);
        let region = hal::BufferTextureCopy {
            buffer_layout: wt::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: Some(height),
            },
            texture_base: super::texture_base([0, 0]),
            size: extent([width, height]).into(),
        };
        let written = hal::BufferBarrier {
            buffer: buffer.raw(),
            usage: hal::StateTransition {
                from: BufferUses::COPY_DST,
                to: BufferUses::MAP_READ,
            },
        };
        // SAFETY: The encoder records. A frame leaves its target as `COLOR_TARGET`, and so does
        // this. The buffer holds all rows.
        unsafe {
            let encoder = &mut recording.encoder;
            encoder.transition_textures(std::iter::once(barrier(
                TextureUses::COLOR_TARGET,
                TextureUses::COPY_SRC,
            )));
            encoder.copy_texture_to_buffer(
                self.texture.raw(),
                TextureUses::COPY_SRC,
                buffer.raw(),
                std::iter::once(region),
            );
            encoder.transition_textures(std::iter::once(barrier(
                TextureUses::COPY_SRC,
                TextureUses::COLOR_TARGET,
            )));
            encoder.transition_buffers(std::iter::once(written));
        }
        let frame = gpu.end(recording)?;
        gpu.gpu.wait_for(frame)?;
        let mut rows = vec![0; len as usize];
        // SAFETY: The frame that wrote all rows has ended.
        unsafe { buffer.read(&mut rows) };
        let row = width as usize * 4;
        let pixels = rows.chunks_exact(stride as usize).flat_map(|r| &r[..row]);
        Ok(pixels.copied().collect())
    }
}
