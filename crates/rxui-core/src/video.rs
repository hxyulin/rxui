//! Pictures from a camera or a decoder.
//!
//! `stream` makes a stream and its writer. [`Ui::video`](crate::Ui::video) shows the stream as an
//! element, and `WindowOptions::video` shows it below the content of a window. The writer takes
//! pictures from any thread.
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
pub use crate::host::video::{Arrival, Picture, VideoStream, VideoWriter, stream};
#[cfg(all(target_os = "linux", feature = "native"))]
pub use crate::host::{Colors, Dmabuf, DmabufFormat, DmabufPlane, Matrix};
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
pub use crate::host::{HardwarePicture, VideoBuffer, VideoError};
pub use crate::scene::VideoId;
