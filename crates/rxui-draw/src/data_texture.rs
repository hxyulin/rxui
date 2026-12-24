//! Arrays that shaders read, in a texture where they cannot read storage buffers.
//!
//! WebGL2 and OpenGL ES 3.0 have no storage buffers. There an array fills the texels of a
//! texture row by row, and the shader loads single texels.

use crate::GraphicsContext;

/// Texels per row. Every device supports this size.
const WIDTH: u32 = 2048;

/// Where an array is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DataStorage {
    Buffer(wgpu::Buffer),
    Texture(wgpu::Texture),
}
impl DataStorage {
    /// Largest array of `format` texels in bytes.
    pub(crate) fn max_texture_bytes(limits: &wgpu::Limits, format: wgpu::TextureFormat) -> u64 {
        row_bytes(limits, format) * u64::from(limits.max_texture_dimension_2d)
    }
    /// A texture that holds at least `bytes`, which must not exceed
    /// [`Self::max_texture_bytes`].
    pub(crate) fn texture(
        graphics: &GraphicsContext,
        label: &'static str,
        format: wgpu::TextureFormat,
        bytes: u64,
    ) -> wgpu::Texture {
        let limits = graphics.device().limits();
        let row = row_bytes(&limits, format);
        graphics.device().create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                // A short array needs no full row.
                width: bytes.min(row).div_ceil(texel_bytes(format)).max(1) as u32,
                height: bytes.div_ceil(row).max(1) as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    }
    pub(crate) fn size(&self) -> u64 {
        match self {
            Self::Buffer(buffer) => buffer.size(),
            Self::Texture(texture) => {
                let texels = u64::from(texture.width()) * u64::from(texture.height());
                texels * texel_bytes(texture.format())
            }
        }
    }
    pub(crate) fn as_buffer(&self) -> Option<&wgpu::Buffer> {
        match self {
            Self::Buffer(buffer) => Some(buffer),
            Self::Texture(_) => None,
        }
    }
    /// Queues a write of whole elements at a byte offset.
    pub(crate) fn write(&self, queue: &wgpu::Queue, offset: u64, bytes: &[u8]) {
        match self {
            Self::Buffer(buffer) => queue.write_buffer(buffer, offset, bytes),
            Self::Texture(texture) => write_texels(queue, texture, offset, bytes),
        }
    }
    /// The first `size` bytes of a buffer, or a whole texture through `view`.
    pub(crate) fn binding<'a>(
        &'a self,
        view: &'a mut Option<wgpu::TextureView>,
        size: u64,
    ) -> wgpu::BindingResource<'a> {
        match self {
            Self::Buffer(buffer) => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer,
                offset: 0,
                size: std::num::NonZero::new(size),
            }),
            Self::Texture(texture) => wgpu::BindingResource::TextureView(
                view.insert(texture.create_view(&Default::default())),
            ),
        }
    }
}

fn texel_bytes(format: wgpu::TextureFormat) -> u64 {
    u64::from(format.block_copy_size(None).expect("a plain color format"))
}
fn row_bytes(limits: &wgpu::Limits, format: wgpu::TextureFormat) -> u64 {
    u64::from(limits.max_texture_dimension_2d.min(WIDTH)) * texel_bytes(format)
}

/// The rest of the first row, whole rows, and the start of the last row, as
/// `[x, y, width, height]`. Writes that fit in one row or start at one need fewer.
fn regions(width: u32, start: u32, count: u32) -> impl Iterator<Item = [u32; 4]> {
    let (mut at, end) = (start, start + count);
    std::iter::from_fn(move || {
        if at == end {
            return None;
        }
        let (x, y) = (at % width, at / width);
        let rows = (end - at) / width;
        let region = if x > 0 || rows == 0 {
            [x, y, (width - x).min(end - at), 1]
        } else {
            [0, y, width, rows]
        };
        at += region[2] * region[3];
        Some(region)
    })
}

fn write_texels(queue: &wgpu::Queue, texture: &wgpu::Texture, offset: u64, bytes: &[u8]) {
    let texel = texel_bytes(texture.format());
    debug_assert!(offset.is_multiple_of(texel) && (bytes.len() as u64).is_multiple_of(texel));
    let mut rest = bytes;
    let (start, count) = (offset / texel, bytes.len() as u64 / texel);
    for [x, y, width, height] in regions(texture.width(), start as u32, count as u32) {
        let row = width * texel as u32;
        let (region, after) = rest.split_at(row as usize * height as usize);
        rest = after;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            region,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }
}

/// How a shader reads an array: elements of `min_size` bytes in a storage buffer, or a
/// texture with this sample type.
pub(crate) fn binding_type(
    graphics: &GraphicsContext,
    min_size: u64,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindingType {
    if graphics.data_textures() {
        wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        }
    } else {
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(min_size),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_cover_a_range_once_in_order() {
        for width in [1, 3, 8] {
            for start in 0..20 {
                for count in 0..30 {
                    let texels: Vec<_> = regions(width, start, count)
                        .flat_map(|[x, y, w, h]| {
                            assert!(x + w <= width);
                            (y..y + h).flat_map(move |y| (x..x + w).map(move |x| y * width + x))
                        })
                        .collect();
                    assert_eq!(texels, (start..start + count).collect::<Vec<_>>());
                    assert!(regions(width, start, count).count() <= 3);
                }
            }
        }
    }
}
