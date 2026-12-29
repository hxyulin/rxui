//! A target without a window.
use super::{Metal, MetalError, MetalTarget, TEXTURE_LIMIT, Texture};
use objc2_metal::{
    MTLDevice, MTLOrigin, MTLPixelFormat, MTLRegion, MTLSize, MTLStorageMode, MTLTexture,
    MTLTextureDescriptor, MTLTextureUsage,
};
use std::ptr::NonNull;

/// A picture in memory that the program can read.
#[derive(Debug)]
pub struct OffscreenTexture {
    texture: Texture,
    size: [usize; 2],
}
impl OffscreenTexture {
    /// Creates a texture of up to 16384 pixels per side.
    ///
    /// # Errors
    ///
    /// Fails if the size is not supported or if there is no memory.
    pub fn new(metal: &Metal, size: [u32; 2]) -> Result<Self, MetalError> {
        if size.iter().any(|&side| side == 0 || side > TEXTURE_LIMIT) {
            return Err(MetalError::InvalidTarget);
        }
        let size = size.map(|v| v as usize);
        // SAFETY: Every Mac supports this size, which was compared above.
        let descriptor = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                MTLPixelFormat::RGBA8Unorm_sRGB,
                size[0],
                size[1],
                false,
            )
        };
        descriptor.setStorageMode(MTLStorageMode::Shared);
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        let texture = metal
            .device()
            .newTextureWithDescriptor(&descriptor)
            .ok_or(MetalError::OutOfMemory)?;
        Ok(Self { texture, size })
    }
    /// The target for a frame.
    pub fn target(&self) -> MetalTarget<'_> {
        MetalTarget {
            texture: &self.texture,
            present: None,
        }
    }
    /// Waits for all frames of the backend and returns red, green, blue and alpha of each
    /// pixel, premultiplied and as sRGB.
    pub fn read(&self, metal: &mut Metal) -> Vec<u8> {
        metal.wait();
        let [width, height] = self.size;
        let mut pixels = vec![0u8; width * height * 4];
        // SAFETY: The slice has exactly the rows of the texture, which is in shared memory. No
        // frame draws to it any more.
        unsafe {
            self.texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                NonNull::from(pixels.as_mut_slice()).cast(),
                width * 4,
                MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size: MTLSize {
                        width,
                        height,
                        depth: 1,
                    },
                },
                0,
            );
        }
        pixels
    }
}
