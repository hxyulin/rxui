//! Drawing boxes before texts shows the same pixels as the plain order.
use super::*;
use crate::testing::TestUi;
use crate::*;
use rxui_draw::{FramebufferOptions, wgpu};

const FONT: &[u8] = include_bytes!("../tests/fonts/SourceSans3-Regular.otf");
const SIZE: [u32; 2] = [220, 160];

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
    fn one_in(&mut self, chance: usize) -> bool {
        self.below(chance) == 0
    }
    /// With a fraction, so that edges miss the pixel grid.
    fn length(&mut self, limit: usize) -> f32 {
        self.below(limit * 8) as f32 / 8.
    }
    fn color(&mut self) -> Color {
        let alpha = [0.2, 0.6, 1.][self.below(3)];
        let mut part = || self.below(256) as f32 / 255.;
        [part(), part(), part(), alpha]
    }
}

#[derive(Clone, PartialEq)]
struct Bar {
    color: Color,
    /// Whether it states where it paints.
    stated: bool,
}
impl Bar {
    /// Outside its bounds too, which it may do.
    fn rect(b: Bounds) -> Rect {
        Rect::new(b.x - 6., b.y + 2., b.width + 12., 5.)
    }
}
impl CustomElement for Bar {
    type State = ();
    fn paint(
        &self,
        _: &(),
        element: &ElementInfo<'_>,
        paint: &mut PaintSession<'_, '_>,
    ) -> Result<(), UiError> {
        Ok(paint.fill_rect(Self::rect(element.bounds), self.color)?)
    }
    fn paint_bounds(&self, _: &(), element: &ElementInfo<'_>) -> Option<Bounds> {
        let Rect {
            x,
            y,
            width,
            height,
        } = Self::rect(element.bounds);
        self.stated.then_some(Bounds {
            x,
            y,
            width,
            height,
        })
    }
}

fn boxed(random: &mut Random, element: Element) -> Element {
    let mut element = element;
    if random.one_in(2) {
        element = element.background(random.color());
    }
    if random.one_in(6) {
        let stops = [(0., random.color()), (1., random.color())];
        element = element.background_gradient(LinearGradient::new([0., 0.], [1., 1.], stops));
    }
    if random.one_in(4) {
        element = element.border(random.length(4), random.color());
    }
    if random.one_in(6) {
        element = element.border_left(random.length(5));
    }
    if random.one_in(3) {
        element = element.radius(random.length(9));
    }
    if random.one_in(4) {
        let shadow = BoxShadow::new(random.color())
            .offset(random.length(8) - 4., random.length(8) - 4.)
            .blur(random.length(8))
            .spread(random.length(6) - 2.);
        element = element.shadow(shadow);
    }
    if random.one_in(12) {
        element = element.opacity(0.5);
    }
    element.padding(random.length(5))
}
fn content(random: &mut Random, depth: usize, image: &Image) -> Element {
    let text = ["Type", "jgpq", "fluff", "ABC def"][random.below(4)];
    let mut element = match random.below(if depth == 0 { 11 } else { 16 }) {
        0..4 => label(text),
        4 => rich_text([span(text).underline(), span("x").color(random.color())]),
        5 => button(text),
        6 => text_input(text).width(60.).accessibility_label("Input"),
        7 => crate::image(image.clone()).width(20.).height(12.),
        8 => {
            let (color, stated) = (random.color(), random.one_in(2));
            custom(Bar { color, stated })
                .width(24.)
                .height(9.)
                .focusable(random.one_in(2))
        }
        9 | 10 => some_icon(random),
        kind => {
            let children: Vec<_> = (0..2 + random.below(4))
                .map(|_| content(random, depth - 1, image))
                .collect();
            let gap = random.length(3);
            match kind {
                11 | 12 => row().gap(gap).children(children),
                13 => column().gap(gap).children(children),
                14 => column().clip().size(70., 40.).children(children),
                _ => column().scroll_y().size(70., 40.).children(children),
            }
        }
    };
    if random.one_in(5) {
        let shadow = TextShadow::new(random.color());
        element = element.text_shadow(shadow.offset(random.length(9) - 4., random.length(9) - 4.));
    }
    element = element
        .color(random.color())
        .font_size(9. + random.length(9));
    boxed(random, element)
}

