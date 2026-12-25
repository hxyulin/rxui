//! Draws a table, a tree, a toolbar, menus and toasts in all looks into PNG files, with the CPU.
//!
//! ```sh
//! cargo run -p rxui-slice --example data_pictures -- folder
//! ```
#[path = "shared/data_page.rs"]
mod data_page;

use data_page::Page;
use rxui_slice::{
    Density, Find, Key, Role, TestPicture, TestUi, Theme, Themes, controls::*,
    render::engine::Engine,
};
use std::{fs::File, io::BufWriter, path::PathBuf, time::Duration};

fn main() {
    let folder = std::env::args().nth(1);
    let folder = PathBuf::from(folder.expect("the first argument is a folder"));
    for (look, theme, density) in [
        ("light", Theme::light(), Density::Balanced),
        ("dark", Theme::dark(), Density::Balanced),
        ("high-contrast", Theme::high_contrast(), Density::Balanced),
        ("compact", Theme::dark(), Density::Compact),
    ] {
        let save = |name: &str, t: &mut TestUi<Page, Engine>| {
            // Animations end.
            t.advance(Duration::from_secs(1));
            let picture = t.picture(2.);
            write(&folder.join(format!("b-{name}-{look}.png")), &picture);
        };
        let start = |size| {
            let mut engine = Engine::new();
            engine.load_system_fonts();
            let page = Page::new();
            page.update(|_, cx| {
                cx.set_themes(Themes {
                    light: theme.clone(),
                    dark: theme.clone(),
                    high_contrast: theme.clone(),
                });
                cx.set_density(density);
            });
            let mut t = TestUi::with_engine(&page, size, engine);
            t.settle();
            t
        };
        let mut t = start([860., 440.]);
        t.click((Role::TreeItem, "lib.rs"));
        t.click(Find::from("README.md").inside(Role::Table));
        t.key(Key::Up);
        t.update(|page, cx| {
            let undo = cx.listener(|_: &mut Page, (), _| {});
            let messages = [
                Toast::new("Copied"),
                Toast::new("Saved").tone(Tone::Success),
                Toast::new("main.rs was deleted").action("Undo", undo),
                Toast::new("The file could not be stored")
                    .tone(Tone::Danger)
                    .description("The disk is full. Remove something and try again, or choose another folder."),
            ];
            page.messages.extend(messages);
        });
        save("page", &mut t);

        let mut t = start([860., 440.]);
        // The header with the focus of the keyboard, and an open menu.
        t.click(Find::from("README.md").inside(Role::Table));
        t.key(Key::Tab.with_shift());
        t.update(|page, _| page.menu.set(true));
        t.settle();
        t.key(Key::Char('o'));
        t.key(Key::Right);
        save("menu", &mut t);

        // Too narrow for the toolbar and the table.
        let mut t = start([360., 440.]);
        t.click((Role::TreeItem, "src"));
        t.update(|page, _| page.widths[0].set(220.));
        t.click((Role::Button, "More"));
        t.hover((Role::MenuItem, "Share"));
        save("narrow", &mut t);

        let mut t = start([860., 440.]);
        t.click((Role::TreeItem, "lib.rs"));
        t.key(Key::Up);
        t.update(|page, _| page.menu_at.set(Some([120., 180.])));
        t.settle();
        t.key(Key::Char('g'));
        save("context", &mut t);
    }
}
fn write(path: &std::path::Path, picture: &TestPicture) {
    let file = BufWriter::new(File::create(path).expect("the folder exists"));
    let [width, height] = picture.size;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the header is right");
    writer
        .write_image_data(&picture.pixels)
        .expect("the size fits");
}
