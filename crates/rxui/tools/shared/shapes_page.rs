//! Long texts with few lines, texts on one baseline, and areas that cut at round corners.
use rxui::{Canvas, Color, Ellipsis, Entity, Ui, Value, View, theme};

const TEXT: &str = "A supply gives each channel its voltage. If one of them needs more current than \
                    its limit, the supply lowers the voltage of that channel and keeps the others.";
const PATH: &str = "/home/user/projects/measurements/2026/supply/channel-4/voltage-and-current.csv";

pub struct Shapes {
    name: Value<String>,
}
impl Shapes {
    pub fn new() -> Entity<Self> {
        Entity::new(Self {
            name: Value::new("Channel 4".into()),
        })
    }
}
impl View for Shapes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(20.).gap(20.).show(|ui| {
            ui.row().gap(20.).show(|ui| {
                for lines in 1..=3 {
                    ui.label(TEXT)
                        .width(220.)
                        .wrap()
                        .max_lines(lines)
                        .padding(8.)
                        .background(theme::SURFACE);
                }
            });
            ui.row().gap(20.).show(|ui| {
                for ellipsis in [Ellipsis::End, Ellipsis::Start, Ellipsis::Middle] {
                    ui.label(PATH)
                        .width(220.)
                        .max_lines(1)
                        .ellipsis(ellipsis)
                        .padding(8.)
                        .background(theme::SURFACE);
                }
            });
            ui.row()
                .gap(12.)
                .align_baseline()
                .padding(8.)
                .background(theme::SURFACE)
                .show(|ui| {
                    ui.label("Voltage").font_size(12.);
                    ui.label("12.4").font_size(40.);
                    ui.label("V").font_size(20.);
                    ui.text_input(&self.name).width(120.);
                    ui.button("Select");
                    ui.label("on one line");
                });
            ui.row().gap(20.).show(|ui| {
                ui.scroll()
                    .width(200.)
                    .height(150.)
                    .radius(24.)
                    .border(1.)
                    .border_color(theme::BORDER)
                    .show(|ui| {
                        for i in 0..12 {
                            ui.label(format!("Row {i}"))
                                .padding(6.)
                                .fill_width()
                                .background(if i % 2 == 0 {
                                    theme::ACCENT_SUBTLE
                                } else {
                                    theme::DANGER_SUBTLE
                                });
                        }
                    });
                stripes(ui, [24.; 4], 0.);
                stripes(ui, [70., 0., 30., 8.], 6.);
            });
        });
    }
}
/// Lines that a round clip cuts, inside of a border.
fn stripes(ui: &mut Ui<'_, Shapes>, radii: [f32; 4], border: f32) {
    ui.stack()
        .width(200.)
        .height(150.)
        .radii(radii)
        .border(border)
        .border_color(theme::ACCENT)
        .clip()
        .show(|ui| {
            ui.canvas(|_, c: &mut Canvas| {
                for i in 0..20 {
                    let color = [Color::hex(0xe0_5050), Color::hex(0x40_70c0)][i % 2];
                    c.fill_rect([i as f32 * 10., 0., 10., 150.], 0., color);
                }
            })
            .fill_width()
            .fill_height();
        });
}
