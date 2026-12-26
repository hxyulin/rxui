//! The memory for the content of one window that the CPU draws.
use super::{GraphicsError, system::Surface};
use crate::cpu::{CpuError, CpuTarget, Format};
use std::sync::Arc;

/// The most surfaces for the content of one window.
const MOST: usize = 3;

/// The system has no memory for a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NoSurface;

#[derive(Debug)]
struct Held {
    surface: Arc<Surface>,
    /// The frame that it shows, counted by [`Surfaces::frames`]. `None` if that is unknown.
    frame: Option<u64>,
}
/// The surfaces for the content of one window.
///
/// Two are enough while the window system takes each frame before the next one starts. The
/// third is only created if not. One is enough if the system copies it before that.
#[derive(Debug, Default)]
pub(super) struct Surfaces {
    held: Vec<Held>,
    /// Frames that the backend has drawn.
    frames: u64,
}
impl Surfaces {
    /// Finds a surface of a size that nobody uses, or creates one. Returns `None` if all are
    /// in use.
    pub fn take(
        &mut self,
        size: [u32; 2],
        create: impl FnOnce([u32; 2]) -> Option<Surface>,
    ) -> Result<Option<usize>, NoSurface> {
        self.held.retain(|held| held.surface.size() == size);
        let free = (self.held.iter().enumerate())
            .filter(|(_, held)| Arc::strong_count(&held.surface) == 1)
            .filter(|(_, held)| !held.surface.is_in_use())
            // The newest one needs no copy. It is only free if its frame changed no pixel.
            .max_by_key(|(_, held)| held.frame)
            .map(|(at, _)| at);
        if free.is_some() || self.held.len() == MOST {
            return Ok(free);
        }
        self.held.push(Held {
            surface: Arc::new(create(size).ok_or(NoSurface)?),
            frame: None,
        });
        Ok(Some(self.held.len() - 1))
    }
    #[cfg(target_os = "macos")]
    pub fn size(&self, at: usize) -> [u32; 2] {
        self.held[at].surface.size()
    }
    /// Lets `f` draw into a surface from [`Self::take`]. `f` returns `None` if it did not draw.
    pub fn draw<R>(
        &mut self,
        at: usize,
        f: impl FnOnce(CpuTarget<'_>) -> Result<Option<R>, GraphicsError>,
    ) -> Result<Option<R>, GraphicsError> {
        let newest = (self.held.iter())
            .position(|held| held.frame == Some(self.frames))
            .filter(|newest| *newest != at)
            .map(|newest| self.held[newest].surface.clone());
        let held = &mut self.held[at];
        let age = held.frame.map_or(0, |frame| self.frames - frame + 1);
        let surface = Arc::get_mut(&mut held.surface).expect("nobody else has a free surface");
        let draw = |newest: Option<&[u8]>| {
            surface.write(|pixels, stride| {
                f(CpuTarget {
                    pixels,
                    stride,
                    format: Format::Bgra,
                    age: age as usize,
                    newest,
                    is_layer: false,
                })
            })
        };
        let result = match &newest {
            Some(newest) => newest.read(|pixels| draw(Some(pixels))).flatten(),
            None => draw(None),
        };
        let result = result.unwrap_or(Err(CpuError::InvalidTarget.into()));
        match &result {
            Ok(Some(_)) => {
                self.frames += 1;
                self.held[at].frame = Some(self.frames);
            }
            Ok(None) => {}
            // The surface can have a part of the frame.
            Err(_) => self.held[at].frame = None,
        }
        result
    }
    /// The surface for a layer. Nobody draws to it as long as the result lives.
    pub fn share(&self, at: usize) -> Arc<Surface> {
        self.held[at].surface.clone()
    }
    /// The surface with the last frame, for a window that lost it.
    #[cfg(windows)]
    pub fn newest(&self) -> Option<&Surface> {
        let is_newest = |held: &&Held| held.frame == Some(self.frames);
        self.held.iter().find(is_newest).map(|held| &*held.surface)
    }
    /// Frees what no layer shows.
    #[cfg(target_os = "macos")]
    pub fn free_unused(&mut self) {
        (self.held).retain(|held| Arc::strong_count(&held.surface) > 1);
    }
}
