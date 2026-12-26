//! The HUD over a video of the page, which is an element below the canvas.
//!
//! ```sh
//! node crates/rxui/tests/browser/serve.mjs
//! ```
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

#[path = "hud.rs"]
mod hud;

#[cfg(target_arch = "wasm32")]
fn main() {
    use rxui::{
        Entity,
        web::{WebCanvas, log_panics},
    };
    use wasm_bindgen::{JsCast, closure::Closure};
    log_panics();
    let hud = hud::Hud::new();
    let battery = hud.battery.clone();
    // Any code of the page can set values. The canvas follows them.
    let change = Closure::<dyn FnMut()>::new(move || {
        let left = battery.get() - 0.001;
        battery.set(if left > 0. { left } else { 1. });
    });
    if let Some(page) = web_sys::window() {
        let run = change.as_ref().unchecked_ref();
        page.set_interval_with_callback_and_timeout_and_arguments_0(run, 100)
            .expect("a page has timers");
    }
    change.forget();
    WebCanvas::new("app")
        .font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .above_page()
        .spawn(|| Entity::new(hud));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("this example runs in a browser");
}
