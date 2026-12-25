//! From values to pixels: a window that changes has to look like a new one, on each backend.
use super::{ARABIC, COLOR, FAMILY, Plain, SOURCE_SANS, Screen, assert_close, save};
use rxui_slice::{
    Align, Entity, Key, ListValue, Place, Ui, Value, View, Window,
    engine::Engine,
    scene::{Paint, VideoId},
};
use std::time::Duration;

const SIZE: [f32; 2] = [360., 300.];
const COLORS: [[f32; 4]; 3] = [
    [0.92, 0.94, 0.96, 1.],
    [0.16, 0.2, 0.26, 1.],
    [0.25, 0.55, 0.95, 1.],
];

struct Panel {
    title: Value<String>,
    open: Value<bool>,
    fade: Value<f32>,
    width: Value<f32>,
    rows: ListValue<Value<String>>,
    typed: Value<String>,
    popup: Value<bool>,
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let [text, surface, accent] = [0, 1, 2].map(Paint::theme);
        ui.column().padding(10.5).gap(6.).show(|ui| {
            ui.row()
                .padding(6.)
                .gap(8.)
                .radius(6.)
                .background(surface)
                .shadow(3., Paint::rgba(0, 0, 0, 160))
                .show(|ui| {
                    ui.label(&self.title).font_size(18.).color(text);
                    ui.button("Press").padding(4.).radius(4.).background(accent);
                });
            ui.when(&self.open, move |this, ui| {
                ui.row().opacity(&this.fade).background(accent).show(|ui| {
                    ui.label("Open ").color(text);
                    ui.label(&this.title).color(text);
                });
            });
            ui.block()
                .width(&self.width)
                .height(7.3)
                .radius(3.)
                .background(accent);
            ui.row().gap(6.).show(|ui| {
                ui.text_input(&self.typed)
                    .width(90.)
                    .placeholder("type")
                    .border(1.)
                    .border_color(accent)
                    .color(text);
                // The label is above the video.
                ui.stack()
                    .width(70.)
                    .height(32.)
                    .background(surface)
                    .show(|ui| {
                        ui.video(VideoId(1));
                        ui.label("live").color(text);
                    });
                ui.stack().show(|ui| {
                    ui.label("anchor").color(text);
                    let place = Place {
                        gap: 3.,
                        align: Align::Center,
                        ..Place::default()
                    };
                    ui.popup(&self.popup, place, move |this, ui| {
                        ui.column()
                            .padding(5.)
                            .radius(4.)
                            .background(surface)
                            .shadow(4., Paint::rgba(0, 0, 0, 160))
                            .show(|ui| {
                                ui.label(&this.title).color(text);
                                ui.block().fill_width().height(1.).background(accent);
                                ui.label("in a popup").color(text);
                            });
                    });
                });
            });
            ui.scroll().height(150.).width(300.).show(|ui| {
                ui.each(&self.rows, |ui| {
                    ui.row()
                        .gap(5.)
                        .bind_background(|this, row| match this.rows.is_selected(row) {
                            true => Paint::theme(2),
                            false => Paint::NONE,
                        })
                        .show(|ui| {
                            ui.text(|_, row, out| out.push(&row.get()))
                                .width(120.)
                                .color(Paint::theme(0));
                            ui.text(|_, row, out| out.number(row.with(String::len) as f64, 1))
                                .color(Paint::theme(0));
                        });
                });
            });
        });
    }
}

fn engine() -> Engine {
    let mut engine = Engine::new();
    for font in [SOURCE_SANS, ARABIC, COLOR] {
        engine.load_font(font.to_vec()).unwrap();
    }
    engine.set_family(FAMILY);
    engine
}
fn window(view: &Entity<Panel>, scale: f32) -> Window {
    let mut window = Window::new(view, SIZE, scale);
    window.set_colors([0.07, 0.09, 0.12, 1.], &COLORS);
    window
}
fn below(state: &mut u32, n: u32) -> u32 {
    // Xorshift.
    *state ^= *state << 13;
    *state ^= *state >> 17;
    *state ^= *state << 5;
    *state % n
}

