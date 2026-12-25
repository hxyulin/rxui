//! Memory of a decoder as textures of wgpu, one for each plane.
//!
//! wgpu 31 makes a texture from a dmabuf with one plane, on Vulkan. Two of them are what the shader
//! for videos reads anyway. It does not tell which modifiers a GPU reads, and Vulkan does not allow
//! to try one, so this asks Vulkan.
#![allow(unsafe_code)]
use super::dmabuf::{Colors, Dmabuf, DmabufFormat};
use crate::host::hardware::VideoError;
use ash::vk;
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    os::fd::OwnedFd,
    sync::{Arc, Mutex},
};
use wgpu::hal::api::Vulkan;

/// Brightness and color differences.
const PLANES: [(vk::Format, wgpu::TextureFormat); 2] = [
    (vk::Format::R8_UNORM, wgpu::TextureFormat::R8Unorm),
    (vk::Format::R8G8_UNORM, wgpu::TextureFormat::Rg8Unorm),
];

/// The modifiers with which the GPU can read both planes.
fn formats(adapter: &wgpu::Adapter) -> Vec<DmabufFormat> {
    // SAFETY: Nothing destroys the adapter through this.
    let Some(adapter) = (unsafe { adapter.as_hal::<Vulkan>() }) else {
        return Vec::new();
    };
    let instance = adapter.shared_instance().raw_instance();
    let modifiers = PLANES.map(|(format, _)| {
        let read = |found: &mut [vk::DrmFormatModifierPropertiesEXT]| {
            let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
            if !found.is_empty() {
                list = list.drm_format_modifier_properties(found);
            }
            let mut all = vk::FormatProperties2::default().push_next(&mut list);
            // SAFETY: The device belongs to the instance. The list has a pointer to as many
            // entries as it says, or none, and then Vulkan only counts.
            unsafe {
                instance.get_physical_device_format_properties2(
                    adapter.raw_physical_device(),
                    format,
                    &mut all,
                );
            }
            list.drm_format_modifier_count as usize
        };
        let mut found = vec![Default::default(); read(&mut [])];
        let count = read(&mut found);
        found.truncate(count);
        let needed = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
        found.retain(|m| {
            // More planes would have data about compression, which a decoder does not write.
            m.drm_format_modifier_plane_count == 1
                && m.drm_format_modifier_tiling_features.contains(needed)
        });
        found
    });
    let [luma, chroma] = modifiers.map(|all| all.into_iter().map(|m| m.drm_format_modifier));
    let chroma: Vec<_> = chroma.collect();
    luma.filter(|modifier| chroma.contains(modifier))
        .map(|modifier| DmabufFormat {
            format: DmabufFormat::NV12,
            modifier,
        })
        .collect()
}

/// Makes textures of a device, which can be replaced after an error.
#[derive(Clone, Debug)]
pub(in crate::host) struct GpuImporter {
    device: Arc<Mutex<wgpu::Device>>,
    formats: Arc<[DmabufFormat]>,
}
impl GpuImporter {
    pub fn new(adapter: &wgpu::Adapter, device: &wgpu::Device) -> Self {
        let needed = [
            ash::ext::external_memory_dma_buf::NAME,
            ash::ext::image_drm_format_modifier::NAME,
        ];
        // SAFETY: Nothing destroys the device through this.
        let can_import = unsafe { device.as_hal::<Vulkan>() }.is_some_and(|device| {
            let enabled = device.enabled_device_extensions();
            needed.iter().all(|name| enabled.contains(name))
        });
        let mut formats = if can_import {
            formats(adapter)
        } else {
            Vec::new()
        };
        // Memory in rows can come from any card. The driver of NVIDIA takes that of another card
        // without an error, and then reads only zeros, which is a green picture. It never writes
        // videos in rows itself.
        if adapter.get_info().driver == "NVIDIA" {
            formats.retain(|format| format.modifier != 0);
        }
        Self {
            device: Arc::new(Mutex::new(device.clone())),
            formats: formats.into(),
        }
    }
    /// Uses another device of the same GPU from now on.
    pub fn set_device(&self, device: &wgpu::Device) {
        *self.device.lock().expect("lock poisoned") = device.clone();
    }
    pub fn formats(&self) -> &[DmabufFormat] {
        &self.formats
    }
    /// Makes textures for a source whose format is one of [`Self::formats`].
    pub fn import(&self, source: &Dmabuf<'_>) -> Result<GpuBuffer, VideoError> {
        // The shader knows only this.
        if source.colors.is_some_and(|colors| colors != Colors::BT709) {
            return Err(VideoError::Colors);
        }
        let [luma, chroma] = source.planes else {
            return Err(VideoError::Invalid);
        };
        let keep = |plane: &super::dmabuf::DmabufPlane<'_>| {
            let file = plane.file.try_clone_to_owned().ok()?;
            Some(Plane {
                file,
                offset: plane.offset,
                stride: plane.stride,
            })
        };
        let (Some(luma), Some(chroma)) = (keep(luma), keep(chroma)) else {
            return Err(VideoError::Memory);
        };
        let layout = Layout {
            size: source.size,
            modifier: source.format.modifier,
            planes: [luma, chroma],
        };
        let device = self.device.lock().expect("lock poisoned").clone();
        let textures = layout.textures(&device).ok_or(VideoError::Memory)?;
        Ok(GpuBuffer {
            layout,
            textures: Mutex::new((device, textures)),
        })
    }
}

