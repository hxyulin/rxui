//! Draws the dock in its states and in all looks into PNG files, with the CPU.
//!
//! ```sh
//! cargo run -p rxui-slice --example dock_pictures -- folder
//! ```
use rxui_slice::{
    Density, Entity, Find, Icon, Key, MenuItem, Role, TestPicture, TestUi, Theme, Themes, Ui,
    Value, View, controls::*, render::engine::Engine, theme,
};
use std::{fs::File, io::BufWriter, path::PathBuf, time::Duration};

const FILES: [&str; 6] = [
    "src/lib.rs",
    "src/menu.rs",
    "src/window.rs",
    "src/controls/tabs.rs",
    "src/controls/dock.rs",
    "README.md",
];
struct Files(Value<u32>);
impl View for Files {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(10.).gap(8.).show(|ui| {
            // The tabs of a page, to compare them with those of the dock.
            ui.add(tabs(&self.0).tab(0, "Project").tab(1, "Recent"))
                .fill_width()
                .accessibility_label("Files");
            for file in FILES {
                ui.label(file);
            }
        });
    }
}
struct Text(&'static str);
impl View for Text {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(self.0).padding(10.);
    }
}
struct Page {
    dock: DockState,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let empty = ui.content(|_, ui| {
            ui.column().padding(10.).show(|ui| {
                ui.add(callout(Tone::Neutral, "Open a file from the menu"));
            });
        });
        let run = ui.listener(|_, (), _| {});
        ui.column()
            .fill_width()
            .fill_height()
            .background(theme::BACKGROUND)
            .show(|ui| {
                ui.add(dock(&self.dock).empty(empty).tab_actions(move |name| {
                    match name.ends_with(".rs") {
                        true => vec![MenuItem::new("Run").icon(Icon::PLAY).on_click(run.clone())],
                        false => Vec::new(),
                    }
                }));
            });
    }
}
fn page() -> Entity<Page> {
    let sources = DockNode::tabs(["lib.rs", "menu.rs", "window.rs"]);
    let below = DockNode::tabs(["Terminal", "Problems"]);
    let editors = DockNode::column(SplitPosition::Fraction(0.62), sources, below);
    let files = DockNode::tabs(["Files", "Search"]);
    let dock = DockState::new(DockNode::row(SplitPosition::Pixels(230.), files, editors));
    dock.add(
        "Files",
        DockPanel::new("Files", &Entity::new(Files(Value::default())))
            .icon(Icon::FOLDER)
            .closable(false),
    );
    for (name, icon, text) in [
        ("Search", Icon::SEARCH, "Nothing found"),
        ("lib.rs", Icon::FILE_TEXT, "pub mod controls;"),
        ("menu.rs", Icon::FILE_TEXT, "pub struct Menu;"),
        ("window.rs", Icon::FILE_TEXT, "pub struct Window;"),
        ("Terminal", Icon::TERMINAL, "$ cargo test"),
        ("Problems", Icon::CIRCLE_ALERT, "No problems"),
    ] {
        let panel = DockPanel::new(name, &Entity::new(Text(text))).icon(icon);
        dock.add(name, panel.modified(name == "menu.rs"));
    }
    Entity::new(Page { dock })
}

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
            write(&folder.join(format!("d-{name}-{look}.png")), &t.picture(2.));
            assert_eq!(t.warnings(), []);
        };
        let start = |size| {
            let mut engine = Engine::new();
            engine.load_system_fonts();
            let page = page();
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
        let size = [860., 480.];
        let mut t = start(size);
        save("page", &mut t);
        assert_eq!(t.unnamed(), []);

        // The focus of the keyboard at a tab, and then the menu of it.
        t.click((Role::Tab, "lib.rs"));
        t.key(Key::Right);
        save("focus", &mut t);
        t.key(Key::Menu);
        save("menu", &mut t);

        // A tab over the side of another group, and over a strip.
        for (name, at) in [("beside", [820., 200.]), ("tab", [300., 12.])] {
            let mut t = start(size);
            t.grab((Role::Tab, "Problems"));
            let window = t.current();
            t.drag_to((window, at));
            save(name, &mut t);
        }

        let mut t = start([480., 300.]);
        t.click(Find::from((Role::Button, "All tabs")).nth(0));
        save("narrow", &mut t);

        let mut t = start([480., 300.]);
        t.update(|page, _| {
            for name in page.dock.layout().panels() {
                page.dock.close(name);
            }
        });
        t.settle();
        save("empty", &mut t);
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
