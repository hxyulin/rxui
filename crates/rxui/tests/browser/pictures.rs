//! Reference pictures of the same views using RXUI's CPU renderer.
#![allow(dead_code, reason = "each example also has a main function")]
use super::Signals;
use rxui::{
    Canvas, Checked, Color, Entity, Key, Role, Stroke, TestUi, View, render::engine::Engine,
};
use serde_json::{Value, json};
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

// Record the inputs alongside the CPU results. Chromium replays these same
// steps and compares its own text, control state, layout and pixels.
enum Step {
    Click(&'static str),
    Type(&'static str, &'static str),
    Enter,
    Grid,
    Waveform,
    EditDocument,
}

fn controls<V: View>(ui: &TestUi<V, Engine>) -> Vec<Value> {
    let mut controls = Vec::new();
    for (role, kind) in [
        (Role::Button, "button"),
        (Role::TextInput, "input"),
        (Role::TextArea, "textarea"),
        (Role::CheckBox, "checkbox"),
        (Role::Switch, "switch"),
        (Role::Slider, "range"),
    ] {
        for el in ui.find_all(role) {
            controls.push(json!({
                "kind": kind, "name": el.name, "rect": el.rect, "invalid": el.is_invalid,
                "checked": el.checked.map(|c| c == Checked::Yes), "number": el.number,
                "disabled": el.is_disabled, "placeholder": el.placeholder,
            }));
        }
    }
    controls
}

fn record<V: View>(
    folder: &Path,
    mut ui: TestUi<V, Engine>,
    steps: &[(&str, &[Step])],
) -> Vec<Value> {
    let mut trace = Vec::new();
    for &(name, inputs) in steps {
        let mut actions = Vec::new();
        for input in inputs {
            actions.push(match *input {
                Step::Click(button) => {
                    ui.click((Role::Button, button));
                    json!(["click", "button", button])
                }
                Step::Type(field, text) => {
                    ui.click((Role::TextInput, field));
                    ui.write(text);
                    json!(["type", field, text])
                }
                Step::Enter => {
                    ui.key(Key::Enter);
                    json!(["enter"])
                }
                Step::Grid => {
                    ui.click((Role::CheckBox, "Grid"));
                    json!(["click", "checkbox", "Grid"])
                }
                Step::Waveform => {
                    ui.click((Role::Canvas, "Waveform"));
                    json!(["waveform"])
                }
                Step::EditDocument => {
                    let sample = include_str!("sample.txt").trim_end();
                    ui.click(Role::TextArea);
                    ui.write(sample);
                    ui.click_at([20., 441.]);
                    json!(["edit", sample])
                }
            });
        }
        save(folder, name, &mut ui);
        let drawings: Vec<_> = ui.find_all(Role::Canvas).iter().map(|el| el.rect).collect();
        let focus = ui.focused().map(|el| {
            if el.role == Role::Dialog {
                "inside dialog".to_owned()
            } else {
                el.name
            }
        });
        trace.push(json!({
            "name": name, "actions": actions, "texts": ui.texts(), "controls": controls(&ui),
            "dialog": ui.has(Role::Dialog), "focus": focus, "drawings": drawings,
        }));
    }
    trace
}

pub(super) fn capture(folder: &Path) {
    use Step::{Click, EditDocument, Enter, Grid, Type, Waveform};
    let mut dark = start(Signals::new(rxui::ElementRef::new()));
    dark.window().set_theme(rxui::Theme::dark());
    let scenes = json!({
        "counter": record(folder, start(counter::Counter::default()), &[
            ("counter", &[]), ("counted", &[Click("More"), Click("More"), Click("Less")]),
        ]),
        "sign_up": record(folder, start(sign_up::SignUp::new()), &[
            ("sign_up", &[]), ("errors", &[Click("Sign up")]),
            ("rejected", &[Type("Name", "Ada"), Type("Email", "ada@example.org"), Type("Age", "x")]),
            ("welcome", &[Type("Age", "36"), Enter]), ("closed", &[Click("Close")]),
        ]),
        "tasks": record(folder, start(tasks::Tasks::new()), &[
            ("tasks", &[]), ("dialog", &[Click("Add…")]), ("done", &[Click("Cancel"), Click("Done")]),
        ]),
        "scratchpad": record(folder, start(scratchpad::Scratchpad::new()), &[("scratchpad", &[EditDocument])]),
        "dom_check": record(folder, start(Signals::new(rxui::ElementRef::new())), &[
            ("dom_check", &[]), ("no-grid", &[Grid]), ("inverted", &[Waveform]),
        ]),
        "dark": record(folder, dark, &[("dark", &[])]),
    });
    let trace = File::create(folder.join("native.json")).expect("create native trace");
    serde_json::to_writer_pretty(trace, &scenes).expect("write native trace");
}
