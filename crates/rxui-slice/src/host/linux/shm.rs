//! Memory that the CPU fills and that the compositor reads.
//!
//! The crate softbuffer does not fit here. It has two buffers and waits in the UI thread until
//! the compositor returns one. It has no alpha, does not show the pixels of the last frame, and
//! commits the surface itself, so a video could not change together with the content.
#![allow(unsafe_code)]
use super::{
    card,
    display::{Display, Pictures},
    dmabuf::Colors,
    planes::to_bt601,
};
use crate::scene::Nv12;
use memmap2::MmapMut;
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, ftruncate, memfd_create};
use std::{
    fmt,
    os::fd::AsFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use wayland_client::protocol::{wl_buffer::WlBuffer, wl_shm::Format, wl_surface::WlSurface};

/// A buffer that the CPU can read and write.
///
/// Only a unique borrow gives access for writing. Between [`Self::attach`] and the release by
/// the compositor, [`Self::is_in_use`] is true and nobody writes.
pub(in crate::host) struct Surface {
    display: Arc<Display>,
    pixels: MmapMut,
    buffer: WlBuffer,
    size: [u32; 2],
    stride: usize,
    format: Format,
    is_busy: Arc<AtomicBool>,
}
impl fmt::Debug for Surface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut f = f.debug_struct("Surface");
        f.field("size", &self.size).field("format", &self.format);
        f.finish_non_exhaustive()
    }
}
impl Surface {
    /// Creates a surface for premultiplied sRGB, as blue, green, red and alpha.
    pub fn bgra(display: &Arc<Display>, size: [u32; 2], is_opaque: bool) -> Option<Self> {
        let format = match is_opaque {
            true => Format::Xrgb8888,
            false => Format::Argb8888,
        };
        Self::new(display, size, format)
    }
    /// Creates a surface for a picture, in a format that the compositor takes.
    pub fn picture(display: &Arc<Display>, size: [u32; 2]) -> Option<Self> {
        let card = match display.pictures() {
            Pictures::Shared => return Self::new(display, size, Format::Nv12),
            Pictures::Converted => return Self::new(display, size, Format::Xrgb8888),
            Pictures::Card(card) => card,
        };
        let memory = (card::Memory::new(card, [size[0], size[1] / 2 * 3]))
            .inspect_err(|error| log::warn!("no memory for a picture: {error}"))
            .ok()?;
        let is_busy = Arc::new(AtomicBool::new(false));
        Some(Self {
            display: display.clone(),
            buffer: display.picture(&memory, size, is_busy.clone())?,
            pixels: memory.pixels,
            size,
            stride: memory.stride as usize,
            format: Format::Nv12,
            is_busy,
        })
    }
    fn new(display: &Arc<Display>, size: [u32; 2], format: Format) -> Option<Self> {
        let [width, height] = size.map(|v| v as usize);
        // The color plane of a picture comes after the brightness, with the same stride.
        let (stride, bytes) = match format {
            Format::Nv12 => (width, width * height / 2 * 3),
            _ => (width * 4, width * 4 * height),
        };
        let length = i32::try_from(bytes).ok().filter(|v| *v > 0)?;
        let memory = memfd_create("rxui", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING).ok()?;
        ftruncate(&memory, bytes as u64).ok()?;
        // The compositor then knows that the memory cannot go away while it reads.
        fcntl_add_seals(&memory, SealFlags::SHRINK | SealFlags::SEAL).ok()?;
        // SAFETY: The file is new and only the compositor gets it, which reads. It cannot
        // shrink. So only this mapping writes, and its borrows order all access in this process.
        let pixels = unsafe { MmapMut::map_mut(&memory) }.ok()?;
        let handle = &display.handle;
        let pool = display.shm.create_pool(memory.as_fd(), length, handle, ());
        let is_busy = Arc::new(AtomicBool::new(false));
        let buffer = pool.create_buffer(
            0,
            size[0] as i32,
            size[1] as i32,
            stride as i32,
            format,
            handle,
            is_busy.clone(),
        );
        // The buffer keeps the memory.
        pool.destroy();
        Some(Self {
            display: display.clone(),
            pixels,
            buffer,
            size,
            stride,
            format,
            is_busy,
        })
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    /// What the compositor has to know about the values.
    pub fn colors(&self) -> Option<Colors> {
        let is_bt709 = self.format == Format::Nv12 && self.display.knows_bt709();
        is_bt709.then_some(Colors::BT709)
    }
    /// Whether the compositor may still read the memory.
    pub fn is_in_use(&self) -> bool {
        if self.is_busy.load(Ordering::Acquire) {
            drop(self.display.dispatch());
        }
        self.is_busy.load(Ordering::Acquire)
    }
    /// Makes this the next content of a surface.
    pub fn attach(&self, surface: &WlSurface) {
        self.is_busy.store(true, Ordering::Release);
        surface.attach(Some(&self.buffer), 0, 0);
    }
    /// Gives the pixels and the bytes from one row to the next to `f`.
    pub fn write<R>(&mut self, f: impl FnOnce(&mut [u8], usize) -> R) -> Option<R> {
        Some(f(&mut self.pixels, self.stride))
    }
    /// Gives the pixels to `f`.
    pub fn read<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        Some(f(&self.pixels))
    }
    /// Copies or converts a picture of the same size. Returns whether that was possible.
    pub fn set_planes(&mut self, picture: &Nv12<'_>) -> bool {
        assert_eq!(self.size, picture.size, "the caller compares the sizes");
        if self.format == Format::Nv12 {
            let [width, height] = picture.size.map(|v| v as usize);
            let (luma, chroma) = self.pixels.split_at_mut(self.stride * height);
            if !self.display.knows_bt709() {
                to_bt601(picture, luma, self.stride, chroma);
                return true;
            }
            for (to, from) in [(luma, picture.luma), (chroma, picture.chroma)] {
                let rows = to.chunks_mut(self.stride).zip(from.chunks_exact(width));
                rows.for_each(|(to, from)| to[..width].copy_from_slice(from));
            }
            return true;
        }
        let mut converter = self.display.converter.lock().expect("lock poisoned");
        let result = converter.convert(picture, &mut self.pixels, self.stride);
        result.is_ok()
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        self.buffer.destroy();
    }
}
