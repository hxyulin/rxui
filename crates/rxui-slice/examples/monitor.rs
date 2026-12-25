//! Numbers from another thread, with a chart and an alarm.
use rxui_slice::*;
use std::{thread, time::Duration};

const SAMPLES: usize = 600;

struct Reading {
    load: f32,
    has_alarm: bool,
}

struct Monitor {
    load: Series,
    last: Value<f32>,
    alarms: ListValue<String>,
    is_paused: Value<bool>,
}

impl Monitor {
    /// The thread gets a sender and ends with this view.
    fn new(cx: &mut Setup<Self>, source: impl FnOnce(Sender<Reading>)) -> Self {
        source(cx.sender(Self::receive));
        Self {
            load: Series::new(SAMPLES),
            last: Value::new(0.),
            alarms: ListValue::new(),
            is_paused: Value::new(false),
        }
    }
    fn receive(&mut self, reading: Reading, _: &mut Cx<'_, Self>) {
        if self.is_paused.get() {
            return;
        }
        self.load.push(reading.load);
        self.last.set(reading.load);
        if reading.has_alarm {
            self.alarms
                .insert(0, format!("Load of {:.0} %", reading.load));
        }
    }
}

impl View for Monitor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill_width()
            .fill_height()
            .padding(16.)
            .gap(12.)
            .show(|ui| {
                ui.row().gap(12.).align(Align::Center).show(|ui| {
                    ui.text(|this, out| write!(out, "{:.1} %", this.last.get()))
                        .font_size(28.)
                        .tabular()
                        .bind_color(|this| match this.last.get() > 90. {
                            true => theme::DANGER,
                            false => theme::TEXT,
                        });
                    ui.spacer();
                    ui.button("")
                        .bind_text(|this, out| {
                            out.push(if this.is_paused.get() {
                                "Go on"
                            } else {
                                "Pause"
                            })
                        })
                        .on_click(|this, _| {
                            this.is_paused.update(|is_paused| *is_paused = !*is_paused)
                        });
                });
                ui.canvas(|this, c| {
                    let [width, height] = c.size();
                    for part in 1..4 {
                        let y = height * part as f32 / 4.;
                        c.line([0., y], [width, y], Stroke::new(1., theme::BORDER));
                    }
                    let plot = Plot::new([0., 0., width, height], 0. ..100.).from_right();
                    c.series(&this.load, &plot, Stroke::new(2., theme::ACCENT));
                })
                .fill_width()
                .height(160.)
                .background(theme::SURFACE)
                .radius(theme::RADIUS)
                .accessibility_role(Role::Image)
                .accessibility_label("Load of the last minute");
                ui.label("Alarms").text_role(TextRole::Heading);
                ui.list(&self.alarms, 24., |ui| {
                    ui.text(|_, alarm, out| out.push(alarm));
                })
                .fill_height();
            });
    }
}

fn simulate(sender: Sender<Reading>) {
    thread::spawn(move || {
        for step in 0.. {
            let load = 50. + 45. * (step as f32 / 40.).sin();
            let reading = Reading {
                load,
                has_alarm: step % 250 == 60,
            };
            // The window is closed.
            if sender.send(reading).is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
}

fn main() -> Result<(), AppError> {
    App::new("org.example.monitor").run(|cx| {
        let monitor = Entity::new_with(|cx| Monitor::new(cx, simulate));
        cx.open_window(WindowOptions::new("Monitor").size([520., 480.]), &monitor);
    })
}

#[test]
fn readings_arrive_until_the_pause() {
    let mut sender = None;
    let monitor = Entity::new_with(|cx| Monitor::new(cx, |s| sender = Some(s)));
    let sender = sender.unwrap();
    let send = |load, has_alarm| assert!(sender.send(Reading { load, has_alarm }).is_ok());
    let mut t = TestUi::of(&monitor, [520., 480.]);
    send(95.5, true);
    t.settle();
    t.find("95.5 %");
    t.find("Load of 96 %");
    t.click("Pause");
    send(10., false);
    t.settle();
    t.find("95.5 %");
    assert_eq!(t.warnings(), []);
}
