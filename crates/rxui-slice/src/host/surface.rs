//! Memory that the CPU fills and that the window server shows without a copy.
#![allow(unsafe_code)]
use super::GraphicsError;
use crate::{
    cpu::{CpuError, CpuTarget, Format},
    scene::Nv12,
};
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_core_video::{
    CVAttachmentMode, CVPixelBuffer, CVPixelBufferCreateWithIOSurface,
    kCVImageBufferColorPrimaries_ITU_R_709_2, kCVImageBufferColorPrimariesKey,
    kCVImageBufferTransferFunction_sRGB, kCVImageBufferTransferFunctionKey,
    kCVImageBufferYCbCrMatrix_ITU_R_709_2, kCVImageBufferYCbCrMatrixKey,
};
use objc2_io_surface::{
    IOSurfaceLockOptions, IOSurfaceRef, kIOSurfaceBytesPerElement, kIOSurfaceColorSpace,
    kIOSurfaceHeight, kIOSurfacePixelFormat, kIOSurfacePlaneBytesPerElement, kIOSurfacePlaneHeight,
    kIOSurfacePlaneInfo, kIOSurfacePlaneWidth, kIOSurfaceWidth,
};
use std::{ptr::NonNull, slice, sync::Arc};

/// The most surfaces for the content of one window.
const MOST: usize = 3;

/// The color space of all content.
pub(super) fn srgb() -> Option<CFRetained<CGColorSpace>> {
    // SAFETY: The name is a valid string for the whole life of the process.
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
}

/// An `IOSurface` that the CPU can read and write.
///
/// Only a unique borrow gives access for writing. Whoever shows a surface keeps an [`Arc`] of
/// it, so nobody can write to it then. The window server only reads.
#[derive(Debug)]
pub(super) struct Surface(CFRetained<IOSurfaceRef>);
// SAFETY: The system allows to use a surface from any thread, and its class is `Send` too. The
// borrows of `Surface` order all access of this process to its memory.
unsafe impl Send for Surface {}
// SAFETY: As above. A shared borrow only permits to read.
unsafe impl Sync for Surface {}

/// Keeps the memory of a surface at its place.
struct Lock<'a>(&'a IOSurfaceRef, IOSurfaceLockOptions);
impl<'a> Lock<'a> {
    fn new(surface: &'a IOSurfaceRef, options: IOSurfaceLockOptions) -> Option<Self> {
        // SAFETY: The second argument may be null.
        let result = unsafe { surface.lock(options, std::ptr::null_mut()) };
        (result == 0).then_some(Self(surface, options))
    }
}
impl Drop for Lock<'_> {
    fn drop(&mut self) {
        // SAFETY: The second argument may be null. The surface was locked with these options.
        unsafe { self.0.unlock(self.1, std::ptr::null_mut()) };
    }
}

fn number(v: u32) -> CFRetained<CFNumber> {
    CFNumber::new_i64(i64::from(v))
}
fn create(properties: &[(&CFString, &CFType)]) -> Option<CFRetained<IOSurfaceRef>> {
    let (keys, values): (Vec<_>, Vec<_>) = properties.iter().copied().unzip();
    let properties = CFDictionary::from_slices(&keys, &values);
    // SAFETY: Each key has a value of the type that the system documents for it.
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }
}