/// No filled icons with sharp tips: with 4 samples, their edges change by a few levels of
/// color if anything else is drawn earlier, even in the same order. They have a test of
/// their own.
fn some_icon(random: &mut Random) -> Element {
    let shown = match random.below(3) {
        0 => Icon::SEARCH,
        1 => Icon::FILE,
        // Leaves its view box.
        _ => Icon::from_svg_path([10., 10.], "M-6 5h22M5 -4v18").unwrap(),
    };
    let size = 6. + random.length(12);
    icon(shown).size(size, size).color(random.color())
}

struct Page(Element);
impl View for Page {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.0.clone()
    }
}

/// Two containers in one place, which clip to one rectangle but with other corners. The
/// white text of the second runs into its corner.
fn same_scissor(random: &mut Random) -> [Element; 2] {
    let place = [random.length(150), random.length(110)];
    [0., 16.].map(|radius| {
        let end = if radius > 0. { 32. } else { 0. };
        let text = label("MMM").color([1.; 4]).background(random.color());
        let clip = column().absolute().left(place[0]).top(place[1]);
        let clip = clip.size(60., 50.).clip().radius(radius);
        clip.child(text.absolute().left(end).top(end))
    })
}

/// A text, and below it the first element that takes focus. Only its ring can touch the
/// text.
fn ring_near_text(random: &mut Random) -> [Element; 2] {
    let (left, top) = (random.length(150), random.length(120));
    let bar = Bar {
        color: random.color(),
        stated: true,
    };
    let below = top + 14. + random.length(6);
    let bar = custom(bar).focusable(true).size(24., 9.).top(below);
    [label("jgpq").color([1.; 4]).top(top), bar].map(|e| e.absolute().left(left).z_index(3))
}
fn page(random: &mut Random, image: &Image) -> Element {
    // Loose elements overlap each other, a grid mostly does not.
    let loose = (0..random.below(9)).map(|_| {
        content(random, 2, image)
            .absolute()
            .left(random.length(180) - 10.)
            .top(random.length(130) - 10.)
            .z_index(random.below(3) as i32)
    });
    let loose: Vec<_> = loose.collect();
    let rows = (0..3).map(|_| {
        row().gap(random.length(4)).children((0..5).map(|_| {
            let element = label(["12", "jg", "W"][random.below(3)]);
            boxed(random, element)
        }))
    });
    let rows: Vec<_> = rows.collect();
    let grid = column().gap(random.length(4)).children(rows);
    // A scrolled list whose cells have clips of their own, which cut some of the texts.
    let rows = (0..8).map(|_| {
        row().gap(random.length(3)).children((0..4).map(|_| {
            let text = label(["12", "file_00", "jg"][random.below(3)]).color([1.; 4]);
            let content = row().gap(2.).child(some_icon(random)).child(text);
            let cell = row().clip().child(content);
            cell.size(24. + random.length(30), 11. + random.length(8))
        }))
    });
    let rows: Vec<_> = rows.collect();
    let list = (column()
        .scroll_y()
        .key("list")
        .absolute()
        .left(random.length(30))
        .top(70.))
    .size(190., 60. + random.length(20))
    .children(rows);
    let ring = random.one_in(4).then(|| ring_near_text(random));
    let clips = random.one_in(4).then(|| same_scissor(random));
    let root = stack()
        .size(220., 160.)
        .children(ring.into_iter().flatten())
        .child(grid)
        .child(list)
        .children(loose);
    root.children(clips.into_iter().flatten())
}

