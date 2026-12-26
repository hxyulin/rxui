//! Live values with charts, a table and settings, in panels that the user can move.
//!
//! ```sh
//! cargo run --release -p rxui --example dashboard
//! ```
use rxui::{controls::*, *};
use std::time::Duration;

/// Number of values that a chart shows.
const SAMPLES: usize = 600;

/// One measured value. A clone is a handle to the same one.
#[derive(Clone)]
struct Signal {
    name: &'static str,
    unit: &'static str,
    range: [f32; 2],
    now: Value<f32>,
    /// The least and the most since the start.
    limits: Value<[f32; 2]>,
    history: Series,
}

impl Signal {
    fn new(name: &'static str, unit: &'static str, range: [f32; 2]) -> Self {
        Self {
            name,
            unit,
            range,
            now: Value::new(range[0]),
            limits: Value::new([f32::INFINITY, f32::NEG_INFINITY]),
            history: Series::new(SAMPLES),
        }
    }
    fn push(&self, value: f32) {
        self.now.set(value);
        let [least, most] = self.limits.get();
        self.limits.set([least.min(value), most.max(value)]);
        self.history.push(value);
    }
}

/// What all panels share. A clone has the same values.
#[derive(Clone)]
struct Model {
    signals: ListValue<Signal>,
    /// The signals whose name has the text of the search.
    found: DerivedList<Signal>,
    search: Value<String>,
    selected: Selection,
    is_paused: Value<bool>,
    /// How many values a second.
    rate: Value<u32>,
    has_grid: Value<bool>,
    /// The place of the pointer in all charts.
    pointer: Value<Option<f32>>,
}

impl Model {
    fn new() -> Self {
        let signals = ListValue::from([
            Signal::new("Speed", "rpm", [0., 3000.]),
            Signal::new("Torque", "Nm", [-20., 20.]),
            Signal::new("Voltage", "V", [20., 28.]),
            Signal::new("Temperature", "°C", [20., 90.]),
            Signal::new("Current", "A", [0., 40.]),
            Signal::new("Pressure", "bar", [0., 8.]),
        ]);
        let search = Value::new(String::new());
        let found = signals.derive_list({
            let search = search.clone();
            move |rows| {
                let text = search.get().to_lowercase();
                rows.retain(|signal| signal.name.to_lowercase().contains(&text));
            }
        });
        Self {
            signals,
            found,
            search,
            selected: Selection::new(),
            is_paused: Value::new(false),
            rate: Value::new(30),
            has_grid: Value::new(true),
            pointer: Value::new(None),
        }
    }
}

/// The content of the window.
pub(crate) struct Dashboard {
    model: Model,
    dock: DockState,
    pause: Command,
    clear: Command,
    /// Number of values so far.
    step: Value<u32>,
    timer: Option<Task>,
    #[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
    rendering: Value<Rendering>,
    #[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
    error: Value<Option<String>>,
}

