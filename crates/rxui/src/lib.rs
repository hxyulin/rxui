//! User interfaces for desktop applications and browsers.
//!
//! The content of a window is a [`View`], which creates its elements once in [`View::build`].
//! After that, a [`Value`] updates the properties that follow it.
//!
//! The [guide](https://github.com/hxyulin/rxui/blob/main/docs/guide.md) starts with a first program, and links a page for
//! each topic.
//!
//! `use rxui::*` brings all names that an application needs. The other modules are for
//! special programs:
//!
//! - [`theme`] has the names of colors and sizes, and [`video`] has streams of pictures.
//! - [`controls`] has the ready-made controls.
//! - [`embed`] shows a view in a program with windows of its own.
//! - [`render`] has the fonts and the backends, for `embed` and for backends of your own.

pub mod controls;
#[cfg(doctest)]
mod documents;
#[cfg(feature = "devtools")]
pub mod inspector;
#[cfg(test)]
mod tests;

#[doc(inline)]
pub use rxui_core::*;
// The compiler then says why it is missing elsewhere.
#[doc(inline)]
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
pub use rxui_core::{App, AppError, AppIcon};
