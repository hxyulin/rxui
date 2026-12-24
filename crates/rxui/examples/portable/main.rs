//! One application for the desktop and the browser. `view.rs` holds all of it: tasks,
//! `sleep`, the clipboard and the theme. Only starting a host differs, below.
//!
//! Desktop: `cargo run -p rxui --example portable --features native,web`.
//! Browser: see `docs/web.md`.

#[cfg(any(target_arch = "wasm32", feature = "native"))]
mod view;

#[cfg(target_arch = "wasm32")]
fn main() {
    rxui::web::log_panics();
    // The browser exposes no system fonts to WebAssembly, so the page ships one.
    rxui::web::WebCanvas::new("rxui")
        .font(include_bytes!("../../tests/fonts/SourceSans3-Regular.otf").as_slice())
        .spawn(|cx| cx.new(view::Notes::open));
}

#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
fn main() -> Result<(), rxui::ApplicationError> {
    use rxui::{Application, WindowOptions};
    Application::new().run(|cx| {
        let notes = cx.new(view::Notes::open);
        cx.open_window(WindowOptions::new().title("Notes"), notes)?;
        Ok(())
    })
}

#[cfg(not(any(target_arch = "wasm32", feature = "native")))]
fn main() {
    eprintln!("on the desktop, portable needs the native feature");
}
