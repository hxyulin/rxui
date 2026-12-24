//! Headless placement harness: synthetic input, queries and optional offscreen rendering.
use crate::{
    ClippedControl, ElementId, ElementInfo, Entity, InputResult, Key, KeyEvent, Modifiers,
    PointerButton, PointerEvent, Runtime, SemanticAction, SemanticNode, TextInputEvent,
    TextMeasure, TextRequest, Ui, UiError, View,
};
#[cfg(feature = "rendering")]
use crate::{
    UiPainter,
    drawing::{FramebufferOptions, GraphicsContext, wgpu},
};
use unicode_segmentation::UnicodeSegmentation;

/// Rounds of [`TestUi::settle`] before it gives up.
const SETTLE_LIMIT: usize = 32;

/// Text measurement without fonts: every grapheme is 8 logical units wide and every
/// line 20 high with its baseline at 15, whatever the style.
///
/// Text breaks only at line feeds. There is no wrapping, hit testing or caret
/// geometry, so a click in a text input puts the caret at the end. It needs only the
/// `layout` feature. Where text geometry matters, use `TestUi::with_fonts`.
#[derive(Clone, Copy, Debug, Default)]
pub struct FixedMeasure;
impl TextMeasure for FixedMeasure {
    fn measure(&mut self, _: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        let lines = request.text.split('\n');
        let columns = lines.clone().map(|line| line.graphemes(true).count()).max();
        Ok([columns.unwrap_or(0) as f32 * 8., lines.count() as f32 * 20.])
    }
    fn text_baseline(&mut self, _: ElementId, _: TextRequest<'_>) -> Result<Option<f32>, UiError> {
        Ok(Some(15.))
    }
}

/// One placement without a window, for tests and tools.
///
/// It owns a [`Runtime`], the [`Ui`] for one root view and the text measurement `M`,
/// and lays out at a fixed logical size. Pick a constructor by what the test needs:
///
/// | Constructor | Feature | GPU | Text |
/// | --- | --- | --- | --- |
/// | `with_fonts` | `rendering` | no | Shaped on the CPU with the given fonts |
/// | `with_measure` | `layout` | no | The given [`TextMeasure`], such as [`FixedMeasure`] |
/// | `new` | `rendering` | yes | Shaped like `with_fonts`; `render` returns pixels |
///
/// `with_fonts` and `new` give the same layout for the same fonts, and share the type
/// `TestUi<T>`. `with_fonts` is not available on `wasm32`.
///
/// Input methods prepare stale geometry first, like the native host, and route through
/// the same `Ui` entry points. Effects keep their normal boundary: call
/// [`Self::settle`] where a test depends on them.
///
/// A [`crate::CustomElement`] is measured, laid out, hit tested and described as in a
/// window. Its `prepare` and `paint` run only in `render`, so without a GPU they never
/// run, and state they would publish stays at its default.
///
/// ```
/// # #[cfg(all(feature = "rendering", not(target_arch = "wasm32")))]
/// # fn main() -> Result<(), rxui::UiError> {
/// use rxui::{TestUi, prelude::*};
/// struct Counter(u32);
/// impl View for Counter {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         button(format!("Count {}", self.0))
///             .key("increment")
///             .on_click(cx.listener(|this, _, _| this.0 += 1))
///     }
/// }
/// # const FONT: &[u8] = include_bytes!("../tests/fonts/SourceSans3-Regular.otf");
/// let mut test = TestUi::with_fonts([200, 80], Counter(0), &[FONT])?;
/// test.click("increment")?;
/// test.settle()?;
/// assert_eq!(test.read(|counter| counter.0), 1);
/// assert!(test.is_visible("increment")?);
/// assert_eq!(test.clipped_controls()?, []);
/// # Ok(()) }
/// # #[cfg(not(all(feature = "rendering", not(target_arch = "wasm32"))))]
/// # fn main() {}
/// ```
pub struct TestUi<
    T: View,
    #[cfg(feature = "rendering")] M = UiPainter,
    #[cfg(not(feature = "rendering"))] M,
