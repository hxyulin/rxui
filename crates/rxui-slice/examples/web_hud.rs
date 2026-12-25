//! The HUD over a video of the page, which is an element below the canvas.
//!
//! ```sh
//! node crates/rxui-slice/tests/browser/serve.mjs
//! ```
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

#[path = "shared/hud.rs"]
mod hud;

#[cfg(target_arch = "wasm32")]
fn main() {
    use rxui_slice::{
        Entity,
        web::{WebCanvas, log_panics},
    };
    use wasm_bindgen::{JsCast, closure::Closure};
    log_panics();
    let hud = hud::Hud::new();
    let health = hud.health.clone();
    // Any code of the page can set values. The host sees it.
    let mut count = 0;
    let change = Closure::<dyn FnMut()>::new(move || {
        count += 1;
        health[count % health.len()].set(format!("HP {}", 100 + count % 300));
    });
    if let Some(page) = web_sys::window() {
        let run = change.as_ref().unchecked_ref();
        page.set_interval_with_callback_and_timeout_and_arguments_0(run, 100)
            .expect("a page has timers");
    }
    change.forget();
    WebCanvas::new("app")
        .font(include_bytes!(
            "../../rxui/tests/fonts/SourceSans3-Regular.otf"
        ))
        .above_page()
        .spawn(|| Entity::new(hud));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("this example runs in a browser");
}
