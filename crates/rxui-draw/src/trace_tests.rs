use super::*;

#[derive(Default)]
struct History {
    dropped: u64,
    samples: VecDeque<TraceSample>,
}
impl TraceSource for History {
    fn range(&self) -> Range<u64> {
        self.dropped..self.dropped + self.samples.len() as u64
    }
    fn sample(&self, index: u64) -> TraceSample {
        self.samples[(index - self.dropped) as usize]
    }
}
fn history(values: impl IntoIterator<Item = (f64, f64)>) -> History {
    History {
        dropped: 0,
        samples: values
            .into_iter()
            .map(|(x, y)| TraceSample::new(x, y))
            .collect(),
    }
}
fn view(x: [f64; 2]) -> TraceView {
    TraceView {
        x,
        y: [-2., 2.],
        size_pixels: [100., 50.],
    }
}
/// The CPU half of a trace: what the point storage holds, in data coordinates.
struct Model {
    reduced: Reduced,
    points: Vec<Option<[f64; 2]>>,
}
impl Model {
    fn new(view: TraceView, source: &History, stepped: bool) -> Self {
        let mut model = Self {
            reduced: Reduced::new(view, source, &source.range(), stepped),
            points: Vec::new(),
        };
        model.extend(view, source);
        model
    }
    fn extend(&mut self, view: TraceView, source: &History) -> usize {
        let mut added = Vec::new();
        if let Some(keep) = self
            .reduced
            .extend(view, source, &source.range(), &mut added)
        {
            self.points.truncate(keep);
        }
        let origin = self.reduced.origin;
        self.points.extend(added.iter().map(|point| {
            point
                .position()
                .map(|p| [0, 1].map(|i| f64::from(p[i]) + origin[i]))
        }));
        assert_eq!(self.points.len(), self.reduced.xs.len());
        added.len()
    }
    /// Values between the edges of the view.
    fn values(&self) -> Vec<Option<f64>> {
        self.points.iter().map(|p| p.map(|p| p[1])).collect()
    }
}
fn noise(count: usize) -> impl Iterator<Item = (f64, f64)> {
    let mut state = 7u64;
    (0..count).map(move |i| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (i as f64, ((state >> 40) as i32 % 1000) as f64 / 1000.)
    })
}

#[test]
fn slices_keep_every_extreme_and_bound_the_point_count() {
    let mut source = history(noise(100_000));
    source.samples[51_234].y = 1.9;
    source.samples[51_235].y = -1.9;
    let model = Model::new(view([0., 100_000.]), &source, false);
    assert_eq!(model.reduced.width, 512.);
    assert!(model.points.len() <= 2 * 100_000 / 512 + 4);
    for value in [1.9, -1.9] {
        assert!(
            model
                .values()
                .iter()
                .flatten()
                .any(|v| (v - value).abs() < 1e-6)
        );
    }
    let positions: Vec<_> = model.points.iter().flatten().map(|p| p[0]).collect();
    assert!(positions.is_sorted());
}
#[test]
fn appending_matches_reducing_the_whole_history() {
    let samples: Vec<_> = noise(5000).collect();
    for stepped in [false, true] {
        let mut source = history(samples[..2000].iter().copied());
        let shown = |end: f64| view([end - 1000., end]);
        let mut live = Model::new(shown(2000.), &source, stepped);
        let mut end = 2000;
        for step in [1, 3, 8, 8, 40, 7, 1, 500].into_iter().cycle().take(40) {
            let next = (end + step).min(5000);
            source.samples.extend(
                samples[end..next]
                    .iter()
                    .map(|s| TraceSample::new(s.0, s.1)),
            );
            end = next;
            let view = shown(end as f64);
            if !live.reduced.reusable(view, &source, &source.range()) {
                live = Model::new(view, &source, stepped);
            }
            let added = live.extend(view, &source);
            assert!(added <= step * 3 + 6, "{step} samples added {added} points");
            // Slices start at fixed positions, so a fresh reduction ends the same way.
            let fresh = Model::new(view, &source, stepped);
            let tail = fresh.points.len() - 4;
            let live = &live.points[live.points.len() - tail..];
            for (a, b) in live
                .iter()
                .flatten()
                .zip(fresh.points[4..].iter().flatten())
            {
                assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 1e-6);
            }
        }
    }
}
#[test]
fn panning_and_small_zooms_reuse_points() {
    let source = history(noise(100_000));
    let samples = source.range();
    let start = view([50_000., 51_000.]);
    let mut model = Model::new(start, &source, false);
    for (x, reuse) in [
        ([50_000., 51_000.], true),
        ([49_800., 50_800.], true),
        ([50_200., 51_200.], true),
        ([50_100., 50_950.], true),
        ([49_000., 50_000.], false),
        ([90_000., 91_000.], false),
        ([50_000., 50_300.], false),
        ([50_000., 53_000.], false),
    ] {
        assert_eq!(
            model.reduced.reusable(view(x), &source, &samples),
            reuse,
            "{x:?}"
        );
    }
    assert_eq!(model.extend(view([49_800., 50_800.]), &source), 0);
}
#[test]
fn gaps_break_the_line_and_lone_samples_get_a_length() {
    let mut source = history([(0., 0.), (10., 1.), (20., f64::NAN), (30., 1.), (40., 0.)]);
    source.samples[4].break_before = true;
    let model = Model::new(view([0., 100.]), &source, false);
    let values = [
        Some(0.),
        Some(1.),
        None,
        Some(1.),
        Some(1.),
        None,
        Some(0.),
        Some(0.),
    ];
    assert_eq!(model.values(), values);
}
#[test]
fn stepped_traces_hold_values() {
    let source = history([(0., 0.), (10., 1.), (20., -1.)]);
    let model = Model::new(view([0., 100.]), &source, true);
    let corners = [[0., 0.], [10., 0.], [10., 1.], [20., 1.], [20., -1.]];
    assert_eq!(model.points, corners.map(Some));
}
#[test]
fn distant_views_move_the_origin() {
    // A nanosecond clock and a large counter, both far outside f32 precision.
    let clock = 1.7e15;
    let source = history((0..4000).map(|i| (clock + i as f64, 9e12 + f64::from(i % 2))));
    let mut shown = view([clock + 1000., clock + 1100.]);
    shown.y = [9e12 - 1., 9e12 + 2.];
    let model = Model::new(shown, &source, false);
    for (index, point) in model.points.iter().flatten().enumerate() {
        assert_eq!(point[0].fract(), 0., "{index}");
        assert_eq!(point[1] - 9e12, (point[0] - clock) % 2.);
    }
    shown.y = [0., 1.];
    assert!(!model.reduced.reusable(shown, &source, &source.range()));
}
#[test]
fn dropped_samples_leave_the_view() {
    let mut source = history(noise(3000));
    let shown = view([0., 1000.]);
    let model = Model::new(shown, &source, false);
    source.samples.drain(..400);
    source.dropped = 400;
    let range = model.reduced.shown(shown, 400.);
    assert!(model.points[range].iter().flatten().all(|p| p[0] >= 400.));
}

