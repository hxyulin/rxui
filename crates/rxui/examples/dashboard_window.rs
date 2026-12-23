//! A dense live dashboard: signals and settings in narrow side panels, charts over a
//! table of values, all fed 250 times a second by simulated samples.
use rxui::{
    CustomElement, Element, ElementInfo, UiError, custom,
    drawing::{LineCap, LineDraw, PaintSession},
    prelude::*,
    taffy::AlignItems,
};
use std::{
    collections::VecDeque,
    rc::Rc,
    time::{Duration, Instant},
};

const SIGNALS: usize = 60;
const CHARTS: usize = 4;
/// Shorter than a frame at 120 Hz, even when macOS delivers the timer 50% late.
const TICK: Duration = Duration::from_millis(4);
/// Samples across a chart.
const SHOWN: usize = 500;

struct ToggleRun;
impl Command for ToggleRun {}
struct ClearHistory;
impl Command for ClearHistory {}

/// One line over a grid, from -1 to 1.
#[derive(PartialEq)]
struct Plot(Rc<Vec<f32>>);
impl CustomElement for Plot {
    type State = ();
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }
    fn paint(
        &self,
        (): &(),
        element: &ElementInfo<'_>,
        paint: &mut PaintSession<'_, '_>,
    ) -> Result<(), UiError> {
        let b = element.content_bounds;
        let mut lines = Vec::with_capacity(self.0.len() + 5);
        for step in 0..=4 {
            let y = b.y + b.height * step as f32 / 4.;
            lines.push(LineDraw::new(
                [b.x, y],
                [b.x + b.width, y],
                [0.5, 0.5, 0.5, 0.25],
            ));
        }
        let point = |index: usize| {
            [
                b.x + b.width * index as f32 / (SHOWN - 1) as f32,
                b.y + b.height * (0.5 - self.0[index].clamp(-1., 1.) / 2.),
            ]
        };
        for index in 1..self.0.len() {
            lines.push(
                LineDraw::new(point(index - 1), point(index), element.color)
                    .width(1.5)
                    .cap(LineCap::Round),
            );
        }
        paint.draw_lines(&lines)?;
        Ok(())
    }
}

struct Dashboard {
    running: bool,
    ticks: u64,
    /// Time of the next sample.
    next: Instant,
    history: Vec<VecDeque<f32>>,
    selected: usize,
    filter: String,
    token: String,
    split: SplitPosition,
    gain: f32,
    table: ScrollHandle,
    signals: ScrollHandle,
}
impl Dashboard {
    fn new() -> Self {
        let mut dashboard = Self {
            running: true,
            ticks: 0,
            next: Instant::now(),
            history: vec![VecDeque::new(); SIGNALS],
            selected: 0,
            filter: String::new(),
            token: "secret-token".into(),
            split: SplitPosition::Fraction(0.55),
            gain: 1.,
            table: ScrollHandle::new(),
            signals: ScrollHandle::new(),
        };
        for _ in 0..SHOWN {
            dashboard.sample();
        }
        dashboard
    }
    fn sample(&mut self) {
        self.ticks += 1;
        let time = self.ticks as f32 * TICK.as_secs_f32();
        for (index, history) in self.history.iter_mut().enumerate() {
            let speed = 1. + index as f32 * 0.13;
            let value = (time * speed).sin() * 0.7 + (time * speed * 7.3).sin() * 0.2;
            if history.len() == SHOWN {
                history.pop_front();
            }
            history.push_back(value * self.gain);
        }
    }
    /// Takes the samples that are due after each tick until it is paused.
    fn schedule(&mut self, cx: &mut Context<'_, Self>) {
        cx.spawn(rxui::sleep(TICK), |s, _, cx| {
            if s.running {
                // A tick arrives late, and more than one sample may be due.
                while s.next <= Instant::now() {
                    s.sample();
                    s.next += TICK;
                }
                s.schedule(cx);
            }
        })
        .detach();
    }
    fn toggle(&mut self, cx: &mut Context<'_, Self>) {
        self.running = !self.running;
        if self.running {
            self.next = Instant::now();
            self.schedule(cx);
        }
    }
    fn value(&self, signal: usize) -> f32 {
        self.history[signal].back().copied().unwrap_or_default()
    }
}

fn name(signal: usize) -> String {
    let group = ["motor", "battery", "imu", "bus"][signal % 4];
    format!("{group}.channel_{signal:02}")
}
fn panel(title: &'static str) -> Element {
    column()
        .fill_height()
        .padding(8.)
        .gap(6.)
        .background(ThemeColor::Surface)
        .accessibility_role(SemanticRole::Group)
        .accessibility_label(title)
        .child(label(title).text_role(TextRole::Subheading))
}
/// A table row of the signal's name and three values.
fn line(height: f32, cells: [String; 4], role: SemanticRole) -> Element {
    let mut line = row()
        .fill_width()
        .height(height)
        .padding_x(8.)
        .gap(8.)
        .align_items(AlignItems::CENTER)
        .accessibility_role(SemanticRole::TableRow);
    for (cell, width) in cells.into_iter().zip([160., 64., 64., 64.]) {
        line = line.child(
            label(cell)
                .width(width)
                .text_overflow(TextOverflow::Ellipsis)
                .accessibility_role(role),
        );
    }
    line
}

impl View for Dashboard {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let height = cx.theme().sizes().row_height;
        let run = cx
            .command(ToggleRun, |s, _, cx| s.toggle(cx))
            .label(if self.running { "Pause" } else { "Resume" });
        let clear = cx
            .command(ClearHistory, |s, _, _| {
                s.history.iter_mut().for_each(VecDeque::clear);
            })
            .label("Clear history");

