//! Memory that the CPU draws to and GDI copies to a window.
//!
//! The window manager keeps a picture of each window. A copy changes only its rectangles there, and
//! only those go to the screen. The process needs no device of the GPU for this. See
//! `docs/design-0.3-windows.md` for the other ways.
#![allow(unsafe_code)]
use super::{native::Handle, rules};
use crate::{cpu::Area, scene::Nv12};
use std::{fmt, ptr, ptr::NonNull, slice};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC, HBITMAP, ReleaseDC, SRCCOPY,
    SelectObject, ValidateRect,
};

/// Rows of blue, green, red and alpha, from the top.
pub(in crate::host) struct Surface {
    bitmap: HBITMAP,
    pixels: NonNull<u8>,
    size: [u32; 2],
}
// SAFETY: The handle and the memory belong to the process and not to a thread. `&mut` is needed to
// write to the memory, and GDI only reads it in `show`, which waits until that is over.
unsafe impl Send for Surface {}
// SAFETY: As above. Two threads can read at once. `show` runs only on the thread of the windows,
// because a `Handle` stays there, so no two threads select the bitmap.
unsafe impl Sync for Surface {}
impl fmt::Debug for Surface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Surface").field(&self.size).finish()
    }
}
impl Surface {
    /// Returns `None` without memory for it.
    pub fn new(size: [u32; 2]) -> Option<Self> {
        let [width, height] = size.map(i32::try_from);
        let (width, height) = (width.ok()?, height.ok()?);
        // The largest slice, and more than any screen.
        let bytes = i64::from(width) * i64::from(height) * 4;
        if width <= 0 || height <= 0 || i32::try_from(bytes).is_err() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // The first row is the top one.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let mut pixels = ptr::null_mut();
        // SAFETY: `info` describes 32 bits per pixel without a table of colors, and lives through
        // the call. Such a bitmap needs no context and no file for its memory.
        let bitmap = unsafe {
            CreateDIBSection(
                ptr::null_mut(),
                &info,
                DIB_RGB_COLORS,
                &mut pixels,
                ptr::null_mut(),
                0,
            )
        };
        if bitmap.is_null() {
            return None;
        }
        let Some(pixels) = NonNull::new(pixels.cast()) else {
            // SAFETY: The bitmap is new, and nobody else has it.
            unsafe { DeleteObject(bitmap) };
            return None;
        };
        Some(Self {
            bitmap,
            pixels,
            size,
        })
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    fn stride(&self) -> usize {
        self.size[0] as usize * 4
    }
    fn len(&self) -> usize {
        self.stride() * self.size[1] as usize
    }
    /// Whether the system may still read the memory. A copy is over when [`Self::show`] returns.
    #[expect(clippy::unused_self, reason = "other systems ask the surface")]
    pub fn is_in_use(&self) -> bool {
        false
    }
    /// Gives the pixels and the bytes from one row to the next to `f`.
    pub fn write<R>(&mut self, f: impl FnOnce(&mut [u8], usize) -> R) -> Option<R> {
        let stride = self.stride();
        // SAFETY: The bitmap has this many bytes, which the system set to zero, and lives as long as
        // `self`. Rows of 32 bits have no gap. `&mut self` is the only way to them, and GDI does
        // not use them outside of `show`.
        let pixels = unsafe { slice::from_raw_parts_mut(self.pixels.as_ptr(), self.len()) };
        Some(f(pixels, stride))
    }
    /// Gives the pixels to `f`.
    pub fn read<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        // SAFETY: As in `write`. Nobody can write while `&self` lives.
        Some(f(unsafe {
            slice::from_raw_parts(self.pixels.as_ptr(), self.len())
        }))
    }
    /// Videos are a part of the content here, so no surface has one.
    pub fn set_planes(&mut self, _: &Nv12<'_>) -> bool {
        false
    }
    /// Copies what changed to a window of the same size. Returns whether that worked.
    pub(super) fn show(&self, window: &Handle, damage: &[Area]) -> bool {
        let copies = rules::copies(damage, self.size);
        if copies.is_empty() {
            return true;
        }
        // SAFETY: The window lives as long as its `Handle`, which belongs to this thread. Both
        // contexts are given back below, after the old bitmap is back in its context. So `self` can
        // delete its bitmap at any time later.
        unsafe {
            let target = GetDC(window.raw());
            if target.is_null() {
                return false;
            }
            let source = CreateCompatibleDC(target);
            let old = SelectObject(source, self.bitmap);
            let mut worked = !source.is_null() && !old.is_null();
            if worked {
                for Area([left, top, right, bottom]) in copies {
                    let (width, height) = (right - left, bottom - top);
                    worked &=
                        BitBlt(target, left, top, width, height, source, left, top, SRCCOPY) != 0;
                }
                SelectObject(source, old);
            }
            // GDI collects calls. After this, it has read all pixels.
            GdiFlush();
            DeleteDC(source);
            ReleaseDC(window.raw(), target);
            worked
        }
    }
    /// Copies everything, for a window that lost its content.
    pub(super) fn show_all(&self, window: &Handle) -> bool {
        let [width, height] = self.size.map(|side| side as i32);
        let worked = self.show(window, &[Area([0, 0, width, height])]);
        if worked {
            // SAFETY: As in `show`. Nothing in the window is out of date now, so the system does not
            // ask for it.
            unsafe { ValidateRect(window.raw(), ptr::null()) };
        }
        worked
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: No context has the bitmap outside of `show`.
        unsafe { DeleteObject(self.bitmap) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_keeps_its_pixels() {
        let mut surface = Surface::new([3, 2]).unwrap();
        surface.write(|pixels, stride| {
            assert_eq!((pixels.len(), stride), (24, 12));
            assert!(pixels.iter().all(|byte| *byte == 0));
            pixels[23] = 7;
        });
        assert_eq!(surface.read(|pixels| pixels[23]), Some(7));
        assert!(Surface::new([0, 2]).is_none());
        assert!(Surface::new([u32::MAX, 2]).is_none());
        assert!(Surface::new([40_000, 40_000]).is_none());
    }
}