impl Surface {
    /// Creates a surface for premultiplied sRGB, as blue, green, red and alpha.
    pub fn bgra(size: [u32; 2]) -> Option<Self> {
        let [width, height] = size.map(number);
        let (bytes, format) = (number(4), number(u32::from_be_bytes(*b"BGRA")));
        // SAFETY: The keys are valid strings for the whole life of the process.
        let surface = create(&unsafe {
            [
                (kIOSurfaceWidth, width.as_ref()),
                (kIOSurfaceHeight, height.as_ref()),
                (kIOSurfaceBytesPerElement, bytes.as_ref()),
                (kIOSurfacePixelFormat, format.as_ref()),
            ]
        })?;
        let space = srgb()?.property_list()?;
        // SAFETY: The property list of a color space is what this key needs.
        unsafe { surface.set_value(kIOSurfaceColorSpace, &space) };
        Some(Self(surface))
    }
    /// Creates a surface for the planes of a picture as in [`Nv12`].
    pub fn nv12(size: [u32; 2]) -> Option<Self> {
        let plane = |size: [u32; 2], bytes| {
            let [width, height] = size.map(number);
            let bytes = number(bytes);
            // SAFETY: The keys are valid strings for the whole life of the process.
            let keys = unsafe {
                [
                    kIOSurfacePlaneWidth,
                    kIOSurfacePlaneHeight,
                    kIOSurfacePlaneBytesPerElement,
                ]
            };
            CFDictionary::<CFString, CFNumber>::from_slices(&keys, &[&width, &height, &bytes])
        };
        let planes =
            CFArray::from_retained_objects(&[plane(size, 1), plane(size.map(|v| v / 2), 2)]);
        let [width, height] = size.map(number);
        // Limited range. For a full one, the last letter is an f.
        let format = number(u32::from_be_bytes(*b"420v"));
        // SAFETY: The keys are valid strings for the whole life of the process.
        let surface = create(&unsafe {
            [
                (kIOSurfaceWidth, width.as_ref()),
                (kIOSurfaceHeight, height.as_ref()),
                (kIOSurfacePixelFormat, format.as_ref()),
                (kIOSurfacePlaneInfo, planes.as_ref()),
            ]
        })?;
        let mut buffer: *mut CVPixelBuffer = std::ptr::null_mut();
        // SAFETY: The call writes one pointer, which this function then owns.
        let buffer = unsafe {
            CVPixelBufferCreateWithIOSurface(None, &surface, None, NonNull::from(&mut buffer));
            CFRetained::from_raw(NonNull::new(buffer)?)
        };
        // Without these, the window server takes BT.601. The other backends show the values
        // as sRGB, so the transfer function is not the one of BT.709. A buffer gives its
        // attachments to its surface.
        // SAFETY: Keys and values are valid strings that belong together.
        unsafe {
            for (key, value) in [
                (
                    kCVImageBufferYCbCrMatrixKey,
                    kCVImageBufferYCbCrMatrix_ITU_R_709_2,
                ),
                (
                    kCVImageBufferColorPrimariesKey,
                    kCVImageBufferColorPrimaries_ITU_R_709_2,
                ),
                (
                    kCVImageBufferTransferFunctionKey,
                    kCVImageBufferTransferFunction_sRGB,
                ),
            ] {
                buffer.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
            }
        }
        Some(Self(surface))
    }
    pub fn size(&self) -> [u32; 2] {
        [self.0.width(), self.0.height()].map(|v| v as u32)
    }
    /// Whether the window server or a transaction on its way there has the surface.
    pub fn is_in_use(&self) -> bool {
        self.0.is_in_use()
    }
    /// The object for the contents of a layer.
    pub fn contents(&self) -> &AnyObject {
        self.0.as_ref()
    }
    /// Gives the pixels and the bytes from one row to the next to `f`. Fails if the system
    /// cannot lock the surface.
    fn write<R>(&mut self, f: impl FnOnce(&mut [u8], usize) -> R) -> Option<R> {
        let _lock = Lock::new(&self.0, IOSurfaceLockOptions::empty())?;
        let stride = self.0.bytes_per_row();
        // SAFETY: The lock keeps the memory, which has all rows and was zero at first. The
        // borrow of `self` is unique, so nobody else in this process has a reference to it.
        let pixels = unsafe {
            let start = self.0.base_address().cast::<u8>();
            slice::from_raw_parts_mut(start.as_ptr(), stride * self.0.height())
        };
        Some(f(pixels, stride))
    }
    fn read<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let _lock = Lock::new(&self.0, IOSurfaceLockOptions::ReadOnly)?;
        // SAFETY: As in `write`. While `self` is borrowed, nobody writes.
        let pixels = unsafe {
            let start = self.0.base_address().cast::<u8>();
            slice::from_raw_parts(start.as_ptr(), self.0.bytes_per_row() * self.0.height())
        };
        Some(f(pixels))
    }
    #[cfg(test)]
    pub fn pixels(&self) -> Vec<u8> {
        self.read(<[u8]>::to_vec).expect("the surface can be read")
    }
    /// Copies a picture of the same size. Returns whether that was possible.
    pub fn set_planes(&mut self, picture: &Nv12<'_>) -> bool {
        assert_eq!(self.size(), picture.size, "the caller compares the sizes");
        let Some(_lock) = Lock::new(&self.0, IOSurfaceLockOptions::empty()) else {
            return false;
        };
        let width = picture.size[0] as usize;
        for (index, from) in [picture.luma, picture.chroma].into_iter().enumerate() {
            let stride = self.0.bytes_per_row_of_plane(index);
            // SAFETY: As in `write`, for the rows of one plane.
            let to = unsafe {
                let start = self.0.base_address_of_plane(index).cast::<u8>();
                slice::from_raw_parts_mut(start.as_ptr(), stride * self.0.height_of_plane(index))
            };
            if stride == width {
                to.copy_from_slice(from);
                continue;
            }
            for (to, from) in to.chunks_mut(stride).zip(from.chunks_exact(width)) {
                to[..width].copy_from_slice(from);
            }
        }
        true
    }
}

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
/// Two are enough while the window server takes each frame before the next one starts. The
/// third is only created if not.
#[derive(Debug, Default)]
pub(super) struct Surfaces {
    held: Vec<Held>,
    /// Frames that the backend has drawn.
    frames: u64,
}
impl Surfaces {
    /// Finds a surface of a size that nobody uses, or creates one. Returns `None` if all are
    /// in use.
    pub fn take(&mut self, size: [u32; 2]) -> Result<Option<usize>, NoSurface> {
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
            surface: Arc::new(Surface::bgra(size).ok_or(NoSurface)?),
            frame: None,
        });
        Ok(Some(self.held.len() - 1))
    }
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
    /// Frees what no layer shows.
    pub fn free_unused(&mut self) {
        (self.held).retain(|held| Arc::strong_count(&held.surface) > 1);
    }
}
