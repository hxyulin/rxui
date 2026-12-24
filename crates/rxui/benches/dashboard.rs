//! Frames of a live dashboard: charts painted by a custom element, value tables, a
//! console, a bus frame list and a docked workspace, fed with synthetic samples from a
//! fixed seed. One view describes the whole window, as a small tool usually does.
//!
//! Every frame runs what the native host runs for one redraw and is timed by phase:
//! `update` (samples or input reach the model), `prepare` (`Ui::prepare`: view,
//! reconciliation and layout), `resources` (`UiPainter::prepare`), `encode` and
//! `submit`. `cpu` is their sum. `frame` adds a wait for the GPU to finish, so it is
//! longer than a frame that lets both overlap. Nothing is presented.
//!
//! Arguments that do not start with `--` select scenarios. `--frames <n>` changes the
//! frame count and `--paced` sleeps until each tick is due, as a display would, which
//! lets the processor lower its clock. `--system-fonts` adds the installed fonts, as the
//! native host does. Fallback searches then cost what they cost in an application, and
//! results depend on the machine's fonts. Set `RXUI_BENCH_LOOP=1` to repeat the selected
//! scenario forever, for attaching a sampling profiler.
use rxui::{
    CustomElement, CustomPrepare, Element, ElementInfo, ElementType, PointerEvent, PointerInput,
    ScrollHandle, UiError, UiPainter, custom,
    drawing::{
        FramebufferOptions, GraphicsContext, LineCap, LineDraw, LineJoin, PaintSession, Point2D,
        PointBuffer, PointBufferOptions, PolylineDraw, Rect, ShapeDraw, Trace, TraceSample,
        TraceSource, TraceView, Transform2D, wgpu,
    },
    prelude::*,
    taffy::prelude::{AlignItems, JustifyContent},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    hint::black_box,
    rc::Rc,
    time::{Duration, Instant},
};

/// One frame at 120 Hz.
const BUDGET_US: f64 = 1e6 / 120.;
const SCALE: f32 = 2.;
const VIEWPORT: [f32; 2] = [1280., 820.];
/// Samples per second of every trace.
const SAMPLE_HZ: u64 = 1000;
const INKS: [[f32; 4]; 4] = [
    [0.1, 0.7, 0.6, 1.],
    [0.6, 0.3, 0.9, 1.],
    [0.9, 0.5, 0.1, 1.],
    [0.2, 0.5, 0.9, 1.],
];

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    /// Uniform in -1..1.
    fn signed(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 52) as f64 - 1.
    }
}

/// Samples of one trace, oldest first, with time in microseconds.
#[derive(Default)]
struct History {
    samples: VecDeque<(u64, f32)>,
    /// Samples ever received, which identifies a version of this history.
    total: u64,
}
type Shared = Rc<RefCell<History>>;

#[derive(Clone, Copy, PartialEq)]
struct Window {
    start: u64,
    span: u64,
}

#[derive(Clone)]
struct Series {
    data: Shared,
    total: u64,
    ink: [f32; 4],
}
impl PartialEq for Series {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.data, &other.data) && self.total == other.total && self.ink == other.ink
    }
}

