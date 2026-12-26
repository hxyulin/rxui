//! A HUD over live video, with raw keys and a locked pointer.
//!
//! W and S change the speed. A click locks the pointer, and the mouse then turns the view. Escape
//! gives the pointer back.
use rxui::*;

/// The size that the HUD is drawn for. It grows and shrinks with the window.
const SIZE: [f32; 2] = [1920., 1080.];
const PANEL: Color = Color::rgba(10, 16, 24, 190);
const LINE: Color = Color::rgba(160, 200, 230, 90);
const LIGHT: Color = Color::rgb(230, 240, 250);
const WEAK: Color = Color::rgb(150, 175, 195);
const GOOD: Color = Color::rgb(98, 214, 150);
const BAD: Color = Color::rgb(255, 120, 105);

/// The content of the window, above the video.
pub(crate) struct Hud {
    /// From 0 to 1. The program that knows it sets it.
    pub battery: Value<f32>,
    speed: Value<i32>,
    /// In degrees.
    heading: Value<f32>,
    is_locked: Value<bool>,
}

impl Hud {
    /// Looks to the north.
    pub fn new() -> Self {
        Self {
            battery: Value::new(0.8),
            speed: Value::new(0),
            heading: Value::new(0.),
            is_locked: Value::new(false),
        }
    }
    fn on_key(&mut self, e: &RawKeyEvent, cx: &mut Cx<'_, Self>) {
        if !e.is_pressed {
            return;
        }
        match e.code {
            KeyCode::Char('W') => self.speed.set((self.speed.get() + 1).min(20)),
            KeyCode::Char('S') => self.speed.set((self.speed.get() - 1).max(0)),
            KeyCode::Escape => {
                if let Some(window) = cx.window() {
                    window.unlock_pointer();
                }
            }
            _ => {}
        }
    }
}

impl View for Hud {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scaled(SIZE)
            .on_raw_key(Self::on_key)
            .on_pointer_down(|_, _, cx| {
                if let Some(window) = cx.window() {
                    window.lock_pointer();
                }
            })
            .on_window(|this, e, _| {
                if let WindowEvent::Lock(lock) = e {
                    this.is_locked.set(lock.is_active());
                }
            })
            .on_raw_motion(|this, e, _| {
                let heading = this.heading.get() + e.delta[0] as f32 * 0.1;
                this.heading.set(heading.rem_euclid(360.));
            })
            .show(|ui| {
                ui.canvas(compass)
                    .width(900.)
                    .height(90.)
                    .align_self(Align::Center, Align::Start)
                    .margin_top(40.)
                    .accessibility_role(Role::Image)
                    .accessibility_label("Compass");
                panel(ui, "Speed", Align::Start, |ui| {
                    ui.text(|this, out| {
                        write!(out, "{} ", this.speed.get())?;
                        out.color(WEAK).push("m/s")
                    })
                    .color(LIGHT)
                    .font_size(56.)
                    .font_weight(600)
                    .tabular();
                });
                panel(ui, "Battery", Align::End, |ui| {
                    let color = |this: &Hud| match this.battery.get() < 0.25 {
                        true => BAD,
                        false => GOOD,
                    };
                    ui.text(|this, out| write!(out, "{:.0} %", this.battery.get() * 100.))
                        .bind_color(color)
                        .font_size(56.)
                        .font_weight(600)
                        .tabular();
                    ui.stack()
                        .height(12.)
                        .radius(6.)
                        .background(LINE)
                        .show(|ui| {
                            ui.block()
                                .bind_width_fraction(|this| this.battery.get())
                                .height(12.)
                                .radius(6.)
                                .bind_background(color);
                        });
                });
                let help = ui.stack().align_self(Align::Center, Align::Center);
                help.pointer_events(false).show(|ui| {
                    ui.when(
                        |this| !this.is_locked.get(),
                        |_, ui| {
                            ui.label(
                                "Click to steer. W and S change the speed, and Escape ends it.",
                            )
                            .font_size(30.)
                            .color(LIGHT)
                            .padding(20.)
                            .radius(12.)
                            .background(PANEL);
                        },
                    );
                });
            });
    }
}

