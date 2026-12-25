//! From values to pixels: a window that changes has to look like a new one, on each backend.
mod bars;
mod images;

use super::{ARABIC, COLOR, FAMILY, Plain, SOURCE_SANS, Screen, assert_close, save};
use rxui_slice::{
    Align, Color, Entity, Key, ListValue, Selection, Theme, Ui, Value, View,
    embed::Window,
    render::{
        cpu::{Cpu, CpuScene, CpuTarget, Format},
        engine::Engine,
        scene::{Backend, Frame},
        text::TextEngine,
    },
    video::VideoId,
};
use std::time::Duration;

const SIZE: [f32; 2] = [360., 300.];
const COLORS: [Color; 3] = [
    Color::rgb(235, 240, 245),
    Color::rgb(41, 51, 66),
    Color::rgb(64, 140, 242),
];

struct Panel {
    title: Value<String>,
    open: Value<bool>,
    fade: Value<f32>,
    width: Value<f32>,
    rows: ListValue<Value<String>>,
    selection: Selection,
    typed: Value<String>,
    popup: Value<bool>,
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let [text, surface, accent] = [0, 1, 2].map(Color::theme);
        ui.column().padding(10.5).gap(6.).show(|ui| {
            ui.row()
                .padding(6.)
                .gap(8.)
                .radius(6.)
                .background(surface)
                .shadow(rxui_slice::Shadow::new(Color::rgba(0, 0, 0, 160)).blur(6.))
                .show(|ui| {
                    ui.label(&self.title).font_size(18.).color(text);
                    ui.button("Press").padding(4.).radius(4.).background(accent);
                });
            ui.when(
                |this| this.open.get(),
                move |this, ui| {
                    ui.row().opacity(&this.fade).background(accent).show(|ui| {
                        ui.label("Open ").color(text);
                        ui.label(&this.title).color(text);
                    });
                },
            );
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
                        ui.video(&VideoId(1));
                        ui.label("live").color(text);
                    });
                ui.stack().show(|ui| {
                    ui.label("anchor").color(text);
                    ui.popup(&self.popup, move |this, ui| {
                        ui.column()
                            .padding(5.)
                            .radius(4.)
                            .background(surface)
                            .shadow(rxui_slice::Shadow::new(Color::rgba(0, 0, 0, 160)).blur(8.))
                            .show(|ui| {
                                ui.label(&this.title).color(text);
                                ui.block().fill_width().height(1.).background(accent);
                                ui.label("in a popup").color(text);
                            });
                    })
                    .distance(3.)
                    .align(Align::Center);
                });
            });
            ui.scroll().height(150.).width(300.).show(|ui| {
                ui.each(&self.rows, |ui| {
                    ui.row()
                        .gap(5.)
                        .bind_background(|this, row| match this.selection.is_selected(row) {
                            true => Color::theme(2),
                            false => Color::NONE,
                        })
                        .show(|ui| {
                            ui.text(|_, row, out| out.push(&row.get()))
                                .width(120.)
                                .color(Color::theme(0));
                            ui.text(|_, row, out| out.number(row.with(String::len) as f64, 1))
                                .color(Color::theme(0));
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
    let colors = COLORS.into_iter().enumerate();
    let theme = colors.fold(Theme::dark(), |theme, (i, color)| {
        theme.with_color(Color::theme(i as u32), color)
    });
    window.set_theme(theme);
    window.set_background(Color::rgb(18, 23, 31));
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
    let (size, glyphs) = (engine.texture_size(), engine.take_uploads());
    let frame = window.scene();
    for (_, screen) in screens {
        screen.glyphs(size, &glyphs);
        screen.draw(&frame);
    }
}

const TEXTS: [&str; 6] = [
    "Voltage",
    "AVA To",
    "سلام",
    "a long name that is cut",
    "x",
    "",
];
fn random_row(r: &mut u32) -> Value<String> {
    Value::new(TEXTS[below(r, 6) as usize].to_owned())
}
fn random_panel(r: &mut u32) -> Entity<Panel> {
    Entity::new(Panel {
        title: Value::new("Title".into()),
        open: Value::new(false),
        fade: Value::new(0.6),
        width: Value::new(40.),
        rows: ListValue::from_iter((0..30).map(|_| random_row(r))),
        selection: Selection::new(),
        typed: Value::default(),
        popup: Value::new(false),
    })
}
/// Some random input and changes of values.
fn change(view: &Entity<Panel>, old: &mut Window, r: &mut u32, step: u64) {
    match below(r, 8) {
        0 => view.read(|v| v.popup.update(|open| *open = !*open)),
        1 => {
            old.text_committed(TEXTS[below(r, 6) as usize]);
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
                4 => drop(v.rows.insert(at, random_row(r))),
                5 if count > 5 => drop(v.rows.remove(at)),
                6 => v
                    .selection
                    .set(v.rows.get(at).map(|row| rxui_slice::Row::id(&row))),
                _ => {
                    let name = TEXTS[below(r, 6) as usize];
                    let text = format!("{name}{}", below(r, 900));
                    v.rows.get(at).unwrap().set(text);
                }
            }
        });
    }
    old.pointer_moved([below(r, 360) as f32, 200.]);
    old.wheel([0., below(r, 200) as f32 - 90.]);
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn a_changed_window_has_the_pixels_of_a_new_one() {
    for scale in [1., 1.5, 2.] {
        let physical = SIZE.map(|v| (v * scale) as u32);
        let mut random = 77 + scale.to_bits();
        let r = &mut random;
        let view = random_panel(r);
        let (mut old, mut text, mut old_screens) =
            (window(&view, scale), engine(), screens(physical));
        for step in 0..60 {
            change(&view, &mut old, r, step);
            show(&mut old, &mut text, &mut old_screens);
            if step % 20 == 15 {
                // As after a frame that failed: a new backend gets everything again from the same engine.
                old_screens = screens(physical);
                old.invalidate_scene();
                text.upload_again();
                show(&mut old, &mut text, &mut old_screens);
            }
            if step % 10 != 9 {
                continue;
            }
            let pictures: Vec<_> = old_screens.iter_mut().map(|(_, s)| s.read()).collect();
            for ((name, _), picture) in old_screens.iter().zip(&pictures) {
                assert_close(name, picture, "wgpu", &pictures[0], 1);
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

/// Each frame changes one of up to three targets. It has to look as if it was drawn completely.
#[test]
fn a_frame_of_the_cpu_draws_all_that_changed() {
    for (scale, targets, seed) in [(1., 1, 3), (1.5, 2, 5), (2., 3, 7), (1., 3, 11)] {
        let size = SIZE.map(|v| (v * scale) as u32);
        let mut random = 1234 + seed;
        let r = &mut random;
        let view = random_panel(r);
        let (mut window, mut text) = (window(&view, scale), engine());
        let mut cpu = Cpu::new();
        cpu.set_video(VideoId(1), &Plain::new([64, 32], [120, 90, 160]).nv12())
            .unwrap();
        let mut scene = CpuScene::default();
        let stride = size[0] as usize * 4;
        let mut all = vec![vec![0u32; stride / 4 * size[1] as usize]; targets];
        for step in 0..150 {
            if step % 3 == 0 {
                change(&view, &mut window, r, step);
            } else {
                window.wheel([0., below(r, 60) as f32 - 25.]);
            }
            window.frame(&mut text);
            cpu.set_glyphs(text.texture_size(), &text.take_uploads())
                .unwrap();
            all.rotate_right(1);
            let (target, others) = all.split_at_mut(1);
            let frame = window.scene();
            let target = CpuTarget {
                pixels: bytemuck::cast_slice_mut(&mut target[0]),
                stride,
                format: Format::Bgra,
                age: if step < targets as u64 { 0 } else { targets },
                newest: others.first().map(|o| bytemuck::cast_slice(o)),
                is_layer: false,
            };
            let before = target.newest.map(<[u8]>::to_vec);
            cpu.draw(&mut scene, &frame, target).unwrap();
            let damage = scene.damage();
            // The same scene in a target of unknown content.
            let mut full = vec![0u32; all[0].len()];
            let again = Frame {
                writes: &[],
                data: &[],
                changed_spaces: &[],
                colors: None,
                ..frame
            };
            let target = CpuTarget {
                pixels: bytemuck::cast_slice_mut(&mut full),
                stride,
                format: Format::Bgra,
                age: 0,
                newest: None,
                is_layer: false,
            };
            let mut copy = scene.clone();
            cpu.draw(&mut copy, &again, target).unwrap();
            assert!(copy.damage().is_empty());
            for (i, (found, full)) in all[0].iter().zip(&full).enumerate() {
                let at = [i % size[0] as usize, i / size[0] as usize];
                assert_eq!(found, full, "step {step} at {at:?}, scale {scale}");
                // All that differs from the frame before is in the damage.
                if let Some(before) = &before
                    && step > 0
                    && before[i * 4..i * 4 + 4] != found.to_ne_bytes()
                {
                    let at = at.map(|v| v as i32);
                    let is_inside = damage.iter().any(|a| {
                        let [l, t, r, b] = a.0;
                        (l..r).contains(&at[0]) && (t..b).contains(&at[1])
                    });
                    assert!(is_inside, "step {step}: {at:?} is not in {damage:?}");
                }
            }
        }
    }
}

/// Several windows with one engine and one backend.
mod shared {
    use super::*;
    use crate::{CpuPicture, Offscreen};
    #[cfg(target_os = "macos")]
    use rxui_slice::render::metal::OffscreenTexture;
    use rxui_slice::render::text::{Fit, FontStyle};

    struct Shown<T: Offscreen> {
        window: Window,
        scene: <T::Gpu as Backend>::Scene,
        texture: T,
    }
    impl<T: Offscreen> Shown<T> {
        fn new(gpu: &mut T::Gpu, view: &Entity<Panel>, scale: f32) -> Self {
            let size = SIZE.map(|v| (v * scale) as u32);
            Self {
                window: window(view, scale),
                scene: Default::default(),
                texture: T::new(gpu, size),
            }
        }
        /// Returns how many instances were written.
        fn draw(&mut self, gpu: &mut T::Gpu, engine: &mut Engine) -> u32 {
            self.window.frame(engine);
            let glyphs = engine.take_uploads();
            gpu.set_glyphs(engine.texture_size(), &glyphs).unwrap();
            let frame = self.window.scene();
            (self.texture.draw(gpu, &mut self.scene, &frame)).instances
        }
    }
    fn panel(title: &str) -> Entity<Panel> {
        Entity::new(Panel {
            title: Value::new(title.to_owned()),
            open: Value::new(true),
            fade: Value::new(0.6),
            width: Value::new(40.),
            rows: ListValue::from_iter((0..30).map(|i| Value::new(format!("row {i}")))),
            selection: Selection::new(),
            typed: Value::new("typed".to_owned()),
            popup: Value::new(false),
        })
    }
    /// The picture of a window that has everything for itself.
    fn alone<T: Offscreen>(view: &Entity<Panel>, scale: f32) -> Vec<u8> {
        let mut gpu = T::gpu();
        let mut shown = Shown::<T>::new(&mut gpu, view, scale);
        shown.draw(&mut gpu, &mut engine());
        shown.texture.read(&mut gpu)
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a native GPU; run with -- --ignored"]
    fn windows_share_an_engine_and_its_textures_on_metal() {
        windows_share_an_engine_and_its_textures::<OffscreenTexture>();
    }
    #[test]
    fn windows_share_an_engine_and_its_textures_on_the_cpu() {
        windows_share_an_engine_and_its_textures::<CpuPicture>();
    }
    fn windows_share_an_engine_and_its_textures<T: Offscreen>() {
        let views = [panel("Voltage"), panel("Current")];
        // The first view is in two windows of different scale.
        let places = [(&views[0], 1.), (&views[0], 2.), (&views[1], 1.)];
        let mut gpu = T::gpu();
        let mut text = engine();
        let mut all = places.map(|(view, scale)| Shown::<T>::new(&mut gpu, view, scale));
        for shown in &mut all {
            assert!(shown.draw(&mut gpu, &mut text) > 0);
        }
        let check = |gpu: &mut T::Gpu, all: &mut [Shown<T>; 3], step: &str| {
            for (i, (view, scale)) in places.into_iter().enumerate() {
                let found = all[i].texture.read(gpu);
                assert!(found == alone::<T>(view, scale), "window {i} after {step}");
            }
        };
        check(&mut gpu, &mut all, "the start");

        // Two windows follow the value, and the third one has nothing to do.
        views[0].read(|v| v.title.set("Größe 77".into()));
        assert!(all[0].window.needs_frame() && all[1].window.needs_frame());
        assert!(!all[2].window.needs_frame());
        let written = [0, 1, 2].map(|i| all[i].draw(&mut gpu, &mut text));
        assert!(written[0] > 0 && written[1] > 0, "{written:?}");
        assert_eq!(written[2], 0);
        check(&mut gpu, &mut all, "a change");

        // Large glyphs fill the textures until the engine empties them.
        let mut out = Vec::new();
        for step in 0.. {
            assert!(step < 400, "the textures never fill");
            let style = FontStyle {
                size: 400. + step as f32 * 0.25,
                line_height: 500.,
                weight: 400,
                ..FontStyle::default()
            };
            text.glyphs("MW", &style, Fit::Line, 1., &mut out);
            if text.generation() > 0 {
                break;
            }
        }
        // Each window writes everything again in its next frame, whenever that is.
        assert!(all[0].draw(&mut gpu, &mut text) > 0);
        assert_eq!(all[0].draw(&mut gpu, &mut text), 0);
        assert!(all[1].draw(&mut gpu, &mut text) > 0);
        assert!(all[2].draw(&mut gpu, &mut text) > 0);
        check(&mut gpu, &mut all, "the textures were emptied");
        assert!(all.iter_mut().all(|s| s.draw(&mut gpu, &mut text) == 0));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a native GPU; run with -- --ignored"]
    fn a_new_backend_restores_all_windows_on_metal() {
        a_new_backend_restores_all_windows::<OffscreenTexture>();
    }
    #[test]
    fn a_new_backend_restores_all_windows_on_the_cpu() {
        a_new_backend_restores_all_windows::<CpuPicture>();
    }
    fn a_new_backend_restores_all_windows<T: Offscreen>() {
        let view = panel("Voltage");
        let mut gpu = T::gpu();
        let mut text = engine();
        let mut all = [1., 2.].map(|scale| Shown::<T>::new(&mut gpu, &view, scale));
        for shown in &mut all {
            shown.draw(&mut gpu, &mut text);
        }
        let before = all.each_ref().map(|s| s.texture.read(&mut gpu));
        gpu = T::gpu();
        text.upload_again();
        for (shown, before) in all.iter_mut().zip(before) {
            let size = shown.window.scene().size;
            shown.scene = Default::default();
            shown.texture = T::new(&mut gpu, size);
            shown.window.invalidate_scene();
            shown.draw(&mut gpu, &mut text);
            assert!(shown.texture.read(&mut gpu) == before);
        }
    }
}
