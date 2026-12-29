//! A view in a canvas of a web page.
//!
//! ```ignore
//! use rxui::{Entity, web::WebCanvas};
//!
//! fn main() {
//!     // The browser gives no fonts of the system, so text needs at least one.
//!     WebCanvas::new("app")
//!         .font(include_bytes!("font.otf"))
//!         .spawn(|| Entity::new(Hello));
//! }
//! ```
//!
//! A page has one thread, and any of its code can set a [`Value`](crate::Value). That asks for one
//! animation frame. An idle page and a hidden tab draw nothing.
//!
//! The page decides how large the canvas is, with CSS. It should have no border or padding.
//!
//! A screen reader finds the elements of the view as invisible elements over the canvas. See
//! `WebCanvas::accessibility`.
// Other systems compile it only for its tests.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unreachable_pub))]
mod aria;
#[cfg(target_arch = "wasm32")]
mod bitmap;
#[cfg(target_arch = "wasm32")]
mod clipboard;
#[cfg(target_arch = "wasm32")]
mod field;
#[cfg(all(target_arch = "wasm32", feature = "wgpu"))]
mod gpu;
#[cfg(target_arch = "wasm32")]
mod input;
#[cfg(target_arch = "wasm32")]
mod mirror;
#[cfg(target_arch = "wasm32")]
mod page;
#[cfg(target_arch = "wasm32")]
mod settings;
// Other systems compile it only for its tests.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
mod translate;

// The parts of the other hosts that know no window system. They name their system as `super::system`
// and the clock as `super::now`.
#[cfg(target_arch = "wasm32")]
#[path = "../capture.rs"]
#[allow(dead_code, reason = "a page tells changes by events")]
mod capture;
#[cfg(target_arch = "wasm32")]
#[path = "../graphics.rs"]
mod graphics;
#[cfg(target_arch = "wasm32")]
#[path = "../hardware.rs"]
#[allow(dead_code, reason = "a page has no decoder")]
mod hardware;
#[cfg(target_arch = "wasm32")]
#[path = "../renderer.rs"]
#[allow(dead_code, reason = "the page needs only a part")]
mod renderer;
#[cfg(target_arch = "wasm32")]
#[path = "../unseen.rs"]
mod unseen;
#[cfg(target_arch = "wasm32")]
#[path = "../video.rs"]
#[allow(dead_code, reason = "a page shows videos with its own elements")]
mod video;
#[cfg(target_arch = "wasm32")]
mod system {
    #[cfg(feature = "wgpu")]
    pub(super) use super::gpu;

    /// A page has no surfaces of its own, and no memory of a decoder.
    #[derive(Clone, Copy, Debug)]
    pub enum Nothing {}
    pub use Nothing as Surface;
    pub(super) use Nothing as Buffer;
    pub(super) use Nothing as Importer;
    pub(super) type HardwarePicture<'a> = &'a Nothing;
    impl Nothing {
        pub fn size(&self) -> [u32; 2] {
            match *self {}
        }
        pub fn is_in_use(&self) -> bool {
            match *self {}
        }
        pub fn set_planes(&mut self, _: &crate::scene::Nv12<'_>) -> bool {
            match *self {}
        }
        pub fn import(
            &self,
            _: HardwarePicture<'_>,
        ) -> Result<Buffer, super::hardware::VideoError> {
            match *self {}
        }
    }
}
/// Seconds since the page started.
#[cfg(target_arch = "wasm32")]
pub(crate) fn now() -> f64 {
    let performance = web_sys::window().and_then(|window| window.performance());
    performance.map_or(0., |performance| performance.now() / 1e3)
}

#[cfg(target_arch = "wasm32")]
pub(crate) use clipboard::{open_url, read_clipboard};
#[cfg(target_arch = "wasm32")]
pub use graphics::GraphicsError;
#[cfg(target_arch = "wasm32")]
pub use page::{WebApp, WebBackend, WebCanvas, WebError, log_panics};