        let toolbar = row()
            .padding(8.)
            .gap(8.)
            .align_items(AlignItems::CENTER)
            .child(menu_button(cx, button("Capture"), || {
                Menu::new("Capture")
                    .item(MenuItem::from(&run))
                    .item(MenuItem::from(&clear))
            }))
            .child(
                label(if self.running { "Running" } else { "Paused" })
                    .key("state")
                    .color(ThemeColor::TextMuted),
            )
            .child(label(format!("{} samples", self.ticks)).key("samples"));

        let shown: Vec<_> = (0..SIGNALS)
            .filter(|signal| name(*signal).contains(&self.filter))
            .collect();
        let signals = panel("Signals")
            .width(180.)
            .child(
                text_input(self.filter.clone())
                    .fill_width()
                    .accessibility_label("Filter")
                    .placeholder("Filter")
                    .on_change(cx.listener(|s, e: &TextChangeEvent, _| {
                        s.filter.clone_from(&e.value);
                    })),
            )
            .child(virtual_list(
                shown.len(),
                height,
                &self.signals,
                cx,
                |index| {
                    let signal = shown[index];
                    button(name(signal))
                        .key(signal)
                        .list_row(self.selected == signal)
                        .on_click(cx.listener(move |s, _, _| s.selected = signal))
                },
            ));

        let mut charts = column()
            .fill_width()
            .fill_height()
            .padding(8.)
            .gap(8.)
            .accessibility_role(SemanticRole::Group)
            .accessibility_label("Charts");
        for pair in 0..CHARTS / 2 {
            let mut line = row().fill_width().flex_grow(1.).flex_basis(0.).gap(8.);
            for chart in [pair * 2, pair * 2 + 1] {
                let signal = (self.selected + chart) % SIGNALS;
                let samples = self.history[signal].iter().copied().collect();
                line = line.child(
                    column()
                        .key(chart)
                        .flex_grow(1.)
                        .flex_basis(0.)
                        .min_width(0.)
                        .fill_height()
                        .child(label(name(signal)).color(ThemeColor::TextMuted))
                        .child(
                            custom(Plot(Rc::new(samples)))
                                .fill_width()
                                .flex_grow(1.)
                                .color(ThemeColor::Accent)
                                .accessibility_role(SemanticRole::Image)
                                .accessibility_label(format!("Chart of {}", name(signal))),
                        ),
                );
            }
            charts = charts.child(line);
        }
        let rows = virtual_list(SIGNALS, height, &self.table, cx, |signal| {
            let value = self.value(signal);
            let low = self.history[signal].iter().copied().fold(0., f32::min);
            let high = self.history[signal].iter().copied().fold(0., f32::max);
            let cells = [value, low, high].map(|value| format!("{value:+.3}"));
            let [value, low, high] = cells;
            line(
                height,
                [name(signal), value, low, high],
                SemanticRole::TableCell,
            )
            .key(signal)
        });
        let table = column()
            .fill_width()
            .fill_height()
            .accessibility_role(SemanticRole::Table)
            .accessibility_label("Values")
            .child(
                line(
                    height,
                    ["Signal", "Now", "Low", "High"].map(str::to_owned),
                    SemanticRole::ColumnHeader,
                )
                .color(ThemeColor::TextMuted),
            )
            .child(rows);

        let settings = panel("Settings")
            .width(170.)
            .child(label("Gain").color(ThemeColor::TextMuted))
            .child(
                slider(self.gain)
                    .fill_width()
                    .range(0., 2.)
                    .accessibility_label("Gain")
                    .on_change(cx.listener(|s, e: &SliderEvent, _| s.gain = e.value)),
            )
            .child(label("Access token").color(ThemeColor::TextMuted))
            .child(
                text_input(self.token.clone())
                    .password(true)
                    .fill_width()
                    .accessibility_label("Access token")
                    .on_change(cx.listener(|s, e: &TextChangeEvent, _| {
                        s.token.clone_from(&e.value);
                    })),
            )
            .child(label("Selected").color(ThemeColor::TextMuted))
            .child(label(name(self.selected)).key("selected"))
            .child(label(format!("{:+.3}", self.value(self.selected))).key("value"));

        column()
            .fill_width()
            .fill_height()
            .background(ThemeColor::Background)
            .on_command(run)
            .on_command(clear)
            .child(toolbar)
            .child(
                row()
                    .fill_width()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_height(0.)
                    .child(signals)
                    .child(
                        split_column(charts, table)
                            .position(self.split)
                            .min_first(120.)
                            .min_second(80.)
                            .on_resize(cx.listener(|s, e: &ResizeEvent, _| s.split = e.position)),
                    )
                    .child(settings),
            )
    }
}
fn main() -> Result<(), ApplicationError> {
    let application = Application::new().theme(Theme::dark());
    #[cfg(feature = "devtools")]
    let application = application.inspector();
    application.run(|cx| {
        cx.set_keymap(Keymap::new().bind::<ToggleRun>(Shortcut::primary("r")));
        let root = cx.new(|cx| {
            let mut dashboard = Dashboard::new();
            dashboard.schedule(cx);
            dashboard
        });
        cx.open_window(
            WindowOptions::new()
                .title("RXUI — dashboard")
                .size(1100., 720.),
            root,
        )?;
        Ok(())
    })
}