type Screens = Vec<(&'static str, Box<dyn Screen>)>;
fn screens(size: [u32; 2]) -> Screens {
    let mut screens = super::screens(size);
    for (_, screen) in &mut screens {
        screen.video(VideoId(1), &Plain::new([64, 32], [120, 90, 160]).nv12());
    }
    screens
}
fn show(window: &mut Window, engine: &mut Engine, screens: &mut Screens) {
    window.frame(engine);
    let frame = window.scene();
    for (_, screen) in screens {
        screen.draw(&frame);
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_changed_window_has_the_pixels_of_a_new_one() {
    for scale in [1., 1.5, 2.] {
        let physical = SIZE.map(|v| (v * scale) as u32);
        let mut random = 77 + scale.to_bits();
        let r = &mut random;
        let names = [
            "Voltage",
            "AVA To",
            "سلام",
            "a long name that is cut",
            "x",
            "",
        ];
        let row = |r: &mut u32| Value::new(names[below(r, 6) as usize].to_owned());
        let view = Entity::new(Panel {
            title: Value::new("Title".into()),
            open: Value::new(false),
            fade: Value::new(0.6),
            width: Value::new(40.),
            rows: ListValue::new((0..30).map(|_| row(r))),
            typed: Value::default(),
            popup: Value::new(false),
        });
        let (mut old, mut text, mut old_screens) =
            (window(&view, scale), engine(), screens(physical));
        for step in 0..60 {
            match below(r, 8) {
                0 => view.read(|v| v.popup.update(|open| *open = !*open)),
                1 => {
                    old.text_committed(names[below(r, 6) as usize]);
                }
                2 => {
                    old.composition_changed("ab", 1);
                }
                3 => old.set_time(Duration::from_millis(step * 170)),
                n => {
                    let keys = [Key::Tab, Key::Left, Key::Backspace, Key::Home];
                    old.key_pressed(keys[n as usize - 4]);
                }
            }
            for _ in 0..=below(r, 3) {
                view.read(|v| {
                    let count = v.rows.len() as u32;
                    let at = below(r, count) as usize;
                    match below(r, 9) {
                        0 => v.title.set(format!("Title {}", below(r, 5000))),
                        1 => v.open.update(|open| *open = !*open),
                        2 => v.fade.set(below(r, 100) as f32 / 100.),
                        3 => v.width.set(below(r, 200) as f32 / 1.7),
                        4 => drop(v.rows.insert(at, row(r))),
                        5 if count > 5 => drop(v.rows.remove(at)),
                        6 => v
                            .rows
                            .select(v.rows.get(at).map(|row| rxui_slice::Row::id(&row))),
                        _ => {
                            let name = names[below(r, 6) as usize];
                            let text = format!("{name}{}", below(r, 900));
                            v.rows.get(at).unwrap().set(text);
                        }
                    }
                });
            }
            old.pointer_moved([below(r, 360) as f32, 200.]);
            old.wheel([0., below(r, 200) as f32 - 90.]);
            show(&mut old, &mut text, &mut old_screens);
            if step % 20 == 15 {
                // As after a frame that failed: a new backend gets everything again from the same engine.
                old_screens = screens(physical);
                old.invalidate_scene();
                show(&mut old, &mut text, &mut old_screens);
            }
            if step % 10 != 9 {
                continue;
            }
            let pictures: Vec<_> = old_screens.iter_mut().map(|(_, s)| s.read()).collect();
            if let [wgpu, metal] = &pictures[..] {
                assert_close("Metal", metal, "wgpu", wgpu, 1);
            }
            // The same content, written at once by a new engine to new backends. The next
            // steps continue with them.
            (text, old_screens) = (engine(), screens(physical));
            old.invalidate_scene();
            show(&mut old, &mut text, &mut old_screens);
            for ((name, screen), changed) in old_screens.iter_mut().zip(&pictures) {
                let new = screen.read();
                save(&format!("window-{scale}-{step}-{name}"), &new, physical);
                assert_close("the changed window", changed, name, &new, 0);
            }
        }
    }
}
