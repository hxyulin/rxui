//! Draws the examples into the PNG files of `docs/images`, with the CPU and the fonts of this
//! computer.
//!
//! ```sh
//! cargo run -p rxui --example example_pictures -- docs/images
//! ```
#![allow(dead_code, reason = "the examples have a `main` of their own")]
use rxui::{Entity, Find, Key, Role, TestPicture, TestUi, View, render::engine::Engine};
use std::{fs::File, io::BufWriter, path::PathBuf, time::Duration};

#[path = "../examples/chat.rs"]
mod chat;
#[path = "../examples/code_editor/main.rs"]
mod code_editor;
#[path = "../examples/command_palette.rs"]
mod command_palette;
#[path = "../examples/dashboard.rs"]
mod dashboard;
#[path = "../examples/gallery/main.rs"]
mod gallery;
#[path = "../examples/hud.rs"]
mod hud;
#[path = "../examples/images.rs"]
mod images;

type Ui<V> = TestUi<V, Engine>;

fn main() {
    let folder = std::env::args().nth(1);
    let folder = PathBuf::from(folder.expect("the first argument is a folder"));
    let save = |name: &str, picture: TestPicture| {
        write(&folder.join(format!("{name}.png")), &picture);
    };

    for look in ["Light", "Dark"] {
        let mut t = start(&Entity::new_with(gallery::Gallery::new), [1120., 760.]);
        t.click(look);
        let name = |page: &str| format!("gallery-{page}-{}", look.to_lowercase());
        save(&name("controls"), shot(&mut t));
        t.click("Empty the list…");
        save(&name("dialog"), shot(&mut t));
        t.key(Key::Escape);
        t.click((Role::Tab, "Data"));
        t.resize([1120., 384.]);
        t.click(Find::from(Role::TableRow).nth(3));
        save(&name("data"), shot(&mut t));
        t.click((Role::Tab, "Dock"));
        t.resize([1120., 480.]);
        save(&name("dock"), shot(&mut t));
    }

    let mut t = start(&Entity::new(dashboard::Dashboard::new()), [1080., 720.]);
    t.advance(Duration::from_secs(20));
    t.click(Find::text("Torque").nth(0));
    save("dashboard", shot(&mut t));

    save(
        "chat",
        shot(&mut start(&Entity::new(chat::Chat::new()), [520., 480.])),
    );

    let mut t = start(&Entity::new(command_palette::App::new()), [720., 400.]);
    t.key(Key::Char('p').with_command().with_shift());
    t.write("the");
    save("command-palette", shot(&mut t));

    let text = code_editor::editor::sample(100_000);
    let mut t = start(
        &Entity::new(code_editor::editor::Editor::new(text)),
        [720., 300.],
    );
    t.click_at([200., 60.]);
    t.key(Key::Down.with_shift());
    t.key(Key::Down.with_shift());
    save("code-editor", shot(&mut t));

    let mut t = start(&Entity::new(images::Pictures::new()), [840., 480.]);
    t.finish_tasks();
    save("images", shot(&mut t));

    save(
        "hud",
        shot(&mut start(&Entity::new(hud::Hud::new()), [960., 540.])),
    );
}

fn start<V: View>(view: &Entity<V>, size: [f32; 2]) -> Ui<V> {
    let mut engine = Engine::new();
    engine.load_system_fonts();
    let mut t = TestUi::with_engine(view, size, engine);
    t.settle();
    t
}

/// The window after its animations.
fn shot<V: View>(t: &mut Ui<V>) -> TestPicture {
    t.advance(Duration::from_secs(1));
    t.picture(2.)
}

fn write(path: &std::path::Path, picture: &TestPicture) {
    let file = BufWriter::new(File::create(path).expect("the folder exists"));
    let [width, height] = picture.size;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::High);
    let mut writer = encoder.write_header().expect("the header is right");
    writer
        .write_image_data(&picture.pixels)
        .expect("the size fits");
}
