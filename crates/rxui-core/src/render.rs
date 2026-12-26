//! Fonts and what draws, for programs that show views themselves. An application needs nothing of
//! this.
//!
//! The core (state, elements, layout) writes a [`scene::Frame`] and asks a [`text::TextEngine`]
//! for glyphs. A [`scene::Backend`] draws the frame and knows nothing about elements. These two
//! modules are the only connection between both sides.

/// Text with `rxui-text`, the engine of all backends.
pub mod engine {
    pub use crate::engine::*;
}
/// The connection of the core and a backend.
pub mod scene {
    pub use crate::scene::*;
}
/// The connection of the core and an engine for text.
pub mod text {
    pub use crate::{test_ui::FixedText, text::*};
}
/// Draws into memory.
pub mod cpu {
    pub use crate::cpu::*;
}
/// Draws with Metal.
#[cfg(target_os = "macos")]
pub mod metal {
    pub use crate::metal::*;
}
/// The version used by [`crate::Image`] and [`webgpu`].
#[cfg(feature = "wgpu")]
pub use wgpu;
/// Draws with wgpu.
#[cfg(feature = "wgpu")]
pub mod webgpu {
    pub use crate::webgpu::*;
}