/// Lines of one chart over a grid.
#[derive(PartialEq)]
struct Plot {
    lines: Lines,
    series: Vec<Series>,
    window: Window,
    axis: [f32; 2],
    cursor: Option<f32>,
}
/// How charts turn samples into lines.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Lines {
    /// Reduces the visible samples to first, extrema and last per physical pixel and
    /// paints a line between each pair, all rebuilt whenever a sample arrives.
    #[default]
    Segments,
    /// Every retained sample in a point buffer.
    Points,
    /// Reduced points that stay on the GPU.
    Trace,
}
#[derive(Default)]
struct PlotState {
    prepared: Option<(Vec<Series>, Window, [f32; 5])>,
    lines: Vec<LineDraw>,
    points: Vec<Points>,
    traces: Vec<Trace>,
}
/// All samples of one trace, relative to the time of the first upload.
struct Points {
    buffer: PointBuffer,
    base: u64,
    sent: u64,
}
impl TraceSource for History {
    fn range(&self) -> std::ops::Range<u64> {
        self.total - self.samples.len() as u64..self.total
    }
    fn sample(&self, index: u64) -> TraceSample {
        let (t, v) = self.samples[(index - self.range().start) as usize];
        TraceSample::new(t as f64, v.into())
    }
}
impl Plot {
    fn view(&self, size: [f32; 2]) -> TraceView {
        let Window { start, span } = self.window;
        TraceView {
            x: [start as f64, (start + span) as f64],
            y: self.axis.map(f64::from),
            size_pixels: size,
        }
    }
    fn line(ink: [f32; 4]) -> PolylineDraw {
        PolylineDraw::new(ink)
            .width_pixels(1.8 * SCALE)
            .join(LineJoin::Round)
            .cap(LineCap::Round)
    }
}
fn visible(samples: &VecDeque<(u64, f32)>, window: Window) -> std::ops::Range<usize> {
    let end = window.start + window.span;
    samples.partition_point(|s| s.0 < window.start)..samples.partition_point(|s| s.0 <= end)
}
/// Emits first, extrema and last of every pixel bucket in time order.
fn reduce(
    samples: impl Iterator<Item = (u64, f32)>,
    bucket: impl Fn(u64) -> i64,
    mut emit: impl FnMut((u64, f32)),
) {
    let mut samples = samples.enumerate().peekable();
    while let Some(first) = samples.next() {
        let pixel = bucket(first.1.0);
        let (mut low, mut high, mut last) = (first, first, first);
        while let Some(&next) = samples.peek() {
            if bucket(next.1.0) != pixel {
                break;
            }
            if next.1.1 < low.1.1 {
                low = next;
            }
            if next.1.1 > high.1.1 {
                high = next;
            }
            last = next;
            samples.next();
        }
        let middle = if low.0 < high.0 {
            [low, high]
        } else {
            [high, low]
        };
        let mut previous = None;
        for (index, sample) in [first, middle[0], middle[1], last] {
            if previous != Some(index) {
                emit(sample);
                previous = Some(index);
            }
        }
    }
}
impl CustomElement for Plot {
    type State = PlotState;
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }
    fn prepare(
        &self,
        state: &mut PlotState,
        element: &ElementInfo<'_>,
        cx: &mut CustomPrepare<'_>,
    ) -> Result<(), UiError> {
        let b = element.content_bounds;
        let bounds = [b.x, b.y, b.width, b.height, cx.raster_scale];
        if state
            .prepared
            .as_ref()
            .is_some_and(|p| p.0 == self.series && p.1 == self.window && p.2 == bounds)
        {
            return Ok(());
        }
        state.prepared = Some((self.series.clone(), self.window, bounds));
        state.lines.clear();
        for i in 0..=4 {
            let x = b.x + i as f32 * b.width / 4.;
            let y = b.y + i as f32 * b.height / 4.;
            let grid = [1., 1., 1., 0.1];
            state
                .lines
                .push(LineDraw::new([x, b.y], [x, b.y + b.height], grid));
            state
                .lines
                .push(LineDraw::new([b.x, y], [b.x + b.width, y], grid));
        }
        let Window { start, span } = self.window;
        let [low, high] = self.axis;
        let pixels = f64::from(b.width * cx.raster_scale) / span as f64;
        for (index, series) in self.series.iter().enumerate() {
            let data = series.data.borrow();
            if self.lines == Lines::Trace {
                state.traces.resize_with(self.series.len(), Trace::new);
                let view = self.view([b.width, b.height].map(|v| v * cx.raster_scale));
                state.traces[index].prepare(cx.painter, cx.format, view, &*data)?;
                continue;
            }
            if self.lines == Lines::Points {
                if state.points.len() == index {
                    let options = PointBufferOptions::new(data.samples.len() + 1000).ring();
                    state.points.push(Points {
                        buffer: cx.painter.graphics().create_point_buffer(options)?,
                        base: data.samples[0].0,
                        sent: data.range().start,
                    });
                    cx.painter.prepare_points(cx.format)?;
                }
                let points = &mut state.points[index];
                let new = (data.total - points.sent) as usize;
                let new: Vec<_> = data
                    .samples
                    .range(data.samples.len() - new..)
                    .map(|&(t, v)| Point2D::new([(t - points.base) as f32, v]))
                    .collect();
                points.buffer.append(&new)?;
                points.sent = data.total;
                continue;
            }
            let mut previous: Option<[f32; 2]> = None;
            reduce(
                data.samples
                    .range(visible(&data.samples, self.window))
                    .copied(),
                |t| ((t - start) as f64 * pixels) as i64,
                |(t, v)| {
                    let end = [
                        b.x + ((t - start) as f64 / span as f64) as f32 * b.width,
                        b.y + (high - v) / (high - low) * b.height,
                    ];
                    state.lines.push(
                        LineDraw::new(previous.unwrap_or(end), end, series.ink)
                            .width(1.8)
                            .cap(LineCap::Round),
                    );
                    previous = Some(end);
                },
            );
        }
        Ok(())
    }
    fn paint(
        &self,
        state: &PlotState,
        element: &ElementInfo<'_>,
        paint: &mut PaintSession<'_, '_>,
    ) -> Result<(), UiError> {
        paint.draw_lines(&state.lines)?;
        let b = element.content_bounds;
        let bounds = Rect::new(b.x, b.y, b.width, b.height);
        if self.lines != Lines::Segments {
            let mut paint = paint.clipped(bounds)?;
            for (series, trace) in self.series.iter().zip(&state.traces) {
                trace.draw(&mut paint, bounds, Self::line(series.ink))?;
            }
            for (series, points) in self.series.iter().zip(&state.points) {
                let [low, high] = self.axis;
                let scale = [b.width / self.window.span as f32, -b.height / (high - low)];
                let start = self.window.start as f64 - points.base as f64;
                let transform = Transform2D([
                    scale[0],
                    0.,
                    0.,
                    scale[1],
                    b.x - start as f32 * scale[0],
                    b.y - high * scale[1],
                ]);
                paint.draw_polyline(&points.buffer, Self::line(series.ink).transform(transform))?;
            }
        }
        cursor(self.cursor, element, paint)
    }
}
fn cursor(
    at: Option<f32>,
    element: &ElementInfo<'_>,
    paint: &mut PaintSession<'_, '_>,
) -> Result<(), UiError> {
    if let Some(at) = at {
        let b = element.content_bounds;
        let x = b.x + at * b.width;
        paint.draw_line(LineDraw::new([x, b.y], [x, b.y + b.height], element.color))?;
        paint.draw_shape(ShapeDraw::ellipse(
            Rect::new(x - 3., b.y + b.height / 2. - 3., 6., 6.),
            element.color,
        ))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Parts {
    lines: Lines,
    charts: usize,
    traces: usize,
    /// Rows of the value table, and how many of them change per tick.
    rows: usize,
    changing: usize,
    logs: bool,
    /// Dock the parts beside a signal tree instead of stacking them.
    docked: bool,
    /// Show this many values as cards in place of the charts. Each card is a container
    /// that drops its detail when narrow.
    cards: usize,
    /// Show this many texts, each a view of its own.
    cells: usize,
}
struct Cell(String);
impl View for Cell {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        label(self.0.clone()).size(52., 20.)
    }
}
struct Frame {
    time: u64,
    id: u32,
    data: [u8; 8],
}
struct Dashboard {
    parts: Parts,
    rng: Rng,
    now: u64,
    traces: Vec<Shared>,
    span: u64,
    /// Time between the newest sample and the right edge of the charts.
    offset: u64,
    /// Hovered chart and position, as a fraction of its width.
    hover: Option<(usize, f32)>,
    values: Vec<f64>,
    next_value: usize,
    console: VecDeque<String>,
    frames: VecDeque<Frame>,
    table: ScrollHandle,
    tree: ScrollHandle,
    console_scroll: ScrollHandle,
    frame_scroll: ScrollHandle,
    dock: DockTree,
    cells: Vec<Entity<Cell>>,
}
impl Dashboard {
    fn new(parts: Parts, seconds: u64, span: u64) -> Self {
        let mut dock = DockTree::from_panels(["charts"]).unwrap();
        let root = dock.root().id();
        let mut split = |target, side, panel: &'static str, at| {
            dock.split(target, side, panel, SplitPosition::Fraction(at))
                .unwrap();
            dock.group_for(&panel.into()).unwrap()
        };
        split(root, DockSide::Left, "signals", 0.2);
        let watches = split(root, DockSide::Bottom, "watches", 0.65);
        split(watches, DockSide::Right, "console", 0.6);
        let mut this = Self {
            parts,
            rng: Rng(0x9e37_79b9_7f4a_7c15),
            // An hour of uptime: microseconds no longer fit an f32.
            now: 3_600_000_000,
            traces: Vec::new(),
            span,
            offset: 0,
            hover: None,
            values: vec![0.; parts.rows],
            next_value: 0,
            console: VecDeque::new(),
            frames: VecDeque::new(),
            table: ScrollHandle::new(),
            tree: ScrollHandle::new(),
            console_scroll: ScrollHandle::new(),
            frame_scroll: ScrollHandle::new(),
            dock,
            cells: Vec::new(),
        };
        this.traces
            .resize_with(parts.charts * parts.traces, Shared::default);
        for _ in 0..seconds * 10 {
            this.sample(100_000);
        }
        for _ in 0..if parts.logs { 200 } else { 0 } {
            this.log();
        }
        this.tick(8_333);
        this
    }
    /// Advances the charted signals by `us`, retaining at most the initial history.
    fn sample(&mut self, us: u64) {
        let step = 1_000_000 / SAMPLE_HZ;
        let (from, to) = (self.now / step, (self.now + us) / step);
        for (index, trace) in self.traces.iter().enumerate() {
            let mut trace = trace.borrow_mut();
            for n in from + 1..=to {
                let t = n as f64 * step as f64 / 1e6;
                let wave = (t * (3. + index as f64 * 0.7)).sin() + 0.3 * (t * 61.).sin();
                let value = wave + self.rng.signed() * 0.08;
                trace.samples.push_back((n * step, value as f32));
                trace.total += 1;
            }
        }
        self.now += us;
    }
    fn log(&mut self) {
        let n = self.rng.next();
        self.console.push_front(format!(
            "[{:>12}] motor: phase current {} mA, duty {}, state {:#06x}",
            self.now,
            n % 9000,
            n % 100,
            n % 65536
        ));
        self.console.truncate(2000);
        for i in 0..4 {
            let data = self.rng.next().to_le_bytes();
            self.frames.push_front(Frame {
                time: self.now + i,
                id: 0x200 + (n as u32 >> i) % 8,
                data,
            });
        }
        self.frames.truncate(4000);
    }
    fn tick(&mut self, us: u64) {
        let kept = self.traces.first().map(|t| t.borrow().samples.len());
        self.sample(us);
        for trace in &self.traces {
            let mut trace = trace.borrow_mut();
            let excess = trace.samples.len() - kept.unwrap_or_default();
            trace.samples.drain(..excess);
        }
        for _ in 0..self.parts.changing {
            self.values[self.next_value] = self.rng.signed() * 500.;
            self.next_value = (self.next_value + 1) % self.values.len();
        }
        if self.parts.logs {
            self.log();
        }
    }
    fn chart(&self, index: usize, cx: &ViewContext<'_, Self>) -> Element {
        let window = Window {
            start: (self.now - self.offset).saturating_sub(self.span),
            span: self.span,
        };
        let traces = &self.traces[index * self.parts.traces..][..self.parts.traces];
        let series: Vec<_> = traces
            .iter()
            .zip(INKS.iter().cycle())
            .map(|(data, &ink)| Series {
                total: data.borrow().total,
                data: data.clone(),
                ink,
            })
            .collect();
        // Fit the axis to the visible samples.
        let mut axis = [f32::MAX, f32::MIN];
        for trace in traces {
            let data = trace.borrow();
            for (_, v) in data.samples.range(visible(&data.samples, window)) {
                axis = [axis[0].min(*v), axis[1].max(*v)];
            }
        }
        let hover = self.hover.filter(|h| h.0 == index).map(|h| h.1);
        let at = hover.map_or(window.start + window.span, |x| {
            window.start + (f64::from(x) * window.span as f64) as u64
        });
        let readings: Vec<_> = traces
            .iter()
            .map(|trace| {
                let data = trace.borrow();
                let next = data.samples.partition_point(|s| s.0 <= at);
                next.checked_sub(1).map_or(0., |i| data.samples[i].1)
            })
            .collect();
        let legend = line()
            .height(24.)
            .children(series.iter().zip(&readings).map(|(series, reading)| {
                line()
                    .gap(4.)
                    .child(row().size(16., 3.).radius(1.5).background(series.ink))
                    .child(small("signal"))
                    .child(mono(format!("{reading:.4}")).width(70.))
            }));
        let plot = custom(Plot {
            lines: self.parts.lines,
            series,
            window,
            axis,
            cursor: hover,
        })
        .key(format!("plot-{index}"))
        .fill_height()
        .clip()
        .focusable(true)
        .on_pointer_move(cx.listener(move |this, e: &PointerInput, _| {
            this.hover = Some((index, e.local_position[0] / e.bounds.width));
        }));
        let mut canvas = grow(row().fill_height().clip()).child(grow(plot));
        if let Some(x) = hover {
            let mut panel = column()
                .gap(4.)
                .padding(8.)
                .margin(12.)
                .radius(7.)
                .background(ThemeColor::Raised)
                .border(1., ThemeColor::Border)
                .child(small(format!("{at} µs")));
            for reading in &readings {
                panel = panel.child(mono(format!("{reading:.6}")));
            }
            canvas = canvas.child(
                row()
                    .absolute()
                    .inset(0.)
                    .pointer_events(rxui::PointerEvents::None)
                    .align_items(AlignItems::FLEX_START)
                    .child(row().width_percent(x))
                    .child(panel),
            );
        }
        let labels = column()
            .width(68.)
            .fill_height()
            .justify_content(JustifyContent::SPACE_BETWEEN)
            .children(
                [axis[1], (axis[0] + axis[1]) / 2., axis[0]].map(|v| mono(format!("{v:.3}"))),
            );
        let ticks = line()
            .fill_width()
            .height(18.)
            .justify_content(JustifyContent::SPACE_BETWEEN)
            .children((0..=4).map(|i| {
                let us = window.start + window.span * i / 4;
                mono(format!("{:.3} s", us as f64 / 1e6))
            }));
        grow(column().key(index).fill_width())
            .child(
                line()
                    .fill_width()
                    .child(label(format!("Chart {index}")))
                    .child(legend),
            )
            .child(
                grow(line().fill_width())
                    .align_items(AlignItems::STRETCH)
                    .child(labels)
                    .child(canvas),
            )
            .child(ticks)
    }
    fn charts(&self, cx: &ViewContext<'_, Self>) -> Element {
        // One column up to four charts, then three beside each other.
        let columns = if self.parts.charts > 4 { 3 } else { 1 };
        grow(column().fill_width().gap(4.)).children((0..self.parts.charts).step_by(columns).map(
            |first| {
                grow(row().fill_width().gap(8.)).children(
                    (first..self.parts.charts.min(first + columns)).map(|i| self.chart(i, cx)),
                )
            },
        ))
    }
    fn cards(&self, cx: &ViewContext<'_, Self>) -> Element {
        let card = |i: usize| {
            grow(cx.container_width(
                |width| width < 250.,
                move |this, narrow, _| {
                    let line = line()
                        .fill_width()
                        .height(22.)
                        .padding_x(6.)
                        .border(1., ThemeColor::Divider)
                        .child(grow(small(format!("phase[{i}]"))))
                        .child(mono(format!("{:.4}", this.values[i])));
                    if *narrow {
                        return line;
                    }
                    line.child(small("mA"))
                        .child(icon(Icon::EYE).size(14., 14.))
                        .child(small("live"))
                },
            ))
            .key(i)
        };
        grow(column().fill_width().gap(2.).clip()).children((0..self.parts.cards).step_by(4).map(
            |first| {
                row()
                    .fill_width()
                    .gap(4.)
                    .children((first..first + 4).map(card))
            },
        ))
    }
    fn watches(&self, cx: &ViewContext<'_, Self>) -> Element {
        let list = virtual_list(self.values.len(), 26., &self.table, cx, |i| {
            line()
                .key(i)
                .fill_width()
                .gap(6.)
                .padding_x(10.)
                .border_top(1.)
                .border_color(ThemeColor::Divider)
                .child(grow(
                    line().child(icon(Icon::EYE).size(14., 14.)).child(
                        quiet(format!("motor.phase[{i}].current"))
                            .key(format!("inspect-{i}"))
                            .on_click(cx.listener(move |this, _, _| this.next_value = i)),
                    ),
                ))
                .child(
                    mono(format!("{:.4} mA", self.values[i]))
                        .key(format!("latest-{i}"))
                        .width(132.)
                        .padding_right(8.)
                        .text_align(TextAlign::Right),
                )
                .child(
                    line().width(76.).child(
                        row()
                            .size(8., 8.)
                            .radius(4.)
                            .background(ThemeColor::Success),
                    ),
                )
                .children([Icon::EYE, Icon::SQUARE, Icon::X].map(|icon| {
                    icon_button(icon)
                        .size(22., 22.)
                        .accessibility_label("Action")
                        .on_click(cx.listener(move |this, _, _| this.next_value = i))
                }))
        });
        grow(column().fill_width())
            .child(
                line()
                    .height(26.)
                    .child(small("Signal"))
                    .child(small("Latest")),
            )
            .child(list.into_element())
    }
    fn console(&self, cx: &ViewContext<'_, Self>) -> Element {
        virtual_list(self.console.len(), 19., &self.console_scroll, cx, |i| {
            line().fill_width().height(19.).padding_x(10.).child(grow(
                mono(self.console[i].clone())
                    .selectable(true)
                    .text_overflow(TextOverflow::Ellipsis),
            ))
        })
        .into_element()
    }
    fn frames(&self, cx: &ViewContext<'_, Self>) -> Element {
        virtual_list(self.frames.len(), 22., &self.frame_scroll, cx, |i| {
            let frame = &self.frames[i];
            line()
                .fill_width()
                .height(22.)
                .gap(7.)
                .padding_x(9.)
                .child(mono(frame.time.to_string()).width(113.))
                .child(mono(format!("{:#x}", frame.id)).width(82.))
                .child(mono("120.0").width(71.))
                .child(grow(
                    line()
                        .gap(5.)
                        .children(frame.data.iter().map(|b| mono(format!("{b:02X}")))),
                ))
        })
        .into_element()
    }
    fn signals(&self, cx: &ViewContext<'_, Self>) -> Element {
        virtual_list(500, 24., &self.tree, cx, |i| {
            line()
                .key(i)
                .fill_width()
                .padding_left(8. + (i % 4) as f32 * 12.)
                .child(icon(Icon::CHEVRON_RIGHT).size(12., 12.))
                .child(
                    quiet(format!("signal_{i}"))
                        .on_click(cx.listener(move |this, _, _| this.next_value = i)),
                )
        })
        .into_element()
    }
}
fn line() -> Element {
    row().align_items(AlignItems::CENTER).gap(8.)
}
fn grow(e: Element) -> Element {
    e.min_width(0.).min_height(0.).flex_basis(0.).flex_grow(1.)
}
fn small(text: impl Into<String>) -> Element {
    label(text).font_size(12.).color(ThemeColor::TextMuted)
}
fn mono(text: impl Into<String>) -> Element {
    label(text)
        .font_weight(FontWeight::MEDIUM)
        .font_family(FontFamily::Monospace)
        .font_size(12.)
}
fn quiet(text: impl Into<String>) -> Element {
    button(text.into())
        .variant(ButtonVariant::Quiet)
        .height(24.)
        .padding_y(0.)
        .font_size(12.)
}
impl View for Dashboard {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let cx = &*cx;
        let mut root = column()
            .fill_width()
            .fill_height()
            .background(ThemeColor::Background)
            .child(
                line()
                    .height(38.)
                    .fill_width()
                    .children(["Charts", "States", "Measure", "Freeze"].map(quiet)),
            );
        if self.parts.docked {
            return root.child(
                dock(&self.dock, |key| {
                    let content = match key {
                        Key::String(s) if &**s == "charts" && self.parts.cards > 0 => {
                            self.cards(cx)
                        }
                        Key::String(s) if &**s == "charts" => self.charts(cx),
                        Key::String(s) if &**s == "watches" => self.watches(cx),
                        Key::String(s) if &**s == "console" => self.console(cx),
                        _ => self.signals(cx),
                    };
                    dock_panel("Panel", content)
                })
                .key("dock")
                .content_policy(TabContentPolicy::MountSelected)
                .divider_size(5.)
                .min_pane_size(100., 80.)
                .on_event(cx.listener(|this, event: &DockEvent, _| {
                    this.dock.apply(event).unwrap();
                })),
            );
        }
        if self.parts.cells > 0 {
            root = root.child(column().padding(10.).gap(5.).children(
                (self.cells.chunks(20)).map(|cells| row().gap(2.).children(cells.iter().cloned())),
            ));
        }
        if self.parts.charts > 0 {
            root = root.child(self.charts(cx));
        }
        if self.parts.rows > 0 {
            root = root.child(self.watches(cx));
        }
        if self.parts.logs {
            root = root
                .child(grow(row().fill_width()).child(self.console(cx)))
                .child(grow(row().fill_width()).child(self.frames(cx)));
        }
        root
    }
}

