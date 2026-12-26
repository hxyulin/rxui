//! Pictures in the memory of a decoder, which nobody copies.
use super::system::{self, Surface};
use std::{
    fmt,
    sync::{Arc, Mutex},
};

/// Why a picture of a decoder cannot be shown as it is. Copying it with
/// [`VideoWriter::send`](crate::video::VideoWriter::send) always works.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VideoError {
    /// There is no place for such pictures. This is so on X11 with
    /// [`Rendering::Cpu`](crate::Rendering::Cpu), and if the compositor or the GPU cannot take
    /// memory of others.
    NoPlace,
    /// The window system or the GPU does not know the format or the modifier. On Linux,
    /// `VideoWriter::formats` says what it knows.
    Format,
    /// The window system or the GPU cannot be told the colors of the picture, and would show
    /// others.
    Colors,
    /// It knows the format, but cannot read this memory. It can belong to another card.
    Memory,
    /// The description contradicts itself. A picture has an even width and height, and its format
    /// says how many planes it has.
    Invalid,
    /// The decoder did not finish all planes within one second.
    Timeout,
    /// The system could not confirm that the decoder finished writing.
    Fence,
}
impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoPlace => "this window system or GPU takes no memory of a decoder",
            Self::Format => "the format or the modifier is not known",
            Self::Colors => "the colors of the picture cannot be told",
            Self::Memory => "the memory of the picture cannot be read",
            Self::Timeout => "the decoder did not finish within one second",
            Self::Fence => "the decoder fence failed",
            Self::Invalid => "the description of the picture is not valid",
        })
    }
}
impl std::error::Error for VideoError {}

/// A buffer of a decoder that the window system or the GPU knows, from
/// [`VideoWriter::import`](crate::video::VideoWriter::import).
///
/// It is cheap to clone. It keeps the memory, but not its content.
#[derive(Clone, Debug)]
pub struct VideoBuffer(pub(super) Arc<system::Buffer>);
impl VideoBuffer {
    /// Width and height in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.0.size()
    }
}

/// A picture in a buffer of a decoder. The decoder gets its buffer back when this is dropped.
pub(super) struct Lent {
    pub buffer: VideoBuffer,
    /// Only here to be dropped. The lock makes it `Sync`.
    _keep: Mutex<Box<dyn Send>>,
}
impl Lent {
    pub fn new(buffer: &VideoBuffer, keep: impl Send + 'static) -> Self {
        Self {
            buffer: buffer.clone(),
            _keep: Mutex::new(Box::new(keep)),
        }
    }
}
impl fmt::Debug for Lent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Lent").field(&self.buffer).finish()
    }
}

/// What a layer below the content shows.
#[derive(Clone, Debug)]
pub(super) enum Image {
    /// A surface of the stream with a copy.
    Copy(Arc<Surface>),
    Lent(Arc<Lent>),
}
impl Image {
    pub fn size(&self) -> [u32; 2] {
        match self {
            Self::Copy(surface) => surface.size(),
            Self::Lent(lent) => lent.buffer.size(),
        }
    }
    /// Whether the window system may still read it.
    #[cfg(target_os = "linux")]
    pub fn is_in_use(&self) -> bool {
        match self {
            Self::Copy(surface) => surface.is_in_use(),
            Self::Lent(lent) => lent.buffer.0.is_in_use(),
        }
    }
}

/// Both planes share one budget. Only a readable fence permits publication.
#[cfg(any(test, all(target_os = "linux", feature = "wgpu")))]
pub(super) fn wait_planes(
    elapsed: impl Fn() -> std::time::Duration,
    mut poll: impl FnMut(usize, std::time::Duration) -> Result<bool, VideoError>,
) -> Result<(), VideoError> {
    for plane in 0..2 {
        let left = std::time::Duration::from_secs(1).saturating_sub(elapsed());
        if left.is_zero() || !poll(plane, left)? {
            return Err(VideoError::Timeout);
        }
    }
    Ok(())
}

#[test]
fn both_fences_must_be_ready_before_one_deadline() {
    use std::{cell::Cell, time::Duration};
    for first in [Ok(true), Ok(false), Err(VideoError::Fence)] {
        for second in [Ok(true), Ok(false), Err(VideoError::Fence)] {
            let time = Cell::new(Duration::ZERO);
            let result = wait_planes(
                || time.get(),
                |i, left| {
                    assert_eq!(left, Duration::from_millis([1000, 250][i]));
                    time.set(Duration::from_millis(750));
                    [first, second][i]
                },
            );
            let expected = match (first, second) {
                (Ok(true), Ok(true)) => Ok(()),
                (Ok(false), _) | (Ok(true), Ok(false)) => Err(VideoError::Timeout),
                _ => Err(VideoError::Fence),
            };
            assert_eq!(result, expected);
        }
    }
    assert_eq!(
        wait_planes(|| Duration::from_secs(1), |_, _| unreachable!()),
        Err(VideoError::Timeout)
    );
}
