//! The settings of the system, as far as a browser tells them. It does not tell the accent color.
use crate::{ColorScheme, SystemState, settings};
use std::cell::Cell;
use wasm_bindgen::{JsCast, closure::Closure};

const DARK: &str = "(prefers-color-scheme: dark)";
const CONTRAST: &str = "(prefers-contrast: more)";
const MOTION: &str = "(prefers-reduced-motion: reduce)";
const TRANSPARENCY: &str = "(prefers-reduced-transparency: reduce)";

/// All canvases of a page have the same settings, so the page follows them once and for ever.
pub(super) fn prepare() {
    thread_local! {
        static IS_READY: Cell<bool> = const { Cell::new(false) };
    }
    if IS_READY.replace(true) {
        return;
    }
    settings::on_first_use(|state, _| {
        state.set(read());
        let state = state.clone();
        let changed = Closure::<dyn Fn()>::new(move || state.set(read()));
        for query in [DARK, CONTRAST, MOTION, TRANSPARENCY] {
            if let Some(list) = list(query) {
                let run = changed.as_ref().unchecked_ref();
                list.add_event_listener_with_callback("change", run).ok();
                // Without a handle, the browser can drop it.
                std::mem::forget(list);
            }
        }
        changed.forget();
    });
}
fn list(query: &str) -> Option<web_sys::MediaQueryList> {
    web_sys::window()?.match_media(query).ok().flatten()
}
fn read() -> SystemState {
    let fits = |query| list(query).is_some_and(|list| list.matches());
    SystemState {
        color_scheme: Some(match fits(DARK) {
            true => ColorScheme::Dark,
            false => ColorScheme::Light,
        }),
        high_contrast: fits(CONTRAST),
        reduce_motion: fits(MOTION),
        reduce_transparency: fits(TRANSPARENCY),
        accent_color: None,
        text_percent: 100,
    }
}