struct Args {
    only: Vec<String>,
    frames: usize,
    paced: bool,
    lines: Lines,
    system_fonts: bool,
    forever: bool,
}
struct Bench {
    graphics: GraphicsContext,
    args: Args,
}
struct Live {
    runtime: Runtime,
    ui: Ui,
    root: Entity<Dashboard>,
    viewport: [f32; 2],
}
impl Live {
    fn tick(&mut self, us: u64) {
        self.edit(|d| d.tick(us));
    }
    fn edit(&mut self, f: impl FnOnce(&mut Dashboard)) {
        self.runtime
            .update(|cx| self.root.update(cx, |dashboard, _| f(dashboard)));
    }
    fn move_to(&mut self, position: [f32; 2]) {
        self.ui
            .pointer(&mut self.runtime, PointerEvent::Moved(position))
            .unwrap();
    }
}
const PHASES: [&str; 5] = ["update", "prepare", "resources", "encode", "submit"];
impl Bench {
    /// Times `frames` calls of `step`, each followed by one redraw. `hz` paces the ticks.
    fn run(
        &self,
        name: &str,
        hz: u64,
        mut dashboard: Dashboard,
        mut step: impl FnMut(&mut Live, usize),
    ) {
        if !self.args.only.is_empty() && !self.args.only.iter().any(|only| only == name) {
            return;
        }
        dashboard.parts.lines = self.args.lines;
        let mut target = self
            .graphics
            .create_framebuffer(
                FramebufferOptions::new((VIEWPORT[0] * SCALE) as u32, (VIEWPORT[1] * SCALE) as u32)
                    .format(wgpu::TextureFormat::Bgra8UnormSrgb),
            )
            .unwrap();
        let mut painter = UiPainter::with_graphics(&self.graphics);
        painter
            .fonts_mut()
            .load_font_shared(std::sync::Arc::<[u8]>::from(
                include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice(),
            ))
            .unwrap();
        if self.args.system_fonts {
            painter.fonts_mut().load_system_fonts();
        }
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            dashboard.cells = (0..dashboard.parts.cells)
                .map(|i| cx.new(|_| Cell(format!("{i}.00"))))
                .collect();
            cx.new(|_| dashboard)
        });
        let ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut live = Live {
            runtime,
            ui,
            root,
            viewport: VIEWPORT,
        };
        let period = Duration::from_secs_f64(1. / hz as f64);
        let mut due = Instant::now();
        // Two extra columns: total CPU time, and CPU plus the wait for the GPU.
        let mut times: [Vec<f64>; 7] = Default::default();
        let warmup = 60;
        let mut before = live.ui.stats();
        let (mut index, mut submitted, mut drawn) = (0, 0, None);
        while self.args.forever || index < warmup + self.args.frames {
            if self.args.paced {
                std::thread::sleep(due.saturating_duration_since(Instant::now()));
                due += period;
            }
            let mut marks = [Instant::now(); 7];
            step(&mut live, index);
            marks[1] = Instant::now();
            live.runtime.begin_frame(period * index as u32);
            live.ui
                .prepare(&mut live.runtime, live.viewport, &mut painter)
                .unwrap();
            marks[2] = Instant::now();
            painter
                .prepare(&live.ui, &target.render_format(), SCALE)
                .unwrap();
            marks[3] = Instant::now();
            // Like the hosts, draw nothing if the picture is the same.
            let revision = live.ui.paint_revision();
            (marks[4], marks[5]) = (marks[3], marks[3]);
            if drawn.replace(revision) != Some(revision) {
                submitted += 1;
                let mut frame = target.begin_frame().unwrap();
                painter
                    .compose(&live.ui, &mut frame, SCALE, |frame, ui| {
                        let mut pass = frame
                            .render_pass()
                            .clear_color(wgpu::Color::BLACK)
                            .begin()?;
                        ui.paint(&mut pass)
                    })
                    .unwrap();
                marks[4] = Instant::now();
                let submission = frame.finish().unwrap();
                marks[5] = Instant::now();
                self.graphics
                    .device()
                    .poll(wgpu::PollType::Wait {
                        submission_index: submission,
                        timeout: Some(Duration::from_secs(10)),
                    })
                    .unwrap();
            }
            marks[6] = Instant::now();
            index += 1;
            if index <= warmup {
                before = live.ui.stats();
                submitted = 0;
                continue;
            }
            if self.args.forever {
                continue;
            }
            let us = |a: usize, b: usize| (marks[b] - marks[a]).as_secs_f64() * 1e6;
            for (phase, times) in times.iter_mut().take(PHASES.len()).enumerate() {
                times.push(us(phase, phase + 1));
            }
            times[5].push(us(0, 5));
            times[6].push(us(0, 6));
        }
        let frames = self.args.frames;
        for (phase, times) in PHASES.iter().chain(&["cpu", "frame"]).zip(&mut times) {
            let over = times.iter().filter(|t| **t > BUDGET_US).count();
            times.sort_by(f64::total_cmp);
            let at = |q: f64| times[((frames - 1) as f64 * q).round() as usize];
            println!(
                "{name},{hz},{phase},{frames},{:.1},{:.1},{:.1},{:.1},{:.2}",
                at(0.5),
                at(0.95),
                at(0.99),
                at(1.),
                over as f64 * 100. / frames as f64
            );
        }
        let stats = live.ui.stats();
        let per = |a: u64, b: u64| (b - a) as f64 / frames as f64;
        eprintln!(
            "{name}: {submitted} frames submitted; per frame {:.0} nodes reused, {:.1} created, {:.1} text measurements, {:.1} layout passes",
            per(before.reused_nodes, stats.reused_nodes),
            per(before.created_nodes, stats.created_nodes),
            per(before.measurements, stats.measurements),
            per(before.layout_passes, stats.layout_passes),
        );
        black_box(&live.ui);
    }
}
fn main() {
    let mut args = Args {
        only: Vec::new(),
        frames: 600,
        paced: false,
        lines: Lines::default(),
        system_fonts: false,
        forever: std::env::var_os("RXUI_BENCH_LOOP").is_some(),
    };
    let mut given = std::env::args().skip(1);
    while let Some(arg) = given.next() {
        match &*arg {
            "--paced" => args.paced = true,
            "--system-fonts" => args.system_fonts = true,
            "--frames" => args.frames = given.next().unwrap().parse().unwrap(),
            "--lines" => {
                args.lines = match &*given.next().unwrap() {
                    "segments" => Lines::Segments,
                    "points" => Lines::Points,
                    "trace" => Lines::Trace,
                    other => panic!("unknown lines {other}"),
                }
            }
            // Cargo passes `--bench`.
            _ if arg.starts_with("--") => {}
            _ => args.only.push(arg),
        }
    }
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let bench = Bench { graphics, args };
    println!("scenario,tick_hz,phase,frames,p50_us,p95_us,p99_us,max_us,over_budget_percent");
    const TICK: u64 = 8_333;
    const SECOND: u64 = 1_000_000;
    let charts = |charts, seconds, span| {
        Dashboard::new(
            Parts {
                charts,
                traces: 4,
                ..Parts::default()
            },
            seconds,
            span,
        )
    };
    for (name, count) in [("charts_1", 1), ("charts_4", 4), ("charts_12", 12)] {
        bench.run(name, 120, charts(count, 10, 2 * SECOND), |live, _| {
            live.tick(TICK)
        });
    }
    // 200,000 samples per trace, none arriving. The visible span swings between 1 and
    // 190 seconds.
    bench.run(
        "history_zoom",
        120,
        charts(1, 200, 2 * SECOND),
        |live, i| {
            let swing = 0.5 - 0.5 * (i as f64 * 0.02).cos();
            live.edit(|d| d.span = (190f64.powf(swing) * 1e6) as u64);
        },
    );
    bench.run(
        "history_pan",
        120,
        charts(1, 200, 60 * SECOND),
        |live, i| {
            let swing = 0.5 - 0.5 * (i as f64 * 0.02).cos();
            live.edit(|d| d.offset = (swing * 130e6) as u64);
        },
    );
    bench.run("crosshair", 120, charts(4, 10, 2 * SECOND), |live, i| {
        live.tick(TICK);
        live.move_to([200. + (i * 7 % 900) as f32, 160.]);
    });
    for (name, rows, changing) in [
        ("rows_100_few", 100, 2),
        ("rows_100_all", 100, 100),
        ("rows_1000_few", 1000, 2),
        ("rows_1000_all", 1000, 1000),
    ] {
        let parts = Parts {
            rows,
            changing,
            ..Parts::default()
        };
        bench.run(name, 120, Dashboard::new(parts, 0, SECOND), |live, _| {
            live.tick(TICK)
        });
    }
    // Grids of short texts, of which one or all change per frame.
    for (name, cells, changing) in [("cells_400_one", 400, 1), ("cells_400_all", 400, 400)] {
        let parts = Parts {
            cells,
            ..Parts::default()
        };
        bench.run(name, 120, Dashboard::new(parts, 0, SECOND), |live, i| {
            let cells = (live.runtime).update(|cx| live.root.read(cx).cells.clone());
            for n in 0..changing {
                live.runtime.update(|cx| {
                    let text = format!("{}.25", (i + n) % 1000);
                    cells[(i + n) % cells.len()].update(cx, |cell, _| cell.0 = text)
                });
            }
        });
    }
    let logs = Parts {
        logs: true,
        ..Parts::default()
    };
    bench.run(
        "logs_tail",
        120,
        Dashboard::new(logs, 0, SECOND),
        |live, _| live.tick(TICK),
    );
    bench.run(
        "logs_back",
        120,
        Dashboard::new(logs, 0, SECOND),
        |live, i| {
            if i == 10 {
                for y in [200., 600.] {
                    live.ui
                        .wheel(
                            &mut live.runtime,
                            [600., y],
                            [0., 1000.],
                            Modifiers::default(),
                        )
                        .unwrap();
                }
            }
            live.tick(TICK);
        },
    );
    let docked = |charts, rows, cards| {
        Dashboard::new(
            Parts {
                lines: Lines::default(),
                charts,
                traces: 4,
                rows,
                changing: 32,
                logs: true,
                docked: true,
                cards,
                cells: 0,
            },
            10,
            2 * SECOND,
        )
    };
    let workspace = || docked(4, 32, 0);
    bench.run("workspace", 120, workspace(), |live, _| live.tick(TICK));
    bench.run("workspace", 60, workspace(), |live, _| live.tick(2 * TICK));
    // Four batches of samples for every frame drawn.
    bench.run("workspace_burst", 120, workspace(), |live, _| {
        for _ in 0..4 {
            live.tick(TICK / 4);
        }
    });
    bench.run("workspace_unchanged", 120, workspace(), |live, _| {
        live.edit(|_| {})
    });
    // Moves between two rows of the signal tree. Nothing else changes.
    bench.run("workspace_hover", 120, workspace(), |live, i| {
        live.move_to([60., 120. + (i % 2) as f32 * 60.]);
    });
    // Drags the divider beside the signals 100 units each way.
    let drag = |live: &mut Live, i: usize| {
        live.tick(TICK);
        let x = |i: usize| VIEWPORT[0] * 0.2 + 100. * (i as f32 * 0.05).sin();
        if i == 10 {
            let handle = live
                .ui
                .elements()
                .filter(|e| e.kind == ElementType::Splitter)
                .map(|e| e.bounds)
                .min_by(|a, b| a.width.total_cmp(&b.width))
                .expect("a divider");
            let at = [handle.x + handle.width / 2., handle.y + handle.height / 2.];
            live.move_to(at);
            live.ui
                .pointer(&mut live.runtime, PointerEvent::Pressed(at))
                .unwrap();
        } else if i > 10 {
            live.move_to([x(i), 400.]);
        }
    };
    bench.run("workspace_splitter", 120, workspace(), drag);
    // The same drag moves 80 containers across their breakpoint together.
    bench.run("containers_live", 120, docked(0, 80, 80), |live, _| {
        live.tick(TICK)
    });
    bench.run("containers_splitter", 120, docked(0, 80, 80), drag);
    bench.run("workspace_resize", 120, workspace(), |live, i| {
        live.tick(TICK);
        let swing = (i as f32 * 0.05).sin().abs() * 200.;
        live.viewport = [VIEWPORT[0] - swing, VIEWPORT[1] - swing / 2.];
    });
}
