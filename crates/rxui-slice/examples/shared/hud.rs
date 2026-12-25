//! A HUD for the examples.
use rxui_slice::{Align, Ui, Value, View, scene::Color};

/// Eight panels with a shadow, a bar of 13 cells and six numbers.
pub struct Hud {
    pub health: Vec<Value<String>>,
    pointer: Value<String>,
    clicks: Value<i32>,
}
impl Hud {
    pub fn new() -> Self {
        Self {
            health: (0..8).map(|i| Value::new(format!("HP {i}"))).collect(),
            pointer: Value::default(),
            clicks: Value::new(0),
        }
    }
}
impl View for Hud {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // One entry in the scene scales the whole HUD to the window.
        ui.scaled([1920., 1080.])
            .on_pointer_move(|this, event, _| {
                let [x, y] = event.position;
                this.pointer.set(format!("{x:.0}, {y:.0}"));
            })
            .show(|ui| {
                ui.column().padding(30.).gap(750.).show(|ui| {
                    for panels in self.health.chunks(4) {
                        ui.row().gap(60.).show(|ui| {
                            for health in panels {
                                panel(ui, health);
                            }
                        });
                    }
                });
                ui.row()
                    .align_self(Align::Start, Align::Start)
                    .offset([850., 500.])
                    .gap(12.)
                    .show(|ui| {
                        ui.button("Reset")
                            .padding(8.)
                            .radius(6.)
                            .background(Color::rgba(34, 46, 60, 230))
                            .hover_background(Color::rgba(70, 90, 120, 255))
                            .on_click(|this, _| this.clicks.update(|n| *n += 1));
                        ui.label(&self.clicks).width(40.);
                        ui.label(&self.pointer).width(120.).tabular();
                    });
            });
    }
}
fn panel(ui: &mut Ui<'_, Hud>, health: &Value<String>) {
    ui.column()
        .width(400.)
        .height(120.)
        .padding(10.)
        .gap(8.)
        .radius(8.)
        .border(0.75)
        .border_color(Color::rgba(128, 153, 182, 90))
        .background(Color::rgba(14, 22, 34, 231))
        .shadow(rxui_slice::Shadow::new(Color::rgba(0, 0, 0, 120)).blur(8.))
        .show(|ui| {
            let label = ui.label(health).font_size(22.).font_weight(600).tabular();
            label.width(200.).height(28.);
            ui.row().gap(3.).show(|ui| {
                for i in 0..13 {
                    let alpha = if i < 8 { 255 } else { 60 };
                    ui.block()
                        .width(26.)
                        .height(12.)
                        .radius(1.)
                        .background(Color::rgba(91, 160, 255, alpha));
                }
            });
            ui.row().gap(6.).show(|ui| {
                for i in 0..5 {
                    ui.stack()
                        .width(66.)
                        .height(30.)
                        .radius(4.)
                        .background(Color::rgba(34, 46, 60, 255))
                        .show(|ui| {
                            ui.label(format!("{}", 400 + i)).font_size(19.);
                        });
                }
            });
        });
}
