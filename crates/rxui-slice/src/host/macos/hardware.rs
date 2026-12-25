//! Pictures from VideoToolbox, or from any other owner of a `CVPixelBuffer`.
#![allow(unsafe_code)]
use super::surface::complete_colors;
use crate::host::hardware::{Image, Refusal};
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFRetained, CFString, Type as _};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetHeight, CVPixelBufferGetIOSurface,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
    kCVImageBufferYCbCrMatrixKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_io_surface::IOSurfaceRef;

/// What [`VideoWriter::import`](crate::host::VideoWriter::import) takes: a picture with an
/// `IOSurface` and two planes with 8 bits, in limited or full range. VideoToolbox gives such
/// pictures if the pixel format is asked for.
///
/// The colors are those in the attachments. Where they are missing, RXUI adds BT.709 with the
/// curve of sRGB. [`Graphics::Metal`](crate::host::Graphics::Metal) shows only BT.709 in limited
/// range.
///
/// RXUI keeps the buffer as long as a [`VideoBuffer`](crate::host::VideoBuffer) of it exists, so a
/// pool does not give it out again. Import each picture anew, which is cheap here, and let go of the
/// result. The `keep` of [`VideoWriter::show`](crate::host::VideoWriter::show) can then be `()`.
///
/// `keep` is dropped when the layer has its next picture. The window server can read the old one for
/// some milliseconds more. A `CVPixelBufferPool` and VideoToolbox wait for that. An application with
/// surfaces of its own has to ask `IOSurfaceIsInUse` before it writes to one again.
pub type Source<'a> = &'a CVPixelBuffer;

/// The largest side of a texture on every Mac, and more than any decoder has.
const LIMIT: usize = 16384;

/// Where pictures go.
#[derive(Clone, Copy, Debug)]
pub(in crate::host) enum Importer {
    /// Into a layer, which the window server reads.
    Layer,
    /// Into the content, which Metal draws.
    Metal,
}
impl Importer {
    pub fn import(&self, source: Source<'_>) -> Result<Buffer, Refusal> {
        let surface = CVPixelBufferGetIOSurface(Some(source)).ok_or(Refusal::Memory)?;
        let size = [
            CVPixelBufferGetWidth(source),
            CVPixelBufferGetHeight(source),
        ];
        let is_limited = match CVPixelBufferGetPixelFormatType(source) {
            f if f == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange => true,
            f if f == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange => false,
            _ => return Err(Refusal::Format),
        };
        if (size.iter()).any(|v| *v == 0 || !v.is_multiple_of(2) || *v > LIMIT) {
            return Err(Refusal::Invalid);
        }
        complete_colors(source);
        if matches!(self, Self::Metal) && !(is_limited && is_bt709(source)) {
            return Err(Refusal::Colors);
        }
        Ok(Buffer {
            surface,
            size: size.map(|v| v as u32),
            _pixels: source.retain(),
        })
    }
}
fn is_bt709(source: &CVPixelBuffer) -> bool {
    // SAFETY: The key and the value are valid strings for the whole life of the process. The mode
    // may be null.
    let (matrix, bt709) = unsafe {
        (
            source.attachment(kCVImageBufferYCbCrMatrixKey, std::ptr::null_mut()),
            kCVImageBufferYCbCrMatrix_ITU_R_709_2,
        )
    };
    matrix.is_some_and(|matrix| matrix.downcast_ref::<CFString>() == Some(bt709))
}

/// A picture of somebody else. RXUI only reads it.
#[derive(Debug)]
pub(in crate::host) struct Buffer {
    surface: CFRetained<IOSurfaceRef>,
    size: [u32; 2],
    /// Without this, the pool of the buffer would give it out again.
    _pixels: CFRetained<CVPixelBuffer>,
}
// SAFETY: The system allows to use both from any thread. Nothing here writes to the memory, and the
// buffer is only retained and released.
unsafe impl Send for Buffer {}
// SAFETY: As above.
unsafe impl Sync for Buffer {}
impl Buffer {
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn surface(&self) -> &IOSurfaceRef {
        &self.surface
    }
}
impl Image {
    /// The object for the contents of a layer.
    pub(super) fn contents(&self) -> &AnyObject {
        match self {
            Self::Copy(surface) => surface.contents(),
            Self::Lent(lent) => lent.buffer.0.surface.as_ref(),
        }
    }
}
