//! The dashboard in a canvas of a page.
//!
//! ```sh
//! node crates/rxui-slice/tests/browser/serve.mjs
//! ```
//!
//! This builds the page and prints its address. Without a parameter, the CPU draws. `?gpu` asks for
//! WebGPU or WebGL2, and `?controls` shows inputs, a combobox and a long list instead.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

#[path = "shared/controls.rs"]
mod controls;
#[path = "shared/dashboard.rs"]
mod dashboard;

#[cfg(target_arch = "wasm32")]
fn main() {
    use rxui_slice::{
        Entity, Rendering, ThemeMode,
        web::{WebCanvas, log_panics},
    };
    log_panics();
    let query = web_sys::window().and_then(|page| page.location().search().ok());
    let has = |name| query.as_ref().is_some_and(|query| query.contains(name));
    let canvas = WebCanvas::new("app")
        .font(include_bytes!(
            "../../rxui/tests/fonts/SourceSans3-Regular.otf"
        ))
        .theme_mode(ThemeMode::Dark)
        .background(rxui_slice::Color::rgb(23, 26, 33))
        .rendering(match has("gpu") {
            true => Rendering::Gpu,
            false => Rendering::Auto,
        });
    if has("controls") {
        return canvas.spawn(|| Entity::new(controls::Filtered::new(10_000)));
    }
    canvas.spawn(|| Entity::new(dashboard::Dashboard::new(40)));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("this example runs in a browser");
}
