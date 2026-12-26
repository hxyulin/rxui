//! Draws the pages of the inspector into PNG files, with the CPU.
//!
//! ```sh
//! cargo run -p rxui --features devtools --example inspector_pictures -- folder
//! ```
#[path = "shared/data_page.rs"]
mod data_page;

use data_page::Page;
use rxui::{
    Entity, Find, Key, ListValue, Role, TestPicture, TestUi, Theme, Themes, Ui, View, inspector,
    render::engine::Engine,
};
use std::{
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    time::Duration,
};

fn main() {
    let folder = std::env::args().nth(1);
    let folder = PathBuf::from(folder.expect("the first argument is a folder"));
    inspector::install();
    for (look, theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
        let mut engine = Engine::new();
        engine.load_system_fonts();
        let page = Page::new();
        page.update(|_, cx| cx.set_themes(Themes::new(theme.clone(), theme.clone())));
        let mut t = TestUi::with_engine(&page, [860., 440.], engine);
        t.settle();
        let app = t.current();
        let save = |name: &str, t: &mut TestUi<Page, Engine>| {
            // Animations end.
            t.advance(Duration::from_secs(1));
            write(&folder.join(format!("{name}-{look}.png")), t.picture(2.));
        };
        for row in ["README.md", "Cargo.toml"] {
            t.click(Find::from(row).inside(Role::Table));
        }
        t.key(Key::Char('i').with_command().with_shift());
        let tool = t.windows().into_iter().find(|id| *id != app);
        let tool = tool.expect("the inspector is open");
        t.switch_to(tool);
        t.click((Role::Button, "Pick element"));
        t.switch_to(app);
        t.click((Role::TreeItem, "Cargo.toml"));
        save("mark", &mut t);
        t.switch_to(tool);
        save("elements", &mut t);
        for page in ["Values", "Updates"] {
            t.click(Find::containing(page).inside(Role::TabList));
            save(&page.to_lowercase(), &mut t);
        }
        t.key(Key::Char('i').with_command().with_shift());
        problems(&folder, look);
    }
}
/// A view with mistakes, in a window with the theme of the last one.
struct Mistakes(ListValue<u32>);
impl View for Mistakes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(12.).gap(8.).show(|ui| {
            ui.row().gap(8.).show(|ui| {
                ui.label("Measurements of today").width(200.);
                ui.button("Export").key("export");
            });
            ui.scroll().fill_width().fill_height().show(|ui| {
                ui.each(&self.0, |ui| {
                    ui.text(|_, row, out| write!(out, "Measurement {}", **row));
                });
            });
        });
    }
}
fn problems(folder: &Path, look: &str) {
    let mut engine = Engine::new();
    engine.load_system_fonts();
    let view = Entity::new(Mistakes((0..400).collect()));
    let mut t = TestUi::with_engine(&view, [260., 300.], engine);
    t.settle();
    let app = t.current();
    t.key(Key::Char('i').with_command().with_shift());
    let tool = t.windows().into_iter().find(|id| *id != app);
    t.switch_to(tool.expect("the inspector is open"));
    t.click(Find::containing("Problems").inside(Role::TabList));
    t.advance(Duration::from_secs(1));
    write(&folder.join(format!("problems-{look}.png")), t.picture(2.));
    t.click(Find::containing("button #export"));
    t.advance(Duration::from_secs(1));
    write(&folder.join(format!("problem-{look}.png")), t.picture(2.));
    t.switch_to(app);
    write(
        &folder.join(format!("problem-mark-{look}.png")),
        t.picture(2.),
    );
}
fn write(path: &Path, picture: TestPicture) {
    let [width, height] = picture.size;
    let file = BufWriter::new(File::create(path).expect("the folder exists"));
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("the file takes the header");
    writer
        .write_image_data(&picture.pixels)
        .expect("the file takes the pixels");
}
