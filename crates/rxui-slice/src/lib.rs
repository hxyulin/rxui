//! A trial of the 0.3 design, from state to pixels. See `docs/design-0.3.md`.
//!
//! The core (state, elements, layout) writes a [`scene::Frame`] and asks a [`text::TextEngine`]
//! for glyphs. A [`scene::Backend`] draws the frame and knows nothing about elements. These two
//! modules are the only connection between both sides.
pub mod engine;
#[cfg(target_os = "macos")]
pub mod metal;
pub mod scene;
pub mod text;
#[cfg(feature = "wgpu")]
pub mod webgpu;