/// A box with a title at the lower left or lower right.
fn panel(ui: &mut Ui<'_, Hud>, title: &str, side: Align, show: impl FnOnce(&mut Ui<'_, Hud>)) {
    ui.column()
        .align_self(side, Align::End)
        .margin(40.)
        .width(320.)
        .padding(24.)
        .gap(8.)
        .radius(12.)
        .border(1.5)
        .border_color(LINE)
        .background(PANEL)
        .show(|ui| {
            ui.label(title).font_size(26.).color(WEAK);
            show(ui);
        });
}

/// A band with the directions around the heading.
fn compass(this: &Hud, c: &mut Canvas) {
    let [width, height] = c.size();
    let heading = this.heading.get();
    c.fill_rect([0., 0., width, height], 12., PANEL);
    let first = ((heading - 60.) / 15.).ceil() as i32;
    let last = ((heading + 60.) / 15.).floor() as i32;
    for step in first..=last {
        let degrees = step * 15;
        let x = width / 2. + (degrees as f32 - heading) / 120. * width;
        let degrees = degrees.rem_euclid(360);
        let name = match degrees {
            0 => "N",
            90 => "E",
            180 => "S",
            270 => "W",
            _ => "",
        };
        let long = if name.is_empty() { 14. } else { 24. };
        c.line([x, 0.], [x, long], Stroke::new(3., WEAK));
        let style = TextStyle::new(28., LIGHT).align(Align::Center, Align::End);
        if name.is_empty() && degrees % 45 == 0 {
            c.text([x, height - 14.], degrees, style);
        } else {
            c.text([x, height - 14.], name, style.font_weight(700));
        }
    }
    let middle = width / 2.;
    let mark = [[middle - 12., 0.], [middle + 12., 0.], [middle, 18.]];
    c.fill_polygon(&mark, GOOD);
}

/// Sends 60 moving pictures a second while the program runs. An application would get them from a
/// camera or a decoder.
#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn play(video: &video::VideoWriter, battery: &Writer<f32>) {
    use std::{thread, time::Duration};
    const WIDTH: usize = 640;
    const HEIGHT: usize = 360;
    let mut count = 0;
    loop {
        // Brightness for each pixel, and one color for each four.
        let light = |i: usize| {
            let [x, y] = [i % WIDTH, i / WIDTH];
            (60 + (x + y / 2 + count * 2) % 160 / 2 + y / 6) as u8
        };
        video.send(video::Picture {
            size: [WIDTH as u32, HEIGHT as u32],
            luma: (0..WIDTH * HEIGHT).map(light).collect(),
            chroma: [140, 112].repeat(WIDTH * HEIGHT / 4),
        });
        battery.set(1. - count as f32 / 6000. % 1.);
        count += 1;
        thread::sleep(Duration::from_millis(16));
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    App::new("org.example.hud").run(|cx| {
        let hud = Hud::new();
        let battery = hud.battery.writer();
        let (stream, video) = video::stream();
        std::thread::spawn(move || play(&video, &battery));
        // The video fills the window below the view.
        let options = WindowOptions::new("HUD").size([1280., 720.]).video(stream);
        cx.open_window(options, &Entity::new(hud));
    })
}

#[test]
fn raw_keys_change_the_speed() {
    let mut t = TestUi::new(Hud::new(), [960., 540.]);
    for _ in 0..3 {
        t.raw_key(RawKeyEvent::new(KeyCode::Char('W'), true));
    }
    t.find("3 m/s");
}

#[test]
fn the_locked_mouse_turns_the_view() {
    let mut t = TestUi::new(Hud::new(), [960., 540.]);
    t.click_at([480., 270.]);
    t.window_event(WindowEvent::Lock(PointerLock::Locked));
    assert!(!t.has(Find::containing("Click to steer")));
    t.raw_motion(MotionEvent::new([-100., 0.], 0.));
    assert_eq!(t.read(|this| this.heading.get()), 350.);
    assert_eq!(t.warnings(), []);
}
