//! Reference pictures of the same views using RXUI's CPU renderer.
#![allow(dead_code, reason = "each example also has a main function")]
use super::Signals;
use rxui::{Canvas, Color, Entity, Stroke, TestUi, View, render::engine::Engine};
use std::{fs::File, io::BufWriter, path::Path, time::Duration};

#[path = "../../examples/counter.rs"]
mod counter;
#[path = "../../examples/scratchpad.rs"]
mod scratchpad;
#[path = "../../examples/sign_up.rs"]
mod sign_up;
#[path = "../../examples/tasks.rs"]
mod tasks;

pub(super) fn waveform(model: &Signals, canvas: &mut Canvas<'_>) {
    let [width, height] = canvas.size();
    let pos = |[x, y]: [f64; 2]| [x as f32 * width / 680., y as f32 * height / 160.];
    if model.grid.get() {
        let grid = Stroke::new(0.5, Color::hex(0x223951));
        for x in (0..680).step_by(40) {
            canvas.line(pos([x as f64, 0.]), pos([x as f64, 160.]), grid);
        }
        for y in (0..160).step_by(40) {
            canvas.line(pos([0., y as f64]), pos([680., y as f64]), grid);
        }
    }
    let points: Vec<_> = super::samples(model.gain.get(), model.inverted.get())
        .map(pos)
        .collect();
    // Reuse the last point at a seam so the whole series is drawn.
    for start in (0..points.len() - 1).step_by(Canvas::MAX_POINTS - 1) {
        let end = points.len().min(start + Canvas::MAX_POINTS);
        canvas.polyline(&points[start..end], Stroke::new(1.5, Color::hex(0x55e5ce)));
    }
}

fn start<V: View>(view: V) -> TestUi<V, Engine> {
    let mut engine = Engine::new();
    engine.load_system_fonts();
    let mut ui = TestUi::with_engine(&Entity::new(view), [420., 460.], engine);
    ui.window().set_theme(rxui::Theme::light());
    ui.settle();
    ui
}

fn save<V: View>(folder: &Path, name: &str, ui: &mut TestUi<V, Engine>) {
    ui.advance(Duration::from_secs(1));
    let picture = ui.picture(1.);
    let file = File::create(folder.join(format!("{name}-cpu.png"))).expect("create reference");
    let [w, h] = picture.size;
    let mut encoder = png::Encoder::new(BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("PNG header")
        .write_image_data(&picture.pixels)
        .expect("write PNG");
}

pub(super) fn capture(folder: &Path) {
    save(folder, "counter", &mut start(counter::Counter::default()));
    let mut pad = start(scratchpad::Scratchpad::new());
    pad.click_at([50., 84.]);
    pad.write(include_str!("sample.txt").trim_end());
    pad.click_at([20., 441.]);
    save(folder, "scratchpad", &mut pad);
    let mut form = start(sign_up::SignUp::new());
    save(folder, "sign_up", &mut form);
    form.click("Sign up");
    save(folder, "errors", &mut form);
    let mut list = start(tasks::Tasks::new());
    save(folder, "tasks", &mut list);
    list.click("Add…");
    save(folder, "dialog", &mut list);
    let mut monitor = start(Signals::new(rxui::ElementRef::new()));
    save(folder, "dom_check", &mut monitor);
    monitor.window().set_theme(rxui::Theme::dark());
    save(folder, "dark", &mut monitor);
}