#[derive(Debug)]
struct Plane {
    file: OwnedFd,
    offset: u32,
    stride: u32,
}
#[derive(Debug)]
struct Layout {
    size: [u32; 2],
    modifier: u64,
    planes: [Plane; 2],
}
impl Layout {
    fn textures(&self, device: &wgpu::Device) -> Option<[wgpu::Texture; 2]> {
        let texture = |index: usize| {
            let (plane, format) = (&self.planes[index], PLANES[index].1);
            let [width, height] = self.size.map(|v| v >> index);
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let native = wgpu::hal::TextureDescriptor {
                label: Some("RXUI video"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUses::RESOURCE,
                memory_flags: wgpu::hal::MemoryFlags::empty(),
                view_formats: Vec::new(),
                texture_binding_view_dimension: None,
            };
            let descriptor = wgpu::TextureDescriptor {
                label: native.label,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: native.dimension,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: None,
            };
            let file = plane.file.try_clone().ok()?;
            let (stride, offset) = (u64::from(plane.stride), u64::from(plane.offset));
            // SAFETY: Nothing destroys the device through this. The extensions are there, because
            // the list of formats is not empty, and it has the modifier for this format and use.
            // The driver compares the size of the memory. The texture has the same description
            // twice, and the decoder has written its content.
            unsafe {
                let native = device
                    .as_hal::<Vulkan>()?
                    .texture_from_dmabuf_fd(file, &native, self.modifier, stride, offset)
                    .inspect_err(|error| log::debug!("no texture for a dmabuf: {error}"))
                    .ok()?;
                Some(device.create_texture_from_hal::<Vulkan>(
                    native,
                    &descriptor,
                    wgpu::TextureUses::RESOURCE,
                    true,
                ))
            }
        };
        Some([texture(0)?, texture(1)?])
    }
}

/// A picture of a decoder that shaders can read.
#[derive(Debug)]
pub(in crate::host) struct GpuBuffer {
    layout: Layout,
    /// For this device.
    textures: Mutex<(wgpu::Device, [wgpu::Texture; 2])>,
}
impl GpuBuffer {
    pub fn size(&self) -> [u32; 2] {
        self.layout.size
    }
    /// The planes for a device. Returns `None` if a new device cannot read them.
    pub fn textures(&self, device: &wgpu::Device) -> Option<[wgpu::Texture; 2]> {
        let mut textures = self.textures.lock().expect("lock poisoned");
        if textures.0 != *device {
            *textures = (device.clone(), self.layout.textures(device)?);
        }
        Some(textures.1.clone())
    }
    /// Waits for the last writer that the kernel knows. Vulkan does not do that.
    pub fn wait_until_written(&self) -> Result<(), VideoError> {
        let start = std::time::Instant::now();
        crate::host::hardware::wait_planes(
            || start.elapsed(),
            |i, left| {
                let mut files = [PollFd::new(&self.layout.planes[i].file, PollFlags::IN)];
                let limit =
                    rustix::time::Timespec::try_from(left).map_err(|_| VideoError::Fence)?;
                match poll(&mut files, Some(&limit)) {
                    Ok(0) => Ok(false),
                    Ok(1) if files[0].revents() == PollFlags::IN => Ok(true),
                    _ => Err(VideoError::Fence),
                }
            },
        )
    }
}
