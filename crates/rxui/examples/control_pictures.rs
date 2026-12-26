//! Draws the ready-made controls in their states with the CPU into PNG files.
//!
//! ```sh
//! cargo run -p rxui-slice --example control_pictures -- folder
//! ```
//!
//! It compiles the sources of the controls as its own code, and not those in the crate. So it does
//! not build if a control uses something that an application cannot use.
#![allow(
    dead_code,
    unused_imports,
    unreachable_pub,
    reason = "the page does not show everything that the controls have"
)]
// In these sources, `crate` is this example.
use rxui_slice::*;

#[path = "../src/controls/mod.rs"]
mod controls;
#[path = "shared/controls_states.rs"]
mod controls_states;
#[path = "shared/pictures.rs"]
mod pictures;

use controls_states::{Page, SIZE};
use std::path::PathBuf;

fn main() {
    let folder = std::env::args().nth(1);
    let folder = PathBuf::from(folder.expect("the first argument is a folder"));
    let mut engine = render::engine::Engine::new();
    engine.load_system_fonts();
    for (name, theme, density) in pictures::looks() {
        let page = Entity::new(Page::default());
        page.update(|_, cx| cx.set_density(density));
        let mut window = embed::Window::new(&page, SIZE, pictures::SCALE);
        window.set_theme(theme);
        let mut save = |window: &mut embed::Window, what: &str| {
            let path = folder.join(format!("a-{name}{what}.png"));
            pictures::save(&path, window, SIZE, &mut engine);
        };
        save(&mut window, "");
        page.update(|page, _| page.goes_on.set(false));
        // The focus is at the radio buttons after the switches, then at segments, and then at tabs.
        for (count, what) in [
            (6, "-radio"),
            (1, "-segmented"),
            (2, "-tabs"),
            (2, "-slider"),
        ] {
            for _ in 0..count {
                window.key_pressed(Key::Tab);
            }
            save(&mut window, what);
        }
        page.update(|page, _| page.shows_popups.set(true));
        save(&mut window, "-popups");
        // The first select is open, and then the combobox.
        window.pointer_moved([500., 60.]);
        window.pointer_pressed(PointerButton::Primary);
        window.pointer_released(PointerButton::Primary);
        window.key_pressed(Key::Down);
        save(&mut window, "-select");
        window.key_pressed(Key::Escape);
        window.key_pressed(Key::Tab);
        window.text_committed("er");
        save(&mut window, "-combobox");
    }
}