impl Dashboard {
    /// Starts without values. They arrive while a window shows it.
    pub fn new() -> Self {
        let model = Model::new();
        let left = DockNode::column(
            SplitPosition::Fraction(0.6),
            DockNode::tabs(["signals"]),
            DockNode::tabs(["settings"]),
        );
        let right = DockNode::column(
            SplitPosition::Fraction(0.68),
            DockNode::tabs(["charts"]),
            DockNode::tabs(["values"]),
        );
        let dock = DockState::new(DockNode::row(SplitPosition::Pixels(240.), left, right));
        let signals = DockPanel::new("Signals", &Entity::new(Signals(model.clone())));
        dock.add("signals", signals.icon(Icon::LIST));
        let charts = DockPanel::new("Charts", &Entity::new(Charts(model.clone())));
        dock.add("charts", charts.icon(Icon::LAYOUT_GRID).closable(false));
        let values = DockPanel::new("Values", &Entity::new(Values(model.clone())));
        dock.add("values", values.icon(Icon::COLUMNS_2));
        let settings = DockPanel::new("Settings", &Entity::new(Settings(model.clone())));
        dock.add("settings", settings.icon(Icon::SETTINGS));
        Self {
            model,
            dock,
            pause: Command::new("Pause").with_shortcut(Key::Char('p').with_command()),
            clear: Command::new("Clear").with_shortcut(Key::Char('k').with_command()),
            step: Value::new(0),
            timer: None,
            #[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
            rendering: Value::new(Rendering::Adaptive),
            #[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
            error: Value::default(),
        }
    }
    /// Takes one value of each signal. An application would get them from a device.
    fn sample(&mut self) {
        let step = self.step.get();
        self.model.signals.with(|signals| {
            for (i, signal) in signals.iter().enumerate() {
                let time = step as f32 / 30.;
                let slow = (time * (0.31 + 0.13 * i as f32) + i as f32).sin();
                let fast = (time * (2.3 + 0.7 * i as f32)).sin();
                let [least, most] = signal.range;
                let part = 0.5 + 0.34 * slow + 0.08 * fast;
                signal.push(least + part * (most - least));
            }
        });
        self.step.set(step + 1);
    }
    fn run(&mut self, cx: &mut Cx<'_, Self>) {
        if self.model.is_paused.get() {
            self.timer = None;
            return;
        }
        self.sample();
        let time = Duration::from_secs(1) / self.model.rate.get();
        self.timer = Some(cx.after(time, Self::run));
    }
    fn clear(&mut self) {
        self.step.set(0);
        self.model.signals.with(|signals| {
            for signal in signals {
                signal.history.clear();
                signal.limits.set([f32::INFINITY, f32::NEG_INFINITY]);
            }
        });
    }
}

impl View for Dashboard {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(Self::run);
        ui.on_unmount(|this, _| this.timer = None);
        ui.column()
            .fill()
            .background(theme::BACKGROUND)
            .on_command(&self.pause, |this, cx| {
                this.model.is_paused.toggle();
                this.run(cx);
            })
            .on_command(&self.clear, |this, _| this.clear())
            .show(|ui| {
                ui.row()
                    .padding(8.)
                    .gap(8.)
                    .align(Align::Center)
                    .background(theme::SURFACE)
                    .show(|ui| {
                        ui.button("")
                            .bind_text(|this, out| {
                                out.push(match this.model.is_paused.get() {
                                    true => "Go on",
                                    false => "Pause",
                                })
                            })
                            .bind_leading_icon(|this| match this.model.is_paused.get() {
                                true => Icon::PLAY,
                                false => Icon::PAUSE,
                            })
                            .command(&self.pause);
                        ui.button("Clear").command(&self.clear);
                        ui.spacer();
                        #[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
                        {
                            let rendering = segmented(&self.rendering)
                                .option(Rendering::Adaptive, "Adaptive")
                                .option(Rendering::Cpu, "CPU")
                                .option(Rendering::Gpu, "GPU")
                                .on_propose(ui, |this, choice, cx| {
                                    this.rendering.set(choice);
                                    this.error.set(None);
                                    cx.try_set_rendering(choice, |this, result, cx| {
                                        if let Err(error) = result
                                            && error != RenderingError::Superseded
                                        {
                                            this.rendering.set(cx.rendering());
                                            this.error.set(Some(error.to_string()));
                                        }
                                    });
                                });
                            ui.add(rendering)
                                .width(260.)
                                .accessibility_label("Renderer");
                            ui.text(|_, out| {
                                out.push(match Rendering::current() {
                                    Rendering::Gpu => "GPU active",
                                    _ => "CPU active",
                                })
                            })
                            .width(72.)
                            .color(theme::TEXT_MUTED);
                        }
                        ui.text(|this, out| match this.step.get() {
                            1 => out.push("1 value"),
                            count => write!(out, "{count} values"),
                        })
                        .width(96.)
                        .text_align(Align::End)
                        .color(theme::TEXT_MUTED)
                        .tabular();
                    });
                #[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
                ui.when_some(&self.error, |_, error, ui| {
                    ui.add(
                        callout(Tone::Danger, error).on_dismiss(ui, |this, _| this.error.set(None)),
                    );
                });
                ui.add(dock(&self.dock)).fill();
            });
    }
}

