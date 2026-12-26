//! What Windows does with a window: sizes, screens, its own loops and its own menu.
use super::{Check, Checks};
use rxui::{Cx, Entity, Key, Spring, Ui, Value, View, WindowEvent, theme};
use std::time::Duration;

pub struct Shape {
    /// Where the square is, from 0 to 1. Each frame moves it.
    place: Value<f32>,
    is_right: bool,
    is_locked: Value<bool>,
    moved: Value<[f64; 2]>,
    edges: Check,
    held: Check,
    sizes: Check,
    scale: Check,
    menu: Check,
    fullscreen: Check,
    lock: Check,
}
impl Shape {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let page = Entity::new(Self {
            place: Value::new(0.),
            is_right: false,
            is_locked: Value::new(false),
            moved: Value::new([0.; 2]),
            edges: checks.judged(
                "edges",
                "Drag the edges and corners of the window, slowly and fast. No black or stretched parts show, and the right end of the blue line stays where it belongs.",
            ),
            held: checks.judged(
                "held",
                "Hold the title bar for a few seconds, and then an edge. The square below goes on smoothly.",
            ),
            sizes: checks.judged(
                "sizes",
                "Press Windows+Up, Windows+Left, minimize the window and open it again. It is sharp and complete each time.",
            ),
            scale: checks.judged(
                "scale",
                "Move the window to a screen with another scale, or change the scale in the settings. Texts are sharp and have the right size.",
            ),
            menu: checks.judged(
                "menu",
                "Press Alt+Space. The menu of the system opens at the title bar. Escape closes it.",
            ),
            fullscreen: checks.seen("fullscreen", "Press “Fullscreen” twice."),
            lock: checks.seen(
                "lock",
                "Press “Lock the pointer” and move the mouse. The pointer is hidden, and the numbers change. Escape ends it.",
            ),
        });
        page.update(|_, cx| Self::tick(cx));
        page
    }
    pub fn checks(&self) -> Vec<Check> {
        [
            &self.edges,
            &self.held,
            &self.sizes,
            &self.scale,
            &self.menu,
            &self.fullscreen,
            &self.lock,
        ]
        .map(Check::clone)
        .to_vec()
    }
    fn tick(cx: &mut Cx<'_, Self>) {
        cx.after(Duration::from_millis(1200), |this, cx| {
            this.is_right = !this.is_right;
            let to = f32::from(u8::from(this.is_right));
            this.place
                .animate_to(to, Spring::new(Duration::from_secs(1), 1.));
            Self::tick(cx);
        })
        .detach();
    }
    fn heard(&mut self, event: WindowEvent) {
        match event {
            WindowEvent::Fullscreen(true) => self.fullscreen.see("the window covers the screen"),
            WindowEvent::Lock(lock) => self.is_locked.set(lock.is_active()),
            WindowEvent::LockRefused => self.lock.see_wrong("the system refused the pointer"),
            _ => {}
        }
    }
}
impl View for Shape {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill_width()
            .gap(12.)
            .on_window(|this, event, _| this.heard(*event))
            .on_raw_motion(|this, event, _| {
                this.moved.set(event.delta);
                this.lock
                    .see("the mouse moved while the pointer was locked");
            })
            .on_key_capture(|this, e, cx| {
                if e.key == Key::Escape && this.is_locked.get() {
                    rxui::unlock_pointer();
                    cx.prevent_default();
                }
            })
            .show(|ui| {
                ui.row().gap(8.).show(|ui| {
                    ui.button("Fullscreen").on_click(|_, cx| {
                        if let Some(window) = cx.window() {
                            window.set_fullscreen(!window.is_fullscreen());
                        }
                    });
                    ui.button("Lock the pointer").on_click(|_, cx| {
                        if let Some(window) = cx.window() {
                            window.lock_pointer();
                        }
                    });
                    ui.text(|this, out| {
                        let [x, y] = this.moved.get();
                        write!(out, "{x:.0}, {y:.0}")
                    })
                    .monospace();
                });
                // It ends at the edge of the page.
                ui.block().fill_width().height(4.).background(theme::ACCENT);
                ui.canvas(|this, c| {
                    let [width, height] = c.size();
                    let way = (width - height).max(0.);
                    let place = [way * this.place.get(), 0., height, height];
                    c.fill_rect(place, 0., theme::TEXT);
                })
                .fill_width()
                .height(40.);
            });
    }
}