#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn boxes_before_texts_show_the_pixels_of_the_plain_order() {
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let errors = (graphics.device()).push_error_scope(wgpu::ErrorFilter::Validation);
    let image = Image::from_rgba8(1, 1, vec![200, 90, 30, 160]).unwrap();
    let mut runs = [0; 2];
    let mut test = TestUi::new(&graphics, SIZE, Page(column())).unwrap();
    test.painter_mut().register_font(FONT).unwrap();
    let root = test.entity().clone();
    for seed in 1..=300u64 {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let page = page(&mut random, &image).key(seed.to_string());
        (test.runtime()).update(|cx| root.update(cx, |root, _| root.0 = page));
        test.settle().unwrap();
        let _ = (test.parts().1).scroll([60., 100.], [0., random.length(40)]);
        let scale = [1., 1.25, 1.5, 2.][random.below(4)];
        let samples = [1, 4][random.below(2)];
        for _ in 0..random.below(4) {
            test.parts().1.focus_next(false);
        }
        if let Some(target) = test.ui().focused_element() {
            let range = TextSelection {
                anchor: TextPosition::new(0),
                focus: TextPosition::new(2),
            };
            let ui = test.parts().1;
            let text_revision = ui.element(target).unwrap().text_revision;
            // Only text inputs accept it.
            let _ = test.semantic_action(SemanticAction::SetSelection {
                target,
                selection: range,
                text_revision,
            });
        }
        test.settle().unwrap();
        let size = SIZE.map(|side| (side as f32 * scale) as u32);
        let mut target = graphics
            .create_framebuffer(
                FramebufferOptions::new(size[0], size[1])
                    .format(wgpu::TextureFormat::Rgba8Unorm)
                    .sample_count(samples)
                    .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
            )
            .unwrap();
        let (_, ui, painter) = test.parts();
        painter.prepare(ui, &target.render_format(), scale).unwrap();
        let images = [true, false].map(|in_order| {
            painter.in_order = in_order;
            painter.text_runs = 0;
            let mut frame = target.begin_frame().unwrap();
            painter
                .compose(ui, &mut frame, scale, |frame, composed| {
                    let clear = wgpu::Color::BLACK;
                    composed.paint(&mut frame.render_pass().clear_color(clear).begin()?)
                })
                .unwrap();
            frame.finish().unwrap();
            runs[usize::from(!in_order)] += painter.text_runs;
            target.read_rgba8().unwrap()
        });
        let different = (images[0].chunks(4).zip(images[1].chunks(4))).position(|(a, b)| a != b);
        if let Some(pixel) = different {
            let width = size[0] as usize;
            let at = [pixel % width, pixel / width];
            panic!("seed {seed}, scale {scale}, {samples} samples: pixel {at:?} differs");
        }
    }
    assert!(runs[1] * 4 < runs[0] * 3, "{runs:?} hardly tests anything");
    assert!(pollster::block_on(errors.pop()).is_none());
}

/// How often drawing changes to texts, in order and with boxes first. That needs no GPU:
/// wgpu's no-op device accepts the frame.
fn text_runs(page: Element) -> [usize; 2] {
    let mut test = TestUi::with_fonts([900, 640], Page(page), &[FONT]).unwrap();
    test.settle().unwrap();
    let (_, ui, painter) = test.parts();
    let graphics = painter.graphics.clone();
    let mut target = (graphics.create_framebuffer(FramebufferOptions::new(900, 640))).unwrap();
    [true, false].map(|in_order| {
        painter.prepare(ui, &target.render_format(), 1.).unwrap();
        painter.in_order = in_order;
        painter.text_runs = 0;
        let mut frame = target.begin_frame().unwrap();
        painter
            .compose(ui, &mut frame, 1., |frame, composed| {
                composed.paint(&mut frame.render_pass().begin()?)
            })
            .unwrap();
        frame.finish().unwrap();
        painter.text_runs
    })
}
fn grid(cell: impl Fn(usize) -> Element) -> Element {
    let cells = |row: usize| (0..20).map(move |i| row * 20 + i);
    let rows = (0..20).map(|i| row().gap(2.).children(cells(i).map(&cell)));
    column().gap(2.).children(rows)
}
const BLUE: Color = [0.2, 0.2, 0.3, 1.];

