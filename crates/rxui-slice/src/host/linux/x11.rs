//! Windows on X11 that the CPU draws, with the crate softbuffer.
//!
//! It keeps one buffer in shared memory, and the X server copies it. So a frame has to wait
//! until the server has copied the last one, but not for the screen. The other limits of the
//! crate only matter on Wayland, see `shm.rs`.
use crate::{
    cpu::{Area, CpuError, CpuTarget, Format},
    host::{GraphicsError, HostError},
};
use softbuffer::{Context, Rect, Surface};
use std::{num::NonZeroU32, sync::Arc};
use winit::{event_loop::OwnedDisplayHandle, window::Window};

pub(super) type Connection = Context<OwnedDisplayHandle>;

pub(super) struct Sheet {
    surface: Surface<OwnedDisplayHandle, Arc<Window>>,
    size: [u32; 2],
    /// The buffer shows the last frame.
    is_known: bool,
}
impl Sheet {
    pub fn new(context: &Connection, window: Arc<Window>) -> Result<Self, HostError> {
        Ok(Self {
            surface: Surface::new(context, window).map_err(|_| HostError::NoSurface)?,
            size: [0; 2],
            is_known: false,
        })
    }
    /// Shows the last frame, for a window that lost it.
    pub fn show_again(&mut self) -> Result<(), softbuffer::SoftBufferError> {
        match self.is_known {
            true => self.surface.buffer_mut()?.present(),
            false => Ok(()),
        }
    }
    /// Lets `f` draw. `f` returns `None` if it did not. Then shows the areas that `damage` finds
    /// in the result.
    pub fn draw<R>(
        &mut self,
        size: [u32; 2],
        f: impl FnOnce(CpuTarget<'_>) -> Result<Option<(R, Vec<Area>)>, GraphicsError>,
    ) -> Result<Option<R>, GraphicsError> {
        let failed = |error| {
            log::warn!("no buffer for a window: {error}");
            GraphicsError::from(CpuError::InvalidTarget)
        };
        let is_known = std::mem::take(&mut self.is_known);
        if self.size != size {
            let [width, height] = size.map(NonZeroU32::new);
            let (Some(width), Some(height)) = (width, height) else {
                return Err(CpuError::InvalidTarget.into());
            };
            self.surface.resize(width, height).map_err(failed)?;
        }
        let is_same = std::mem::replace(&mut self.size, size) == size;
        let mut buffer = self.surface.buffer_mut().map_err(failed)?;
        let age = usize::from(is_known && is_same && buffer.age() == 1);
        let result = f(CpuTarget {
            pixels: bytemuck::cast_slice_mut(&mut buffer),
            stride: size[0] as usize * 4,
            format: Format::Bgra,
            age,
            newest: None,
            is_layer: false,
        })?;
        let Some((result, damage)) = result else {
            self.is_known = is_known && is_same;
            return Ok(None);
        };
        let rect = |Area([left, top, right, bottom]): &Area| {
            Some(Rect {
                x: *left as u32,
                y: *top as u32,
                width: NonZeroU32::new((right - left) as u32)?,
                height: NonZeroU32::new((bottom - top) as u32)?,
            })
        };
        let damage: Vec<_> = damage.iter().filter_map(rect).collect();
        if !damage.is_empty() {
            buffer.present_with_damage(&damage).map_err(failed)?;
        }
        self.is_known = true;
        Ok(Some(result))
    }
}
