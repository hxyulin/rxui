//! A screen like that of one large dashboard application: navigation, tools, cards, charts, a
//! table with states, tabs, and content above other content.
use rxui_slice::{Align, Justify, ListValue, Role, Selection, Ui, Value, View, scene::Color};

const BACK: Color = Color::rgba(16, 18, 23, 255);
const CARD: Color = Color::rgba(27, 30, 38, 255);
const LINE: Color = Color::rgba(52, 57, 70, 255);
const WEAK: Color = Color::rgba(140, 148, 165, 255);
const BLUE: Color = Color::rgba(74, 134, 232, 255);
const STATES: [(&str, Color); 3] = [
    ("Healthy", Color::rgba(62, 166, 104, 255)),
    ("Slow", Color::rgba(214, 158, 46, 255)),
    ("Down", Color::rgba(209, 72, 72, 255)),
];
const TABS: [&str; 4] = ["Services", "Hosts", "Alerts", "Costs"];
const POINTS: usize = 96;

pub struct Service {
    pub name: String,
    pub state: Value<usize>,
    pub load: Value<f64>,
    pub delay: Value<f64>,
}
pub struct Card {
    pub name: &'static str,
    pub number: Value<f64>,
    /// From 0 to 1.
    pub bars: Value<Vec<f32>>,
}
pub struct Dashboard {
    pub cards: Vec<Card>,
    pub services: ListValue<Service>,
    pub selection: Selection,
    /// From 0 to 1.
    pub line: Value<Vec<f32>>,
    pub tab: Value<usize>,
    /// The blur of the shadows of cards, or zero for none.
    pub shadow: f32,
}
/// Numbers from 0 to 1 that look like a measurement.
pub fn wave(count: usize, start: usize) -> Vec<f32> {
    (start..start + count)
        .map(|i| {
            let x = i as f32;
            0.5 + 0.3 * (x * 0.13).sin() + 0.15 * (x * 0.71).sin()
        })
        .collect()
}
impl Dashboard {
    pub fn new(services: usize) -> Self {
        let names = ["Requests", "Errors", "Delay", "Memory", "Disk", "Cost"];
        Self {
            cards: (0..)
                .zip(names)
                .map(|(i, name)| Card {
                    name,
                    number: Value::new(i as f64 * 37.5 + 12.),
                    bars: Value::new(wave(24, i * 9)),
                })
                .collect(),
            services: ListValue::from_iter((0..services).map(|i| Service {
                name: format!("service-{i:03}"),
                state: Value::new(if i % 7 == 3 { 1 + i % 2 } else { 0 }),
                load: Value::new((i * 37 % 100) as f64),
                delay: Value::new((i * 91 % 400) as f64 / 10.),
            })),
            selection: Selection::new(),
            line: Value::new(wave(POINTS, 0)),
            tab: Value::new(0),
            shadow: 0.,
        }
    }
    /// A chart whose line is made of upright boxes, each from one point to the next.
    fn chart(&self, ui: &mut Ui<'_, Self>, [width, height]: [f32; 2]) {
        let step = width / (POINTS - 1) as f32;
        ui.stack()
            .width(width)
            .height(height)
            .clip()
            .accessibility_role(Role::Image)
            .accessibility_label("requests per second")
            .bind_accessibility_value(|this, out| {
                let last = this.line.with(|line| line.last().copied());
                out.number(f64::from(last.unwrap_or(0.)) * 100., 0)?;
                out.push(" % of the most")
            })
            .show(|ui| {
                for i in 0..5 {
                    ui.block()
                        .height(1.)
                        .offset([0., height * i as f32 / 4.])
                        .background(LINE);
                }
                for i in 0..POINTS - 1 {
                    let ends = move |line: &Vec<f32>| {
                        let [a, b] = [line[i], line[i + 1]].map(|v| (1. - v) * height);
                        (a.min(b), (a - b).abs() + 2.)
                    };
                    ui.block()
                        .width(step.max(2.))
                        .bind_height(move |this| this.line.with(|line| ends(line).1))
                        .bind_offset(move |this| {
                            [i as f32 * step, this.line.with(|line| ends(line).0)]
                        })
                        .background(BLUE);
                }
                // Above the lines.
                ui.label("requests per second")
                    .accessibility_hidden(true)
                    .align_self(Align::End, Align::Start)
                    .margin(8.)
                    .padding_x(6.)
                    .padding_y(2.)
                    .radius(4.)
                    .background(Color::rgba(16, 18, 23, 200))
                    .color(WEAK);
            });
    }
    fn table(&self, ui: &mut Ui<'_, Self>) {
        ui.row().gap(12.).padding_x(12.).padding_y(4.).show(|ui| {
            for (name, width) in [
                ("Service", 160.),
                ("State", 90.),
                ("Load", 80.),
                ("ms", 80.),
            ] {
                ui.label(name).width(width).color(WEAK);
            }
        });
        ui.list(&self.services, 28., |ui| {
            ui.row()
                .gap(12.)
                .padding_x(12.)
                .padding_y(4.)
                .align(Align::Center)
                .hover_background(LINE)
                .bind_background(|this, row| match this.selection.is_selected(row) {
                    true => BLUE,
                    false => Color::NONE,
                })
                .bind_accessibility_selected(|this, row| this.selection.is_selected(row))
                .on_click(|this, row, _| this.selection.select(row))
                .show(|ui| {
                    ui.text(|_, row, out| out.push(&row.name)).width(160.);
                    ui.row()
                        .width(90.)
                        .radius(9.)
                        .padding_x(8.)
                        .bind_background(|_, row| STATES[row.state.get()].1)
                        .show(|ui| {
                            ui.text(|_, row, out| out.push(STATES[row.state.get()].0));
                        });
                    ui.text(|_, row, out| {
                        out.number(row.load.get(), 0)?;
                        out.push(" %")
                    })
                    .width(80.)
                    .tabular();
                    ui.text(|_, row, out| out.number(row.delay.get(), 1))
                        .width(80.)
                        .tabular();
                });
        })
        .accessibility_label("Services");
    }
}
fn card(ui: &mut Ui<'_, Dashboard>, card: &Card, shadow: f32) {
    ui.stack()
        .fill_width()
        .accessibility_label(card.name)
        .show(|ui| {
            let color = if shadow > 0. { 140 } else { 0 };
            ui.column()
                .padding(12.)
                .gap(6.)
                .radius(8.)
                .shadow(rxui_slice::Shadow::new(Color::rgba(0, 0, 0, color)).blur(shadow * 2.))
                .clip()
                .border(1.)
                .border_color(LINE)
                .background(CARD)
                .show(|ui| {
                    ui.label(card.name).color(WEAK);
                    let number = card.number.clone();
                    ui.text(move |_, out| out.number(number.get(), 1))
                        .fill_width()
                        .font_size(24.)
                        .line_height(1.25)
                        .font_weight(600)
                        .tabular();
                    let bars = ui.row().gap(2.).height(32.).align(Align::End);
                    let bars = bars.accessibility_role(Role::Image);
                    bars.accessibility_label("History").show(|ui| {
                        for i in 0..24 {
                            ui.block()
                                .fill_width()
                                .height(card.bars.derive(move |bars| bars[i] * 32.))
                                .radius(1.)
                                .background(BLUE);
                        }
                    });
                });
            // It lies on the corner of the card.
            ui.label("live")
                .align_self(Align::End, Align::Start)
                .offset([6., -6.])
                .padding_x(6.)
                .radius(8.)
                .font_size(11.)
                .background(STATES[0].1);
        });
}
impl View for Dashboard {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().background(BACK).show(|ui| {
            ui.column()
                .width(180.)
                .padding(12.)
                .gap(4.)
                .background(CARD)
                .accessibility_label("Sections")
                .show(|ui| {
                    for i in 0..18 {
                        ui.row()
                            .padding(4.)
                            .gap(8.)
                            .radius(4.)
                            .hover_background(LINE)
                            .show(|ui| {
                                ui.block()
                                    .width(12.)
                                    .height(12.)
                                    .margin_top(4.)
                                    .radius(3.)
                                    .background(BLUE);
                                ui.label(format!("Section {i}")).fill_width();
                            });
                    }
                });
            ui.column().fill_width().padding(16.).gap(14.).show(|ui| {
                ui.row().gap(8.).align(Align::Center).show(|ui| {
                    ui.label("Overview")
                        .font_size(20.)
                        .line_height(1.4)
                        .font_weight(700)
                        .accessibility_role(Role::Heading);
                    ui.spacer();
                    for name in ["Refresh", "Share", "Export", "Range", "Filter", "Settings"] {
                        ui.button(name).background(CARD).radius(6.);
                    }
                });
                ui.row().gap(14.).show(|ui| {
                    for data in &self.cards {
                        card(ui, data, self.shadow);
                    }
                });
                ui.stack()
                    .padding(12.)
                    .radius(8.)
                    .border(1.)
                    .border_color(LINE)
                    .background(CARD)
                    .show(|ui| {
                        self.chart(ui, [1000., 180.]);
                    });
                let tabs = ui.row().gap(4.).accessibility_role(Role::TabList);
                tabs.accessibility_label("Tables").show(|ui| {
                    for (i, name) in TABS.into_iter().enumerate() {
                        ui.stack()
                            .padding_x(12.)
                            .padding_y(4.)
                            .radius(6.)
                            .bind_background(move |this| match this.tab.get() == i {
                                true => BLUE,
                                false => CARD,
                            })
                            .accessibility_role(Role::Tab)
                            .bind_accessibility_selected(move |this| this.tab.get() == i)
                            .on_click(move |this, _| this.tab.set(i))
                            .show(|ui| {
                                ui.label(name);
                            });
                    }
                });
                ui.column()
                    .fill_height()
                    .radius(8.)
                    .clip()
                    .border(1.)
                    .border_color(LINE)
                    .background(CARD)
                    .show(|ui| {
                        ui.part(|this, ui| match this.tab.get() {
                            0 => this.table(ui),
                            tab => {
                                ui.row().padding(24.).justify(Justify::Center).show(|ui| {
                                    ui.label(format!("No {} yet", TABS[tab].to_lowercase()))
                                        .color(WEAK);
                                });
                            }
                        });
                    });
            });
        });
    }
}