/// The names with a search. A click selects a signal in all panels.
struct Signals(Model);

impl View for Signals {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(8.).gap(8.).show(|ui| {
            ui.text_input(&self.0.search)
                .leading_icon(Icon::SEARCH)
                .placeholder("Search");
            ui.list(&self.0.found, theme::ROW_HEIGHT, |ui| {
                let row = ui.row().fill_height().align(Align::Center);
                row.padding_x(theme::ROW_PADDING).show(|ui| {
                    ui.text(|_, signal, out| out.push(signal.name)).fill_width();
                    ui.text(|_, signal, out| {
                        write!(out, "{:.1} ", signal.now.get())?;
                        out.color(theme::TEXT_MUTED).push(signal.unit)
                    })
                    .tabular();
                });
            })
            .selection(&self.0.selected)
            .fill_height()
            .accessibility_label("Signals");
        });
    }
}

/// The first four signals, two beside each other.
struct Charts(Model);

impl View for Charts {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let signals = self.0.signals.with(|rows| rows[..4].to_vec());
        ui.column().fill_height().padding(12.).gap(12.).show(|ui| {
            for pair in signals.chunks(2) {
                ui.row().fill_height().gap(12.).show(|ui| {
                    for signal in pair {
                        chart(ui, signal);
                    }
                });
            }
        });
    }
}

fn chart(ui: &mut Ui<'_, Charts>, signal: &Row<Signal>) {
    let signal = Signal::clone(signal);
    let column = ui.column().fill().gap(6.);
    column.show(|ui| {
        ui.row().gap(6.).show(|ui| {
            ui.label(signal.name).font_weight(600).fill_width();
            let (now, unit) = (signal.now.clone(), signal.unit);
            ui.text(move |_, out| write!(out, "{:.1} {unit}", now.get()))
                .tabular();
        });
        let name = signal.name;
        ui.canvas(move |this, c| draw(&this.0, &signal, c))
            .fill()
            .background(theme::SURFACE)
            .radius(theme::RADIUS)
            .on_pointer_move(|this, e, _| this.0.pointer.set(Some(e.local[0])))
            .on_hover(|this, is_over, _| {
                if !is_over {
                    this.0.pointer.set(None);
                }
            })
            .accessibility_role(Role::Image)
            .accessibility_label(format!("{name} over time"));
    });
}

/// The newest value is at the right edge.
fn draw(model: &Model, signal: &Signal, c: &mut Canvas) {
    let [width, height] = c.size();
    let [least, most] = signal.range;
    let muted = TextStyle::new(11., theme::TEXT_MUTED);
    if model.has_grid.get() {
        for part in 1..4 {
            let y = height * part as f32 / 4.;
            c.line([0., y], [width, y], Stroke::new(1., theme::DIVIDER));
        }
    }
    c.text([6., 4.], most, muted);
    c.text(
        [6., height - 4.],
        least,
        muted.align(Align::Start, Align::End),
    );
    let plot = Plot::new([0., 0., width, height], least..most).from_right();
    c.series(&signal.history, &plot, Stroke::new(1.5, theme::ACCENT));

    let Some(x) = model.pointer.get() else {
        return;
    };
    let sample = plot.sample_at(&signal.history, x);
    let Some((number, value)) = sample.and_then(|n| Some((n, signal.history.get(n)?))) else {
        return;
    };
    let at = plot.point(&signal.history, number, value);
    c.line([at[0], 0.], [at[0], height], Stroke::new(1., theme::BORDER));
    c.fill_circle(at, 3.5, theme::ACCENT);
    let side = if x > width / 2. {
        Align::End
    } else {
        Align::Start
    };
    let gap = if x > width / 2. { -8. } else { 8. };
    let text = TextStyle::new(12., theme::TEXT).font_weight(600);
    c.text(
        [at[0] + gap, 4.],
        format_args!("{value:.1}"),
        text.align(side, Align::Start),
    );
}

