//! Movement with springs: a value that moves, colors that change softly, and content that comes and
//! goes.
use rxui::{controls::*, *};
use std::time::Duration;

const DISC: f32 = 48.;

struct Movement {
    /// The middle of the disc.
    place: Value<[f32; 2]>,
    /// Seconds that a movement takes about.
    response: Value<f32>,
    damping: Value<f32>,
    is_open: Value<bool>,
}

impl Movement {
    fn new() -> Self {
        Self {
            place: Value::new([80., 80.]),
            response: Value::new(0.4),
            damping: Value::new(0.6),
            is_open: Value::new(false),
        }
    }
    fn setting(ui: &mut Ui<'_, Self>, name: &str, value: &Value<f32>, most: f32) {
        ui.row().gap(12.).align(Align::Center).show(|ui| {
            ui.label(name).width(80.);
            ui.add(slider(value).range(0.1, most).step(0.05))
                .fill_width()
                .accessibility_label(name);
            let value = value.clone();
            ui.text(move |_, out| write!(out, "{:.2}", value.get()))
                .tabular();
        });
    }
}

impl View for Movement {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(16.).gap(16.).fill_height().show(|ui| {
            ui.stack()
                .fill_height()
                .radius(theme::RADIUS_LARGE)
                .background(theme::SURFACE)
                .clip()
                .accessibility_label("Click to move the disc")
                .on_pointer_down(|this, e, _| {
                    let response = Duration::from_secs_f32(this.response.get());
                    let spring = Spring::new(response, this.damping.get());
                    this.place.animate_to(e.local, spring);
                })
                .show(|ui| {
                    ui.label("Click here")
                        .align_self(Align::Center, Align::Center)
                        .color(theme::TEXT_MUTED);
                    ui.block()
                        .width(DISC)
                        .height(DISC)
                        .radius(DISC / 2.)
                        .background(theme::ACCENT)
                        .pointer_events(false)
                        .bind_translate(|this| this.place.get().map(|at| at - DISC / 2.));
                });
            Self::setting(ui, "Response", &self.response, 1.5);
            Self::setting(ui, "Damping", &self.damping, 1.);
            ui.row().gap(8.).show(|ui| {
                for color in [theme::DANGER, theme::WARNING, theme::SUCCESS] {
                    ui.block()
                        .fill_width()
                        .height(40.)
                        .radius(theme::RADIUS)
                        .background(theme::CONTROL)
                        .hover_background(color)
                        .transition(Spring::default());
                }
            });
            ui.button("Details").on_click(|this, _| {
                this.is_open.update(|is_open| *is_open = !*is_open);
            });
            ui.when(
                |this| this.is_open.get(),
                |_, ui| {
                    ui.column()
                        .padding(12.)
                        .radius(theme::RADIUS)
                        .background(theme::SURFACE)
                        .transition(Spring::default())
                        .enter_from(Pose::FADED.with_offset([0., -8.]))
                        .exit_to(Pose::FADED)
                        .show(|ui| {
                            ui.label("With less motion in the system, nothing moves.");
                        });
                },
            );
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.animation").run(|cx| {
        let options = WindowOptions::new("Animation").size([520., 520.]);
        cx.open_window(options, &Entity::new(Movement::new()));
    })
}

#[test]
fn the_disc_moves_to_the_click() {
    let mut t = TestUi::new(Movement::new(), [520., 520.]);
    t.click_at([316., 116.]);
    t.advance(Duration::from_millis(100));
    let [x, _] = t.read(|this| this.place.get());
    assert!(x > 80. && x < 300., "{x}");
    t.advance(Duration::from_secs(3));
    assert_eq!(t.read(|this| this.place.get()), [300., 100.]);
    assert_eq!(t.warnings(), []);
}

#[test]
fn the_details_leave_after_their_movement() {
    let mut t = TestUi::new(Movement::new(), [520., 520.]);
    t.click("Details");
    t.advance(Duration::from_secs(2));
    assert_eq!(t.find(Find::containing("With less motion")).opacity, 1.);
    t.click("Details");
    t.advance(Duration::from_secs(2));
    assert!(!t.has(Find::containing("With less motion")));
}