> {
    #[cfg(feature = "rendering")]
    graphics: Option<GraphicsContext>,
    runtime: Runtime,
    entity: Entity<T>,
    ui: Ui,
    measure: M,
    size: [u32; 2],
}
#[cfg(feature = "rendering")]
impl<T: View> TestUi<T> {
    /// Mounts `root` in a new runtime with a logical size of `size`, on a graphics
    /// device that [`Self::render`] can use. Load fonts through [`Self::painter_mut`].
    pub fn new(graphics: &GraphicsContext, size: [u32; 2], root: T) -> Result<Self, UiError> {
        let mut test = Self::with_measure(size, root, UiPainter::with_graphics(graphics))?;
        test.graphics = Some(graphics.clone());
        Ok(test)
    }
    /// Mounts `root` without a GPU and shapes text on the CPU with `fonts`, the bytes
    /// of TrueType or OpenType files. No installed font is used, so results are the
    /// same on every machine. [`Self::render`] fails with
    /// [`UiError::NoGraphicsDevice`].
    ///
    /// The painter runs on wgpu's no-op device: it accepts work and draws nothing.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_fonts(size: [u32; 2], root: T, fonts: &[&[u8]]) -> Result<Self, UiError> {
        let (device, queue) = wgpu::Device::noop(&wgpu::DeviceDescriptor::default());
        let mut painter = UiPainter::new(&device, &queue);
        for &font in fonts {
            painter.register_font(font)?;
        }
        Self::with_measure(size, root, painter)
    }
    /// The painter, for loading fonts and inspecting resource statistics.
    pub fn painter_mut(&mut self) -> &mut UiPainter {
        &mut self.measure
    }
    /// Prepares and renders one frame over transparent black at a raster scale of one,
    /// returning `width * height` RGBA8 pixels in row-major order. Fails with
    /// [`UiError::NoGraphicsDevice`] unless [`Self::new`] supplied a device.
    pub fn render(&mut self) -> Result<Vec<u8>, UiError> {
        let graphics = self.graphics.clone().ok_or(UiError::NoGraphicsDevice)?;
        self.prepare()?;
        render_rgba8(
            &graphics,
            &self.ui,
            &mut self.measure,
            self.size,
            wgpu::Color::TRANSPARENT,
        )
    }
}
impl<T: View, M: TextMeasure> TestUi<T, M> {
    /// Mounts `root` without a GPU and measures text with `measure`, such as
    /// [`FixedMeasure`].
    pub fn with_measure(size: [u32; 2], root: T, measure: M) -> Result<Self, UiError> {
        let mut runtime = Runtime::new();
        let entity = runtime.update(|cx| cx.new(|_| root));
        let ui = Ui::new(&mut runtime, entity.clone())?;
        Ok(Self {
            #[cfg(feature = "rendering")]
            graphics: None,
            runtime,
            entity,
            ui,
            measure,
            size,
        })
    }
    /// The runtime, for updates, flushes and entity reads.
    pub fn runtime(&mut self) -> &mut Runtime {
        &mut self.runtime
    }
    /// The placement.
    pub fn ui(&self) -> &Ui {
        &self.ui
    }
    /// All three parts at once, for `Ui` methods the harness does not wrap.
    pub fn parts(&mut self) -> (&mut Runtime, &mut Ui, &mut M) {
        (&mut self.runtime, &mut self.ui, &mut self.measure)
    }
    /// The root entity.
    pub fn entity(&self) -> &Entity<T> {
        &self.entity
    }
    /// Reads the root view's state.
    pub fn read<R>(&mut self, f: impl FnOnce(&T) -> R) -> R {
        self.runtime.update(|cx| f(&self.entity.read(cx)))
    }
    /// Changes the logical size used by the next preparation.
    pub fn resize(&mut self, size: [u32; 2]) {
        self.size = size;
        self.ui.invalidate_geometry();
    }
    /// Reconciles and lays out if the views or fonts changed since the last preparation,
    /// or advances motion in flight. Drive animations with
    /// `runtime().begin_frame(time)` before rendering each frame.
    pub fn prepare(&mut self) -> Result<(), UiError> {
        if self.ui.is_animating() || self.stale()? {
            let size = [self.size[0] as f32, self.size[1] as f32];
            self.ui
                .prepare(&mut self.runtime, size, &mut self.measure)?;
        }
        Ok(())
    }
    fn stale(&self) -> Result<bool, UiError> {
        Ok(!self.ui.is_prepared()
            || self.ui.needs_prepare(&self.runtime)?
            || self.ui.measurement_generation() != self.measure.generation())
    }
    /// Prepares and flushes effects until neither leaves work for the other. Gives up
    /// with [`UiError::Unsettled`] after a fixed number of rounds or on an effect cycle.
    ///
    /// Time does not advance: motion in flight and views that request an animation
    /// frame count as settled. Background tasks are not awaited; deliver them with
    /// `runtime().poll_tasks()` first.
    pub fn settle(&mut self) -> Result<(), UiError> {
        for _ in 0..SETTLE_LIMIT {
            self.prepare()?;
            self.runtime.flush().map_err(|_| UiError::Unsettled)?;
            if !self.stale()? {
                return Ok(());
            }
        }
        Err(UiError::Unsettled)
    }
    /// The first displayed element with `key`, in paint order, even if it is clipped
    /// away; see [`Self::is_visible`]. Keys are unique among
    /// siblings only; use `ui().elements()` to tell nested duplicates apart.
    pub fn element(&mut self, key: impl Into<Key>) -> Result<Option<ElementInfo<'_>>, UiError> {
        self.prepare()?;
        let key = key.into();
        Ok(self.ui.elements().find(|e| e.key == Some(&key)))
    }
    /// Semantics of the first visible element with `key`.
    pub fn semantics(&mut self, key: impl Into<Key>) -> Result<Option<SemanticNode<'_>>, UiError> {
        let Some(id) = self.element(key)?.map(|e| e.id) else {
            return Ok(None);
        };
        Ok(self.ui.semantic_node(id))
    }
    /// Whether any part of the first element with `key` is inside the viewport and its
    /// clipping ancestors; false if there is no such element. For the visible part, use
    /// [`ElementInfo::visible_bounds`].
    pub fn is_visible(&mut self, key: impl Into<Key>) -> Result<bool, UiError> {
        Ok(self
            .element(key)?
            .is_some_and(|e| e.visible_bounds().is_some()))
    }
    /// The key of the focused element. None if nothing has focus or the focused
    /// element has no key; `ui().focused_element()` tells these apart.
    pub fn focused_key(&mut self) -> Result<Option<&Key>, UiError> {
        self.prepare()?;
        let focused = self.ui.focused_element();
        Ok(focused
            .and_then(|id| self.ui.element(id))
            .and_then(|e| e.key))
    }
    /// Interactive elements that are cut off where no scrolling can reveal them; see
    /// [`Ui::clipped_controls`].
    pub fn clipped_controls(&mut self) -> Result<Vec<ClippedControl>, UiError> {
        self.prepare()?;
        Ok(self.ui.clipped_controls())
    }
    /// The data of the inspector, without opening it; see [`Ui::inspect`].
    #[cfg(feature = "devtools")]
    pub fn inspect(&mut self, point: Option<[f32; 2]>) -> Result<crate::Inspection, UiError> {
        self.prepare()?;
        Ok(self.ui.inspect(point))
    }
    /// Presses and releases the primary button at the center of the element with `key`.
    ///
    /// # Panics
    ///
    /// If no visible element has `key`.
    pub fn click(&mut self, key: impl Into<Key>) -> Result<bool, UiError> {
        let key = key.into();
        let b = self
            .element(key.clone())?
            .unwrap_or_else(|| panic!("no visible element keyed {key:?}"))
            .bounds;
        let position = [b.x + b.width / 2., b.y + b.height / 2.];
        let modifiers = Modifiers::default();
        let button = PointerButton::Primary;
        let down = self.pointer(PointerEvent::Down {
            position,
            button,
            modifiers,
        })?;
        let up = self.pointer(PointerEvent::Up {
            position,
            button,
            modifiers,
        })?;
        Ok(down | up)
    }
    /// Routes a pointer event with text caret placement, as the native host does.
    pub fn pointer(&mut self, event: PointerEvent) -> Result<bool, UiError> {
        self.prepare()?;
        self.ui
            .pointer_with_text(&mut self.runtime, event, &mut self.measure, false)
    }
    /// Routes a precise (trackpad) wheel event at a logical position.
    pub fn wheel(&mut self, position: [f32; 2], delta: [f32; 2]) -> Result<InputResult, UiError> {
        self.prepare()?;
        self.ui
            .wheel(&mut self.runtime, position, delta, Modifiers::default())
    }
    /// Routes a trackpad pinch at a logical position. Returns whether a listener ran.
    pub fn pinch(
        &mut self,
        position: [f32; 2],
        delta: f32,
        gesture: crate::PinchPhase,
    ) -> Result<bool, UiError> {
        self.prepare()?;
        let modifiers = Modifiers::default();
        self.ui
            .pinch(&mut self.runtime, position, delta, gesture, modifiers)
    }
    /// Routes a wheel event whose delta came from `source`, such as mouse-wheel steps.
    pub fn wheel_with_source(
        &mut self,
        position: [f32; 2],
        delta: [f32; 2],
        source: crate::WheelSource,
    ) -> Result<InputResult, UiError> {
        self.prepare()?;
        self.ui.wheel_with_source(
            &mut self.runtime,
            position,
            delta,
            Modifiers::default(),
            source,
        )
    }
    /// Routes a key event to the focused element's listeners. Focus traversal and
    /// text editing keys are separate: use [`Self::text_input`] and `Ui::focus_next`.
    pub fn key(&mut self, event: KeyEvent) -> Result<InputResult, UiError> {
        self.prepare()?;
        self.ui.key(&mut self.runtime, event)
    }
    /// Applies a text editing event to the focused text input.
    pub fn text_input(&mut self, event: TextInputEvent) -> Result<bool, UiError> {
        self.prepare()?;
        self.ui
            .text_input(&mut self.runtime, event, &mut self.measure)
    }
    /// Applies an assistive technology action.
    pub fn semantic_action(&mut self, action: SemanticAction) -> Result<bool, UiError> {
        self.prepare()?;
        self.ui
            .semantic_action(&mut self.runtime, action, &mut self.measure)
    }
}