/// All signals as numbers.
struct Values(Model);

impl View for Values {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let number = |out: &mut Out, value: f32| match value.is_finite() {
            true => write!(out, "{value:.1}"),
            false => out.push("–"),
        };
        let values = table(&self.0.signals, theme::ROW_HEIGHT)
            .column(0, "Signal", Width::fill(120.), |_, signal, out| {
                out.push(signal.name)
            })
            .column(1, "Now", Width::fixed(80.), move |_, signal, out| {
                number(out, signal.now.get())
            })
            .align(Align::End)
            .column(2, "Least", Width::fixed(80.), move |_, signal, out| {
                number(out, signal.limits.get()[0])
            })
            .align(Align::End)
            .column(3, "Most", Width::fixed(80.), move |_, signal, out| {
                number(out, signal.limits.get()[1])
            })
            .align(Align::End)
            .column(4, "Unit", Width::fixed(60.), |_, signal, out| {
                out.push(signal.unit)
            })
            .selection(&self.0.selected);
        ui.add(values).fill().accessibility_label("Values");
    }
}

struct Settings(Model);

impl View for Settings {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(12.).gap(12.).show(|ui| {
            field("Values a second").show(ui, |ui| {
                ui.row().gap(8.).align(Align::Center).show(|ui| {
                    ui.add(slider(&self.0.rate).range(1, 60))
                        .fill_width()
                        .accessibility_label("Values a second");
                    ui.text(|this, out| write!(out, "{}", this.0.rate.get()))
                        .width(20.)
                        .text_align(Align::End)
                        .tabular();
                });
            });
            ui.add(checkbox(&self.0.has_grid, "Lines behind the charts"));
        });
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    App::new("org.example.dashboard")
        .rendering(Rendering::Adaptive)
        .run_window(
            WindowOptions::new("Dashboard")
                .size([1080., 720.])
                .min_size([680., 380.]),
            Dashboard::new(),
        )
}

#[test]
fn values_arrive_until_the_pause() {
    let mut t = TestUi::new(Dashboard::new(), [1080., 720.]);
    t.advance(Duration::from_millis(500));
    let count = t.read(|this| this.step.get());
    assert!(count > 10, "{count}");
    t.key(Key::Char('p').with_command());
    t.find("Go on");
    let paused = t.read(|this| this.step.get());
    assert!(t.read(|this| this.timer.is_none()));
    t.advance(Duration::from_secs(1));
    t.find(format!("{paused} values").as_str());
    t.click("Go on");
    t.advance(Duration::from_millis(100));
    assert!(t.read(|this| this.step.get()) > paused);
    assert_eq!(t.unnamed(), []);
    assert_eq!(t.warnings(), []);
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
#[test]
fn an_unavailable_gpu_leaves_the_current_choice_visible() {
    let mut t = TestUi::new(Dashboard::new(), [680., 380.]);
    t.click((Role::RadioButton, "GPU"));
    t.find("CPU active");
    assert_eq!(t.read(|this| this.rendering.get()), Rendering::Cpu);
    assert!(t.read(|this| this.error.get().is_some()));
    t.click((Role::RadioButton, "Adaptive"));
    assert!(t.read(|this| this.error.get().is_none()));
    assert!(t.warnings().is_empty());
}

#[test]
fn the_search_leaves_the_signals_that_match() {
    let mut t = TestUi::new(Dashboard::new(), [1080., 720.]);
    t.click((Role::TextInput, "Search"));
    t.write("tem");
    let list = t.find_all(Role::Option);
    assert_eq!(list.len(), 1);
}