/// Renders with a rounded, 4 pixel wide white line at one pixel per unit.
#[cfg(not(target_arch = "wasm32"))]
fn render(
    graphics: &crate::GraphicsContext,
    painter: &mut Painter,
    trace: &mut Trace,
    source: &History,
    x: [f64; 2],
) -> impl Fn(usize, usize) -> u8 + use<> {
    use crate::{FramebufferOptions, LineCap, LineJoin, framebuffer::tests::pixels};
    let mut target = graphics
        .create_framebuffer(
            FramebufferOptions::new(64, 64)
                .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
        )
        .unwrap();
    let view = TraceView {
        x,
        y: [0., 64.],
        size_pixels: [64.; 2],
    };
    trace
        .prepare(painter, &target.render_format(), view, source)
        .unwrap();
    let bytes = pixels(graphics, &mut target, |frame| {
        let mut pass = frame
            .render_pass()
            .clear_color(wgpu::Color::BLACK)
            .begin()
            .unwrap();
        let mut paint = painter.begin(&mut pass).unwrap();
        let style = PolylineDraw::default()
            .width_pixels(4.)
            .join(LineJoin::Round)
            .cap(LineCap::Round);
        trace
            .draw(&mut paint, Rect::new(0., 0., 64., 64.), style)
            .unwrap();
    });
    move |x, y| bytes[(y * 64 + x) * 4]
}
#[test]
#[ignore = "requires a GPU; run with -- --ignored"]
fn traces_draw_the_view_and_upload_only_new_points() {
    let graphics = pollster::block_on(crate::GraphicsContext::headless()).unwrap();
    let mut painter = Painter::new(&graphics);
    let clock = 1.7e15;
    let mut source = history((0..=1000).map(|i| (clock + f64::from(i), 32.)));
    source.samples[980].y = 60.;
    let mut trace = Trace::new();
    let shown = |end: f64| [clock + end - 64., clock + end];
    let mut draw =
        |trace: &mut Trace, source: &History, x| render(&graphics, &mut painter, trace, source, x);
    let pixel = draw(&mut trace, &source, shown(1000.));
    // The line at half height, with a peak 20 units before the right edge.
    assert_eq!([pixel(10, 32), pixel(10, 28), pixel(10, 36)], [255, 0, 0]);
    assert_eq!([pixel(44, 5), pixel(44, 0)], [255, 0]);
    let uploaded = trace.uploaded_bytes();
    let _ = draw(&mut trace, &source, shown(1000.));
    assert_eq!(trace.uploaded_bytes(), uploaded);
    source
        .samples
        .extend((1001..=1008).map(|i| TraceSample::new(clock + f64::from(i), 32.)));
    let pixel = draw(&mut trace, &source, shown(1008.));
    assert!(trace.uploaded_bytes() - uploaded <= 10 * 8 * 2);
    assert!(pixel(36, 5) == 255 && pixel(62, 32) == 255);
    // Following the line for longer than the storage holds keeps the whole view drawn.
    for end in 1009..3000 {
        source
            .samples
            .push_back(TraceSample::new(clock + f64::from(end), 32.));
        source.samples.pop_front();
        source.dropped += 1;
        if end % 500 == 0 {
            let pixel = draw(&mut trace, &source, shown(f64::from(end)));
            assert!((2..62).all(|x| pixel(x, 32) == 255));
        }
    }
    trace.reset();
    let empty = History::default();
    let pixel = draw(&mut trace, &empty, shown(1000.));
    assert_eq!(pixel(10, 32), 0);
}
