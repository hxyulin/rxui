//! The dashboard in a canvas of a page.
//!
//! ```sh
//! node crates/rxui/tests/browser/serve.mjs
//! ```
//!
//! This builds the page and prints its address. The CPU draws it. With `?gpu` in the address, it
//! is WebGPU or WebGL2.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

#[path = "dashboard.rs"]
mod dashboard;

#[cfg(target_arch = "wasm32")]
fn main() {
    use rxui::{
        Entity, Rendering,
        web::{WebCanvas, log_panics},
    };
    log_panics();
    let query = web_sys::window().and_then(|page| page.location().search().ok());
    let wants_gpu = query.is_some_and(|query| query.contains("gpu"));
    WebCanvas::new("app")
        .font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .rendering(match wants_gpu {
            true => Rendering::Gpu,
            false => Rendering::Auto,
        })
        .spawn(|| Entity::new(dashboard::Dashboard::new()));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("this example runs in a browser");
}