/// 400 boxed labels once took 800 GPU draws.
#[test]
fn a_grid_of_boxed_labels_seldom_changes_between_boxes_and_texts() {
    let boxed = |i| label(format!("{i}")).size(40., 16.).background(BLUE);
    assert_eq!(text_runs(grid(boxed)), [400, 400usize.div_ceil(32)]);
}
#[test]
fn cells_with_their_own_clips_share_draws_unless_a_clip_cuts_their_text() {
    let cell = |text: String| {
        let text = label(text).background(BLUE);
        row()
            .clip()
            .size(40., 28.)
            .child(row().padding(2.).child(text))
    };
    assert_eq!(
        text_runs(grid(|i| cell(format!("{i}")))),
        [400, 400usize.div_ceil(32)]
    );
    // Every cut text needs its scissor.
    let cut = text_runs(grid(|i| cell(format!("a long text {i}"))));
    assert_eq!(cut, [400, 400]);
}
#[test]
fn icons_beside_texts_do_not_separate_the_texts() {
    let entry = |i| {
        let text = label(format!("{i}"));
        row().size(42., 18.).child(icon(Icon::FILE)).child(text)
    };
    assert_eq!(text_runs(grid(entry)), [400, 400usize.div_ceil(32)]);
}
/// Leaves each container with a text that fits and one that is cut, or only one of them.
#[test]
fn clips_that_cut_only_some_texts_cost_no_more_than_their_own_scissors() {
    let text = |text: &str| label(text).background(BLUE);
    let cell = |texts: &[&str]| {
        let texts: Vec<_> = texts.iter().map(|t| text(t)).collect();
        row()
            .clip()
            .size(40., 28.)
            .child(row().padding(2.).gap(4.).children(texts))
    };
    const FITS: &str = "1";
    const CUT: &str = "a long text";
    let runs = |cell: &dyn Fn(usize) -> Element| text_runs(grid(cell))[1];
    // Of one scissor for each container, a few more at the start.
    assert!(runs(&|_| cell(&[FITS, CUT])) <= 402);
    assert!(runs(&|_| cell(&[FITS, CUT, FITS])) <= 402);
    let mixed = |i: usize| match i % 2 {
        0 => cell(&[FITS, CUT]),
        _ => cell(&[FITS]),
    };
    assert!(runs(&mixed) <= 402);
    let mixed_later = |i: usize| match i {
        ..40 => cell(&[FITS, CUT]),
        _ => mixed(i),
    };
    assert!(runs(&mixed_later) <= 405);
    // One column of a table is cut, and the other three share a scissor.
    let table = |i: usize| cell(&[if i.is_multiple_of(4) { CUT } else { FITS }]);
    assert!(runs(&table) <= 202);
    // Afterwards, clips that cut nothing share one again.
    let later = |i: usize| match i {
        ..200 => cell(&[FITS, CUT]),
        _ => cell(&[FITS]),
    };
    assert!(runs(&later) <= 210 + 200usize.div_ceil(32));
}

/// States `bounds`, wherever it paints.
#[derive(Clone, PartialEq)]
struct Stated(Option<Bounds>);
impl CustomElement for Stated {
    type State = ();
    fn paint_bounds(&self, _: &(), _: &ElementInfo<'_>) -> Option<Bounds> {
        self.0
    }
}
#[test]
fn paint_bounds_that_are_not_finite_make_no_promise() {
    let runs = |bounds: Option<[f32; 4]>| {
        let bounds = bounds.map(|[x, y, width, height]| Bounds {
            x,
            y,
            width,
            height,
        });
        let marked = |i| {
            let mark = custom(Stated(bounds)).size(4., 4.);
            let text = label(format!("{i}"));
            row().size(42., 18.).gap(4.).child(text).child(mark)
        };
        text_runs(grid(marked))[1]
    };
    let [inf, nan] = [f32::INFINITY, f32::NAN];
    let elsewhere = runs(Some([-50., -50., 10., 10.]));
    assert_eq!(elsewhere, 400usize.div_ceil(32));
    let anywhere = runs(None);
    assert_ne!(anywhere, elsewhere);
    for bounds in [
        [-inf, -inf, inf, inf],
        [nan; 4],
        [0., 0., 5., nan],
        [0., 0., inf, inf],
        [f32::MAX, 0., f32::MAX, 5.],
    ] {
        assert_eq!(runs(Some(bounds)), anywhere, "{bounds:?}");
    }
}

/// The antialiased edge of a sharp tip reaches farther than one pixel.
#[test]
#[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
fn filled_icons_with_sharp_tips_stay_above_earlier_texts() {
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let mut test = TestUi::new(&graphics, [90, 70], Page(column())).unwrap();
    test.painter_mut().register_font(FONT).unwrap();
    let root = test.entity().clone();
    for path in ["M4 0L6 0L5 10z", "M0 0L1.6 0L.8 10z"] {
        for place in 0..192 {
            let tip = Icon::from_svg_path([10., 10.], path).unwrap().fill();
            let tip = icon(tip).color([1., 0., 0., 1.]).size(20., 20.);
            let [left, top] = [
                4. + (place % 24) as f32 * 1.7,
                10. + (place / 24) as f32 * 0.9,
            ];
            let page = stack()
                .size(90., 70.)
                .child(column().size(10., 10.).background(BLUE))
                .child(
                    label("MMMM")
                        .color([1.; 4])
                        .font_size(20.)
                        .absolute()
                        .left(4.)
                        .top(30.),
                )
                .child(tip.absolute().left(left).top(top))
                .key(place);
            test.runtime()
                .update(|cx| root.update(cx, |root, _| root.0 = page));
            test.settle().unwrap();
            let [plain, sorted] = [true, false].map(|in_order| {
                test.painter_mut().in_order = in_order;
                test.render().unwrap()
            });
            assert!(plain == sorted, "{path} at {left}, {top}");
        }
    }
}
