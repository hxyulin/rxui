//! Textures of images.
use super::{Device, MetalError, Texture};
use crate::image::Image;
use objc2_metal::{
    MTLDevice, MTLOrigin, MTLPixelFormat, MTLRegion, MTLSize, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};
use std::ptr::NonNull;

/// The largest texture that every Mac supports.
pub(super) const LIMIT: u32 = 16384;

/// Retain an immutable snapshot made by wgpu on the same Metal device.
#[cfg(feature = "wgpu")]
pub(super) fn shared(device: &Device, image: &Image) -> Option<Texture> {
    use objc2::Message;
    use objc2_metal::MTLResource;
    let (_, texture) = image.texture()?;
    // SAFETY: RXUI owns the only handle to this snapshot. Its copy completed
    // before publication. Both queues only read it from then on. Metal retains
    // the texture for each command buffer and we never destroy the raw resource.
    let guard = unsafe { texture.as_hal::<wgpu::hal::api::Metal>() }?;
    let raw = guard.raw_handle();
    std::ptr::eq(&*raw.device(), device).then(|| raw.retain())
}

/// Makes a texture of some levels of an image, of which none is larger than [`LIMIT`]. The CPU
/// writes the pixels. A blit encoder would make the driver hold much more memory, see `glyphs`.
pub(super) fn texture(
    device: &Device,
    image: &Image,
    first: u32,
    count: u32,
) -> Result<Texture, MetalError> {
    let ([width, height], _) = image.level(first);
    if width.max(height) > LIMIT {
        return Err(MetalError::InvalidFrame);
    }
    // SAFETY: Every Mac supports this size, which was compared above.
    let descriptor = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RGBA8Unorm_sRGB,
            width as usize,
            height as usize,
            false,
        )
    };
    // SAFETY: An image has at most as many levels as a texture of its size.
    unsafe { descriptor.setMipmapLevelCount(count as usize) };
    descriptor.setUsage(MTLTextureUsage::ShaderRead);
    let texture = device
        .newTextureWithDescriptor(&descriptor)
        .ok_or(MetalError::OutOfMemory)?;
    for at in 0..count {
        let ([width, height], pixels) = image.level(first + at);
        let [width, height] = [width, height].map(|v| v as usize);
        assert_eq!(pixels.len(), width * height * 4);
        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize {
                width,
                height,
                depth: 1,
            },
        };
        // SAFETY: The slice has exactly the rows of this level, and Metal copies them before it
        // returns. No frame has seen the texture.
        unsafe {
            texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                region,
                at as usize,
                NonNull::from(pixels).cast(),
                width * 4,
            );
        }
    }
    Ok(texture)
}