/// Paints a prepared placement into a new linear RGBA8 framebuffer at raster scale one.
#[cfg(feature = "rendering")]
pub(crate) fn render_rgba8(
    graphics: &GraphicsContext,
    ui: &Ui,
    painter: &mut UiPainter,
    size: [u32; 2],
    clear: wgpu::Color,
) -> Result<Vec<u8>, UiError> {
    let mut target = graphics.create_framebuffer(
        FramebufferOptions::new(size[0], size[1])
            .format(wgpu::TextureFormat::Rgba8Unorm)
            .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC),
    )?;
    painter.prepare(ui, &target.render_format(), 1.)?;
    // An offscreen target only refuses a frame when it is empty.
    let mut frame = target.begin_frame().map_err(|_| UiError::InvalidGeometry)?;
    painter.compose(ui, &mut frame, 1., |frame, composed| {
        let mut pass = frame.render_pass().clear_color(clear).begin()?;
        composed.paint(&mut pass)
    })?;
    frame.finish()?;
    Ok(target.read_rgba8()?)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        CustomElement, CustomMeasure, IntoElement, TextChangeEvent, ViewContext, button, column,
        custom, label, modal, row, stack,
    };
    use std::{cell::Cell, rc::Rc};

    pub(crate) struct Form {
        pub(crate) count: u32,
        pub(crate) name: String,
    }
    impl View for Form {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .child(
                    column()
                        .key("swatch")
                        .size(20., 20.)
                        .background([1., 0., 0., 1.]),
                )
                .child(
                    button(format!("Count {}", self.count))
                        .key("increment")
                        .on_click(cx.listener(|this, _, _| this.count += 1)),
                )
                .child(
                    crate::text_input(self.name.clone())
                        .key("name")
                        .width(120.)
                        .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
                            this.name = edit.value.clone()
                        })),
                )
        }
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn form(graphics: &GraphicsContext) -> TestUi<Form> {
        let mut test = TestUi::new(
            graphics,
            [160, 120],
            Form {
                count: 0,
                name: String::new(),
            },
        )
        .unwrap();
        test.painter_mut()
            .fonts_mut()
            .load_font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
            .unwrap();
        test
    }

    #[cfg(feature = "rendering")]
    #[test]
    #[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
    fn harness_renders_routes_input_and_answers_queries() {
        let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
        let mut test = form(&graphics);
        let swatch = test.element("swatch").unwrap().unwrap().bounds;
        assert_eq!([swatch.width, swatch.height], [20., 20.]);
        assert!(test.element("missing").unwrap().is_none());
        assert_eq!(
            test.semantics("increment").unwrap().unwrap().role,
            crate::SemanticRole::Button
        );

        assert!(test.click("increment").unwrap());
        assert!(test.click("increment").unwrap());
        assert_eq!(test.read(|form| form.count), 2);
        let label = test.semantics("increment").unwrap().unwrap().label;
        assert_eq!(label, Some("Count 2"));

        test.click("name").unwrap();
        test.text_input(TextInputEvent::Insert("Ada".into()))
            .unwrap();
        assert_eq!(test.read(|form| form.name.clone()), "Ada");

        let pixels = test.render().unwrap();
        assert_eq!(pixels.len(), 160 * 120 * 4);
        assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[(119 * 160 + 159) * 4..][..4], &[0, 0, 0, 0]);
        test.resize([0, 0]);
        assert!(matches!(test.render(), Err(UiError::InvalidGeometry)));
    }

    fn empty_form() -> Form {
        Form {
            count: 0,
            name: String::new(),
        }
    }
    /// A view from a closure, for one-off layouts.
    struct Page<F>(F);
    impl<F: Fn() -> crate::Element + 'static> View for Page<F> {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            (self.0)()
        }
    }
    fn page<F: Fn() -> crate::Element + 'static>(
        size: [u32; 2],
        view: F,
    ) -> TestUi<Page<F>, FixedMeasure> {
        TestUi::with_measure(size, Page(view), FixedMeasure).unwrap()
    }
    fn clipped<T: View, M: TextMeasure>(test: &mut TestUi<T, M>) -> Vec<(Key, [f32; 2])> {
        let all = test.clipped_controls().unwrap();
        all.into_iter()
            .map(|c| (c.key.unwrap(), c.hidden))
            .collect()
    }

    #[test]
    fn fixed_measure_routes_input_without_fonts_or_a_gpu() {
        let mut test = TestUi::with_measure([160, 120], empty_form(), FixedMeasure).unwrap();
        assert!(test.click("increment").unwrap());
        assert_eq!(test.read(|form| form.count), 1);
        let label = test.semantics("increment").unwrap().unwrap().label;
        assert_eq!(label, Some("Count 1"));
        test.click("name").unwrap();
        assert_eq!(test.focused_key().unwrap(), Some(&"name".into()));
        test.text_input(TextInputEvent::Insert("Ada".into()))
            .unwrap();
        assert_eq!(test.read(|form| form.name.clone()), "Ada");
    }

    #[test]
    fn fixed_measure_counts_graphemes_and_lines() {
        let mut test = page([200, 200], || {
            row()
                .align_items(taffy::AlignItems::FLEX_START)
                .child(label("e\u{301}a\nabc").key("text"))
        });
        let bounds = test.element("text").unwrap().unwrap().bounds;
        assert_eq!([bounds.width, bounds.height], [24., 40.]);
    }

    /// Each round an effect changes the view, which queues the next effect.
    struct Chain {
        step: u32,
        last: u32,
    }
    impl View for Chain {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().child(
                button(format!("{}", self.step))
                    .key("start")
                    .on_click(cx.listener(|this, _, cx| this.advance(cx))),
            )
        }
    }
    impl Chain {
        fn advance(&mut self, cx: &mut crate::Context<'_, Self>) {
            self.step += 1;
            if self.step < self.last {
                let this = cx.entity().clone();
                cx.defer(move |cx| this.update(cx, |this, cx| this.advance(cx)).unwrap());
            }
        }
    }

    #[test]
    fn settle_runs_effects_to_the_end_and_gives_up_on_a_cycle() {
        let chain = |last| {
            let root = Chain { step: 0, last };
            let mut test = TestUi::with_measure([100, 100], root, FixedMeasure).unwrap();
            test.click("start").unwrap();
            assert_eq!(test.read(|c| c.step), 1);
            test
        };
        let mut test = chain(5);
        test.settle().unwrap();
        assert_eq!(test.read(|c| c.step), 5);
        let label = test.ui().elements().find_map(|e| e.text);
        assert_eq!(label, Some("5"));
        assert!(matches!(chain(u32::MAX).settle(), Err(UiError::Unsettled)));
    }

    #[test]
    fn visibility_follows_ancestor_clips_and_the_viewport() {
        let mut test = page([100, 100], || {
            stack()
                .child(
                    column().size(50., 50.).clip().child(
                        column()
                            .flex_shrink(0.)
                            .child(column().key("inside").size(20., 20.))
                            .child(column().key("cut").size(80., 40.))
                            .child(column().key("below").size(20., 20.)),
                    ),
                )
                .child(column().key("empty").size(0., 0.))
        });
        for (key, visible) in [
            ("inside", true),
            ("cut", true),
            ("below", false),
            ("empty", false),
            ("missing", false),
        ] {
            assert_eq!(test.is_visible(key).unwrap(), visible, "{key}");
        }
        let cut = test.element("cut").unwrap().unwrap().visible_bounds();
        let cut = cut.unwrap();
        assert_eq!([cut.width, cut.height], [50., 30.]);
        test.resize([100, 15]);
        assert!(!test.is_visible("cut").unwrap());
    }

    fn block(key: &'static str, width: f32, height: f32) -> crate::Element {
        button("x")
            .key(key)
            .size(width, height)
            .flex_shrink(0.)
            .disabled(key == "disabled")
    }

    #[test]
    fn clipped_controls_lists_what_no_scrolling_can_reveal() {
        // The viewport cuts one button and hides the next two. Labels do not count.
        let mut test = page([100, 50], || {
            column()
                .child(block("shown", 100., 30.))
                .child(block("cut", 120., 30.))
                .child(block("below", 20., 30.))
                .child(block("disabled", 20., 30.))
                .child(label("text"))
        });
        assert_eq!(
            clipped(&mut test),
            [
                ("cut".into(), [20., 10.]),
                ("below".into(), [0., 30.]),
                ("disabled".into(), [0., 30.]),
            ]
        );
        let first = test.clipped_controls().unwrap().remove(0);
        assert_eq!(first.label.as_deref(), Some("x"));
        test.resize([120, 120]);
        assert_eq!(test.clipped_controls().unwrap(), []);
    }

    #[test]
    fn clipped_controls_accepts_scrollable_content_but_not_its_cross_axis() {
        let mut test = page([100, 100], || {
            column().child(
                column()
                    .key("list")
                    .size(100., 60.)
                    .scroll_y()
                    .child(block("top", 50., 40.))
                    .child(block("tall", 50., 90.))
                    .child(block("wide", 130., 40.)),
            )
        });
        for _ in 0..3 {
            assert_eq!(clipped(&mut test), [("wide".into(), [30., 0.])]);
            test.wheel([50., 30.], [0., 60.]).unwrap();
        }
        assert!(!test.is_visible("top").unwrap());
        // A scroll area that is out of view cannot show its content either.
        test.resize([100, 0]);
        assert_eq!(
            clipped(&mut test),
            [
                ("top".into(), [0., 40.]),
                ("tall".into(), [0., 90.]),
                ("wide".into(), [30., 40.]),
            ]
        );
    }

    #[test]
    fn clipped_controls_measures_overlays_against_the_viewport_and_skips_the_background() {
        let mut test = page([200, 100], || {
            column()
                .size(20., 20.)
                .clip()
                .child(block("background", 60., 20.))
                .child(modal(block("dialog", 150., 50.)))
        });
        assert_eq!(clipped(&mut test), []);
        test.resize([100, 100]);
        let all = clipped(&mut test);
        assert!(all.iter().all(|c| c.0 == "dialog".into()), "{all:?}");
    }

    /// Stands in for a chart: sized by layout, listening for presses, painted by
    /// the application.
    #[derive(Clone)]
    struct Chart(Rc<Cell<u32>>);
    impl PartialEq for Chart {
        fn eq(&self, other: &Self) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }
    impl CustomElement for Chart {
        type State = ();
        fn measure(&self, request: CustomMeasure<'_>) -> [f32; 2] {
            [request.known[0].unwrap_or(80.), 40.]
        }
        fn hit_test(&self, point: [f32; 2], _: [f32; 2]) -> bool {
            point[1] < 30.
        }
        #[cfg(feature = "rendering")]
        fn prepare(
            &self,
            _: &mut (),
            _: &ElementInfo<'_>,
            _: &mut crate::CustomPrepare<'_>,
        ) -> Result<(), UiError> {
            self.0.set(self.0.get() + 1);
            Ok(())
        }
    }
    struct Charts {
        chart: Chart,
        presses: u32,
    }
    impl View for Charts {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column().child(
                custom(self.chart.clone())
                    .key("chart")
                    .focusable(true)
                    .accessibility_label("Speed")
                    .on_pointer_down(cx.listener(|this, _: &crate::PointerInput, _| {
                        this.presses += 1;
                    })),
            )
        }
    }
    fn charts() -> Charts {
        Charts {
            chart: Chart(Rc::default()),
            presses: 0,
        }
    }

    #[test]
    fn custom_elements_lay_out_and_take_input_without_preparing() {
        let mut test = TestUi::with_measure([100, 100], charts(), FixedMeasure).unwrap();
        let bounds = test.element("chart").unwrap().unwrap().bounds;
        assert_eq!([bounds.width, bounds.height], [80., 40.]);
        test.click("chart").unwrap();
        for (y, presses) in [(35., 1), (10., 2)] {
            test.pointer(PointerEvent::Down {
                position: [10., y],
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            })
            .unwrap();
            assert_eq!(test.read(|c| c.presses), presses);
        }
        let label = test.semantics("chart").unwrap().unwrap().label;
        assert_eq!(label, Some("Speed"));
        assert_eq!(test.focused_key().unwrap(), Some(&"chart".into()));
        assert_eq!(test.read(|c| c.chart.0.get()), 0);
    }

    #[cfg(all(feature = "rendering", not(target_arch = "wasm32")))]
    mod shaped {
        use super::*;
        const FONT: &[u8] = include_bytes!("../tests/fonts/SourceSans3-Regular.otf");

        #[test]
        fn fonts_shape_wrap_and_place_carets_without_a_gpu() {
            let mut test = TestUi::with_fonts(
                [100, 200],
                Page(|| {
                    column()
                        .align_items(taffy::AlignItems::FLEX_START)
                        .child(label("iiii").key("narrow"))
                        .child(label("WWWW").key("wide"))
                        .child(label("several words that need more lines").key("wrapped"))
                }),
                &[FONT],
            )
            .unwrap();
            let mut size = |key: &str| {
                let b = test.element(key).unwrap().unwrap().bounds;
                [b.width, b.height]
            };
            let ([narrow, line], [wide, _]) = (size("narrow"), size("wide"));
            assert!(0. < narrow && narrow * 2. < wide, "{narrow} {wide}");
            let [width, height] = size("wrapped");
            assert!(width <= 100. && height >= 2. * line, "{width} {height}");

            // A press at the start of the text puts the caret before it.
            let mut form = empty_form();
            form.name = "Ada".into();
            let mut test = TestUi::with_fonts([160, 120], form, &[FONT]).unwrap();
            let b = test.element("name").unwrap().unwrap().content_bounds;
            test.pointer(PointerEvent::Down {
                position: [b.x + 1., b.y + b.height / 2.],
                button: PointerButton::Primary,
                modifiers: Modifiers::default(),
            })
            .unwrap();
            test.text_input(TextInputEvent::Insert("X".into())).unwrap();
            assert_eq!(test.read(|form| form.name.clone()), "XAda");
        }

        #[test]
        fn render_without_a_gpu_is_an_error_and_never_prepares_custom_elements() {
            let mut test = TestUi::with_fonts([100, 100], charts(), &[FONT]).unwrap();
            test.settle().unwrap();
            assert!(matches!(test.render(), Err(UiError::NoGraphicsDevice)));
            assert_eq!(test.read(|c| c.chart.0.get()), 0);
        }

        #[test]
        #[ignore = "requires a native GPU; run with --features rendering -- --ignored"]
        fn layout_matches_with_and_without_a_gpu() {
            let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
            let mut gpu = form(&graphics);
            let mut cpu = TestUi::with_fonts([160, 120], empty_form(), &[FONT]).unwrap();
            gpu.settle().unwrap();
            cpu.settle().unwrap();
            let all = |test: &TestUi<Form>| -> Vec<_> {
                test.ui().elements().map(|e| e.bounds).collect()
            };
            assert_eq!(all(&gpu), all(&cpu));
        }
    }
}
