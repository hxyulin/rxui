//! An immutable texture, even if the application reuses its render target.
use super::{Data, Image, ImageError, NEXT, Pixels};
use std::sync::{Arc, OnceLock, atomic::Ordering};
use wgpu::{Device, Queue, Texture, TextureFormat, TextureUsages};

pub(super) struct Snapshot {
    device: Device,
    queue: Queue,
    texture: Texture,
    bytes: OnceLock<Vec<u8>>,
}

impl Image {
    /// Copies the first level of a desktop wgpu render target into a new image.
    /// Submit the application's drawing first. The texture must have `COPY_SRC`,
    /// a single 2D layer, one sample and the format `Rgba8UnormSrgb` or
    /// `Bgra8UnormSrgb`. Use opaque pixels or premultiply alpha in linear light.
    ///
    /// This waits for the copy. For live content do it on a worker. The original
    /// target may be reused afterwards. Show the image with [`crate::Ui::image`]
    /// or [`crate::Canvas::image`]. This never selects a window renderer.
    ///
    /// Native Metal on the same device and wgpu on the supplied device sample the
    /// copy directly at full resolution. CPU drawing, another device, cropping or
    /// generating smaller levels reads pixels back once. Call [`Self::prepare`] on
    /// a worker before display if you need those levels. If device loss prevents
    /// a later readback, the fallback logs the error and shows a transparent image.
    ///
    /// # Errors
    ///
    /// Returns [`ImageError::Gpu`] for an unsupported description or a failed wait.
    ///
    /// # Panics
    ///
    /// As with wgpu submissions, use a live texture, device and queue from the
    /// same device. Violating wgpu validation rules may panic.
    pub fn from_wgpu(device: &Device, queue: &Queue, source: &Texture) -> Result<Self, ImageError> {
        let size = source.size();
        let format = source.format();
        if !matches!(
            format,
            TextureFormat::Rgba8UnormSrgb | TextureFormat::Bgra8UnormSrgb
        ) || source.dimension() != wgpu::TextureDimension::D2
            || size.depth_or_array_layers != 1
            || source.sample_count() != 1
            || !source.usage().contains(TextureUsages::COPY_SRC)
        {
            return Err(ImageError::Gpu(
                "expected a single-sample 2D RGBA or BGRA sRGB texture with COPY_SRC".into(),
            ));
        }
        let bytes = u64::from(stride(size.width)) * u64::from(size.height);
        if bytes > device.limits().max_buffer_size || bytes > isize::MAX as u64 {
            return Err(ImageError::Gpu(
                "image exceeds the device readback limit".into(),
            ));
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("RXUI image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(source.as_image_copy(), texture.as_image_copy(), size);
        let copied = queue
            .submit([encoder.finish()])
            .ok_or_else(|| ImageError::Gpu("submission failed".into()))?;
        // The native Metal queue is independent. Publish only a completed texture.
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(copied),
                timeout: None,
            })
            .map_err(|error| ImageError::Gpu(error.to_string()))?;
        let snapshot = Snapshot {
            device: device.clone(),
            queue: queue.clone(),
            texture,
            bytes: OnceLock::new(),
        };
        Ok(Self(Arc::new(Data {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            size: [size.width, size.height],
            pixels: Pixels::Gpu(Box::new(snapshot)),
            is_opaque: false,
            smaller: OnceLock::new(),
        })))
    }

    pub(crate) fn texture(&self) -> Option<(&Device, &Texture)> {
        match &self.0.pixels {
            Pixels::Gpu(snapshot) => Some((&snapshot.device, &snapshot.texture)),
            Pixels::Memory(_) => None,
        }
    }
}

fn stride(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

impl Snapshot {
    pub(super) fn pixels(&self) -> &[u8] {
        self.bytes.get_or_init(|| {
            self.read().unwrap_or_else(|error| {
                log::error!("cannot read the image from the GPU: {error}");
                vec![0; self.texture.width() as usize * self.texture.height() as usize * 4]
            })
        })
    }

    fn read(&self) -> Result<Vec<u8>, String> {
        let texture = &self.texture;
        let pitch = stride(texture.width());
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("RXUI image readback"),
            size: u64::from(pitch) * u64::from(texture.height()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        let copied = self
            .queue
            .submit([encoder.finish()])
            .ok_or("submission failed")?;
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(copied),
                timeout: None,
            })
            .map_err(|error| error.to_string())?;
        let mapped = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|error| error.to_string())?;
        let width = texture.width() as usize * 4;
        let mut bytes = Vec::with_capacity(width * texture.height() as usize);
        for row in mapped.chunks_exact(pitch as usize) {
            bytes.extend_from_slice(&row[..width]);
        }
        if texture.format() == TextureFormat::Bgra8UnormSrgb {
            for pixel in bytes.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        Ok(bytes)
    }
}
