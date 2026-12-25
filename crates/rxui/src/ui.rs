use crate::layout_tree::LayoutTree;
use crate::{
    AccessError, Dispatch, Entity, Mount, ResolvedPaint, Runtime, StyleColor, TextChangeEvent,
    TextInputEvent, TextInputInfo, TextMovement, TextPosition, TextSelection, TextSubmitEvent,
    Theme, ThemeColor, ViewContext,
    editing::{
        Composition, EditAction, EditKind, Editor, InputOptions, Pending, Proposal, after_boundary,
        boundary, logical_column, logical_vertical, multi_line, next, paragraph_selection,
        previous, single_line, word_left, word_right, word_selection,
    },
    element::{ClickEvent, Color, Element, ElementData, ElementKind, IntoElement, Key, View},
    id::{IdMap, IdSet, next_runtime},
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    error::Error,
    fmt,
};
use taffy::{ResolveOrZero, prelude::*};

/// Failure during description preparation, measurement, or input dispatch.
#[derive(Debug)]
#[non_exhaustive]
pub enum UiError {
    /// Invalid overlay anchor coordinates, spacing or viewport margin.
    InvalidOverlay,
    /// A geometry anchor is bound more than once in one Ui.
    DuplicateAnchorHandle,
    /// A scope has duplicate command types or ambiguous shortcut chords.
    AmbiguousCommand,
    /// Dock pane minima, divider thickness or drag threshold are invalid.
    InvalidDockConfiguration,
    /// A focus handle is bound to multiple elements in one placement.
    DuplicateFocusHandle,
    /// Tab keys are duplicated within a tab group.
    DuplicateTabKey,
    /// A selected tab is absent or disabled.
    InvalidTabSelection,
    /// Entity/mount access failed.
    Access(AccessError),
    /// Siblings contain the same explicit key.
    DuplicateKey(Key),
    /// A component attempts to mount itself or an ancestor recursively.
    RecursiveComponent(crate::EntityId),
    /// A style has non-finite, out-of-range, or negative size/spacing values.
    InvalidStyle,
    /// Invalid image dimensions, byte length or placement parameters.
    InvalidImage,
    /// Encoded image could not be decoded.
    #[cfg(feature = "image-decoding")]
    ImageDecode(Box<dyn Error>),
    /// A button contains another button/input, also through a component boundary.
    NestedControl,
    /// A label/image/input/component/caption-button leaf was given children.
    LeafChildren,
    /// An [`crate::icon_button`] has no accessible name.
    MissingAccessibleName,
    /// Viewport or input coordinates are invalid.
    InvalidGeometry,
    /// Application supplied an input value containing control characters (text areas
    /// allow line breaks and tabs), or a host sent invalid IME preedit offsets.
    InvalidTextValue,
    /// Opacity is non-finite or outside 0..=1.
    InvalidOpacity,
    /// A handle was attached to an element without scrolling enabled.
    InvalidScrollHandle,
    /// The same scroll handle was bound twice inside one UI placement.
    DuplicateScrollHandle,
    /// Metric-dependent view layout did not settle within the preparation budget.
    UnstableControlLayout,
    /// Effects and views kept changing each other until `TestUi::settle` gave up.
    Unsettled,
    /// Rendering was requested from a `TestUi` without a graphics device.
    #[cfg(feature = "rendering")]
    NoGraphicsDevice,
    /// Invalid split extent/minima or scrollbar geometry.
    InvalidRangeControl,
    /// Group opacity requires the scoped frame composition API.
    #[cfg(feature = "rendering")]
    CompositionRequired,
    /// Host text measurement failed.
    Measurement(Box<dyn Error>),
    /// RXUI drawing pipeline/recording failure.
    #[cfg(feature = "rendering")]
    Graphics(rxui_draw::Error),
    /// RXUI drawing CPU text failure.
    #[cfg(feature = "rendering")]
    Text(rxui_draw::TextError),
    /// RXUI drawing text preparation failure.
    #[cfg(feature = "rendering")]
    TextRender(rxui_draw::TextRenderError),
}
impl From<AccessError> for UiError {
    fn from(value: AccessError) -> Self {
        Self::Access(value)
    }
}
impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOverlay => f.write_str("invalid overlay configuration"),
            Self::DuplicateAnchorHandle => f.write_str("duplicate geometry anchor in one UI"),
            Self::AmbiguousCommand => {
                f.write_str("duplicate command type or shortcut in one scope")
            }
            Self::InvalidDockConfiguration => {
                f.write_str("invalid dock pane minima, divider thickness or drag threshold")
            }
            Self::DuplicateFocusHandle => f.write_str("duplicate focus handle in one UI placement"),
            Self::DuplicateTabKey => f.write_str("duplicate key in tab group"),
            Self::InvalidTabSelection => f.write_str("selected tab must exist and be enabled"),
            Self::Access(e) => e.fmt(f),
            Self::Measurement(e) => e.fmt(f),
            Self::DuplicateKey(key) => write!(f, "duplicate sibling key: {key:?}"),
            Self::RecursiveComponent(id) => write!(f, "recursive component placement: {id:?}"),
            #[cfg(feature = "rendering")]
            Self::Graphics(e) => e.fmt(f),
            #[cfg(feature = "rendering")]
            Self::Text(e) => e.fmt(f),
            #[cfg(feature = "rendering")]
            Self::TextRender(e) => e.fmt(f),
            Self::InvalidTextValue => {
                f.write_str("text input value contains disallowed control characters")
            }
            Self::InvalidStyle => f.write_str("invalid RXUI element style"),
            Self::NestedControl => f.write_str("buttons cannot contain interactive controls"),
            Self::InvalidImage => f.write_str("invalid image data or placement"),
            #[cfg(feature = "image-decoding")]
            Self::ImageDecode(e) => e.fmt(f),
            Self::LeafChildren => f.write_str(
                "leaf elements cannot contain children; compose button content with a container",
            ),
            Self::MissingAccessibleName => {
                f.write_str("icon buttons need an accessible name; add accessibility_label")
            }
            Self::InvalidRangeControl => f.write_str("invalid split or scrollbar configuration"),
            Self::InvalidScrollHandle => f.write_str("scroll handle requires a scrolling viewport"),
            Self::DuplicateScrollHandle => {
                f.write_str("scroll handle is bound more than once in this UI")
            }
            Self::UnstableControlLayout => {
                f.write_str("metric-dependent control layout did not settle")
            }
            Self::Unsettled => f.write_str("effects and layout did not settle"),
            #[cfg(feature = "rendering")]
            Self::NoGraphicsDevice => f.write_str(
                "this TestUi has no graphics device; create it with TestUi::new to render",
            ),
            Self::InvalidOpacity => f.write_str("opacity must be finite and within 0..=1"),
            #[cfg(feature = "rendering")]
            Self::CompositionRequired => f.write_str("group opacity requires UiPainter::compose"),
            Self::InvalidGeometry => f.write_str("invalid RXUI viewport or input geometry"),
        }
    }
}
impl Error for UiError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Access(e) => Some(e),
            Self::Measurement(e) => Some(e.as_ref()),
            #[cfg(feature = "image-decoding")]
            Self::ImageDecode(e) => Some(e.as_ref()),
            #[cfg(feature = "rendering")]
            Self::Graphics(e) => Some(e),
            #[cfg(feature = "rendering")]
            Self::Text(e) => Some(e),
            #[cfg(feature = "rendering")]
            Self::TextRender(e) => Some(e),
            _ => None,
        }
    }
}

/// Stable retained node identity, unique within one Ui tree and never recycled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ElementId {
    pub(crate) tree: u64,
    pub(crate) serial: u64,
}
#[cfg(all(feature = "devtools", feature = "native", unix))]
impl ElementId {
    /// Number within the placement. It is not used again after the element is removed.
    pub(crate) fn serial(self) -> u64 {
        self.serial
    }
}

/// Logical rectangle, with X right and Y down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
}
impl Bounds {
    /// Intersection with another axis-aligned rectangle, retaining zero-area results.
    pub fn intersection(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Self {
            x,
            y,
            width: ((self.x + self.width).min(other.x + other.width) - x).max(0.),
            height: ((self.y + self.height).min(other.y + other.height) - y).max(0.),
        }
    }
    /// Half-open containment, excluding zero-area rectangles.
    pub fn contains(&self, point: [f32; 2]) -> bool {
        point[0] >= self.x
            && point[1] >= self.y
            && point[0] < self.x + self.width
            && point[1] < self.y + self.height
    }
}

/// Rounded descendant clip from a clipping ancestor with corner radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundedClip {
    /// Ancestor content box in absolute logical units.
    pub bounds: Bounds,
    /// Ancestor radii inset by its border and padding, clockwise from the top-left.
    pub radii: [f32; 4],
}
impl RoundedClip {
    /// Whether a logical point lies inside the rounded rectangle.
    pub fn contains(&self, point: [f32; 2]) -> bool {
        let b = self.bounds;
        if !b.contains(point) {
            return false;
        }
        let [tl, tr, br, bl] = self.radii;
        let factor = [
            (b.width, tl + tr),
            (b.width, bl + br),
            (b.height, tl + bl),
            (b.height, tr + br),
        ]
        .into_iter()
        .filter(|(_, sum)| *sum > 0.)
        .fold(1_f32, |factor, (size, sum)| factor.min(size / sum));
        for (radius, right, bottom) in [
            (tl, false, false),
            (tr, true, false),
            (br, true, true),
            (bl, false, true),
        ] {
            let radius = radius * factor;
            let x = if right {
                b.x + b.width - point[0]
            } else {
                point[0] - b.x
            };
            let y = if bottom {
                b.y + b.height - point[1]
            } else {
                point[1] - b.y
            };
            if x < radius
                && y < radius
                && (x - radius).powi(2) + (y - radius).powi(2) > radius.powi(2)
            {
                return false;
            }
        }
        true
    }
}
/// Width request from Taffy's leaf measurement algorithm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextWidth {
    /// Smallest intrinsic width.
    MinContent,
    /// Unconstrained intrinsic width.
    MaxContent,
    /// Available content width in logical units.
    Available(f32),
}
/// Measurement input; owned text is retained by the UI node.
#[derive(Clone, Copy, Debug)]
pub struct TextRequest<'a> {
    /// Current leaf text.
    pub text: &'a str,
    /// Leaf font size in logical units.
    pub font_size: f32,
    /// Width constraint for intrinsic sizing/wrapping.
    pub width: TextWidth,
    /// Disable wrapping for single-line editing geometry.
    pub single_line: bool,
    /// Resolved family, weight, slope, line height and alignment.
    pub style: &'a crate::TextStyle,
    /// Styled byte ranges of rich text, overriding `style`; empty for plain text.
    pub spans: &'a [crate::ResolvedSpan],
    /// Retained text/font revision, scoped to the element identity.
    pub revision: u64,
}
/// Host-supplied text sizing, allowing headless tests and real RXUI drawing shaping.
pub trait TextMeasure {
    /// Measures text content, excluding node padding/border.
    fn measure(&mut self, id: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError>;
    /// Baseline of the first line, from the top of the text, for
    /// `AlignItems::BASELINE`. RXUI calls it right after [`Self::measure`] with the same
    /// arguments, so an adapter can return what it kept. The default None aligns the
    /// bottom edge of the element.
    fn text_baseline(
        &mut self,
        _id: ElementId,
        _request: TextRequest<'_>,
    ) -> Result<Option<f32>, UiError> {
        Ok(None)
    }
    /// Measures a text of a [`crate::CustomElement`]. Such an element can have several;
    /// `index` counts the ones measured in one call. The request's revision differs
    /// between texts and styles, but does not count up. The default uses
    /// [`Self::measure`] and [`Self::text_baseline`].
    fn measure_custom_text(
        &mut self,
        id: ElementId,
        _index: usize,
        request: TextRequest<'_>,
    ) -> Result<crate::TextMetrics, UiError> {
        Ok(crate::TextMetrics {
            size: self.measure(id, request)?,
            baseline: self.text_baseline(id, request)?,
        })
    }
    /// Whether missing geometry denotes a real edge rather than an unsupported adapter.
    fn supports_text_geometry(&self) -> bool {
        false
    }
    /// Optional shaped-text hit test in local text units. None uses an end-of-value fallback.
    fn text_hit_test(
        &mut self,
        _id: ElementId,
        _request: TextRequest<'_>,
        _point: [f32; 2],
    ) -> Result<Option<TextPosition>, UiError> {
        Ok(None)
    }
    /// Optional shaped-text caret geometry in local units.
    fn text_caret(
        &mut self,
        _id: ElementId,
        _request: TextRequest<'_>,
        _position: TextPosition,
    ) -> Result<Option<Bounds>, UiError> {
        Ok(None)
    }
    /// Optional visually adjacent caret, preserving bidirectional affinity.
    fn text_neighbor(
        &mut self,
        _id: ElementId,
        _request: TextRequest<'_>,
        _position: TextPosition,
        _right: bool,
    ) -> Result<Option<TextPosition>, UiError> {
        Ok(None)
    }
    /// Optional shaped selection rectangles covering a byte range, in local text
    /// units: one per visual line fragment, as a selection highlight would draw.
    /// RXUI uses them for rich text link hit testing, focus reveal and assistive
    /// bounds. None means links have no geometry: keyboard and assistive focus and
    /// activation still work, pointer input does not reach them.
    fn text_range_rects(
        &mut self,
        _id: ElementId,
        _request: TextRequest<'_>,
        _range: std::ops::Range<usize>,
    ) -> Result<Option<Vec<Bounds>>, UiError> {
        Ok(None)
    }
    /// Changes when fonts or other external measurement inputs change.
    /// A new generation invalidates all text leaves; default zero means stable inputs.
    /// Within one generation, equal requests must have equal sizes and baselines, because
    /// `Ui` keeps the answers.
    fn generation(&self) -> u64 {
        0
    }
}

/// Retained element kind, independent of user component types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ElementType {
    /// Horizontal flex container.
    Row,
    /// Vertical flex container.
    Column,
    /// Overlapping single-cell container.
    Stack,
    /// Text leaf.
    Label,
    /// Shared raster/GPU image leaf.
    Image,
    /// Activatable caption or composed-content button.
    Button,
    /// Controlled editable text leaf, single-line or a text area.
    TextInput,
    /// Stateful component boundary.
    Component,
    /// Scroll viewport control.
    Scrollbar,
    /// Controlled pane divider.
    Splitter,
    /// Application-defined leaf from [`crate::custom`].
    Custom,
}
/// Read-only snapshot for painting/inspection; iteration follows tree paint order.
#[non_exhaustive]
pub struct ElementInfo<'a> {
    /// Viewport overlay boundary. Logical ownership is retained, while custom
    /// painters reset ancestor clipping/opacity here.
    pub viewport_overlay: bool,
    /// Stable identity.
    pub id: ElementId,
    /// Description-tree parent, independent of sibling paint order.
    pub parent: Option<ElementId>,
    /// Local group opacity, applied once to this complete painted subtree. On an
    /// overlay root it includes the enter/exit fade.
    pub opacity: f32,
    /// Explicit sibling key, if provided.
    pub key: Option<&'a Key>,
    /// Element kind.
    pub kind: ElementType,
    /// Absolute logical border bounds.
    pub bounds: Bounds,
    /// Absolute logical content bounds, excluding padding and border.
    pub content_bounds: Bounds,
    /// Effective ancestor/viewport clip for this node's own painting and hit testing.
    pub clip_bounds: Bounds,
    /// Innermost rounded clipping ancestor, within `clip_bounds`.
    pub rounded_clip: Option<RoundedClip>,
    /// All rounded clipping ancestors, from outermost to innermost. Painting and
    /// hit testing use their intersection.
    pub rounded_clips: &'a [RoundedClip],
    /// Retained logical scroll offset; zero for ordinary elements.
    pub scroll_offset: [f32; 2],
    /// Maximum reachable scroll offset after layout.
    pub scroll_range: [f32; 2],
    /// Owned node text, borrowed for the snapshot. Password inputs expose the mask.
    pub text: Option<&'a str>,
    /// Placeholder to paint in `editing.placeholder_color`, present only while the
    /// input is empty and not composing.
    pub placeholder: Option<&'a str>,
    /// Sibling-scoped paint order; layout and focus retain description order.
    pub z_index: i32,
    /// Pointer targeting policy, independent of keyboard/semantic focus.
    pub pointer_events: crate::PointerEvents,
    /// Effective subtree inertness; painting and geometry are preserved.
    pub inert: bool,
    /// Image source and resolved placement, absent for other kinds.
    pub image: Option<crate::ImageInfo<'a>>,
    /// Selection/composition retained by this text input placement.
    pub editing: Option<TextInputInfo>,
    /// Leaf font size.
    pub font_size: f32,
    /// Resolved inherited font family, weight, slope, line height and alignment.
    pub text_style: &'a crate::TextStyle,
    /// Monotonic text/font revision for constant-time prepared-resource validation.
    pub text_revision: u64,
    /// Leaf text color.
    pub color: Color,
    /// Optional background fill.
    pub background: Option<Color>,
    /// Resolved paint values for the current interaction state.
    pub paint: ResolvedPaint,
    /// Resolved border widths in left, right, top, bottom order.
    pub border: [f32; 4],
    /// Whether the element is disabled, such as a disabled button or text input, or a
    /// scrollbar or divider that has nothing to change.
    pub disabled: bool,
    /// Whether this element is under the pointer.
    pub hovered: bool,
    /// Whether this element is held down or has pointer capture.
    pub pressed: bool,
    /// Whether this element has keyboard focus.
    pub focused: bool,
    /// Whether to draw the focus ring: focused and, under the default
    /// [`crate::FocusRingPolicy::Keyboard`], reached by keyboard or a text input.
    pub focus_visible: bool,
    /// Whether the underlying element participates in focus navigation.
    pub focusable: bool,
    /// Numeric control geometry, when this element is a scrollbar/divider.
    pub range: Option<crate::RangeInfo>,
    /// Link spans and their hover, press and focus state, for rich text with links.
    pub links: Option<LinkInfo<'a>>,
}
/// Cumulative preparation counters, excluding host text/GPU work inside callbacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UiStats {
    /// Component descriptions evaluated.
    pub component_evaluations: u64,
    /// New retained nodes allocated.
    pub created_nodes: u64,
    /// Retained nodes reused by reconciliation.
    pub reused_nodes: u64,
    /// Removed retained nodes.
    pub removed_nodes: u64,
    /// Retained nodes whose base/state styling was resolved.
    pub style_resolutions: u64,
    /// Host text measurement requests.
    pub measurements: u64,
    /// Taffy layout computations requested.
    pub layout_passes: u64,
    /// Rich text elements whose link rectangles were requested from the measurer,
    /// after their text, spans, width or fonts changed.
    pub link_measurements: u64,
}
/// Mouse input in logical window coordinates.
///
/// `Moved`, `Pressed` and `Released` stand for the primary button without modifiers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerEvent {
    /// Pointer moved.
    Moved([f32; 2]),
    /// Mouse motion with a source-window modifier snapshot.
    Motion {
        /// Logical position.
        position: [f32; 2],
        /// Modifiers.
        modifiers: crate::Modifiers,
    },
    /// General mouse button press.
    Down {
        /// Logical position.
        position: [f32; 2],
        /// Changed button.
        button: crate::PointerButton,
        /// Modifiers.
        modifiers: crate::Modifiers,
    },
    /// General mouse button release.
    Up {
        /// Logical position.
        position: [f32; 2],
        /// Changed button.
        button: crate::PointerButton,
        /// Modifiers.
        modifiers: crate::Modifiers,
    },
    /// Host-synthesized release on deactivation. Routes up listeners without
    /// activating controls or committing pointer defaults; follow with `Cancelled`.
    CancelledUp {
        /// Logical position.
        position: [f32; 2],
        /// Released button.
        button: crate::PointerButton,
        /// Modifiers after deactivation.
        modifiers: crate::Modifiers,
    },
    /// Primary button pressed.
    Pressed([f32; 2]),
    /// Primary button released.
    Released([f32; 2]),
    /// Pointer left the window; capture remains until release/cancellation.
    Left,
    /// Capture was cancelled, for example when the window lost focus.
    Cancelled,
}

pub(crate) trait Component {
    fn entity_id(&self) -> crate::EntityId;
    #[cfg(any(feature = "devtools", debug_assertions))]
    fn view_name(&self) -> &'static str;
    fn mount(&self, runtime: &mut Runtime) -> Result<Box<dyn MountedView>, AccessError>;
    /// Describes the content of its mount. `state` is that of a container. The mount has
    /// no code of its own for this: after a hot reload, it would be older than this.
    fn evaluate(
        &self,
        mounted: &dyn MountedView,
        state: Option<&container_dispatch::State>,
        runtime: &mut Runtime,
    ) -> Result<Element, UiError>;
    /// Set when the content is built from the element's own laid-out size.
    fn container(&self) -> Option<&dyn container_dispatch::Container> {
        None
    }
    /// Set for a part of a view, which is built again only when its value changes.
    fn memo(&self) -> Option<&dyn memo_dispatch::Memo> {
        None
    }
}
pub(crate) struct ViewEntity<T: View>(pub Entity<T>);
impl<T: View> Component for ViewEntity<T> {
    fn entity_id(&self) -> crate::EntityId {
        self.0.id()
    }
    #[cfg(any(feature = "devtools", debug_assertions))]
    fn view_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }
    fn mount(&self, runtime: &mut Runtime) -> Result<Box<dyn MountedView>, AccessError> {
        Ok(Box::new(runtime.update(|cx| cx.mount(&self.0))?))
    }
    fn evaluate(
        &self,
        mounted: &dyn MountedView,
        _: Option<&container_dispatch::State>,
        runtime: &mut Runtime,
    ) -> Result<Element, UiError> {
        runtime.evaluate_checked(mount_of::<T>(mounted), describe)
    }
}
pub(crate) trait MountedView {
    fn mount_id(&self) -> crate::MountId;
    fn dirty(&self, runtime: &Runtime) -> Result<bool, AccessError>;
    fn as_any(&self) -> &dyn std::any::Any;
}
/// The mount of a component that belongs to a `T`.
fn mount_of<T: 'static>(mounted: &dyn MountedView) -> &Mount<T> {
    mounted
        .as_any()
        .downcast_ref()
        .expect("a component is mounted on its owner")
}
/// Placement values a view read during its last evaluation.
#[derive(Default)]
struct PlacementReads {
    theme: Option<Theme>,
    window: bool,
    /// See [`crate::runtime::moves`].
    #[cfg(debug_assertions)]
    moves: u8,
}
/// Runs a view evaluation with `theme` and `window` available through
/// `ViewContext::theme` and `ViewContext::window_size`, returning what the view read.
fn placed<R>(
    runtime: &mut Runtime,
    theme: Theme,
    window: [f32; 2],
    evaluate: impl FnOnce(&mut Runtime) -> R,
) -> (R, PlacementReads) {
    struct Clear<'a>(&'a crate::runtime::RuntimeInner);
    impl Drop for Clear<'_> {
        fn drop(&mut self) {
            self.0.view_theme.borrow_mut().take();
            self.0.view_window.take();
        }
    }
    let inner = runtime.inner.clone();
    *inner.view_theme.borrow_mut() = Some((theme, false));
    inner.view_window.set(Some((window, false)));
    #[cfg(debug_assertions)]
    inner.view_moves.set(0);
    let _clear = Clear(&inner);
    let result = evaluate(runtime);
    let theme = inner.view_theme.borrow_mut().take();
    let reads = PlacementReads {
        theme: theme.and_then(|(theme, read)| read.then_some(theme)),
        window: inner.view_window.take().is_some_and(|(_, read)| read),
        #[cfg(debug_assertions)]
        moves: inner.view_moves.get(),
    };
    (result, reads)
}
fn describe<T: View>(value: &T, cx: &mut ViewContext<'_, T>) -> Result<Element, UiError> {
    #[cfg(all(feature = "hot-reload", unix))]
    let element = subsecond::call(|| value.view(cx).into_element());
    #[cfg(not(all(feature = "hot-reload", unix)))]
    let element = value.view(cx).into_element();
    element.0.validate()?;
    Ok(element)
}
impl<T: 'static> MountedView for Mount<T> {
    fn mount_id(&self) -> crate::MountId {
        self.id()
    }
    fn dirty(&self, runtime: &Runtime) -> Result<bool, AccessError> {
        runtime.is_dirty(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
fn kind(element: &ElementData) -> ElementType {
    match element.kind {
        ElementKind::Row => ElementType::Row,
        ElementKind::Column => ElementType::Column,
        ElementKind::Stack => ElementType::Stack,
        ElementKind::Scrollbar(_) => ElementType::Scrollbar,
        ElementKind::Splitter(_) => ElementType::Splitter,
        ElementKind::Label(_) | ElementKind::RichText(_) => ElementType::Label,
        ElementKind::Image(_) => ElementType::Image,
        ElementKind::TextInput { .. } => ElementType::TextInput,
        ElementKind::Button { .. } => ElementType::Button,
        ElementKind::Component(_) => ElementType::Component,
        ElementKind::Custom(_) => ElementType::Custom,
    }
}
fn text(element: &ElementData) -> Option<&str> {
    match &element.kind {
        ElementKind::Label(text) | ElementKind::TextInput { value: text, .. } => Some(text),
        ElementKind::RichText(rich) => Some(&rich.text),
        ElementKind::Button { text, .. } => text.as_deref(),
        _ => None,
    }
}
/// What layout asked about the text of a label, with the answers it used. A new text with
/// the same answers has the same layout.
#[derive(Default)]
struct Measured {
    /// Text revision and font generation of the answers.
    source: (u64, u64),
    answers: Vec<Answer>,
    /// Layout used more answers than these.
    incomplete: bool,
}
struct Answer {
    width: TextWidth,
    size: [f32; 2],
    /// Whether layout used the width and the height; a stretched label has a given width.
    used: [bool; 2],
    baseline: Option<f32>,
    /// Whether layout asked for the baseline.
    baseline_used: bool,
}
impl Measured {
    /// One layout asks for a few widths; a window that is being resized adds more.
    const KEPT: usize = 8;
    /// Taffy keeps its own answers until a node is dirty, so a source may only change with
    /// that, or by [`Self::adopt`].
    fn renew(&mut self, source: (u64, u64)) {
        if self.source != source {
            self.source = source;
            self.answers.clear();
            self.incomplete = false;
        }
    }
    /// Takes over a revision that changes no measurement.
    fn adopt(&mut self, old: u64, new: u64) {
        if self.source.0 == old {
            self.source.0 = new;
        }
    }
    fn find(&mut self, width: TextWidth) -> Option<&mut Answer> {
        self.answers.iter_mut().find(|a| a.width == width)
    }
    fn add(&mut self, answer: Answer) {
        if self.answers.len() < Self::KEPT {
            self.answers.push(answer);
        } else {
            self.incomplete = true;
        }
    }
}
fn is_label(element: &ElementData) -> bool {
    matches!(
        element.kind,
        ElementKind::Label(_) | ElementKind::RichText(_)
    )
}
/// The content width and height of a label, where they are set and cannot shrink. Texts that
/// fit in one have the same layout. Without a set size, or in other containers, the
/// measured size also decides how the label grows, shrinks or sizes a track.
fn fixed_axes(taffy: &LayoutTree, node: &Node) -> [Option<f32>; 2] {
    let style = taffy.style(node.layout);
    let fixed = style.flex_shrink == 0.
        && style.flex_basis.is_auto()
        && style.aspect_ratio.is_none()
        && match taffy.parent(node.layout) {
            Some(parent) => taffy.style(parent).display == Display::Flex,
            None => false,
        };
    let content = taffy.layout(node.layout);
    [
        (style.size.width, content.content_box_width()),
        (style.size.height, content.content_box_height()),
    ]
    .map(|(set, content)| (fixed && set.into_option().is_some()).then_some(content))
}
fn rich_spans(
    element: &ElementData,
) -> Option<&[(std::ops::Range<usize>, crate::typography::SpanStyle)]> {
    match &element.kind {
        ElementKind::RichText(rich) => Some(&rich.spans),
        _ => None,
    }
}
fn image_properties(element: &ElementData) -> Option<&crate::image::Properties> {
    if let ElementKind::Image(props) = &element.kind {
        Some(props)
    } else {
        None
    }
}
fn disabled_kind(element: &ElementData) -> bool {
    matches!(
        element.kind,
        ElementKind::Button { disabled: true, .. } | ElementKind::TextInput { disabled: true, .. }
    )
}
fn compatible(old: &ElementData, new: &ElementData) -> bool {
    match (&old.kind, &new.kind) {
        (ElementKind::Component(a), ElementKind::Component(b)) => {
            a.entity_id() == b.entity_id()
                && a.container().is_some() == b.container().is_some()
                && memo_dispatch::same_part(a.as_ref(), b.as_ref())
        }
        (ElementKind::Custom(a), ElementKind::Custom(b)) => {
            std::any::Any::type_id(a.as_any()) == std::any::Any::type_id(b.as_any())
        }
        _ => kind(old) == kind(new),
    }
}
/// Painting extent of one visible node; see [`Ui::ink_extent`]. Apart from a box
/// shadow and text glyphs (positioned relative to `content`), its own ink stays
/// within `bounds`, and all of it is clipped to `clip`.
#[cfg(feature = "rendering")]
pub(crate) struct InkExtent {
    pub(crate) clip: Bounds,
    pub(crate) bounds: Bounds,
    pub(crate) content: Bounds,
    /// Whether any interaction state paints a box shadow.
    pub(crate) shadow: bool,
    /// Extent of a visible focus ring, which can reach outside `bounds`.
    pub(crate) focus: Option<Bounds>,
}
/// A visible node that paints exactly its resolved box and text; see [`Ui::still_element`].
#[cfg(feature = "rendering")]
pub(crate) struct StillElement<'a> {
    pub(crate) bounds: Bounds,
    pub(crate) clip: Bounds,
    pub(crate) rounded_clips: &'a [RoundedClip],
    pub(crate) border: [f32; 4],
    pub(crate) paint: &'a ResolvedPaint,
    pub(crate) gradient: bool,
    /// Origin of its text, if it has any.
    pub(crate) text: Option<[f32; 2]>,
    pub(crate) text_shadow: Option<(crate::TextShadow, Color)>,
}
/// Text of one visible node with its placement, read in one lookup.
#[cfg(feature = "rendering")]
pub(crate) struct VisibleText<'a> {
    pub(crate) request: TextRequest<'a>,
    /// Final logical origin; see [`Ui::text_origin`].
    pub(crate) origin: [f32; 2],
    pub(crate) clip: Bounds,
    pub(crate) shadow: Option<crate::TextShadow>,
    /// Has a caret or selection, whose geometry comes from the layout.
    pub(crate) editor: bool,
}
/// Painter-relevant content of one visible node; see [`Ui::visible_content`].
#[cfg(feature = "rendering")]
pub(crate) enum VisibleContent<'a> {
    Text(VisibleText<'a>),
    Image,
    Custom,
    Other,
}
pub(crate) struct Node {
    pub(crate) element: Box<ElementData>,
    layout: NodeId,
    children: Vec<ElementId>,
    mounted: Option<Box<dyn MountedView>>,
    container: Option<Box<container_dispatch::State>>,
    pub(crate) bounds: Bounds,
    pub(crate) content_bounds: Bounds,
    pub(crate) visible: bool,
    /// Out of flow and hidden as if its style were `Display::None`: a scrollbar whose
    /// viewport does not overflow, or a toolbar item without room.
    collapsed: bool,
    needs_evaluation: bool,
    /// Times a component was evaluated, for the inspector.
    #[cfg(feature = "devtools")]
    builds: u32,
    ancestors: Vec<crate::EntityId>,
    text_revision: u64,
    measured: RefCell<Measured>,
    /// Changes to the owned description or its structural child list.
    semantic_revision: u64,
    parent: Option<ElementId>,
    clip_bounds: Bounds,
    rounded_clip: Option<RoundedClip>,
    rounded_clips: std::sync::Arc<[RoundedClip]>,
    pub(crate) scroll_offset: [f32; 2],
    pub(crate) scroll_range: [f32; 2],
    /// `scroll_offset` when bounds were last computed.
    painted_offset: [f32; 2],
    editor: Option<Box<Editor>>,
    /// What a component's view read during its last evaluation.
    reads: PlacementReads,
    resolved_theme: Theme,
    color_binding: StyleColor,
    font_binding: Option<f32>,
    font_size: f32,
    text_binding: crate::typography::Overrides,
    text_style: crate::TextStyle,
    /// Theme-resolved rich text spans; empty for other text.
    pub(crate) spans: Box<[crate::ResolvedSpan]>,
    paint: ResolvedPaint,
    state_paints: Option<Box<[ResolvedPaint; 3]>>,
    border: [f32; 4],
    layout_dirty: bool,
    image_size: [f32; 2],
    /// Measured caption height of a text button, for vertical centering.
    #[cfg_attr(not(feature = "rendering"), allow(dead_code))]
    caption_height: f32,
    image_tint: Color,
    button_owner: Option<ElementId>,
    control_color: bool,
    inert: bool,
    pointer_allowed: bool,
    button_name: String,
}

impl Node {
    /// The rounded clips of its children if they differ from its own: when it clips with
    /// corner radii, its content box with the inset radii comes on top.
    fn descendant_rounded_clips(&self) -> Option<std::sync::Arc<[RoundedClip]>> {
        if !self.element.clip || self.paint.radii.iter().all(|r| *r <= 0.) {
            return None;
        }
        let (b, c) = (self.bounds, self.descendant_clip_box());
        let [left, top] = [c.x - b.x, c.y - b.y];
        let [right, bottom] = [
            b.x + b.width - c.x - c.width,
            b.y + b.height - c.y - c.height,
        ];
        let [tl, tr, br, bl] = self.paint.radii;
        let clip = RoundedClip {
            bounds: c,
            radii: [
                (tl - left.max(top)).max(0.),
                (tr - right.max(top)).max(0.),
                (br - right.max(bottom)).max(0.),
                (bl - left.max(bottom)).max(0.),
            ],
        };
        Some(self.rounded_clips.iter().copied().chain([clip]).collect())
    }
    /// Whether the node itself has no box.
    fn undisplayed(&self) -> bool {
        self.collapsed || self.element.style.display == Display::None
    }
    /// Scrolls to `offset`, which positions follow with the next visit. Returns whether it
    /// differs from the current offset.
    pub(crate) fn set_scroll_offset(&mut self, offset: [f32; 2], layout: &mut LayoutTree) -> bool {
        let changed = self.scroll_offset != offset;
        if changed {
            self.scroll_offset = offset;
            layout.mark_moved(self.layout);
        }
        changed
    }
    fn is_overlay(&self) -> bool {
        (self.element.input.as_ref()).is_some_and(|input| input.overlay.is_some())
    }
    /// Whether the element takes focus when nothing disables or hides it.
    fn may_focus(&self) -> bool {
        let chosen = self.element.input.as_ref().and_then(|p| p.focusable);
        chosen.unwrap_or_else(|| match &self.element.kind {
            ElementKind::Button { .. }
            | ElementKind::TextInput { .. }
            | ElementKind::Scrollbar(_)
            | ElementKind::Splitter(_) => true,
            ElementKind::RichText(rich) => rich.has_links(),
            _ => false,
        })
    }
    /// The box a clipping element clips its descendants to. Like a CSS scrollport, a
    /// scroll container clips at its padding box, so content scrolls under the
    /// padding; other clipping elements clip at their content box.
    pub(crate) fn descendant_clip_box(&self) -> Bounds {
        if self.element.scroll.is_none() {
            return self.content_bounds;
        }
        let [left, right, top, bottom] = self.border;
        let b = self.bounds;
        Bounds {
            x: b.x + left,
            y: b.y + top,
            width: (b.width - left - right).max(0.),
            height: (b.height - top - bottom).max(0.),
        }
    }
    fn displayed_text(&self) -> Option<&str> {
        self.editor
            .as_ref()
            .map(|e| e.display.as_str())
            .or_else(|| text(&self.element))
    }
    fn accessible_text(&self) -> Option<&dyn crate::AccessibleText> {
        let text = self.element.semantics.as_ref()?.text.as_deref()?;
        self.displayed_text().is_none().then_some(text)
    }
    fn input_options(&self) -> Option<&InputOptions> {
        match &self.element.kind {
            ElementKind::TextInput { options, .. } => options.as_deref(),
            _ => None,
        }
    }
    /// A text input without multiline editing: no wrapping, horizontal scrolling.
    fn single_line(&self) -> bool {
        // Most text leaves are labels without editing state; test that field first.
        self.editor.is_some()
            && matches!(self.element.kind, ElementKind::TextInput { .. })
            && !self.input_options().is_some_and(|o| o.multiline)
    }
    fn multiline(&self) -> bool {
        self.input_options().is_some_and(|o| o.multiline)
    }
    fn masked(&self) -> bool {
        self.input_options().is_some_and(|o| o.password)
    }
    /// Committed text of an input or selectable label, independent of preedit/masking.
    fn edit_value(&self) -> &str {
        match &self.element.kind {
            ElementKind::TextInput { value, .. } | ElementKind::Label(value) => value,
            ElementKind::RichText(rich) => &rich.text,
            _ => "",
        }
    }
    /// Placeholder text while an input is empty and not composing.
    fn placeholder(&self) -> Option<&str> {
        let ElementKind::TextInput { value, options, .. } = &self.element.kind else {
            return None;
        };
        options
            .as_ref()?
            .placeholder
            .as_deref()
            .filter(|_| value.is_empty())
            .filter(|_| {
                self.editor
                    .as_ref()
                    .is_some_and(|e| e.composition.is_none())
            })
    }
    fn text_request(&self) -> TextRequest<'_> {
        self.request_for(self.displayed_text().unwrap_or(""))
    }
    fn request_for<'a>(&'a self, text: &'a str) -> TextRequest<'a> {
        TextRequest {
            text,
            font_size: self.font_size,
            width: TextWidth::Available(self.content_bounds.width),
            single_line: self.single_line(),
            style: &self.text_style,
            spans: &self.spans,
            revision: self.text_revision,
        }
    }
}
/// Theme defaults of an element's paint and, for controls and rows, of its hover,
/// pressed and disabled states, before explicit paint and state patches.
fn default_paint(
    element: &ElementData,
    theme: &Theme,
    color: crate::Color,
) -> (ResolvedPaint, Option<[ResolvedPaint; 3]>) {
    use crate::element::Surface;
    let c = theme.palette();
    let m = theme.sizes();
    let mut paint = ResolvedPaint::new(theme, color);
    let button = matches!(element.kind, ElementKind::Button { .. });
    let input = matches!(element.kind, ElementKind::TextInput { .. });
    match element.surface {
        Surface::Raised(level) => {
            paint.background = Some(c.raised);
            paint.border_color = Some(c.raised_border);
            paint.radii = [m.radius_large; 4];
            paint.shadow = crate::StyleShadow::Theme(level).resolve(theme);
        }
        Surface::Row { selected } => {
            paint.background = selected.then_some(c.row_selected);
            // A danger row, such as a destructive menu item, keeps the row fills.
            if button && element.button_variant == crate::ButtonVariant::Danger {
                paint.color = c.danger;
            }
            paint.radii = [m.radius_small; 4];
            // Rows abut their list's clip, so the ring stays inside them.
            paint.focus_offset = -paint.focus_width;
            let mut states = [paint; 3];
            for state in &mut states[..2] {
                state.background = Some(if selected {
                    c.row_selected
                } else {
                    c.row_hover
                });
            }
            states[2].color = c.text_disabled;
            return (paint, Some(states));
        }
        Surface::Part(part) => {
            paint.radii = [part.radius(m); 4];
            if let crate::standard::Part::Banner(tone) = part {
                let fill = theme.color(tone.background());
                paint.background = Some(fill);
                // A quiet edge: the tone at 30% CSS-equivalent alpha over its fill.
                let under = crate::appearance::over(fill, c.surface);
                let edge = crate::theme::css_alpha(theme.color(tone.foreground()), under, 0.3);
                paint.border_color = Some(edge);
            }
        }
        Surface::Plain => {}
    }
    if !button && !input {
        return (paint, element.states.is_some().then_some([paint; 3]));
    }
    if !matches!(element.surface, Surface::Part(_)) {
        paint.radii = [m.radius; 4];
    }
    if input {
        paint.background = Some(c.input);
        paint.border_color = Some(c.input_border);
    } else {
        match element.button_variant {
            crate::ButtonVariant::Default => {
                paint.background = Some(c.control);
                paint.border_color = Some(c.border);
                paint.shadow = crate::StyleShadow::Theme(crate::Elevation::Control).resolve(theme);
            }
            crate::ButtonVariant::Primary => {
                // The fill covers the border, so the button has no visible edge.
                paint.background = Some(c.accent);
                paint.color = c.accent_text;
            }
            crate::ButtonVariant::Quiet => paint.color = c.text_muted,
            crate::ButtonVariant::Danger => {
                paint.color = c.danger;
                paint.border_color = Some(c.danger);
            }
        }
    }
    // An invalid control, such as one in a field with an error, keeps a danger
    // border in every enabled state.
    if invalid(element) {
        paint.border_color = Some(c.danger);
    }
    let mut states = [paint; 3];
    let [hover, pressed, disabled] = &mut states;
    disabled.background = Some(c.control_disabled);
    disabled.color = c.text_disabled;
    disabled.border_color = Some(c.border_disabled);
    disabled.shadow = None;
    match (input, element.button_variant) {
        // Inputs keep their fill; focus, not hover, changes their border.
        (true, _) => {}
        (false, crate::ButtonVariant::Default) => {
            hover.background = Some(c.control_hover);
            pressed.background = Some(c.control_pressed);
        }
        (false, crate::ButtonVariant::Primary) => {
            hover.background = Some(c.accent_hover);
            pressed.background = Some(c.accent_pressed);
        }
        (false, crate::ButtonVariant::Quiet) => {
            hover.background = Some(c.row_hover);
            pressed.background = Some(c.control_pressed);
            hover.color = c.text;
            pressed.color = c.text;
            disabled.background = None;
            disabled.border_color = None;
        }
        (false, crate::ButtonVariant::Danger) => {
            hover.background = Some(c.danger_subtle);
            pressed.background = Some(c.danger_subtle);
        }
    }
    (paint, Some(states))
}
/// Whether a control is marked invalid, which its default border shows.
fn invalid(element: &ElementData) -> bool {
    element.semantics.as_ref().is_some_and(|s| s.invalid)
}
/// Whether an element retains editing state: every text input, and labels marked
/// selectable.
fn has_editor(element: &ElementData) -> bool {
    match element.kind {
        ElementKind::TextInput { .. } => true,
        ElementKind::Label(_) | ElementKind::RichText(_) => {
            element.input.as_ref().is_some_and(|p| p.selectable)
        }
        _ => false,
    }
}
fn masked(element: &ElementData) -> bool {
    matches!(&element.kind, ElementKind::TextInput { options: Some(o), .. } if o.password)
}

#[derive(PartialEq)]
struct ActiveReveal {
    target: ElementId,
    viewport: [f32; 2],
    // Border and content boxes in layout coordinates, independent of scrolling.
    path: Vec<(ElementId, Bounds, Bounds)>,
}
/// Which layout roots a pass computed.
#[derive(Clone, Copy, Default)]
struct LaidOut {
    root: bool,
    overlay: bool,
}
impl LaidOut {
    fn any(self) -> bool {
        self.root || self.overlay
    }
}

/// The retained elements of one window or canvas.
///
/// It reconciles view descriptions by key, computes flex layout and routes input. It owns
/// no window, fonts, graphics device or event loop. Call [`Self::prepare`] before input
/// that depends on geometry, and [`Runtime::flush`] after each batch of input.
/// Applications that use `Application` or a test that uses [`TestUi`](crate::TestUi) do
/// not need this type directly.
pub struct Ui {
    owner: Box<dyn MountedView>,
    root_component: Box<dyn Component>,
    root_entity: crate::EntityId,
    /// Type name of the root view.
    #[cfg(all(feature = "devtools", feature = "native", unix))]
    root_name: &'static str,
    pub(crate) tree: u64,
    next_node: u64,
    mount_revision: u64,
    root: Option<ElementId>,
    pub(crate) nodes: IdMap<ElementId, Node>,
    order: Vec<ElementId>,
    paint_order: Option<Vec<ElementId>>,
    opacity_count: usize,
    pub(crate) taffy: LayoutTree,
    viewport: Option<[f32; 2]>,
    measurement_generation: u64,
    geometry_ready: bool,
    /// Reconciliation started without completing, so child lists may name
    /// removed nodes until `clean_partial_tree` runs.
    partial_tree: bool,
    geometry_revision: u64,
    needs_evaluation: bool,
    paint: paint_state::State,
    input: input_dispatch::State,
    text_client: text_client_dispatch::State,
    pub(crate) scrolling: Option<Box<crate::scrolling::Scrolling>>,
    pub(crate) anchors: Option<Box<crate::anchors::Anchors>>,
    runtime: std::rc::Weak<crate::runtime::RuntimeInner>,
    hovered: Option<ElementId>,
    pressed: Option<ElementId>,
    focused: Option<ElementId>,
    /// The last focus-relevant input was a key, not a pointer press.
    keyboard_modality: bool,
    focus_ring: crate::FocusRingPolicy,
    focus_state: Option<Box<focus::State>>,
    /// Focus request serial at the start of the last host input, and the serial
    /// below which requests ended because input moved focus.
    focus_input: u64,
    focus_cut: u64,
    links: Option<Box<link_dispatch::State>>,
    dock_drag: Option<Box<dock_dispatch::Drag>>,
    dock_release: Option<Box<dock_dispatch::DockDragSession>>,
    #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
    dock_external_preview: Option<Box<(dock_dispatch::DockDragSession, [f32; 2])>>,
    #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
    dock_native_outside: bool,
    #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
    dock_native_allowed: bool,
    overlays: Option<Box<overlay_dispatch::State>>,
    stats: UiStats,
    active_views: Vec<crate::EntityId>,
    component_nodes: Vec<ElementId>,
    /// Containers, whose content is built after their size is known. A container is
    /// always listed after the containers around it.
    container_nodes: Vec<ElementId>,
    /// Scrollbars laid out only while their viewport overflows.
    overflow_bars: Vec<ElementId>,
    toolbars: Vec<toolbar_dispatch::Fit>,
    editor_nodes: Vec<ElementId>,
    editing_restore_nodes: Vec<ElementId>,
    editing_commands: std::rc::Rc<std::cell::RefCell<Vec<editing_transfer::CaptureCommand>>>,
    measured_rows: IdSet<ElementId>,
    active_reveals: IdMap<ElementId, ActiveReveal>,
    active_reveal_evaluations: u64,
    accessibility_handles: IdMap<usize, Vec<ElementId>>,
    accessibility_handle_evaluations: u64,
    /// Elements with an [`crate::AccessibleText`].
    accessible_texts: Vec<ElementId>,
    /// Elements with an active descendant, in tree order.
    active_sources: Vec<ElementId>,
    image_nodes: Vec<ElementId>,
    live_image_nodes: Vec<ElementId>,
    pub(crate) scroll_handle_nodes: Vec<ElementId>,
    composed_buttons: Vec<ElementId>,
    order_dirty: bool,
    /// Labels with a new text that no layout has seen yet.
    changed_labels: IdSet<ElementId>,
    active: bool,
    caret_visible: bool,
    theme: Theme,
    /// What the root view read during its last evaluation.
    root_reads: PlacementReads,
    /// Window size that views see; `viewport` follows once it is laid out.
    window_size: [f32; 2],
    style_roots: IdSet<ElementId>,
    motion: animation_dispatch::Motion,
    #[cfg(debug_assertions)]
    memo: memo_dispatch::Checks,
    scroll_motion: Option<Box<scroll_motion::ScrollMotion>>,
    #[cfg(feature = "devtools")]
    pub(crate) inspector: inspector::State,
}
impl Ui {
    /// Mounts a root view. Preparing evaluates it for the first time.
    pub fn new<T: View>(runtime: &mut Runtime, root: Entity<T>) -> Result<Self, UiError> {
        Self::mounted(runtime, Box::new(ViewEntity(root)))
    }
    fn mounted(runtime: &mut Runtime, root: Box<dyn Component>) -> Result<Self, UiError> {
        let owner = root.mount(runtime)?;
        let taffy = LayoutTree::default();
        Ok(Self {
            owner,
            root_entity: root.entity_id(),
            #[cfg(all(feature = "devtools", feature = "native", unix))]
            root_name: root.view_name(),
            root_component: root,
            tree: next_runtime(),
            next_node: 1,
            mount_revision: 0,
            root: None,
            nodes: IdMap::default(),
            order: Vec::new(),
            paint_order: None,
            opacity_count: 0,
            taffy,
            viewport: None,
            measurement_generation: 0,
            geometry_ready: false,
            partial_tree: false,
            geometry_revision: 0,
            needs_evaluation: true,
            paint: paint_state::State::default(),
            input: input_dispatch::State::default(),
            text_client: text_client_dispatch::State::default(),
            scrolling: None,
            anchors: None,
            runtime: std::rc::Rc::downgrade(&runtime.inner),
            hovered: None,
            pressed: None,
            focused: None,
            keyboard_modality: true,
            focus_ring: crate::FocusRingPolicy::default(),
            focus_state: None,
            focus_input: 0,
            focus_cut: 0,
            links: None,
            dock_drag: None,
            dock_release: None,
            #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
            dock_external_preview: None,
            #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
            dock_native_outside: false,
            #[cfg(all(feature = "native-docking", not(target_arch = "wasm32")))]
            dock_native_allowed: false,
            overlays: None,
            stats: UiStats::default(),
            active_views: Vec::new(),
            component_nodes: Vec::new(),
            container_nodes: Vec::new(),
            overflow_bars: Vec::new(),
            toolbars: Vec::new(),
            editor_nodes: Vec::new(),
            editing_restore_nodes: Vec::new(),
            editing_commands: Default::default(),
            active_reveals: IdMap::default(),
            measured_rows: Default::default(),
            active_reveal_evaluations: 0,
            accessibility_handles: IdMap::default(),
            accessibility_handle_evaluations: 0,
            accessible_texts: Vec::new(),
            active_sources: Vec::new(),
            image_nodes: Vec::new(),
            live_image_nodes: Vec::new(),
            scroll_handle_nodes: Vec::new(),
            composed_buttons: Vec::new(),
            order_dirty: true,
            changed_labels: IdSet::default(),
            active: true,
            caret_visible: true,
            theme: Theme::default(),
            root_reads: PlacementReads::default(),
            window_size: [0.; 2],
            style_roots: IdSet::default(),
            motion: Default::default(),
            #[cfg(debug_assertions)]
            memo: Default::default(),
            scroll_motion: None,
            #[cfg(feature = "devtools")]
            inspector: inspector::State::default(),
        })
    }
    /// Root theme for this placement; subtree overrides remain independent.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }
    /// Installs a validated root theme without rebuilding views or resetting input.
    /// Prepare before painting/geometry input. Returns false for an identical theme.
    pub fn set_theme(&mut self, theme: Theme) -> Result<bool, UiError> {
        theme.validate()?;
        if self.theme == theme {
            return Ok(false);
        }
        if self
            .root_reads
            .theme
            .as_ref()
            .is_some_and(|read| *read != theme)
        {
            self.needs_evaluation = true;
        }
        self.theme = theme;
        self.paint.changed();
        if let Some(root) = self.root {
            self.style_roots.insert(root);
        }
        Ok(true)
    }
    /// Whether retained descriptions contain opacity below one (including hidden nodes).
    /// Custom GPU hosts use compose when this is true; CPU/custom painters can inspect
    /// ElementInfo.opacity and parent to implement their own subtree composition.
    pub fn needs_composition(&self) -> bool {
        self.opacity_count != 0 || self.motion_layers()
    }
    pub(crate) fn tree_id(&self) -> u64 {
        self.tree
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn composition_key(&self) -> [u64; 4] {
        [
            self.paint.content(),
            self.stats.style_resolutions,
            self.geometry_revision,
            self.measurement_generation,
        ]
    }
    /// The only elements whose content can differ since `key`, possibly repeated. `None`
    /// if anything else changed, which can affect every element.
    #[cfg(feature = "rendering")]
    pub(crate) fn changed_since(&self, key: [u64; 4]) -> Option<&[ElementId]> {
        (self.composition_key()[1..] == key[1..])
            .then(|| self.paint.changed_since(key[0]))
            .flatten()
    }
    /// [`Self::composition_key`] plus the layout passes, and the overlay motion revision,
    /// which changes layer opacity and offsets without other preparation work.
    #[cfg(feature = "rendering")]
    pub(crate) fn layer_key(&self) -> [u64; 6] {
        let [a, b, c, d] = self.composition_key();
        [a, b, c, d, self.stats.layout_passes, self.motion_revision()]
    }
    /// Current component placement identities, including the root. Native hosts use
    /// these to resolve the source window for a bound listener's update context.
    pub fn mount_ids(&self) -> impl Iterator<Item = crate::MountId> + '_ {
        let nodes = self.component_nodes.iter().chain(&self.container_nodes);
        std::iter::once(self.owner.mount_id()).chain(nodes.filter_map(|id| {
            self.nodes
                .get(id)?
                .mounted
                .as_ref()
                .map(|mount| mount.mount_id())
        }))
    }
    /// Changes only when this placement adds or removes a component mount.
    /// Hosts can use this to cache the identities returned by [`Self::mount_ids`].
    pub fn mount_revision(&self) -> u64 {
        self.mount_revision
    }
    /// Earliest deadline for views in this placement, in `Runtime::begin_frame`
    /// clock units. Custom hosts combine this with their own window timers.
    pub fn next_wakeup(&self, runtime: &Runtime) -> Option<std::time::Duration> {
        self.mount_ids()
            .filter_map(|mount| runtime.mount_wakeup(mount))
            .min()
    }
    /// Cumulative counters, suitable for before/after comparisons.
    pub fn stats(&self) -> UiStats {
        self.stats
    }
    /// External text measurement generation used by the prepared geometry snapshot.
    pub fn measurement_generation(&self) -> u64 {
        self.measurement_generation
    }
    /// Whether this placement has unevaluated component work or unavailable geometry.
    /// Hosts also account for viewport, font-generation and visual-input changes.
    pub fn needs_prepare(&self, runtime: &Runtime) -> Result<bool, AccessError> {
        let stale = self.content_needs_prepare(runtime)?;
        #[cfg(feature = "devtools")]
        let stale = stale || self.inspector_stale()?;
        Ok(stale)
    }
    fn content_needs_prepare(&self, runtime: &Runtime) -> Result<bool, AccessError> {
        if self.editing_transfer_pending()
            || self.scroll_commands_pending()
            || self.overlay_pending()
            || self.input.pending()
            || self.text_client.pending()
            || self.focus_state.as_ref().is_some_and(|s| s.pending())
            || self.focus_commands_queued(runtime)
        {
            return Ok(true);
        }
        if !self.geometry_ready
            || self.needs_evaluation
            || !self.style_roots.is_empty()
            || self.owner.dirty(runtime)?
            || self
                .root
                .is_some_and(|id| self.layout_stale(id).unwrap_or(true))
        {
            return Ok(true);
        }
        for id in &self.live_image_nodes {
            if let Some(node) = self.nodes.get(id)
                && let Some(props) = image_properties(&node.element)
                && let Some(size) = props.source.pixel_size()
                && node.image_size != [size[0] as f32, size[1] as f32]
            {
                return Ok(true);
            }
        }
        for &id in &self.component_nodes {
            if self.component_stale(runtime, id) && !self.waits_for_container(runtime, id) {
                return Ok(true);
            }
        }
        Ok(self.containers_pending(runtime))
    }
    /// Invalidates geometry after a viewport/DPI lifecycle change. State and retained
    /// identities survive, but geometry-based input waits for successful preparation.
    pub fn invalidate_geometry(&mut self) {
        self.geometry_ready = false;
    }
    /// Whether an identity belongs to this placement, also after node removal.
    pub fn owns_element(&self, id: ElementId) -> bool {
        id.tree == self.tree
    }
    /// Evaluates dirty components, reconciles descriptions, and computes affected layout.
    /// Invalid descriptions are rejected before that component's dependencies commit.
    /// A later child/measurement failure can follow earlier committed components;
    /// preparation is not a whole-tree rollback transaction. Retry after correction.
    pub fn prepare(
        &mut self,
        runtime: &mut Runtime,
        viewport: [f32; 2],
        measurer: &mut impl TextMeasure,
    ) -> Result<(), UiError> {
        #[cfg(feature = "devtools")]
        let started = self.begin_inspected_prepare();
        self.prepare_content(runtime, viewport, measurer)?;
        #[cfg(feature = "devtools")]
        self.update_inspector(runtime, viewport, measurer, started)?;
        Ok(())
    }
    fn prepare_content(
        &mut self,
        runtime: &mut Runtime,
        viewport: [f32; 2],
        measurer: &mut impl TextMeasure,
    ) -> Result<(), UiError> {
        profiling::scope!("rxui::Ui::prepare");
        self.begin_motion(runtime);
        if self.partial_tree {
            self.clean_partial_tree();
        }
        // Smooth scroll offsets for this frame, before views read scroll metrics.
        self.advance_scroll_motion()?;
        self.advance_drag(runtime)?;
        self.geometry_ready = false;
        let force_evaluation = self.needs_evaluation;
        // Retain retry intent even if a user view or measurer unwinds.
        self.needs_evaluation = true;
        let mut refining_viewports = HashSet::new();
        for attempt in 0..4 {
            let mut unrelated_work = false;
            let mut measurement_work = false;
            let result = self.prepare_inner(
                runtime,
                viewport,
                measurer,
                force_evaluation && attempt == 0,
            );
            if result.is_err() {
                self.needs_evaluation = true;
                self.clean_partial_tree();
                return result;
            }
            self.geometry_ready = false;
            self.needs_evaluation = true;
            let post = (|| {
                self.publish_focus()?;
                self.sync_overlay_focus();
                self.restore_dock_drop_focus();
                self.apply_focus_commands(runtime);
                self.apply_scroll_commands()?;
                self.clear_invalid_interaction();
                self.cancel_invalid_capture();
                self.refresh_dock_drag();
                self.advance_key_sequence(runtime)?;
                self.flush_input_cancellations(runtime)?;
                // Only the publications below may be deferred. Check other work
                // first, even when it dirties the same mount as a measured list.
                self.geometry_ready = true;
                self.needs_evaluation = false;
                self.sync_open_menu(runtime)?;
                self.publish_toolbars(runtime)?;
                unrelated_work = self.content_needs_prepare(runtime)?;
                unrelated_work |= self.publish_scroll_refinement(runtime, &refining_viewports)?;
                measurement_work = !refining_viewports.is_empty();
                refining_viewports = self.measure_virtual_rows(runtime)?;
                measurement_work |= !refining_viewports.is_empty();
                // Refined rows can move an anchor, so this does not count as unrelated.
                self.publish_anchors(runtime);
                Ok::<_, UiError>(())
            })();
            if let Err(error) = post {
                self.geometry_ready = false;
                self.needs_evaluation = true;
                self.clean_partial_tree();
                return Err(error);
            }
            self.geometry_ready = true;
            self.needs_evaluation = false;
            let defer_measurements = attempt == 3 && measurement_work && !unrelated_work;
            if !self.content_needs_prepare(runtime)? || defer_measurements {
                self.end_focus_request();
                self.finish_motion(runtime);
                return Ok(());
            }
            self.geometry_ready = false;
        }
        self.needs_evaluation = true;
        Err(UiError::UnstableControlLayout)
    }
    fn clean_partial_tree(&mut self) {
        self.accessibility_handles.clear();
        self.accessibility_handle_evaluations = 0;
        self.active_reveals.clear();
        self.partial_tree = false;
        let ids: IdSet<_> = self.nodes.keys().copied().collect();
        for node in self.nodes.values_mut() {
            node.children.retain(|id| ids.contains(id));
        }
        if self.root.is_some_and(|id| !ids.contains(&id)) {
            self.root = None;
        }
    }
    fn prepare_inner(
        &mut self,
        runtime: &mut Runtime,
        viewport: [f32; 2],
        measurer: &mut impl TextMeasure,
        force_evaluation: bool,
    ) -> Result<(), UiError> {
        if viewport.iter().any(|v| !v.is_finite() || *v < 0.) {
            return Err(UiError::InvalidGeometry);
        }
        self.collect_focus_commands(runtime);
        #[cfg(debug_assertions)]
        {
            self.memo = Default::default();
        }
        let resized = self.window_size != viewport;
        if resized {
            self.window_size = viewport;
            for id in self.component_nodes.iter().chain(&self.container_nodes) {
                if let Some(node) = self.nodes.get_mut(id) {
                    node.needs_evaluation |= node.reads.window;
                }
            }
        }
        let force_evaluation = force_evaluation || resized && self.root_reads.window;
        let before_focus = self.focused;
        self.snapshot_overlay_focus();
        let focus_anchor = self.tab_anchor();
        let evaluated = self.stats.component_evaluations;
        self.refresh_descriptions(runtime, force_evaluation, Builds::None)?;
        self.resolve_styles()?;
        self.cancel_invalid_capture();
        if self.flush_input_cancellations(runtime)? {
            self.refresh_descriptions(runtime, false, Builds::None)?;
            self.resolve_styles()?;
        }
        self.refresh_images(evaluated != self.stats.component_evaluations)?;
        let root = self.root.expect("initially dirty root");
        if self.order_dirty {
            self.rebuild_order(root);
        }
        self.collect_overlays(before_focus, viewport)?;
        let generation = measurer.generation();
        if generation != self.measurement_generation {
            for node in self.nodes.values() {
                if text(&node.element).is_some() {
                    self.taffy.mark_dirty(node.layout);
                }
            }
        }
        // Until bounds follow the new layout, a retry has to lay out again.
        let resized = self.viewport.take() != Some(viewport);
        let mut laid_out = self.layout_roots(root, viewport, resized, measurer)?;
        if !self.container_nodes.is_empty() {
            laid_out =
                self.settle_containers(runtime, root, viewport, before_focus, laid_out, measurer)?;
        }
        // A new corner radius moves the clips of descendants without a layout.
        if laid_out.root || self.taffy.moved(self.nodes[&root].layout) {
            self.update_bounds(
                root,
                [0., 0.],
                true,
                Bounds {
                    x: 0.,
                    y: 0.,
                    width: viewport[0],
                    height: viewport[1],
                },
            )?;
        }
        self.refresh_overlay_bounds(viewport)?;
        #[cfg(debug_assertions)]
        if laid_out.any() {
            self.warn_about_missing_sizes();
        }
        self.dismiss_unavailable_overlays(runtime)?;
        self.viewport = Some(viewport);
        self.measurement_generation = generation;
        if self.order_dirty {
            self.rebuild_order(root);
        }
        self.restore_tab_focus(focus_anchor);
        self.restore_toolbar_focus();
        self.clear_invalid_interaction();
        self.editor_nodes.retain(|id| self.nodes.contains_key(id));
        for index in 0..self.editor_nodes.len() {
            self.update_text_scroll(self.editor_nodes[index], measurer)?;
        }
        self.refresh_links(measurer)?;
        self.refresh_accessibility_handles();
        if self.active_reveal_evaluations != self.stats.component_evaluations || laid_out.any() {
            let active: IdMap<_, _> = self
                .active_sources
                .iter()
                .filter_map(|id| {
                    let handle = self.nodes[id]
                        .element
                        .semantics
                        .as_ref()?
                        .active_descendant
                        .as_ref()?;
                    if !self.semantic_visible(*id) {
                        return None;
                    }
                    let target = self
                        .accessibility_target(handle)
                        .filter(|target| !self.semantic_disabled(*target))?;
                    Some((*id, self.active_reveal_geometry(target, viewport)))
                })
                .collect();
            let pressed = self.input.pressed_target.take();
            for (&source, geometry) in &active {
                // Scrolling would move a pressed row from under a double click, and a
                // highlight elsewhere, such as in a list further down the page, must
                // not scroll what the user is looking at.
                if pressed != Some(geometry.target)
                    && self.active_reveals.get(&source) != Some(geometry)
                    && self.focused.is_some_and(|id| self.within(id, source))
                {
                    self.reveal(geometry.target);
                }
            }
            self.active_reveals = active;
            self.active_reveal_evaluations = self.stats.component_evaluations;
        }
        self.geometry_ready = true;
        self.needs_evaluation = false;
        Ok(())
    }
    /// Whether the next preparation may lay out the root again.
    fn layout_stale(&self, root: ElementId) -> Result<bool, UiError> {
        Ok(!self.changed_labels.is_empty() || self.taffy.dirty(self.nodes[&root].layout))
    }
    /// Marks the layout of the labels with a new text stale, except where the text measures
    /// the same as the old one in everything that layout used.
    fn measure_changed_labels(&mut self, measurer: &mut impl TextMeasure) -> Result<(), UiError> {
        let generation = measurer.generation();
        let labels: Vec<_> = self.changed_labels.iter().copied().collect();
        for id in labels {
            let Some(node) = self.nodes.get_mut(&id) else {
                continue;
            };
            // Layout measures the text anyway, or the label is hidden.
            if self.taffy.dirty(node.layout) {
                continue;
            }
            let fixed = fixed_axes(&self.taffy, node);
            // A measurer that unwinds leaves a record that asks for a new layout.
            let unknown = Measured {
                incomplete: true,
                ..Measured::default()
            };
            let mut measured = std::mem::replace(node.measured.get_mut(), unknown);
            let mut same = !measured.incomplete
                && (measured.answers.is_empty() || measured.source.1 == generation);
            let mut renewed = 0;
            for old in &mut measured.answers {
                if !same {
                    break;
                }
                let request = TextRequest {
                    width: old.width,
                    ..node.text_request()
                };
                self.stats.measurements += 1;
                let answer = measurer
                    .measure(id, request)
                    .and_then(|size| Ok((size, measurer.text_baseline(id, request)?)));
                // After an error or an invalid size, layout measures again and reports it.
                let Some((size, baseline)) = answer
                    .ok()
                    .filter(|(size, _)| size.iter().all(|v| v.is_finite() && *v >= 0.))
                else {
                    same = false;
                    break;
                };
                let before = std::mem::replace(&mut old.size, size);
                let first = std::mem::replace(&mut old.baseline, baseline);
                renewed += 1;
                same = (0..2).all(|i| {
                    !old.used[i]
                        || size[i] == before[i]
                        || fixed[i].is_some_and(|content| size[i].max(before[i]) <= content)
                }) && (!old.baseline_used || first == baseline);
            }
            if !same {
                self.taffy.mark_dirty(node.layout);
                // Layout asks again, and can use what the new text already answered.
                measured.answers.truncate(renewed);
                for answer in &mut measured.answers {
                    answer.used = [false; 2];
                    answer.baseline_used = false;
                }
                measured.incomplete = false;
            }
            measured.source = (node.text_revision, generation);
            *node.measured.get_mut() = measured;
        }
        self.changed_labels.clear();
        Ok(())
    }
    /// Lays out the root and every overlay whose layout is stale, or all of them, with
    /// the scrollbars and toolbar items that the resulting sizes call for.
    fn layout_roots(
        &mut self,
        root: ElementId,
        viewport: [f32; 2],
        all: bool,
        measurer: &mut impl TextMeasure,
    ) -> Result<LaidOut, UiError> {
        self.measure_changed_labels(measurer)?;
        self.prepare_toolbars()?;
        let mut laid_out = self.layout_stale_roots(root, viewport, all, measurer)?;
        let mut pass = laid_out;
        // Each pass settles at least the outermost of nested viewports and toolbars. The
        // bound keeps sizes that depend on each other from repeating layout forever.
        for _ in 0..=self.overflow_bars.len() + self.toolbars.len() {
            if !pass.any() || !(self.update_overflow_bars()? | self.fit_toolbars()?) {
                break;
            }
            pass = self.layout_stale_roots(root, viewport, false, measurer)?;
            laid_out.root |= pass.root;
            laid_out.overlay |= pass.overlay;
        }
        Ok(laid_out)
    }
    /// Shows and hides overflow scrollbars for the sizes just laid out. Returns whether
    /// that made a layout stale.
    fn update_overflow_bars(&mut self) -> Result<bool, UiError> {
        self.overflow_bars.retain(|id| self.nodes.contains_key(id));
        let mut changed = false;
        for index in 0..self.overflow_bars.len() {
            let id = self.overflow_bars[index];
            let node = &self.nodes[&id];
            let (ElementKind::Scrollbar(bar), Some(parent)) = (&node.element.kind, node.parent)
            else {
                continue;
            };
            let Some(overflow) = bar.overflow else {
                continue;
            };
            let layout = self.taffy.layout(self.nodes[&parent].layout);
            let size = [layout.content_box_width(), layout.content_box_height()];
            // Hidden, such as in an inactive tab. It keeps its bars until shown.
            if size[0] <= 0. || size[1] <= 0. {
                continue;
            }
            let collapsed = !overflow.bars(size)[bar.axis.index()];
            if collapsed == node.collapsed {
                continue;
            }
            self.set_collapsed(id, collapsed)?;
            changed = true;
        }
        Ok(changed)
    }
    fn layout_stale_roots(
        &mut self,
        root: ElementId,
        viewport: [f32; 2],
        all: bool,
        measurer: &mut impl TextMeasure,
    ) -> Result<LaidOut, UiError> {
        let mut laid_out = LaidOut::default();
        let layout = self.nodes[&root].layout;
        if all || self.taffy.dirty(layout) {
            laid_out.root = true;
            self.layout_subtree(layout, viewport, measurer)?;
        }
        let portals = self
            .overlays
            .as_ref()
            .map(|s| s.roots.clone())
            .unwrap_or_default();
        for id in portals {
            let layout = self.nodes[&id].layout;
            if all || self.taffy.dirty(layout) {
                laid_out.overlay = true;
                self.layout_subtree(layout, viewport, measurer)?;
            }
        }
        Ok(laid_out)
    }
    fn layout_subtree(
        &mut self,
        layout_root: NodeId,
        viewport: [f32; 2],
        measurer: &mut impl TextMeasure,
    ) -> Result<(), UiError> {
        profiling::scope!("rxui::layout");
        #[cfg(feature = "devtools")]
        let started = self.inspector.clock();
        let nodes = &self.nodes;
        let mut error = None;
        let measurements = &mut self.stats.measurements;
        let generation = measurer.generation();
        let mut captions = Vec::new();
        let available = Size {
            width: AvailableSpace::Definite(viewport[0]),
            height: AvailableSpace::Definite(viewport[1]),
        };
        self.taffy
            .compute(layout_root, available, &mut |inputs, id, style| {
                // From the top of the content box.
                let mut baseline = None;
                let mut output = taffy::compute_leaf_layout(
                    inputs,
                    style,
                    |_, _| 0.,
                    |known, available| {
                        // Taffy passes the border-box known size but expects a
                        // content-box measurement; its available space already
                        // excludes padding and border, so known axes take it.
                        let known = Size {
                            width: known
                                .width
                                .and(available.width.into_option())
                                .map(|width| width.max(0.)),
                            height: known
                                .height
                                .and(available.height.into_option())
                                .map(|height| height.max(0.)),
                        };
                        let node = &nodes[&id];
                        if let ElementKind::Image(props) = &node.element.kind {
                            let [w, h] = [
                                node.image_size[0] * props.uv[2],
                                node.image_size[1] * props.uv[3],
                            ];
                            return match (known.width, known.height) {
                                (Some(width), Some(height)) => Size { width, height },
                                (Some(width), None) => Size {
                                    width,
                                    height: if w > 0. { width * h / w } else { 0. },
                                },
                                (None, Some(height)) => Size {
                                    width: if h > 0. { height * w / h } else { 0. },
                                    height,
                                },
                                _ => Size {
                                    width: w,
                                    height: h,
                                },
                            };
                        }
                        if let ElementKind::Custom(custom) = &node.element.kind {
                            let size = custom.measure(crate::CustomMeasure {
                                known: [known.width, known.height],
                                available: [available.width, available.height],
                                font_size: node.font_size,
                                text_style: &node.text_style,
                                text: crate::custom::MeasureText {
                                    id,
                                    measurer: &mut *measurer,
                                    error: &mut error,
                                    measurements: &mut *measurements,
                                    count: 0,
                                },
                            });
                            if size.iter().any(|v| !v.is_finite() || *v < 0.) {
                                error.get_or_insert(UiError::InvalidGeometry);
                                return Size::ZERO;
                            }
                            return Size {
                                width: known.width.unwrap_or(size[0]),
                                height: known.height.unwrap_or(size[1]),
                            };
                        }
                        let Some(text) = node.displayed_text() else {
                            return Size::ZERO;
                        };
                        // A caption still needs its height to sit centered in a
                        // fixed-size button.
                        let caption =
                            matches!(node.element.kind, ElementKind::Button { text: Some(_), .. });
                        if let Size {
                            width: Some(width),
                            height: Some(height),
                        } = known
                            && !caption
                        {
                            return Size { width, height };
                        }
                        // Intrinsic grid probes can supply a known width below
                        // zero after ancestor padding. Text's content constraint
                        // is zero in that case, matching definite available space.
                        let width = known
                            .width
                            .map(|width| TextWidth::Available(width.max(0.)))
                            .unwrap_or(match available.width {
                                AvailableSpace::MinContent => TextWidth::MinContent,
                                AvailableSpace::MaxContent => TextWidth::MaxContent,
                                AvailableSpace::Definite(value) => {
                                    TextWidth::Available(value.max(0.))
                                }
                            });
                        // Taffy reads baselines of final layouts only.
                        let wants_baseline = inputs.run_mode == taffy::RunMode::PerformLayout;
                        let used = [known.width.is_none(), known.height.is_none()];
                        let mut measured =
                            is_label(&node.element).then(|| node.measured.borrow_mut());
                        if let Some(measured) = &mut measured {
                            measured.renew((node.text_revision, generation));
                            if let Some(answer) = measured.find(width) {
                                answer.used = [0, 1].map(|axis| answer.used[axis] || used[axis]);
                                let size = answer.size;
                                if wants_baseline {
                                    answer.baseline_used = true;
                                    baseline = answer.baseline.map(|first| (first, size[1]));
                                }
                                return Size {
                                    width: known.width.unwrap_or(size[0]),
                                    height: known.height.unwrap_or(size[1]),
                                };
                            }
                        }
                        *measurements += 1;
                        let request = TextRequest {
                            text,
                            width,
                            ..node.text_request()
                        };
                        let answer = measurer.measure(id, request).and_then(|size| {
                            if size.iter().any(|v| !v.is_finite() || *v < 0.) {
                                return Err(UiError::InvalidGeometry);
                            }
                            Ok(Answer {
                                width,
                                size,
                                used,
                                baseline: measurer.text_baseline(id, request)?,
                                baseline_used: wants_baseline,
                            })
                        });
                        let answer = match answer {
                            Ok(answer) => answer,
                            Err(e) => {
                                if let Some(measured) = &mut measured {
                                    measured.incomplete = true;
                                }
                                error.get_or_insert(e);
                                return Size::ZERO;
                            }
                        };
                        let size = answer.size;
                        if wants_baseline {
                            baseline = answer.baseline.map(|first| (first, size[1]));
                        }
                        if caption {
                            captions.push((id, size[1]));
                        }
                        if let Some(measured) = &mut measured {
                            measured.add(answer);
                        }
                        Size {
                            width: known.width.unwrap_or(size[0]),
                            height: known.height.unwrap_or(size[1]),
                        }
                    },
                );
                if inputs.run_mode != taffy::RunMode::PerformLayout {
                    return output;
                }
                let node = &nodes[&id];
                let edges = style
                    .padding
                    .resolve_or_zero(inputs.parent_size.width, |_, _| 0.)
                    + style
                        .border
                        .resolve_or_zero(inputs.parent_size.width, |_, _| 0.);
                let content = [
                    (output.size.width - edges.horizontal_axis_sum()).max(0.),
                    (output.size.height - edges.vertical_axis_sum()).max(0.),
                ];
                let first = match &node.element.kind {
                    ElementKind::Custom(custom) => custom.baseline(
                        content,
                        crate::CustomMeasure {
                            known: content.map(Some),
                            available: content.map(AvailableSpace::Definite),
                            font_size: node.font_size,
                            text_style: &node.text_style,
                            text: crate::custom::MeasureText {
                                id,
                                measurer: &mut *measurer,
                                error: &mut error,
                                measurements: &mut *measurements,
                                count: 0,
                            },
                        },
                    ),
                    // The caption is centered; see `node_text_origin`.
                    ElementKind::Button { .. } => {
                        baseline.map(|(first, height)| first + ((content[1] - height) / 2.).max(0.))
                    }
                    _ => baseline.map(|(first, _)| first),
                };
                if first.is_some_and(|v| !v.is_finite()) {
                    error.get_or_insert(UiError::InvalidGeometry);
                } else {
                    output.baselines.first = first.map(|v| edges.top + v);
                }
                output
            });
        for (id, height) in captions {
            let elements = self.nodes.len();
            if let Some(node) = self.nodes.get_mut(&id)
                && node.caption_height != height
            {
                node.caption_height = height;
                self.paint.element_changed(id, elements);
            }
        }
        self.stats.layout_passes += 1;
        #[cfg(feature = "devtools")]
        self.inspector.record(inspection::Phase::Layout, started);
        if let Some(error) = error {
            self.taffy.mark_dirty(layout_root);
            // The leaves that failed keep an empty size until they are measured again.
            for node in self.nodes.values() {
                if text(&node.element).is_some()
                    || matches!(node.element.kind, ElementKind::Custom(_))
                {
                    self.taffy.mark_dirty(node.layout);
                }
            }
            return Err(error);
        }
        Ok(())
    }
    fn refresh_descriptions(
        &mut self,
        runtime: &mut Runtime,
        force_evaluation: bool,
        builds: Builds,
    ) -> Result<(), UiError> {
        profiling::scope!("rxui::evaluate_views");
        #[cfg(feature = "devtools")]
        let started = self.inspector.clock();
        self.capture_editing_commands();
        // Cleared on success; an error or unwind leaves it for the next prepare.
        self.partial_tree = true;
        let before = self.stats.component_evaluations;
        self.active_views.clear();
        self.active_views.push(self.root_entity);
        if self.owner.dirty(runtime)? || force_evaluation {
            let (description, reads) =
                placed(runtime, self.theme.clone(), self.window_size, |runtime| {
                    self.root_component
                        .evaluate(self.owner.as_ref(), None, runtime)
                });
            let description = description?;
            self.root_reads = reads;
            self.stats.component_evaluations += 1;
            self.reconcile(runtime, self.root, description, None)?;
        }
        self.component_nodes
            .retain(|id| self.nodes.contains_key(id));
        // From the outside in, which is the order of creation: what describes a component
        // comes first, and can give it a new description or remove it.
        let (mut component, mut container) = (0, 0);
        loop {
            let next = self.component_nodes.get(component).copied();
            let build = builds.get(container, &self.container_nodes);
            if let Some(id) = build
                && next.is_none_or(|next| id.serial < next.serial)
            {
                container += 1;
                self.build_container(runtime, id)?;
            } else if let Some(id) = next {
                component += 1;
                if self.component_stale(runtime, id) && !self.waits_for_container(runtime, id) {
                    self.refresh_component(runtime, id)?;
                }
            } else {
                break;
            }
        }
        if before != self.stats.component_evaluations {
            self.composed_buttons.retain(|id| {
                self.nodes.get(id).is_some_and(|n| {
                    matches!(n.element.kind, ElementKind::Button { text: None, .. })
                })
            });
            self.composed_buttons.sort_unstable_by_key(|id| id.serial);
            self.composed_buttons.dedup();
            for id in self.composed_buttons.clone() {
                let mut labels = Vec::new();
                self.button_labels(id, &mut labels);
                let name = labels.join(" ");
                self.nodes.get_mut(&id).unwrap().button_name = name;
            }
        }
        self.publish_editing_bindings();
        self.restore_editing_requests();
        self.partial_tree = false;
        #[cfg(feature = "devtools")]
        self.inspector
            .record(inspection::Phase::Evaluation, started);
        Ok(())
    }
    fn button_labels(&self, id: ElementId, labels: &mut Vec<String>) {
        let node = &self.nodes[&id];
        // A collapsed toolbar item keeps its name for when it shows again.
        if node.element.style.display == Display::None
            || node.element.semantics.as_ref().is_some_and(|s| s.hidden)
        {
            return;
        }
        if let ElementKind::Label(text) = &node.element.kind {
            labels.push(text.clone());
        }
        if let ElementKind::RichText(rich) = &node.element.kind {
            labels.push(rich.text.clone());
        }
        for child in &node.children {
            self.button_labels(*child, labels);
        }
    }
    fn reconcile(
        &mut self,
        runtime: &mut Runtime,
        old: Option<ElementId>,
        element: Element,
        parent: Option<ElementId>,
    ) -> Result<ElementId, UiError> {
        let mut element = element.0;
        if parent.is_some_and(|id| matches!(self.nodes[&id].element.kind, ElementKind::Stack))
            && element.style.position != taffy::style::Position::Absolute
        {
            element.style.grid_row = taffy::prelude::line(1);
            element.style.grid_column = taffy::prelude::line(1);
        }
        if matches!(
            element.kind,
            ElementKind::Button { .. }
                | ElementKind::TextInput { .. }
                | ElementKind::Scrollbar(_)
                | ElementKind::Splitter(_)
        ) {
            let mut ancestor = parent;
            while let Some(id) = ancestor {
                let node = &self.nodes[&id];
                if matches!(node.element.kind, ElementKind::Button { .. }) {
                    return Err(UiError::NestedControl);
                }
                ancestor = node.parent;
            }
        }
        if let ElementKind::Component(component) = &element.kind
            && component.container().is_none()
            && component.memo().is_none()
            && self.active_views.contains(&component.entity_id())
        {
            return Err(UiError::RecursiveComponent(component.entity_id()));
        }
        let descriptions = std::mem::take(&mut element.children);
        let id = if let Some(id) = old
            && compatible(&self.nodes[&id].element, &element)
        {
            if disabled_kind(&self.nodes[&id].element) != disabled_kind(&element) {
                self.capture_paint(id, None);
            }
            if let ElementKind::Component(component) = &element.kind {
                self.compare_memo(runtime, id, component.as_ref());
            }
            let elements = self.nodes.len();
            let node = self.nodes.get_mut(&id).unwrap();
            let same_style = node.element.style == element.style;
            let same_paint = element.paints_like(&node.element, same_style);
            if !same_paint {
                self.paint.element_changed(id, elements);
            }
            self.order_dirty |= node.element.z_index != element.z_index
                || node
                    .element
                    .input
                    .as_ref()
                    .and_then(|p| p.overlay.as_ref())
                    .map(|p| p.modal)
                    != element
                        .input
                        .as_ref()
                        .and_then(|p| p.overlay.as_ref())
                        .map(|p| p.modal);
            node.layout_dirty |= !same_style
                || node.element.layout_overrides != element.layout_overrides
                || node.element.surface != element.surface;
            // Elements that paint alike differ in none of the fields in parentheses.
            if node.element.pointer_events != element.pointer_events
                || invalid(&node.element) != invalid(&element)
                || !same_paint
                    && (!same_style
                        || node.element.paint != element.paint
                        || node.element.font_size != element.font_size
                        || node.element.text_style != element.text_style
                        || node.element.theme != element.theme
                        || node.element.inert != element.inert
                        || node.element.button_variant != element.button_variant
                        || node.element.surface != element.surface
                        || node.element.states != element.states
                        || image_properties(&node.element) != image_properties(&element)
                        || node.element.layout_overrides != element.layout_overrides)
            {
                self.style_roots.insert(id);
            }
            if let (Some(old), Some(new)) =
                (image_properties(&node.element), image_properties(&element))
                && (old.uv[2..] != new.uv[2..])
                && (element.style.size.width.is_auto() || element.style.size.height.is_auto())
            {
                self.taffy.mark_dirty(node.layout);
            }
            if let (ElementKind::Custom(old), ElementKind::Custom(new)) =
                (&node.element.kind, &element.kind)
                && !new.measure_eq(old.as_ref())
            {
                self.taffy.mark_dirty(node.layout);
            }
            if rich_spans(&node.element) != rich_spans(&element) {
                self.style_roots.insert(id);
            }
            if text(&node.element) != text(&element) {
                if !is_label(&element) {
                    self.taffy.mark_dirty(node.layout);
                } else {
                    self.changed_labels.insert(id);
                }
                node.text_revision = node
                    .text_revision
                    .checked_add(1)
                    .expect("RXUI text revision exhausted");
            }
            // Selectable labels gain or lose their editing state with the flag.
            if has_editor(&element) != node.editor.is_some() {
                if node.editor.is_some() {
                    node.editor = None;
                } else {
                    node.editor = Some(Box::new(Editor::new(
                        text(&element).unwrap_or(""),
                        masked(&element),
                    )));
                    if !self.editor_nodes.contains(&id) {
                        self.editor_nodes.push(id);
                    }
                }
            } else if !matches!(element.kind, ElementKind::TextInput { .. })
                && let (Some(editor), Some(old), Some(new)) =
                    (&mut node.editor, text(&node.element), text(&element))
            {
                editor.reconcile(old, new);
            }
            if let (
                Some(editor),
                ElementKind::TextInput { value: old, .. },
                ElementKind::TextInput {
                    value: new,
                    read_only,
                    disabled,
                    change,
                    ..
                },
            ) = (&mut node.editor, &node.element.kind, &element.kind)
            {
                let mask = masked(&element);
                if ((*read_only || *disabled || change.is_none() || mask)
                    && editor.cancel_composition())
                    || editor.masked != mask
                {
                    editor.masked = mask;
                    editor.rebuild(old);
                    node.text_revision = node
                        .text_revision
                        .checked_add(1)
                        .expect("RXUI text revision exhausted");
                    self.taffy.mark_dirty(node.layout);
                }
                // Equal bytes do not establish document identity. A new document
                // starts a fresh editing session; accepted version increments do not.
                let old_identity = node
                    .element
                    .text_editing
                    .as_ref()
                    .and_then(|p| p.identity.as_ref());
                let new_identity = element
                    .text_editing
                    .as_ref()
                    .and_then(|p| p.identity.as_ref());
                if old_identity
                    .zip(new_identity)
                    .is_some_and(|(a, b)| a.document != b.document)
                {
                    if editor.cancel_composition() {
                        editor.rebuild(new);
                        node.text_revision = node
                            .text_revision
                            .checked_add(1)
                            .expect("RXUI text revision exhausted");
                        self.taffy.mark_dirty(node.layout);
                        self.paint.element_changed(id, elements);
                    }
                    let ime_reset_revision = editor.ime_reset_revision;
                    **editor = Editor::new(new, mask);
                    editor.ime_reset_revision = ime_reset_revision;
                }
                // A stored clone of an old description must not keep its weak
                // handle binding live after this description is replaced.
                if node.element.text_editing.is_some() || element.text_editing.is_some() {
                    editor.life = Default::default();
                }
                editor.reconcile(old, new);
            }
            if matches!(element.kind, ElementKind::Button { text: None, .. })
                && !matches!(node.element.kind, ElementKind::Button { text: None, .. })
            {
                self.composed_buttons.push(id);
            }
            self.opacity_count += usize::from(element.opacity < 1.);
            self.opacity_count -= usize::from(node.element.opacity < 1.);
            if node.element.scroll_handle.is_none() && element.scroll_handle.is_some() {
                self.scroll_handle_nodes.push(id);
            }
            node.semantic_revision += 1;
            if node.element.clip != element.clip || node.element.scroll != element.scroll {
                self.taffy.mark_moved(node.layout);
            }
            std::mem::replace(&mut node.element, element).recycle();
            self.stats.reused_nodes += 1;
            id
        } else {
            if let Some(old) = old {
                self.remove(old)?;
            }
            let id = ElementId {
                tree: self.tree,
                serial: self.next_node,
            };
            self.next_node = self
                .next_node
                .checked_add(1)
                .expect("RXUI element identity exhausted");
            let mounted = if let ElementKind::Component(component) = &element.kind {
                self.mount_revision += 1;
                Some(component.mount(runtime)?)
            } else {
                None
            };
            let container = match &element.kind {
                ElementKind::Component(component) if component.container().is_some() => {
                    Some(Box::default())
                }
                _ => None,
            };
            let ancestors = if mounted.is_some() {
                if container.is_some() {
                    self.container_nodes.push(id);
                } else {
                    self.component_nodes.push(id);
                }
                self.active_views.clone()
            } else {
                Vec::new()
            };
            let layout = self.taffy.insert(
                element.style.clone(),
                id,
                matches!(element.kind, ElementKind::Image(_) | ElementKind::Custom(_)),
            );
            let editor = if has_editor(&element) {
                self.editor_nodes.push(id);
                Some(Box::new(Editor::new(
                    text(&element).unwrap_or(""),
                    masked(&element),
                )))
            } else {
                None
            };
            if matches!(element.kind, ElementKind::Button { text: None, .. }) {
                self.composed_buttons.push(id);
            }
            if matches!(element.kind, ElementKind::Image(_)) {
                self.image_nodes.push(id);
            }
            if element.scroll_handle.is_some() {
                self.scroll_handle_nodes.push(id);
            }
            let collapsed =
                matches!(&element.kind, ElementKind::Scrollbar(p) if p.overflow.is_some());
            if collapsed {
                self.overflow_bars.push(id);
            }
            self.style_roots.insert(id);
            self.opacity_count += usize::from(element.opacity < 1.);
            self.nodes.insert(
                id,
                Node {
                    element,
                    layout,
                    children: Vec::new(),
                    mounted,
                    container,
                    bounds: Bounds::default(),
                    content_bounds: Bounds::default(),
                    visible: false,
                    collapsed,
                    needs_evaluation: true,
                    #[cfg(feature = "devtools")]
                    builds: 0,
                    ancestors,
                    text_revision: 1,
                    measured: RefCell::default(),
                    semantic_revision: 1,
                    parent,
                    clip_bounds: Bounds::default(),
                    rounded_clip: None,
                    rounded_clips: Default::default(),
                    scroll_offset: [0.; 2],
                    scroll_range: [0.; 2],
                    painted_offset: [0.; 2],
                    editor,
                    reads: PlacementReads::default(),
                    resolved_theme: Theme::default(),
                    color_binding: ThemeColor::Text.into(),
                    font_binding: None,
                    font_size: 16.,
                    text_binding: Default::default(),
                    spans: Box::default(),
                    text_style: Default::default(),
                    paint: ResolvedPaint::new(&Theme::default(), Theme::default().palette().text),
                    state_paints: None,
                    border: [0.; 4],
                    layout_dirty: true,
                    image_size: [0.; 2],
                    caption_height: 0.,
                    image_tint: [1.; 4],
                    button_owner: None,
                    control_color: false,
                    inert: false,
                    pointer_allowed: true,
                    button_name: String::new(),
                },
            );
            if let Some(parent) = parent {
                self.nodes.get_mut(&parent).unwrap().children.push(id);
            }
            self.stats.created_nodes += 1;
            self.paint.tree_changed();
            self.order_dirty = true;
            id
        };
        if parent.is_none() {
            self.root = Some(id);
        }
        let node = self.nodes.get_mut(&id).unwrap();
        let (contains, mounted) = (node.container.is_some(), node.mounted.is_some());
        // The new builder of a container runs once the size it needs is laid out.
        node.needs_evaluation |= contains;
        let rich = matches!(node.element.kind, ElementKind::RichText(_));
        let measured_row = node
            .element
            .input
            .as_ref()
            .map(|p| p.measured_row.is_some());
        if measured_row == Some(true) {
            self.measured_rows.insert(id);
        } else {
            self.measured_rows.remove(&id);
        }
        // Most elements have no input properties, which these look at.
        if measured_row.is_some() {
            self.register_focus_node(id);
            self.register_toolbar(id);
            self.register_overlay_node(id);
        }
        if rich {
            self.register_link_node(id);
        }
        if mounted && !contains {
            self.refresh_component(runtime, id)?;
        } else if !contains {
            self.reconcile_children(runtime, id, descriptions)?;
        }
        Ok(id)
    }
    fn reconcile_children(
        &mut self,
        runtime: &mut Runtime,
        parent: ElementId,
        descriptions: Vec<Element>,
    ) -> Result<(), UiError> {
        let old = &self.nodes[&parent].children;
        if old.is_empty() && descriptions.is_empty() {
            return Ok(());
        }
        let key = |id: &ElementId| self.nodes[id].element.key.as_ref();
        // Most lists keep their order, so only children after the first difference need a
        // search. Keys are unique, so those before it cannot match anything else.
        let same = old
            .iter()
            .zip(&descriptions)
            .take_while(|(id, description)| key(id) == description.0.key.as_ref())
            .count();
        let moved = old[same..].to_vec();
        let keyed: HashMap<_, _> = moved
            .iter()
            .filter_map(|id| Some((key(id)?.clone(), *id)))
            .collect();
        // Unkeyed children match by position among unkeyed siblings only, so inserting or
        // removing a keyed sibling does not shift them onto the wrong node.
        let unkeyed: Vec<_> = moved
            .iter()
            .copied()
            .filter(|id| key(id).is_none())
            .collect();
        let mut unkeyed = unkeyed.into_iter();
        let mut next = Vec::with_capacity(descriptions.len());
        for (index, description) in descriptions.into_iter().enumerate() {
            let candidate = match &description.0.key {
                // Created children are added behind the old ones.
                _ if index < same => Some(self.nodes[&parent].children[index]),
                Some(key) => keyed.get(key).copied(),
                None => unkeyed.next(),
            };
            next.push(self.reconcile(runtime, candidate, description, Some(parent))?);
        }
        if !moved.is_empty() {
            let retained: IdSet<_> = next.iter().copied().collect();
            for id in moved {
                if !retained.contains(&id) && self.nodes.contains_key(&id) {
                    self.remove(id)?;
                }
            }
        }
        let layout = self.nodes[&parent].layout;
        let children = next
            .iter()
            .map(|id| &self.nodes[id])
            .filter(|node| !node.is_overlay())
            .map(|node| node.layout);
        if !children
            .clone()
            .eq(self.taffy.children(layout).iter().copied())
        {
            let children: Vec<_> = children.collect();
            self.taffy.set_children(layout, &children);
            self.order_dirty = true;
        }
        let node = self.nodes.get_mut(&parent).unwrap();
        if node.children != next {
            self.paint.tree_changed();
            node.semantic_revision += 1;
        }
        node.children = next;
        Ok(())
    }
    fn component_stale(&self, runtime: &Runtime, id: ElementId) -> bool {
        self.nodes.get(&id).is_some_and(|node| {
            let mounted = node.mounted.as_ref().unwrap();
            node.needs_evaluation || runtime.inner.mount_dirty(mounted.mount_id())
        })
    }
    fn refresh_component(&mut self, runtime: &mut Runtime, id: ElementId) -> Result<(), UiError> {
        // An earlier component's new description can remove a later one.
        let Some(node) = self.nodes.get(&id) else {
            return Ok(());
        };
        let mounted = node.mounted.as_ref().unwrap();
        if node.needs_evaluation || runtime.inner.mount_dirty(mounted.mount_id()) {
            let ElementKind::Component(component) = &node.element.kind else {
                unreachable!()
            };
            let component = component.clone();
            let entity_id = component.entity_id();
            let previous = std::mem::replace(&mut self.active_views, node.ancestors.clone());
            self.active_views.push(entity_id);
            self.nodes.get_mut(&id).unwrap().needs_evaluation = true;
            let theme = self.evaluation_theme(id);
            #[cfg(debug_assertions)]
            let outer_check = self.begin_check(runtime, id);
            let result = (|| {
                let (description, reads) = placed(runtime, theme, self.window_size, |runtime| {
                    let node = &self.nodes[&id];
                    let mounted = node.mounted.as_deref().unwrap();
                    component.evaluate(mounted, node.container.as_deref(), runtime)
                });
                #[cfg_attr(not(debug_assertions), expect(unused_mut))]
                let mut description = description?;
                #[cfg(debug_assertions)]
                self.check_memo(runtime, id, component.as_ref(), &mut description, &reads);
                let node = self.nodes.get_mut(&id).unwrap();
                node.reads = reads;
                #[cfg(feature = "devtools")]
                {
                    node.builds += 1;
                }
                self.stats.component_evaluations += 1;
                self.reconcile_children(runtime, id, vec![description])
            })();
            self.active_views = previous;
            #[cfg(debug_assertions)]
            self.end_check(outer_check);
            result?;
            self.nodes.get_mut(&id).unwrap().needs_evaluation = false;
        }
        Ok(())
    }
    /// The theme a component placement's view sees: the nearest `Element::theme`
    /// at or above its node, else the placement's root theme.
    fn evaluation_theme(&self, id: ElementId) -> Theme {
        let mut current = Some(id);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if let Some(theme) = &node.element.theme {
                return theme.clone();
            }
            current = node.parent;
        }
        self.theme.clone()
    }
    fn resolve_styles(&mut self) -> Result<(), UiError> {
        profiling::scope!("rxui::resolve_styles");
        if self.style_roots.is_empty() {
            return Ok(());
        }
        let roots: Vec<_> = self
            .style_roots
            .iter()
            .copied()
            .filter(|id| {
                let Some(node) = self.nodes.get(id) else {
                    return false;
                };
                let mut parent = node.parent;
                while let Some(id) = parent {
                    if self.style_roots.contains(&id) {
                        return false;
                    }
                    parent = self.nodes.get(&id).and_then(|n| n.parent);
                }
                true
            })
            .collect();
        for id in roots {
            let (theme, color, font, text) = self.nodes[&id]
                .parent
                .and_then(|p| self.nodes.get(&p))
                .map_or_else(
                    || {
                        (
                            self.theme.clone(),
                            ThemeColor::Text.into(),
                            None,
                            Default::default(),
                        )
                    },
                    |p| {
                        (
                            p.resolved_theme.clone(),
                            p.color_binding,
                            p.font_binding,
                            p.text_binding.clone(),
                        )
                    },
                );
            self.resolve_subtree(id, &theme, color, font, &text)?;
        }
        self.style_roots.clear();
        Ok(())
    }
    fn resolve_subtree(
        &mut self,
        id: ElementId,
        parent_theme: &Theme,
        parent_color: StyleColor,
        parent_font: Option<f32>,
        parent_text: &crate::typography::Overrides,
    ) -> Result<(), UiError> {
        let inert = self.nodes[&id].element.inert
            || self.nodes[&id]
                .parent
                .is_some_and(|parent| self.nodes[&parent].inert);
        // Cancel preedit before layout rather than while clearing focus afterward.
        if inert {
            self.cancel_composition(id);
        }
        let node = &self.nodes[&id];
        let element = &node.element;
        let theme = element.theme.as_ref().unwrap_or(parent_theme).clone();
        let color = element.paint.color.unwrap_or(parent_color);
        let own_text = element.text_style.as_deref();
        let role = own_text.and_then(|own| own.role);
        // A role resolves to concrete values here, which descendants inherit.
        let font = element
            .font_size
            .or(role.map(|r| theme.sizes().role_size(r)))
            .or(parent_font);
        let font_size = font.unwrap_or(theme.sizes().font_size);
        let mut text_binding =
            own_text.map_or_else(|| parent_text.clone(), |own| own.over(parent_text));
        if let Some(role) = role
            && own_text.and_then(|own| own.weight).is_none()
        {
            text_binding.weight = Some(theme.sizes().role_weight(role));
        }
        // Bordered and filled buttons label in medium weight unless a weight is
        // set on them or inherited.
        if matches!(element.kind, ElementKind::Button { .. })
            && element.surface == crate::element::Surface::Plain
            && element.button_variant != crate::ButtonVariant::Quiet
            && text_binding.weight.is_none()
        {
            text_binding.weight = Some(crate::FontWeight::MEDIUM);
        }
        let mut text_style = text_binding.resolve(&theme);
        let control = matches!(
            element.kind,
            ElementKind::Button { .. } | ElementKind::TextInput { .. }
        );
        let input = matches!(element.kind, ElementKind::TextInput { .. });
        if has_editor(element) {
            text_style.overflow = crate::TextOverflow::Wrap;
        }
        let metrics = theme.sizes();
        let part = match element.surface {
            crate::element::Surface::Part(part) => Some(part),
            _ => None,
        };
        let list_row = matches!(element.surface, crate::element::Surface::Row { .. });
        let layout = if node.layout_dirty
            || element.scroll.is_some()
            || ((control || part.is_some() || list_row) && metrics != node.resolved_theme.sizes())
        {
            let mut layout = element.style.clone();
            if control {
                use taffy::geometry::Rect;
                let all = |x, y| Rect {
                    left: length(x),
                    right: length(x),
                    top: length(y),
                    bottom: length(y),
                };
                if element.layout_overrides & 1 == 0 {
                    layout.padding = if input {
                        all(metrics.input_padding_x, metrics.input_padding_y)
                    } else {
                        all(metrics.button_padding_x, metrics.button_padding_y)
                    };
                }
                if element.layout_overrides & 8 == 0 {
                    layout.border = all(metrics.border_width, metrics.border_width);
                }
                if input {
                    if element.layout_overrides & 2 == 0 {
                        layout.size.width = length(metrics.input_width);
                    }
                    // Text areas size to their content above their minimum height.
                    let area = matches!(
                        &element.kind,
                        ElementKind::TextInput { options: Some(o), .. } if o.multiline
                    );
                    if element.layout_overrides & 4 == 0 && !area {
                        layout.size.height = length(metrics.input_height);
                    }
                }
            }
            // A part's sizes win over the control defaults, as a segment's do.
            if let Some(part) = part {
                part.layout(metrics, &mut layout, element.layout_overrides);
            }
            if list_row {
                // Rows are denser than controls: no vertical padding, and a minimum
                // height that taller content may exceed.
                if element.layout_overrides & 1 == 0 {
                    let x = length(metrics.row_padding_x);
                    let y = length(0.);
                    layout.padding = taffy::geometry::Rect {
                        left: x,
                        right: x,
                        top: y,
                        bottom: y,
                    };
                }
                if element.layout_overrides & 4 == 0
                    && layout.min_size.height == LengthPercentageAuto::auto()
                {
                    layout.min_size.height = length(metrics.row_height);
                }
            }
            // The parent's direction can change without this element changing.
            if let Some(parent) = node.parent
                && element.scroll_shrinks(self.nodes[&parent].element.style.flex_direction)
            {
                layout.flex_shrink = 1.;
            }
            if node.collapsed {
                layout.position = taffy::Position::Absolute;
            }
            Some(layout)
        } else {
            None
        };
        let (mut paint, states) = default_paint(element, &theme, color.resolve(&theme));
        // A row's ring stays inside it at any explicit width.
        let inside_ring = matches!(element.surface, crate::element::Surface::Row { .. })
            && element.paint.focus_offset.is_none();
        let states = states.map(|mut states| {
            for state in &mut states {
                element.paint.apply(&theme, state);
            }
            if let Some(patches) = &element.states {
                patches.hover.apply(&theme, &mut states[0]);
                patches.pressed.apply(&theme, &mut states[1]);
                patches.disabled.apply(&theme, &mut states[2]);
            }
            if inside_ring {
                for state in &mut states {
                    state.focus_offset = -state.focus_width;
                }
            }
            Box::new(states)
        });
        element.paint.apply(&theme, &mut paint);
        if inside_ring {
            paint.focus_offset = -paint.focus_width;
        }
        let children = node.children.clone();
        let layout_id = node.layout;
        if let Some(layout) = layout
            && self.taffy.style(layout_id) != &layout
        {
            // A grid also uses sizes of labels that did not matter before; see `fixed_axes`.
            if self.taffy.style(layout_id).display != layout.display {
                for child in self.taffy.children(layout_id).to_vec() {
                    self.taffy.mark_dirty(child);
                }
            }
            self.taffy.set_style(layout_id, layout);
        }
        let (button_owner, control_color) = self.nodes[&id]
            .parent
            .and_then(|p| self.nodes.get(&p).map(|n| (p, n)))
            .map_or((None, false), |(parent, n)| {
                if matches!(n.element.kind, ElementKind::Button { .. }) {
                    (Some(parent), true)
                } else {
                    (n.button_owner, n.control_color)
                }
            });
        let inherited = self.nodes[&id].parent.map(|parent| &self.nodes[&parent]);
        let inert = self.nodes[&id].element.inert || inherited.is_some_and(|n| n.inert);
        let pointer_allowed = !inert
            && self.nodes[&id].element.pointer_events != crate::PointerEvents::None
            && inherited.is_none_or(|n| n.pointer_allowed);
        let control_color = control_color && self.nodes[&id].element.paint.color.is_none();
        self.capture_paint(id, Some(&theme));
        let node = self.nodes.get_mut(&id).unwrap();
        node.inert = inert;
        node.pointer_allowed = pointer_allowed;
        node.button_owner = button_owner;
        node.control_color = control_color;
        // Theme-bound span colors change with the theme; sizes and families can
        // change with the description.
        let spans: Box<[crate::ResolvedSpan]> = match &node.element.kind {
            ElementKind::RichText(rich) => rich
                .spans
                .iter()
                .map(|(range, style)| style.resolve(range.clone(), &theme))
                .collect(),
            _ => Box::default(),
        };
        if spans != node.spans {
            let metrics = spans.len() != node.spans.len()
                || spans.iter().zip(&node.spans).any(|(a, b)| {
                    a.range != b.range
                        || a.family != b.family
                        || a.weight != b.weight
                        || a.style != b.style
                        || a.font_size != b.font_size
                        || a.features != b.features
                });
            if metrics {
                self.taffy.mark_dirty(layout_id);
            }
            node.spans = spans;
            node.text_revision = node
                .text_revision
                .checked_add(1)
                .expect("RXUI text revision exhausted");
            if !metrics {
                let revision = node.text_revision;
                node.measured.get_mut().adopt(revision - 1, revision);
            }
        }
        if (node.font_size != font_size || node.text_style != text_style)
            && (node.displayed_text().is_some()
                || matches!(node.element.kind, ElementKind::Custom(_)))
        {
            self.taffy.mark_dirty(layout_id);
            node.text_revision = node
                .text_revision
                .checked_add(1)
                .expect("RXUI text revision exhausted");
        }
        if node.reads.theme.as_ref().is_some_and(|read| *read != theme) {
            node.needs_evaluation = true;
        }
        node.resolved_theme = theme.clone();
        node.color_binding = color;
        node.font_binding = font;
        node.layout_dirty = false;
        node.font_size = font_size;
        node.text_style = text_style;
        node.image_tint = if let ElementKind::Image(props) = &node.element.kind {
            props.tint.resolve(&theme)
        } else {
            [1.; 4]
        };
        if node.paint.radii != paint.radii {
            // Descendants are clipped to them.
            self.taffy.mark_moved(layout_id);
        }
        node.paint = paint;
        node.state_paints = states;
        self.stats.style_resolutions += 1;
        node.text_binding = text_binding.clone();
        for child in children {
            self.resolve_subtree(child, &theme, color, font, &text_binding)?;
        }
        Ok(())
    }
    fn refresh_images(&mut self, refresh_all: bool) -> Result<(), UiError> {
        if refresh_all {
            self.image_nodes.retain(|id| self.nodes.contains_key(id));
            self.live_image_nodes.clear();
            self.live_image_nodes
                .extend(self.image_nodes.iter().copied().filter(|id| {
                    image_properties(&self.nodes[id].element)
                        .is_some_and(|props| props.source.is_live())
                }));
        }
        let ids = if refresh_all {
            &self.image_nodes
        } else {
            &self.live_image_nodes
        };
        for id in ids {
            let node = self.nodes.get_mut(id).unwrap();
            let ElementKind::Image(props) = &node.element.kind else {
                continue;
            };
            if let Some(size) = props.source.pixel_size() {
                let size = [size[0] as f32, size[1] as f32];
                if size != node.image_size {
                    node.image_size = size;
                    let style = self.taffy.style(node.layout);
                    if style.size.width.is_auto() || style.size.height.is_auto() {
                        self.taffy.mark_dirty(node.layout);
                    }
                }
            }
        }
        Ok(())
    }
    fn remove(&mut self, id: ElementId) -> Result<(), UiError> {
        let mut capture = self.captured_pointer();
        while let Some(current) = capture {
            if current == id {
                self.cancel_capture(crate::PointerCancelReason::TargetUnavailable);
                break;
            }
            capture = self.nodes.get(&current).and_then(|n| n.parent);
        }
        let exit = self.begin_exit(id);
        self.paint.tree_changed();
        let mut node = self.nodes.remove(&id).unwrap();
        if node.mounted.is_some() {
            self.mount_revision += 1;
        }
        if let Some(overlays) = &mut self.overlays {
            overlays.forget(id);
        }
        self.opacity_count -= usize::from(node.element.opacity < 1.);
        for child in std::mem::take(&mut node.children) {
            self.remove(child)?;
        }
        self.taffy.remove(node.layout);
        self.changed_labels.remove(&id);
        self.stats.removed_nodes += 1;
        self.order_dirty = true;
        self.retire_node(id, node, exit);
        Ok(())
    }
    fn update_bounds(
        &mut self,
        id: ElementId,
        origin: [f32; 2],
        visible: bool,
        clip: Bounds,
    ) -> Result<(), UiError> {
        let node = &self.nodes[&id];
        let rounded_clips = match node.parent {
            Some(parent) if !node.is_overlay() => {
                let parent = &self.nodes[&parent];
                (parent.descendant_rounded_clips()).unwrap_or_else(|| parent.rounded_clips.clone())
            }
            _ => Default::default(),
        };
        self.update_node_bounds(id, true, origin, visible, clip, &rounded_clips)
    }
    /// Writes the positions that follow from the layout, and skips a subtree where nothing
    /// can differ from the last visit. [`LayoutTree::moved`] tells about changes inside it,
    /// and the comparison here about those that come from outside. It can visit every node,
    /// so it looks each one up as rarely as it can.
    /// An overlay below the `root` has its own position and is left out.
    fn update_node_bounds(
        &mut self,
        id: ElementId,
        root: bool,
        origin: [f32; 2],
        visible: bool,
        clip: Bounds,
        rounded_clips: &std::sync::Arc<[RoundedClip]>,
    ) -> Result<(), UiError> {
        let elements = self.nodes.len();
        let node = self.nodes.get_mut(&id).unwrap();
        if !root && node.is_overlay() {
            return Ok(());
        }
        let clips_differ = !std::sync::Arc::ptr_eq(&node.rounded_clips, rounded_clips)
            && node.rounded_clips != *rounded_clips;
        if clips_differ {
            node.rounded_clip = rounded_clips.last().copied();
            node.rounded_clips = rounded_clips.clone();
        }
        let layout = *self.taffy.layout(node.layout);
        let visible = visible && !node.undisplayed();
        let bounds = Bounds {
            x: origin[0] + layout.location.x,
            y: origin[1] + layout.location.y,
            width: layout.size.width,
            height: layout.size.height,
        };
        if [bounds.x, bounds.y, bounds.width, bounds.height]
            .iter()
            .any(|v| !v.is_finite())
        {
            self.taffy.mark_moved(node.layout);
            return Err(UiError::InvalidGeometry);
        }
        if !clips_differ
            && node.bounds == bounds
            && node.clip_bounds == clip
            && node.visible == visible
            && !self.taffy.moved(node.layout)
        {
            return Ok(());
        }
        // An error leaves it marked, so the next visit starts over.
        self.taffy.mark_moved(node.layout);
        let border = [
            layout.border.left,
            layout.border.right,
            layout.border.top,
            layout.border.bottom,
        ];
        let content_bounds = Bounds {
            x: bounds.x + layout.border.left + layout.padding.left,
            y: bounds.y + layout.border.top + layout.padding.top,
            width: (bounds.width
                - layout.padding.left
                - layout.padding.right
                - layout.border.left
                - layout.border.right)
                .max(0.),
            height: (bounds.height
                - layout.padding.top
                - layout.padding.bottom
                - layout.border.top
                - layout.border.bottom)
                .max(0.),
        };
        // A clipping element clips its descendants, not its own painting: its
        // shadow and outside focus ring extend beyond its box.
        let mut changed = node.bounds != bounds
            || node.content_bounds != content_bounds
            || node.clip_bounds != clip
            || node.border != border;
        let shown = node.visible != visible;
        node.bounds = bounds;
        node.content_bounds = content_bounds;
        node.clip_bounds = clip;
        node.border = border;
        node.visible = visible;
        // Display:none panels retain their last valid scroll state. Hidden Taffy
        // layouts have zero extents; clamp against fresh content when shown again.
        if visible && (node.element.scroll.is_some() || node.scroll_range != [0.; 2]) {
            let allowed = node
                .element
                .scroll
                .map_or([false; 2], |axes| axes.allowed());
            let range = [
                if allowed[0] {
                    layout.scroll_width()
                } else {
                    0.
                },
                if allowed[1] {
                    layout.scroll_height()
                } else {
                    0.
                },
            ];
            if range.iter().any(|v| !v.is_finite()) {
                self.paint.tree_changed();
                return Err(UiError::InvalidGeometry);
            }
            changed |= node.scroll_range != range;
            node.scroll_range = range;
            for axis in 0..2 {
                node.scroll_offset[axis] =
                    node.scroll_offset[axis].clamp(0., node.scroll_range[axis]);
            }
        }
        // The offset can already differ from the painted one: scrolling writes it first.
        changed |= node.painted_offset != node.scroll_offset;
        node.painted_offset = node.scroll_offset;
        if shown {
            self.paint.tree_changed();
        } else if changed {
            self.paint.element_changed(id, elements);
        }
        let child_clip = if node.element.clip {
            clip.intersection(node.descendant_clip_box())
        } else {
            clip
        };
        let child_origin = [
            bounds.x - node.scroll_offset[0],
            bounds.y - node.scroll_offset[1],
        ];
        if node.children.is_empty() {
            self.taffy.set_placed(node.layout);
            return Ok(());
        }
        let own_rounded_clips = node.descendant_rounded_clips();
        let child_rounded_clips = own_rounded_clips.as_ref().unwrap_or(rounded_clips);
        let children = std::mem::take(&mut node.children);
        let result = children.iter().try_for_each(|&child| {
            self.update_node_bounds(
                child,
                false,
                child_origin,
                visible,
                child_clip,
                child_rounded_clips,
            )
        });
        let node = self.nodes.get_mut(&id).unwrap();
        node.children = children;
        if result.is_ok() {
            self.taffy.set_placed(node.layout);
        }
        result
    }
    fn collect_order(&mut self, id: ElementId) {
        self.order.push(id);
        for child in self.nodes[&id].children.clone() {
            self.collect_order(child);
        }
    }
    fn rebuild_order(&mut self, root: ElementId) {
        self.order.clear();
        self.collect_order(root);
        if self.nodes.values().any(|n| {
            n.element.z_index != 0
                || n.element
                    .input
                    .as_ref()
                    .is_some_and(|p| p.overlay.is_some())
        }) {
            let mut order = self.paint_order.take().unwrap_or_default();
            order.clear();
            self.collect_paint_order(root, &mut order);
            let mut portals: Vec<_> = self
                .order
                .iter()
                .copied()
                .filter(|id| self.is_overlay(*id))
                .collect();
            portals.sort_by_key(|id| self.in_modal_layer(*id));
            for id in portals {
                self.collect_paint_order(id, &mut order);
            }
            self.paint_order = Some(order);
        } else {
            self.paint_order = None;
        }
        self.order_dirty = false;
    }
    fn collect_paint_order(&self, id: ElementId, order: &mut Vec<ElementId>) {
        order.push(id);
        let mut children = self.nodes[&id].children.clone();
        children.sort_by_key(|child| self.nodes[child].element.z_index);
        for child in children {
            if self.is_overlay(child) {
                continue;
            }
            self.collect_paint_order(child, order);
        }
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn custom_element(&self, id: ElementId) -> Option<&dyn crate::custom::AnyCustom> {
        match &self.painted_node(id)?.element.kind {
            ElementKind::Custom(custom) => Some(custom.as_ref()),
            _ => None,
        }
    }
    /// What `UiPainter::prepare` needs from a visible node, without building its
    /// `ElementInfo`. `None` for hidden or removed nodes.
    #[cfg(feature = "rendering")]
    #[inline]
    pub(crate) fn visible_content(&self, id: ElementId) -> Option<VisibleContent<'_>> {
        let node = self.painted_node(id).filter(|n| n.visible)?;
        Some(match &node.element.kind {
            ElementKind::Image(_) => VisibleContent::Image,
            ElementKind::Custom(_) => VisibleContent::Custom,
            _ => match node.displayed_text() {
                Some(text) => VisibleContent::Text(VisibleText {
                    request: node.request_for(text),
                    origin: Self::node_text_origin(node, false),
                    clip: node.clip_bounds,
                    shadow: node.element.text_shadow,
                    editor: node.editor.is_some(),
                }),
                None => VisibleContent::Other,
            },
        })
    }
    /// Final logical text origin, including an input's horizontal scroll.
    #[cfg(feature = "rendering")]
    pub(crate) fn text_origin(&self, id: ElementId, placeholder: bool) -> Option<[f32; 2]> {
        let node = self.painted_node(id).filter(|n| n.visible)?;
        Some(Self::node_text_origin(node, placeholder))
    }
    #[cfg(feature = "rendering")]
    fn node_text_origin(node: &Node, placeholder: bool) -> [f32; 2] {
        [
            node.content_bounds.x
                - if placeholder {
                    0.
                } else {
                    node.editor.as_ref().map_or(0., |e| e.scroll_x)
                },
            // Like native buttons, a caption sits centered in a taller button.
            node.content_bounds.y
                + match node.element.kind {
                    ElementKind::Button { text: Some(_), .. } => {
                        ((node.content_bounds.height - node.caption_height) / 2.).max(0.)
                    }
                    _ => 0.,
                },
        ]
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn text_shadow(&self, id: ElementId) -> Option<(crate::TextShadow, Color)> {
        Self::node_text_shadow(self.painted_node(id)?)
    }
    #[cfg(feature = "rendering")]
    #[inline]
    fn node_text_shadow(node: &Node) -> Option<(crate::TextShadow, Color)> {
        // Few elements have one, so this decides without looking at the kind.
        let shadow = node.element.text_shadow?;
        if !matches!(
            node.element.kind,
            ElementKind::Label(_) | ElementKind::RichText(_)
        ) {
            return None;
        }
        let color = shadow.color(&node.resolved_theme);
        (color[3] > 0.).then_some((shadow, color))
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn background_gradient(&self, id: ElementId) -> Option<&crate::LinearGradient> {
        let node = self.painted_node(id).filter(|node| node.visible)?;
        node.element.background_gradient.as_ref()
    }
    /// Measurement request for a visible empty input's placeholder, sharing the
    /// input's font, width and text revision.
    #[cfg(feature = "rendering")]
    pub(crate) fn placeholder_request(&self, id: ElementId) -> Option<TextRequest<'_>> {
        let node = self.nodes.get(&id).filter(|n| n.visible)?;
        Some(TextRequest {
            text: node.placeholder()?,
            ..node.text_request()
        })
    }
    /// A visible container or label that nothing but its description changes: no
    /// interaction state, focus, selection, links or running transition. Most elements
    /// are like this, and reading them here is much cheaper than [`Self::element`].
    #[cfg(feature = "rendering")]
    #[inline]
    pub(crate) fn still_element(&self, id: ElementId) -> Option<StillElement<'_>> {
        let node = self.nodes.get(&id)?;
        let has_text = match &node.element.kind {
            ElementKind::Row
            | ElementKind::Column
            | ElementKind::Stack
            | ElementKind::Component(_) => false,
            ElementKind::Label(_) => true,
            ElementKind::RichText(rich) if !rich.has_links() => true,
            _ => return None,
        };
        if !node.visible
            || node.editor.is_some()
            || node.state_paints.is_some()
            || (node.control_color && node.button_owner.is_some())
            || matches!(node.element.surface, crate::element::Surface::Row { .. })
            || self.focused == Some(id)
            || self.has_motion(id)
        {
            return None;
        }
        Some(StillElement {
            bounds: node.bounds,
            clip: node.clip_bounds,
            rounded_clips: &node.rounded_clips,
            border: node.border,
            paint: &node.paint,
            gradient: node.element.background_gradient.is_some(),
            // Neither an editor, which scrolls its text, nor a button, which centers it.
            text: has_text.then_some([node.content_bounds.x, node.content_bounds.y]),
            text_shadow: Self::node_text_shadow(node),
        })
    }
    /// Where a visible node's own ink can appear, without building its
    /// `ElementInfo`; `None` for hidden or removed nodes.
    #[cfg(feature = "rendering")]
    pub(crate) fn ink_extent(&self, id: ElementId) -> Option<InkExtent> {
        let node = self.painted_node(id).filter(|n| n.visible)?;
        Some(InkExtent {
            clip: node.clip_bounds,
            bounds: node.bounds,
            content: node.content_bounds,
            shadow: node.paint.shadow.is_some()
                || node
                    .state_paints
                    .as_ref()
                    .is_some_and(|states| states.iter().any(|p| p.shadow.is_some()))
                || self.motion_shadow(id),
            focus: self
                .focus_visible(id)
                .then(|| Self::focus_ring_extent(node))
                .flatten(),
        })
    }
    /// Union of the focus ring extents of a node's interaction states, so the
    /// ring is never culled whichever state paints it.
    #[cfg(feature = "rendering")]
    fn focus_ring_extent(node: &Node) -> Option<Bounds> {
        let mut extent = node.paint.focus_extent(node.bounds)?;
        for state in node.state_paints.iter().flat_map(|s| s.iter()) {
            if let Some(b) = state.focus_extent(node.bounds) {
                let (x, y) = (extent.x.min(b.x), extent.y.min(b.y));
                extent = Bounds {
                    x,
                    y,
                    width: (extent.x + extent.width).max(b.x + b.width) - x,
                    height: (extent.y + extent.height).max(b.y + b.height) - y,
                };
            }
        }
        Some(extent)
    }
    /// A visible node's parent for composition (`None` for roots and overlays,
    /// which composite on their own) and its opacity. `None` for hidden nodes.
    #[cfg(feature = "rendering")]
    pub(crate) fn composition_node(&self, id: ElementId) -> Option<(Option<ElementId>, f32)> {
        let Some(node) = self.nodes.get(&id) else {
            return self.ghost_composition_node(id);
        };
        if !node.visible {
            return None;
        }
        if self.is_overlay(id) {
            return Some((None, node.element.opacity * self.overlay_opacity(id)));
        }
        Some((node.parent, node.element.opacity))
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn painting_ids(&self) -> &[ElementId] {
        self.painted_order()
    }
    fn painting_order(&self) -> &[ElementId] {
        self.paint_order.as_deref().unwrap_or(&self.order)
    }
    /// Paint order including the retained visuals of exiting overlays.
    fn painted_order(&self) -> &[ElementId] {
        self.motion_order().unwrap_or_else(|| self.painting_order())
    }
    /// A live node, or one retained for an exiting overlay's visual.
    #[cfg_attr(not(feature = "rendering"), allow(dead_code))]
    fn painted_node(&self, id: ElementId) -> Option<&Node> {
        self.nodes.get(&id).or_else(|| self.ghost_node(id))
    }
    fn pointer_allowed(&self, id: ElementId) -> bool {
        self.nodes[&id].pointer_allowed && self.modal_allows(id)
    }
    /// Whether a visible node's clipped box, and a custom element's own hit test,
    /// contain the point.
    fn node_contains(n: &Node, point: [f32; 2]) -> bool {
        // A passive overlay's root fills the viewport but only its surface is a target.
        let passive = n
            .element
            .input
            .as_ref()
            .and_then(|p| p.overlay.as_ref())
            .is_some_and(|p| {
                let through = p.through.as_ref();
                p.passive || through.is_some_and(|(_, bounds)| bounds.get().contains(point))
            });
        !passive
            && n.visible
            && n.bounds.contains(point)
            && n.clip_bounds.contains(point)
            && n.rounded_clips.iter().all(|clip| clip.contains(point))
            && match &n.element.kind {
                ElementKind::Custom(custom) => custom.hit_test(
                    [point[0] - n.bounds.x, point[1] - n.bounds.y],
                    [n.bounds.width, n.bounds.height],
                ),
                _ => true,
            }
    }
    pub(crate) fn pointer_target(&self, point: [f32; 2]) -> Option<ElementId> {
        self.painting_order().iter().rev().copied().find(|id| {
            let n = &self.nodes[id];
            Self::node_contains(n, point)
                && (matches!(
                    n.element.kind,
                    ElementKind::Button { .. }
                        | ElementKind::TextInput { .. }
                        | ElementKind::Scrollbar(_)
                        | ElementKind::Splitter(_)
                ) || n.element.pointer_events == crate::PointerEvents::Block
                    || n.element.input.as_ref().is_some_and(|p| p.pointer_target())
                    // Rich text is a target only over its links.
                    || self.link_at(*id, point).is_some())
                && self.pointer_allowed(*id)
        })
    }
    fn enabled(&self, id: ElementId) -> bool {
        if !self.modal_allows(id) {
            return false;
        }
        self.enabled_unconfined(id)
    }
    fn enabled_unconfined(&self, id: ElementId) -> bool {
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        if self.range_unavailable(id) {
            return false;
        }
        if !node.visible
            || node.inert
            || matches!(
                node.element.kind,
                ElementKind::Button { disabled: true, .. }
                    | ElementKind::TextInput { disabled: true, .. }
            )
            || !node.may_focus()
        {
            return false;
        }
        let mut current = Some(id);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if node.undisplayed() {
                return false;
            }
            current = node.parent;
        }
        true
    }
    fn clear_invalid_interaction(&mut self) {
        if self
            .hovered
            .is_some_and(|id| !self.input_available(id) || !self.pointer_allowed(id))
        {
            self.hovered = None;
        }
        if self
            .pressed
            .is_some_and(|id| !self.input_available(id) || !self.pointer_allowed(id))
        {
            self.pressed = None;
        }
        // Before focus clears, so a removed or disabled client reports why.
        self.validate_client_composition();
        if self.focused.is_some_and(|id| !self.enabled(id)) {
            self.change_focus(None);
        }
        self.prune_hover(false);
        self.queue_focus_notifications();
    }
    /// Iterates visible retained elements in paint order after successful preparation.
    pub fn elements(&self) -> impl Iterator<Item = ElementInfo<'_>> {
        self.painted_order()
            .iter()
            .filter_map(|id| self.element(*id))
    }
    /// Whether a retained identity still exists, including hidden/unprepared nodes.
    /// Hosts can use this to dispose per-node measurement and GPU caches.
    pub fn contains_element(&self, id: ElementId) -> bool {
        self.nodes.contains_key(&id) || self.ghost_node(id).is_some()
    }
    /// Whether geometry is ready for inspection, painting and input routing.
    pub fn is_prepared(&self) -> bool {
        self.geometry_ready && self.style_roots.is_empty()
    }
    /// Whether [`Self::element`] finds this element.
    #[cfg(feature = "rendering")]
    pub(crate) fn is_shown(&self, id: ElementId) -> bool {
        match self.nodes.get(&id) {
            Some(node) => node.visible && self.is_prepared(),
            None => self.element(id).is_some(),
        }
    }
    /// Looks up one visible element from the current prepared snapshot.
    pub fn element(&self, id: ElementId) -> Option<ElementInfo<'_>> {
        if !self.is_prepared() {
            return None;
        }
        let Some(node) = self.nodes.get(&id) else {
            return self.ghost_element(id);
        };
        if !node.visible {
            return None;
        }
        let range = self.range_info(id);
        let disabled = match &node.element.kind {
            ElementKind::Button { disabled, .. } | ElementKind::TextInput { disabled, .. } => {
                *disabled
            }
            ElementKind::Scrollbar(_) | ElementKind::Splitter(_) => {
                range.as_ref().is_none_or(|r| r.read_only)
            }
            _ => false,
        };
        let paint = self.state_paint(
            id,
            node,
            disabled,
            [self.hovered, self.pressed, self.captured_pointer()],
        );
        let paint = self.motion_paint(id, paint);
        Some(ElementInfo {
            viewport_overlay: node.is_overlay(),
            id,
            parent: node.parent,
            opacity: node.element.opacity * self.overlay_opacity(id),
            key: node.element.key.as_ref(),
            kind: kind(&node.element),
            bounds: node.bounds,
            content_bounds: node.content_bounds,
            clip_bounds: node.clip_bounds,
            rounded_clip: node.rounded_clip,
            rounded_clips: &node.rounded_clips,
            scroll_offset: node.scroll_offset,
            scroll_range: node.scroll_range,
            z_index: node.element.z_index,
            pointer_events: node.element.pointer_events,
            inert: node.inert,
            text: node.displayed_text(),
            placeholder: node.placeholder(),
            image: if let ElementKind::Image(props) = &node.element.kind {
                let (destination, uv) =
                    crate::image::placement(node.content_bounds, node.image_size, props);
                Some(crate::ImageInfo {
                    source: &props.source,
                    destination,
                    uv,
                    tint: node.image_tint,
                    filter: props.filter,
                    alpha: props.alpha,
                })
            } else {
                None
            },
            editing: self.node_text_input_info(id, node),
            font_size: node.font_size,
            text_style: &node.text_style,
            text_revision: node.text_revision,
            color: paint.color,
            background: paint.background,
            paint,
            border: node.border,
            disabled,
            hovered: self.hovered == Some(id),
            pressed: self.pressed == Some(id) || self.captured_pointer() == Some(id),
            focused: self.focused == Some(id),
            focus_visible: self.focus_visible(id),
            focusable: !disabled && node.may_focus() && self.enabled(id),
            range,
            links: match node.element.kind {
                ElementKind::RichText(_) => self.link_info(id),
                _ => None,
            },
        })
    }
    /// Target paint of `node` for the given hovered, pressed and captured elements,
    /// before any transition.
    fn state_paint(
        &self,
        id: ElementId,
        node: &Node,
        disabled: bool,
        [hovered, pressed, captured]: [Option<ElementId>; 3],
    ) -> ResolvedPaint {
        let mut paint = node.state_paints.as_ref().map_or(node.paint, |states| {
            if disabled {
                states[2]
            } else if pressed == Some(id) || captured == Some(id) {
                states[1]
            } else if hovered == Some(id) {
                states[0]
            } else {
                node.paint
            }
        });
        // A focused input outlines itself in its focus color, under the ring.
        if !disabled
            && self.focused == Some(id)
            && matches!(node.element.kind, ElementKind::TextInput { .. })
            && node.element.paint.border_color.is_none()
            && paint.border_color.is_some()
        {
            paint.border_color = Some(paint.focus_color);
        }
        if let crate::element::Surface::Row { selected } = node.element.surface
            && !disabled
        {
            let c = node.resolved_theme.palette();
            if selected && paint.background == Some(c.row_selected) && !self.row_list_focused(id) {
                paint.background = Some(c.row_selected_inactive);
            } else if !selected && paint.background.is_none() && self.focus_visible(id) {
                // Keyboard focus highlights a row like hover, as in menus.
                paint.background = Some(c.row_hover);
            }
        }
        if let Some(owner) = node.button_owner
            && node.control_color
        {
            let owner = &self.nodes[&owner];
            let owner_id = node.button_owner.unwrap();
            let is_disabled = matches!(
                owner.element.kind,
                ElementKind::Button { disabled: true, .. }
            );
            if let Some(states) = &owner.state_paints {
                paint.color = if is_disabled {
                    states[2].color
                } else if pressed == Some(owner_id) {
                    states[1].color
                } else if hovered == Some(owner_id) {
                    states[0].color
                } else {
                    owner.paint.color
                };
            }
        }
        paint
    }
    /// Whether focus is within the list that owns row `id`: its nearest focusable
    /// ancestor, or else its nearest scrolling ancestor, or else its parent.
    fn row_list_focused(&self, id: ElementId) -> bool {
        let Some(focused) = self.focused else {
            return false;
        };
        let parent = self.nodes.get(&id).and_then(|n| n.parent);
        let mut scrolling = None;
        let mut current = parent;
        let mut list = None;
        while let Some(ancestor) = current {
            let n = &self.nodes[&ancestor];
            let focusable = n.element.input.as_ref().and_then(|p| p.focusable);
            if focusable.unwrap_or(matches!(
                n.element.kind,
                ElementKind::Button { .. } | ElementKind::TextInput { .. }
            )) {
                list = Some(ancestor);
                break;
            }
            if scrolling.is_none() && n.element.scroll.is_some() {
                scrolling = Some(ancestor);
            }
            current = n.parent;
        }
        let Some(list) = list.or(scrolling).or(parent) else {
            return focused == id;
        };
        let mut current = Some(focused);
        while let Some(node) = current {
            if node == list {
                return true;
            }
            current = self.nodes.get(&node).and_then(|n| n.parent);
        }
        false
    }
    /// Topmost enabled focusable target within the logical viewport and ancestor clips,
    /// using the current retained scroll offsets.
    pub fn hit_test(&self, point: [f32; 2]) -> Option<ElementId> {
        if !self.is_prepared() {
            return None;
        }
        let [width, height] = self.viewport?;
        if !(Bounds {
            x: 0.,
            y: 0.,
            width,
            height,
        })
        .contains(point)
        {
            return None;
        }
        self.pointer_target(point).filter(|id| self.enabled(*id))
    }
    /// Scrolls the innermost hit container, chaining unconsumed motion to ancestors.
    /// Delta is logical content motion: positive values move toward later content.
    /// Retained geometry changes without description evaluation or Taffy layout.
    pub fn scroll(&mut self, point: [f32; 2], mut delta: [f32; 2]) -> Result<bool, UiError> {
        if point.iter().chain(delta.iter()).any(|v| !v.is_finite()) {
            return Err(UiError::InvalidGeometry);
        }
        if !self.geometry_ready {
            return Ok(false);
        }
        let mut current = self.wheel_target(point);
        let mut changed = false;
        while let Some(id) = current {
            let node = self.nodes.get_mut(&id).unwrap();
            if node.element.scroll.is_some() {
                let mut offset = node.scroll_offset;
                for (axis, motion) in delta.iter_mut().enumerate() {
                    let old = offset[axis];
                    offset[axis] = (old + *motion).clamp(0., node.scroll_range[axis]);
                    *motion -= offset[axis] - old;
                }
                changed |= node.set_scroll_offset(offset, &mut self.taffy);
            }
            current = node.parent;
            if self.is_overlay(id) {
                break;
            }
        }
        if changed {
            self.refresh_geometry()?;
            self.hovered = self
                .pointer_target(point)
                .filter(|id| self.input_available(*id));
        }
        Ok(changed)
    }
    /// The element wheel motion starts from: the topmost pointer target, or the
    /// viewport bound to a scrollbar under the pointer.
    fn wheel_target(&self, point: [f32; 2]) -> Option<ElementId> {
        let current = self.topmost_at(point);
        if let Some(id) = current
            && let ElementKind::Scrollbar(p) = &self.nodes[&id].element.kind
        {
            return p.handle.element_in(self.tree);
        }
        current
    }
    pub(crate) fn scroll_revision(&self) -> (u64, u64, u64) {
        (
            self.geometry_revision,
            self.stats.layout_passes,
            self.stats.component_evaluations,
        )
    }
    pub(crate) fn refresh_geometry(&mut self) -> Result<(), UiError> {
        self.geometry_revision = self
            .geometry_revision
            .checked_add(1)
            .expect("RXUI geometry revision exhausted");
        let [width, height] = self.viewport.expect("prepared viewport");
        self.update_bounds(
            self.root.expect("prepared root"),
            [0., 0.],
            true,
            Bounds {
                x: 0.,
                y: 0.,
                width,
                height,
            },
        )?;
        self.refresh_overlay_bounds([width, height])?;
        if let Some(inner) = self.runtime.upgrade() {
            let runtime = Runtime { inner };
            self.publish_scroll(&runtime)?;
            self.publish_anchors(&runtime);
        }
        Ok(())
    }
    fn reveal(&mut self, id: ElementId) -> bool {
        self.reveal_area(id, None)
    }
    /// Reveals `area`, relative to the element's content box, or the whole element.
    fn reveal_area(&mut self, id: ElementId, area: Option<Bounds>) -> bool {
        let mut parent = self.nodes[&id].parent;
        let mut changed = false;
        while let Some(ancestor) = parent {
            if self.is_overlay(ancestor) {
                break;
            }
            let node = &self.nodes[&id];
            let target = area.map_or(node.bounds, |a| Bounds {
                x: node.content_bounds.x + a.x,
                y: node.content_bounds.y + a.y,
                ..a
            });
            let node = self.nodes.get_mut(&ancestor).unwrap();
            if let Some(axes) = node.element.scroll {
                let allowed = axes.allowed();
                let content = node.content_bounds;
                let starts = [target.x, target.y];
                let ends = [target.x + target.width, target.y + target.height];
                let near = [content.x, content.y];
                let far = [content.x + content.width, content.y + content.height];
                let mut offset = node.scroll_offset;
                for axis in 0..2 {
                    if allowed[axis] {
                        let delta = if starts[axis] < near[axis] && ends[axis] > far[axis] {
                            // It fills the viewport, as a wide table's rows do.
                            0.
                        } else if starts[axis] < near[axis]
                            || ends[axis] - starts[axis] > far[axis] - near[axis]
                        {
                            starts[axis] - near[axis]
                        } else {
                            (ends[axis] - far[axis]).max(0.)
                        };
                        offset[axis] = (offset[axis] + delta).clamp(0., node.scroll_range[axis]);
                    }
                }
                if node.set_scroll_offset(offset, &mut self.taffy) {
                    changed = true;
                    self.refresh_geometry()
                        .expect("prepared layout remains valid");
                }
            }
            parent = self.nodes[&ancestor].parent;
        }
        changed
    }
    /// Routes mouse listeners and control defaults through this placement. Returns
    /// whether visual/application state changed. Button activation requires press
    /// and release on the same surviving identity; explicit capture routes gestures
    /// independently of hit_target. Hosts prepare geometry before sending input.
    pub fn pointer(&mut self, runtime: &mut Runtime, event: PointerEvent) -> Result<bool, UiError> {
        #[cfg(feature = "devtools")]
        let (event, inspected) = match self.inspector_pointer(event)? {
            (Some(event), changed) => (event, changed),
            (None, changed) => return Ok(changed),
        };
        let changed = self.pointer_general(runtime, event, 1)?;
        #[cfg(feature = "devtools")]
        let changed = self.inspector_after_pointer(changed, inspected)?;
        Ok(changed)
    }
    /// Moves focus in tree order, wrapping at the end. Hidden/disabled controls are skipped.
    /// This is keyboard navigation, so the focus ring becomes visible.
    pub fn focus_next(&mut self, reverse: bool) -> bool {
        let shown = self.set_keyboard_modality(true);
        self.scoped_focus_next(reverse, false) | shown
    }
    /// Like [`Self::focus_next`], but does not wrap: nothing has the focus after the last
    /// control, so that Tab goes on in the page around the view.
    #[cfg(feature = "web")]
    pub(crate) fn focus_next_or_leave(&mut self, reverse: bool) -> bool {
        let shown = self.set_keyboard_modality(true);
        self.scoped_focus_next(reverse, true) | shown
    }
    /// When focus rings are drawn. The default shows them after keyboard navigation
    /// and on text inputs, and hides them after a pointer press, like CSS
    /// `:focus-visible`. Returns whether the policy changed.
    pub fn set_focus_ring_policy(&mut self, policy: crate::FocusRingPolicy) -> bool {
        std::mem::replace(&mut self.focus_ring, policy) != policy
    }
    /// Whether the focused element, if any, currently shows its focus ring.
    pub fn focus_ring_visible(&self) -> bool {
        self.focused.is_some_and(|id| self.focus_visible(id))
    }
    fn focus_visible(&self, id: ElementId) -> bool {
        self.focused == Some(id)
            && (self.focus_ring == crate::FocusRingPolicy::Always
                || self.keyboard_modality
                // A focused link follows the modality, even in selectable text.
                || (self.focused_link().is_none()
                    && self.nodes.get(&id).is_some_and(|n| n.editor.is_some())))
    }
    /// Records the input modality; returns whether a visible ring changed.
    pub(crate) fn set_keyboard_modality(&mut self, keyboard: bool) -> bool {
        let before = self.focus_ring_visible();
        self.keyboard_modality = keyboard;
        self.queue_focus_notifications();
        before != self.focus_ring_visible()
    }
    /// Whether a primary press at `point` should move the native window: the
    /// topmost pointer target there is marked with `Element::window_drag_region`.
    /// Interactive descendants, such as title-bar buttons, keep their input.
    pub fn window_drag_region_at(&self, point: [f32; 2]) -> bool {
        #[cfg(feature = "devtools")]
        if self.inspector_covers(point) {
            return false;
        }
        let Some([width, height]) = self.viewport.filter(|_| self.is_prepared()) else {
            return false;
        };
        (0. ..width).contains(&point[0])
            && (0. ..height).contains(&point[1])
            && self
                .pointer_target(point)
                .and_then(|id| self.nodes[&id].element.input.as_ref())
                .is_some_and(|p| p.window_drag_region)
    }
    /// Activates the focused button through the same handler as pointer input.
    pub fn activate_focused(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        self.owner.dirty(runtime)?;
        match self.focused {
            Some(id) if self.geometry_ready => self.activate(runtime, id),
            _ => Ok(false),
        }
    }
    /// Whether [`Self::activate_focused`] has something to activate.
    #[cfg(feature = "web")]
    pub(crate) fn can_activate_focused(&self) -> bool {
        self.focused.is_some_and(|id| {
            self.enabled(id)
                && matches!(
                    self.nodes[&id].element.kind,
                    ElementKind::Button {
                        listener: Some(_),
                        ..
                    }
                )
        })
    }
    fn change_focus(&mut self, next: Option<ElementId>) {
        if self.focused != next {
            // Outside preparation, only host input moves focus.
            if self.geometry_ready {
                self.focus_cut = self.focus_input;
            }
            self.cancel_key_sequence();
            if let Some(old) = self.focused {
                if let Some(node) = self.nodes.get_mut(&old)
                    && let Some(editor) = node.editor.as_mut()
                {
                    editor.break_group();
                    editor.drag_selection = None;
                    editor.goal = None;
                    // A selectable label's selection does not outlive its focus.
                    if matches!(
                        node.element.kind,
                        ElementKind::Label(_) | ElementKind::RichText(_)
                    ) {
                        editor.selection = TextSelection {
                            anchor: editor.selection.focus,
                            focus: editor.selection.focus,
                        };
                    }
                }
                self.cancel_composition(old);
            }
            self.focused = next;
            self.validate_client_composition();
            self.reset_link_focus();
            self.remember_focus(next);
            self.caret_visible = true;
            self.queue_focus_notifications();
        }
    }
    fn rebuild_editor(&mut self, id: ElementId) {
        let elements = self.nodes.len();
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        let Some(editor) = &mut node.editor else {
            return;
        };
        let ElementKind::TextInput { value, .. } = &node.element.kind else {
            return;
        };
        let old = editor.display.clone();
        editor.rebuild(value);
        if old != editor.display {
            node.text_revision = node
                .text_revision
                .checked_add(1)
                .expect("RXUI text revision exhausted");
            self.taffy.mark_dirty(node.layout);
            self.paint.element_changed(id, elements);
            self.geometry_ready = false;
        }
    }
    fn cancel_composition(&mut self, id: ElementId) -> bool {
        let changed = self
            .nodes
            .get_mut(&id)
            .and_then(|n| n.editor.as_mut())
            .is_some_and(|e| e.cancel_composition());
        if changed {
            self.rebuild_editor(id);
        }
        changed
    }
    fn sync_edit_views(&mut self, runtime: &mut Runtime) -> Result<(), UiError> {
        let builds = Builds::LaidOut;
        if let Err(error) = self.refresh_descriptions(runtime, self.needs_evaluation, builds) {
            self.geometry_ready = false;
            self.needs_evaluation = true;
            return Err(error);
        }
        self.resolve_styles()?;
        if let Some(root) = self.root {
            if self.order_dirty {
                self.rebuild_order(root);
            }
            if self.layout_stale(root)? {
                self.geometry_ready = false;
            }
        }
        self.refresh_accessibility_handles();
        self.needs_evaluation = false;
        self.clear_invalid_interaction();
        Ok(())
    }
    /// Current selection, composition and history availability for a retained input
    /// or selectable label. This needs no prepared geometry; controlled values reflect
    /// the most recent reconciliation. Returns None for foreign/removed identities
    /// and other kinds. Selectable labels report read-only state and no caret.
    pub fn text_input_info(&self, id: ElementId) -> Option<TextInputInfo> {
        self.node_text_input_info(id, self.nodes.get(&id)?)
    }
    fn node_text_input_info(&self, id: ElementId, node: &Node) -> Option<TextInputInfo> {
        let editor = node.editor.as_ref()?;
        let (read_only, disabled, caret) = match &node.element.kind {
            ElementKind::TextInput {
                read_only,
                disabled,
                change,
                ..
            } => (*read_only || change.is_none(), *disabled, true),
            _ => (true, false, false),
        };
        let mut info = editor.info(
            read_only,
            caret && self.focused == Some(id) && self.active && self.caret_visible,
        );
        info.can_undo &= !disabled;
        info.can_redo &= !disabled;
        if editor.masked {
            let value = node.edit_value();
            info.display_selection = TextSelection {
                anchor: editor.to_display(value, editor.selection.anchor),
                focus: editor.to_display(value, editor.selection.focus),
            };
        }
        info.placeholder_color = node.resolved_theme.palette().text_muted;
        Some(info)
    }
    /// Current retained focus identity, independent of native activation.
    pub fn focused_element(&self) -> Option<ElementId> {
        self.focused
    }
    /// Changes when active composition is cancelled, including an external value
    /// replacement. Native hosts use it to reset the platform IME session even when
    /// the focused element remains the same. A normal IME commit does not reset it.
    pub fn ime_reset_revision(&self) -> u64 {
        if self.focused.is_some_and(|id| self.is_text_client(id)) {
            return self.client_ime_revision();
        }
        self.focused
            .and_then(|id| self.nodes.get(&id))
            .and_then(|n| n.editor.as_ref())
            .map_or(0, |e| e.ime_reset_revision)
    }
    /// Whether the focus accepts committed text/IME: a live, editable text input or
    /// text area, or a [`Self::focused_text_client`].
    pub fn accepts_text_input(&self) -> bool {
        self.active
            && self.focused.is_some_and(|id| {
                self.enabled(id)
                    && matches!(
                        self.nodes[&id].element.kind,
                        ElementKind::TextInput {
                            disabled: false,
                            read_only: false,
                            change: Some(_),
                            ..
                        }
                    )
            })
            || self.focused_text_client().is_some()
    }
    /// Whether the focus accepts platform IME composition: an editable input that is
    /// not masked, or a text input client. Password inputs take committed text only.
    pub fn accepts_ime(&self) -> bool {
        #[cfg(feature = "devtools")]
        if self.inspector_keyboard() {
            return false;
        }
        if self.raw_keyboard() {
            return false;
        }
        self.accepts_text_input() && self.focused.is_some_and(|id| !self.nodes[&id].masked())
    }
    /// Whether focus is on selectable text: any text input, including read-only
    /// inputs, or a selectable label.
    pub fn has_text_focus(&self) -> bool {
        self.active
            && self
                .focused
                .is_some_and(|id| self.enabled(id) && self.nodes[&id].editor.is_some())
    }
    /// Whether the focused element (or root) is inside a raw-keyboard subtree.
    pub fn raw_keyboard(&self) -> bool {
        let mut current = self.focused.or(self.root);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if node.element.input.as_ref().is_some_and(|p| p.raw_keyboard) {
                return true;
            }
            current = node.parent;
        }
        false
    }
    /// Changes native activation. Losing activation cancels composition/capture while
    /// retaining the focused identity and committed selection for later reactivation.
    /// Cancellation callbacks run during the next preparation; hosts can forward
    /// PointerEvent::Cancelled first to dispatch them immediately.
    pub fn set_active(&mut self, active: bool) -> bool {
        let changed = self.active != active;
        self.active = active;
        self.caret_visible = true;
        if !active {
            self.cancel_key_sequence();
            self.cancel_capture(crate::PointerCancelReason::Host);
            self.input.buttons = crate::PointerButtons::default();
            self.hovered = None;
            self.prune_hover(true);
            self.pressed = None;
            self.clear_link_pointer(true);
            if let Some(id) = self.focused {
                if let Some(editor) = self.nodes.get_mut(&id).and_then(|n| n.editor.as_mut()) {
                    editor.break_group();
                    editor.drag_selection = None;
                }
                self.cancel_composition(id);
            }
            self.cancel_client_composition(crate::ImeCancelReason::Deactivated);
        }
        self.queue_focus_notifications();
        changed
    }
    /// Paint-only caret visibility for a host's on-demand blink deadline.
    /// Returns whether a focused input's appearance changed; it does no text work.
    pub fn set_caret_visible(&mut self, visible: bool) -> bool {
        let changed = self.caret_visible != visible;
        self.caret_visible = visible;
        changed && self.has_text_focus()
    }
    /// Current retained selection text for clipboard integration; prepare/synchronize
    /// after external model updates before relying on this snapshot. Password inputs
    /// never expose their selection, so Copy and Cut are unavailable there.
    pub fn selected_text(&self) -> Option<&str> {
        let node = self.nodes.get(&self.focused?)?;
        if node.masked() {
            return None;
        }
        let range = node.editor.as_ref()?.selection.range();
        (!range.is_empty()).then(|| &node.edit_value()[range])
    }
    /// Whether layout and retained bounds are current, so geometry can be revealed.
    fn layout_current(&self) -> Result<bool, UiError> {
        Ok(match (self.viewport, self.root) {
            (Some(_), Some(root)) => !self.layout_stale(root)?,
            _ => false,
        })
    }
    /// Keeps the active caret visible: single-line inputs scroll horizontally; text
    /// areas and selectable labels reveal it through scrolling ancestors. That reveal
    /// waits for current layout, which the next preparation completes.
    fn update_text_scroll(
        &mut self,
        id: ElementId,
        measure: &mut impl TextMeasure,
    ) -> Result<(), UiError> {
        let Some(node) = self
            .nodes
            .get(&id)
            .filter(|node| node.visible && node.editor.is_some())
        else {
            return Ok(());
        };
        let editor = node.editor.as_ref().unwrap();
        let position = editor.ime_position(node.edit_value());
        if !node.single_line() {
            if !editor.reveal || !self.layout_current()? {
                return Ok(());
            }
            let caret = measure.text_caret(id, node.text_request(), position)?;
            self.nodes
                .get_mut(&id)
                .unwrap()
                .editor
                .as_mut()
                .unwrap()
                .reveal = false;
            if let Some(caret) = caret {
                self.reveal_area(id, Some(Bounds { width: 1., ..caret }));
            }
            return Ok(());
        }
        let Some(caret) = measure.text_caret(id, node.text_request(), position)? else {
            return Ok(());
        };
        let node = self.nodes.get_mut(&id).unwrap();
        let width = node.content_bounds.width;
        let editor = node.editor.as_mut().unwrap();
        editor.reveal = false;
        let old_scroll = editor.scroll_x;
        if caret.x < editor.scroll_x {
            editor.scroll_x = caret.x.max(0.);
        } else if caret.x + 1. > editor.scroll_x + width {
            editor.scroll_x = (caret.x + 1. - width).max(0.);
        }
        // A shorter externally supplied value should not retain an obsolete offset.
        editor.scroll_x = editor.scroll_x.min(caret.x.max(0.));
        if old_scroll != editor.scroll_x {
            self.geometry_revision = self
                .geometry_revision
                .checked_add(1)
                .expect("RXUI geometry revision exhausted");
        }
        Ok(())
    }
    /// Logical native IME candidate rectangle for the active editor, using the same
    /// shaping snapshot as painting. A custom host applies DPI/platform conversion.
    /// For a text input client it is the element's `ime_cursor_area` translated to
    /// window coordinates, or its content box, from the prepared geometry; an area
    /// with non-finite values or negative size is `UiError::InvalidGeometry`.
    pub fn ime_cursor_area(
        &mut self,
        measure: &mut impl TextMeasure,
    ) -> Result<Option<Bounds>, UiError> {
        if let Some(id) = self.focused_text_client() {
            return self.client_ime_area(id);
        }
        if !self.accepts_ime() {
            return Ok(None);
        }
        let id = self.focused.unwrap();
        self.update_text_scroll(id, measure)?;
        let node = &self.nodes[&id];
        let editor = node.editor.as_ref().unwrap();
        let position = editor.ime_position(node.edit_value());
        let Some(caret) = measure.text_caret(id, node.text_request(), position)? else {
            return Ok(None);
        };
        Ok(Some(Bounds {
            x: node.content_bounds.x + caret.x - editor.scroll_x,
            y: node.content_bounds.y + caret.y,
            width: 1.,
            height: caret.height,
        }))
    }
    /// Routes controlled editing without requiring a frame. Dirty descriptions
    /// reconcile before input and after each committed proposal, so application
    /// acceptance/normalization/rejection is authoritative for the next event.
    /// Selection/preedit do not dispatch model changes or rerun Taffy here.
    /// A focused selectable label accepts selection, navigation and copy only.
    ///
    /// When the focus is a [text input client](Self::focused_text_client), `Insert`,
    /// `Paste` and `Commit` route to its `on_text_insert` listeners, `Preedit` and
    /// `CancelComposition` to its `on_ime` listeners, and other events are ignored:
    /// clients handle editing keys through key listeners.
    pub fn text_input(
        &mut self,
        runtime: &mut Runtime,
        event: TextInputEvent,
        measure: &mut impl TextMeasure,
    ) -> Result<bool, UiError> {
        self.sync_edit_views(runtime)?;
        if matches!(&event, TextInputEvent::Preedit { text, .. } if !text.is_empty()) {
            // The input method took the key that would have continued the sequence.
            self.cancel_key_sequence();
        }
        if let Some(id) = self.focused_text_client() {
            return self.client_text_input(runtime, id, event);
        }
        let Some(id) = self
            .focused
            .filter(|id| self.enabled(*id) && self.nodes[id].editor.is_some())
        else {
            return Ok(false);
        };
        if !self.active {
            return Ok(false);
        }
        let caret_was_hidden = !self.caret_visible;
        self.caret_visible = true;
        let node = &self.nodes[&id];
        let (change, submit, read_only) = match &node.element.kind {
            ElementKind::TextInput {
                change,
                read_only,
                options,
                ..
            } => (
                change.clone(),
                options.as_ref().and_then(|o| o.on_submit.clone()),
                *read_only,
            ),
            _ => (None, None, true),
        };
        let value = node.edit_value();
        let readonly = read_only || change.is_none();
        let multiline = node.multiline();
        let masked = node.masked();
        let selection = node.editor.as_ref().unwrap().selection;
        let composing = node.editor.as_ref().unwrap().composition.is_some();
        let event = match event {
            TextInputEvent::Enter { modifiers, repeat } => {
                let submits = !multiline
                    || match node.input_options().map(|o| o.shortcut).unwrap_or_default() {
                        crate::SubmitShortcut::PrimaryEnter => {
                            modifiers.primary() && !modifiers.shift && !modifiers.alt
                        }
                        crate::SubmitShortcut::Enter => !modifiers.shift,
                        crate::SubmitShortcut::Never => false,
                    };
                if submits && repeat {
                    return Ok(false);
                }
                if submits {
                    TextInputEvent::Submit
                } else {
                    TextInputEvent::Insert("\n".into())
                }
            }
            // A password input reveals neither words nor composition text.
            TextInputEvent::BackspaceWord if masked => TextInputEvent::BackspaceToStart,
            TextInputEvent::DeleteWord if masked => TextInputEvent::DeleteToEnd,
            TextInputEvent::Preedit { .. } if masked => return Ok(false),
            event => event,
        };
        let edit_kind = match &event {
            TextInputEvent::Insert(text)
                if selection.is_collapsed()
                    && unicode_segmentation::UnicodeSegmentation::graphemes(
                        text.as_str(),
                        true,
                    )
                    .count()
                        == 1
                    && !text.chars().any(char::is_whitespace) =>
            {
                EditKind::Typing
            }
            TextInputEvent::Backspace if selection.is_collapsed() => EditKind::Backspace,
            TextInputEvent::Delete if selection.is_collapsed() => EditKind::Delete,
            _ => EditKind::Separate,
        };
        match event {
            TextInputEvent::Undo | TextInputEvent::Redo if !readonly && !composing => {
                let redo = event == TextInputEvent::Redo;
                let value = value.to_owned();
                let editor = self.nodes.get_mut(&id).unwrap().editor.as_mut().unwrap();
                let Some(step) = editor.replay(&value, redo) else {
                    return Ok(false);
                };
                let (range, insert, restored) =
                    (step.range.clone(), step.text.clone(), step.selection);
                self.propose_edit(
                    runtime,
                    id,
                    &value,
                    Proposal {
                        range,
                        insert: &insert,
                        action: if redo {
                            EditAction::Redo
                        } else {
                            EditAction::Undo
                        },
                        selection: Some(restored),
                    },
                    change.unwrap(),
                )?;
            }
            TextInputEvent::CancelComposition => {
                return Ok(self.cancel_composition(id) || caret_was_hidden);
            }
            TextInputEvent::Preedit { text, cursor } if !readonly => {
                if text.chars().any(char::is_control)
                    || cursor.is_some_and(|(a, b)| {
                        a > b
                            || b > text.len()
                            || !text.is_char_boundary(a)
                            || !text.is_char_boundary(b)
                    })
                {
                    return Err(UiError::InvalidTextValue);
                }
                let editor = self.nodes.get_mut(&id).unwrap().editor.as_mut().unwrap();
                editor.break_group();
                editor.reveal = true;
                let replacement = editor
                    .composition
                    .as_ref()
                    .map_or(selection, |c| c.replacement);
                editor.composition = Some(Composition {
                    text,
                    cursor,
                    replacement,
                });
                self.rebuild_editor(id);
                self.update_text_scroll(id, measure)?;
                return Ok(true);
            }
            TextInputEvent::Move { movement, extend } if !composing => {
                let single = node.single_line();
                let movement = match movement {
                    TextMovement::LineStart | TextMovement::Up | TextMovement::PageUp if single => {
                        TextMovement::Start
                    }
                    TextMovement::LineEnd | TextMovement::Down | TextMovement::PageDown
                        if single =>
                    {
                        TextMovement::End
                    }
                    TextMovement::WordLeft if masked => TextMovement::Start,
                    TextMovement::WordRight if masked => TextMovement::End,
                    movement => movement,
                };
                let editor = node.editor.as_ref().unwrap();
                let goal = editor.goal.filter(|(_, s)| *s == selection).map(|(x, _)| x);
                let right = matches!(
                    movement,
                    TextMovement::Right | TextMovement::WordRight | TextMovement::End
                );
                let focus = selection.focus;
                let mut next_goal = None;
                let position = if !extend
                    && !selection.is_collapsed()
                    && matches!(movement, TextMovement::Left | TextMovement::Right)
                {
                    let request = node.text_request();
                    let a = measure.text_caret(
                        id,
                        request,
                        editor.to_display(value, selection.anchor),
                    )?;
                    let b = measure.text_caret(
                        id,
                        node.text_request(),
                        editor.to_display(value, selection.focus),
                    )?;
                    if let (Some(a), Some(b)) = (a, b) {
                        if (a.x >= b.x) == right {
                            selection.anchor
                        } else {
                            selection.focus
                        }
                    } else {
                        TextPosition::new(if right {
                            selection.range().end
                        } else {
                            selection.range().start
                        })
                    }
                } else {
                    match movement {
                        TextMovement::Start => TextPosition::new(0),
                        TextMovement::End => TextPosition::new(value.len()),
                        TextMovement::WordLeft => {
                            TextPosition::new(word_left(value, focus.byte_offset))
                        }
                        TextMovement::WordRight => {
                            TextPosition::new(word_right(value, focus.byte_offset))
                        }
                        TextMovement::Left | TextMovement::Right => measure
                            .text_neighbor(
                                id,
                                node.text_request(),
                                editor.to_display(value, focus),
                                right,
                            )?
                            .map(|p| editor.to_value(value, p))
                            .unwrap_or_else(|| {
                                if measure.supports_text_geometry() {
                                    return focus;
                                }
                                TextPosition::new(if right {
                                    next(value, focus.byte_offset)
                                } else {
                                    previous(value, focus.byte_offset)
                                })
                            }),
                        TextMovement::LineStart | TextMovement::LineEnd => {
                            self.line_edge(id, measure, focus, movement == TextMovement::LineEnd)?
                        }
                        TextMovement::Up
                        | TextMovement::Down
                        | TextMovement::PageUp
                        | TextMovement::PageDown => {
                            let (position, x) = self.vertical_position(
                                id,
                                measure,
                                focus,
                                goal,
                                matches!(movement, TextMovement::Down | TextMovement::PageDown),
                                matches!(movement, TextMovement::PageUp | TextMovement::PageDown),
                            )?;
                            next_goal = Some(x);
                            position
                        }
                    }
                };
                let node = &self.nodes[&id];
                let value = node.edit_value();
                let valid = if measure.supports_text_geometry() {
                    measure
                        .text_caret(
                            id,
                            node.text_request(),
                            node.editor.as_ref().unwrap().to_display(value, position),
                        )?
                        .is_some()
                } else {
                    position.byte_offset <= value.len()
                        && boundary(value, position.byte_offset) == position.byte_offset
                };
                if !valid {
                    return Err(UiError::InvalidGeometry);
                }
                let editor = self.nodes.get_mut(&id).unwrap().editor.as_mut().unwrap();
                editor.break_group();
                editor.drag_selection = None;
                editor.selection = TextSelection {
                    anchor: if extend { selection.anchor } else { position },
                    focus: position,
                };
                editor.goal = next_goal.map(|x| (x, editor.selection));
                editor.reveal = true;
                let changed = selection != editor.selection;
                self.update_text_scroll(id, measure)?;
                return Ok(changed || caret_was_hidden);
            }
            TextInputEvent::SelectAll if !composing => {
                let length = value.len();
                let editor = self.nodes.get_mut(&id).unwrap().editor.as_mut().unwrap();
                editor.break_group();
                editor.drag_selection = None;
                editor.selection = TextSelection {
                    anchor: TextPosition::new(0),
                    focus: TextPosition::new(length),
                };
                let changed = selection != editor.selection;
                self.update_text_scroll(id, measure)?;
                return Ok(changed || caret_was_hidden);
            }
            TextInputEvent::Submit if !composing => {
                return match submit {
                    Some(listener) => Ok(runtime.update(|cx| {
                        listener.dispatch(
                            &TextSubmitEvent {
                                value: value.to_owned(),
                            },
                            cx,
                        )
                    })? == Dispatch::Handled),
                    None => Ok(false),
                };
            }
            TextInputEvent::Insert(_)
            | TextInputEvent::Paste(_)
            | TextInputEvent::Backspace
            | TextInputEvent::Delete
            | TextInputEvent::BackspaceWord
            | TextInputEvent::DeleteWord
            | TextInputEvent::BackspaceToStart
            | TextInputEvent::DeleteToEnd
                if composing =>
            {
                return Ok(false);
            }
            TextInputEvent::Insert(_)
            | TextInputEvent::Commit(_)
            | TextInputEvent::Backspace
            | TextInputEvent::Delete
            | TextInputEvent::Paste(_)
            | TextInputEvent::BackspaceWord
            | TextInputEvent::DeleteWord
            | TextInputEvent::BackspaceToStart
            | TextInputEvent::DeleteToEnd
                if readonly =>
            {
                return Ok(false);
            }
            TextInputEvent::Insert(insert)
            | TextInputEvent::Commit(insert)
            | TextInputEvent::Paste(insert) => {
                let range = node
                    .editor
                    .as_ref()
                    .unwrap()
                    .composition
                    .as_ref()
                    .map_or(selection.range(), |c| c.replacement.range());
                let insert = if multiline {
                    multi_line(&insert)
                } else {
                    single_line(&insert)
                };
                let value = value.to_owned();
                self.propose_edit(
                    runtime,
                    id,
                    &value,
                    Proposal::new(range, &insert, edit_kind),
                    change.unwrap(),
                )?;
            }
            TextInputEvent::Backspace
            | TextInputEvent::Delete
            | TextInputEvent::BackspaceWord
            | TextInputEvent::DeleteWord
            | TextInputEvent::BackspaceToStart
            | TextInputEvent::DeleteToEnd => {
                let mut range = selection.range();
                if range.is_empty() {
                    match event {
                        TextInputEvent::Backspace => range.start = previous(value, range.start),
                        TextInputEvent::BackspaceWord => {
                            range.start = word_left(value, range.start)
                        }
                        TextInputEvent::BackspaceToStart => range.start = 0,
                        TextInputEvent::DeleteWord => range.end = word_right(value, range.end),
                        TextInputEvent::DeleteToEnd => range.end = value.len(),
                        _ => range.end = next(value, range.end),
                    }
                }
                let value = value.to_owned();
                self.propose_edit(
                    runtime,
                    id,
                    &value,
                    Proposal::new(range, "", edit_kind),
                    change.unwrap(),
                )?;
            }
            _ => return Ok(false),
        }
        if let Some(editor) = self.nodes.get_mut(&id).and_then(|n| n.editor.as_mut()) {
            editor.reveal = true;
            self.update_text_scroll(id, measure)?;
        }
        Ok(true)
    }
    /// Start or end of the visual line holding `focus`: the lower and higher offsets
    /// at that line's two horizontal edges, so right-to-left lines also start at
    /// their logical start. Hosts without geometry use the paragraph.
    fn line_edge(
        &self,
        id: ElementId,
        measure: &mut impl TextMeasure,
        focus: TextPosition,
        end: bool,
    ) -> Result<TextPosition, UiError> {
        let node = &self.nodes[&id];
        let editor = node.editor.as_ref().unwrap();
        let value = node.edit_value();
        if measure.supports_text_geometry()
            && let Some(caret) =
                measure.text_caret(id, node.text_request(), editor.to_display(value, focus))?
        {
            let y = caret.y + caret.height / 2.;
            let left = measure.text_hit_test(id, node.text_request(), [-1e9, y])?;
            let right = measure.text_hit_test(id, node.text_request(), [1e9, y])?;
            if let (Some(left), Some(right)) = (left, right) {
                let (low, high) = if left.byte_offset <= right.byte_offset {
                    (left, right)
                } else {
                    (right, left)
                };
                return Ok(editor.to_value(value, if end { high } else { low }));
            }
        }
        let offset = focus.byte_offset;
        Ok(TextPosition::new(if end {
            crate::editing::paragraph_end(value, offset)
        } else {
            crate::editing::paragraph_start(value, offset)
        }))
    }
    /// Target of a vertical move and the horizontal goal it preserves. Geometry hosts
    /// hit-test the preferred X one line (or one visible page) away; past the first
    /// or last line the caret moves to the start or end. Hosts without geometry move
    /// between paragraphs by grapheme column, ten paragraphs per page.
    fn vertical_position(
        &self,
        id: ElementId,
        measure: &mut impl TextMeasure,
        focus: TextPosition,
        goal: Option<f32>,
        down: bool,
        page: bool,
    ) -> Result<(TextPosition, f32), UiError> {
        let node = &self.nodes[&id];
        let editor = node.editor.as_ref().unwrap();
        let value = node.edit_value();
        let edge = || TextPosition::new(if down { value.len() } else { 0 });
        if measure.supports_text_geometry()
            && let Some(caret) =
                measure.text_caret(id, node.text_request(), editor.to_display(value, focus))?
        {
            let x = goal.unwrap_or(caret.x);
            let visible = node.bounds.intersection(node.clip_bounds).height;
            let distance = if page {
                (visible - caret.height).max(caret.height)
            } else {
                caret.height
            };
            let y = caret.y + caret.height / 2. + if down { distance } else { -distance };
            if y < 0. {
                return Ok((edge(), x));
            }
            let Some(hit) = measure.text_hit_test(id, node.text_request(), [x, y])? else {
                return Ok((edge(), x));
            };
            let line = measure.text_caret(id, node.text_request(), hit)?;
            // Hit testing clamps below the last line; that is the end of the text.
            if line.is_none_or(|line| (line.y - caret.y).abs() < caret.height / 4.) {
                return Ok((edge(), x));
            }
            return Ok((editor.to_value(value, hit), x));
        }
        let column = goal.map_or_else(|| logical_column(value, focus.byte_offset), |g| g as usize);
        let lines = if page { 10 } else { 1 };
        let target = logical_vertical(
            value,
            focus.byte_offset,
            if down { lines } else { -lines },
            column,
        );
        Ok((TextPosition::new(target), column as f32))
    }
    fn propose_edit(
        &mut self,
        runtime: &mut Runtime,
        id: ElementId,
        value: &str,
        proposal: Proposal<'_>,
        change: crate::Listener<TextChangeEvent>,
    ) -> Result<(), UiError> {
        let Proposal {
            range,
            insert,
            action,
            selection: restored,
        } = proposal;
        let mut proposed = String::with_capacity(value.len() - range.len() + insert.len());
        proposed.push_str(&value[..range.start]);
        proposed.push_str(insert);
        proposed.push_str(&value[range.end..]);
        let selection = restored.unwrap_or_else(|| {
            TextSelection::caret(after_boundary(&proposed, range.start + insert.len()))
        });
        let editor = self.nodes.get_mut(&id).unwrap().editor.as_mut().unwrap();
        let previous = editor.selection;
        editor.composition = None;
        editor.selection = selection;
        editor.pending = Some(Pending {
            proposed: proposed.clone(),
            previous,
            action,
        });
        // Rebuild composition display before reconciliation even if application rejects.
        self.rebuild_editor(id);
        runtime.update(|cx| {
            change.dispatch(
                &TextChangeEvent {
                    value: proposed,
                    selection,
                },
                cx,
            )
        })?;
        self.sync_edit_views(runtime)?;
        if let Some(node) = self.nodes.get_mut(&id)
            && let (Some(editor), ElementKind::TextInput { value: actual, .. }) =
                (&mut node.editor, &node.element.kind)
            && editor.pending.is_some()
        {
            editor.reconcile(value, actual);
        }
        Ok(())
    }
    /// Pointer routing with shaped caret placement and drag selection. The plain
    /// pointer method still supports focus/activation; native hosts use this method.
    pub fn pointer_with_text(
        &mut self,
        runtime: &mut Runtime,
        event: PointerEvent,
        measure: &mut impl TextMeasure,
        extend: bool,
    ) -> Result<bool, UiError> {
        self.pointer_with_text_clicks(runtime, event, measure, extend, 1)
    }
    /// Routes a pointer event with a click count supplied by the host.
    ///
    /// A count of two selects a word, or the punctuation or whitespace there. Three selects
    /// the paragraph, which is the whole value in a single-line input. A password input
    /// selects its whole value. Dragging after a double click extends by whole words. With
    /// `extend`, the press moves the end of the selection. The host decides which presses
    /// count as one series.
    pub fn pointer_with_text_clicks(
        &mut self,
        runtime: &mut Runtime,
        event: PointerEvent,
        measure: &mut impl TextMeasure,
        extend: bool,
        click_count: u8,
    ) -> Result<bool, UiError> {
        #[cfg(feature = "devtools")]
        let (event, inspected) = match self.inspector_pointer(event)? {
            (Some(event), changed) => (event, changed),
            (None, changed) => return Ok(changed),
        };
        let changed = self.pointer_with_carets(runtime, event, measure, extend, click_count)?;
        #[cfg(feature = "devtools")]
        let changed = self.inspector_after_pointer(changed, inspected)?;
        Ok(changed)
    }
    fn pointer_with_carets(
        &mut self,
        runtime: &mut Runtime,
        event: PointerEvent,
        measure: &mut impl TextMeasure,
        extend: bool,
        click_count: u8,
    ) -> Result<bool, UiError> {
        let previous_pressed = self.pressed;
        let mut changed = self.pointer_general(runtime, event, click_count)?;
        let (kind, point, button, _) = event.parts();
        if (kind == 3 || (kind == 2 && button == Some(crate::PointerButton::Primary)))
            && let Some(editor) = previous_pressed
                .and_then(|id| self.nodes.get_mut(&id))
                .and_then(|n| n.editor.as_mut())
        {
            editor.drag_selection = None;
        }
        if self.input.prevented {
            return Ok(changed);
        }
        let id = if kind == 0 && button == Some(crate::PointerButton::Primary) {
            self.focused
        } else if kind == 1 {
            self.pressed
        } else {
            None
        };
        let Some(point) = point else {
            return Ok(changed);
        };
        let Some(id) = id.filter(|id| self.nodes[id].editor.is_some()) else {
            return Ok(changed);
        };
        changed |= self.cancel_composition(id);
        let node = &self.nodes[&id];
        let editor = node.editor.as_ref().unwrap();
        let local = [
            point[0] - node.content_bounds.x + editor.scroll_x,
            point[1] - node.content_bounds.y,
        ];
        let position = measure
            .text_hit_test(id, node.text_request(), local)?
            .unwrap_or(TextPosition::new(editor.display.len()));
        let position = if measure.supports_text_geometry() {
            if measure
                .text_caret(id, node.text_request(), position)?
                .is_none()
            {
                return Err(UiError::InvalidGeometry);
            }
            position
        } else {
            TextPosition {
                byte_offset: boundary(&editor.display, position.byte_offset),
                ..position
            }
        };
        // Composition was cancelled above, so only masking separates display offsets
        // from the committed value.
        let value = node.edit_value();
        let position = editor.to_value(value, position);
        let whole = TextSelection {
            anchor: TextPosition::new(0),
            focus: TextPosition::new(value.len()),
        };
        // Triple-click selects the paragraph in wrapped text, else the whole value;
        // a password reveals no word boundaries.
        let line = |position: TextPosition| {
            if node.single_line() {
                whole
            } else {
                paragraph_selection(value, position.byte_offset)
            }
        };
        let segment = if (kind == 0 && click_count >= 3 && !extend)
            || (kind == 1 && editor.drag_line && editor.drag_selection.is_some())
        {
            Some(line(position))
        } else if (kind == 0 && click_count == 2 && !extend)
            || (kind == 1 && editor.drag_selection.is_some())
        {
            Some(if editor.masked {
                whole
            } else {
                word_selection(value, position)
            })
        } else {
            None
        };
        let editor = self.nodes.get_mut(&id).unwrap().editor.as_mut().unwrap();
        let old = editor.selection;
        editor.break_group();
        editor.reveal = true;
        if kind == 0 {
            editor.drag_selection = segment;
            editor.drag_line = click_count >= 3 && !extend;
            if let Some(segment) = segment {
                editor.selection = segment;
            } else {
                if !extend {
                    editor.selection.anchor = position;
                }
                editor.selection.focus = position;
            }
        } else if let (Some(origin), Some(segment)) = (editor.drag_selection, segment) {
            editor.selection = if segment.range().start < origin.range().start {
                TextSelection {
                    anchor: origin.focus,
                    focus: segment.anchor,
                }
            } else {
                TextSelection {
                    anchor: origin.anchor,
                    focus: segment.focus,
                }
            };
        } else {
            editor.selection.focus = position;
        }
        changed |= old != editor.selection;
        self.caret_visible = true;
        self.update_text_scroll(id, measure)?;
        Ok(changed)
    }
    fn semantic_visible(&self, id: ElementId) -> bool {
        if !self.overlay_semantic_allows(id) {
            return false;
        }
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        if !node.visible || node.inert {
            return false;
        }
        let mut current = Some(id);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            if Self::hides_semantics(node) {
                return false;
            }
            current = node.parent;
        }
        true
    }
    /// Whether this element removes its whole subtree from the semantic tree.
    fn hides_semantics(node: &Node) -> bool {
        node.undisplayed() || node.element.semantics.as_ref().is_some_and(|p| p.hidden)
    }
    /// Identities `semantics` yields, in the same order, in one tree walk.
    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_ids(&self) -> Vec<ElementId> {
        let modal = self.active_modal().is_some();
        let mut ids = Vec::with_capacity(self.order.len());
        // Ancestors of the current element, and whether each shows its children.
        let mut path: Vec<(ElementId, bool)> = Vec::new();
        for &id in &self.order {
            let node = &self.nodes[&id];
            while path.last().is_some_and(|(p, _)| Some(*p) != node.parent) {
                path.pop();
            }
            let shown = path.last().is_none_or(|p| p.1) && !Self::hides_semantics(node);
            path.push((id, shown));
            if shown && node.visible && !node.inert && (!modal || self.overlay_semantic_allows(id))
            {
                ids.push(id);
            }
        }
        ids
    }
    /// Whether the element is a direct child of the window's node.
    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_root(&self, id: ElementId) -> bool {
        self.nodes[&id].parent.is_none() || self.is_overlay(id)
    }
    /// Modal that limits which elements take part in interaction.
    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_modal(&self) -> Option<ElementId> {
        self.active_modal()
    }
    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_children(&self, id: ElementId) -> impl Iterator<Item = ElementId> {
        self.nodes[&id]
            .children
            .iter()
            .copied()
            .filter(|id| !self.is_overlay(*id))
    }
    /// Iterates borrowed semantics after successful preparation. Offscreen controls
    /// remain available for assistive navigation/reveal; hidden subtrees are excluded.
    pub fn semantics(&self) -> impl Iterator<Item = crate::SemanticNode<'_>> {
        self.order.iter().filter_map(|id| self.semantic_node(*id))
    }
    /// One prepared semantic element. Returns None for unavailable geometry,
    /// hidden/removed nodes and identities belonging to another placement.
    pub fn semantic_node(&self, id: ElementId) -> Option<crate::SemanticNode<'_>> {
        if !self.is_prepared() || !self.semantic_visible(id) {
            return None;
        }
        let node = &self.nodes[&id];
        let properties = node.element.semantics.as_deref();
        let text = node.accessible_text();
        let inferred = match node.element.kind {
            _ if text.is_some() => crate::SemanticRole::MultilineTextInput,
            ElementKind::Row
            | ElementKind::Column
            | ElementKind::Stack
            | ElementKind::Component(_)
            | ElementKind::Custom(_) => crate::SemanticRole::Container,
            ElementKind::Label(_) | ElementKind::RichText(_) => crate::SemanticRole::Label,
            ElementKind::Image(_) => crate::SemanticRole::Image,
            ElementKind::Scrollbar(_) => crate::SemanticRole::Scrollbar,
            ElementKind::Splitter(_) => crate::SemanticRole::Splitter,
            ElementKind::Button { .. } => crate::SemanticRole::Button,
            ElementKind::TextInput { .. } if node.masked() => crate::SemanticRole::PasswordInput,
            ElementKind::TextInput { .. } if node.multiline() => {
                crate::SemanticRole::MultilineTextInput
            }
            ElementKind::TextInput { .. } => crate::SemanticRole::TextInput,
        };
        let role = properties.and_then(|p| p.role).unwrap_or(inferred);
        let label =
            properties
                .and_then(|p| p.label.as_deref())
                .or_else(|| match &node.element.kind {
                    ElementKind::Button {
                        text: Some(text), ..
                    } => Some(text.as_str()),
                    ElementKind::Button { text: None, .. } if !node.button_name.is_empty() => {
                        Some(node.button_name.as_str())
                    }
                    ElementKind::Label(text) if role == crate::SemanticRole::Heading => {
                        Some(text.as_str())
                    }
                    ElementKind::RichText(rich) if role == crate::SemanticRole::Heading => {
                        Some(rich.text.as_str())
                    }
                    _ => None,
                });
        let disabled = self.semantic_disabled(id);
        let read_only = matches!(
            node.element.kind,
            ElementKind::TextInput {
                read_only: true,
                ..
            } | ElementKind::TextInput { change: None, .. }
        );
        let action = properties.is_some_and(|p| p.action.is_some());
        let read_only = read_only || text.is_some_and(|t| !action || t.read_only());
        // Rich text that is focusable only through its links publishes focus on
        // the link nodes rather than the label.
        let focusable = self.enabled(id) && !self.link_only_focus(id);
        let activatable = !disabled
            && (action
                || matches!(
                    node.element.kind,
                    ElementKind::Button {
                        listener: Some(_),
                        ..
                    }
                ));
        let editable = !disabled
            && !read_only
            && (text.is_some() || matches!(node.element.kind, ElementKind::TextInput { .. }));
        // Published offsets index the displayed (masked) value.
        let selection = node
            .editor
            .as_ref()
            .filter(|e| e.composition.is_none())
            .map(|e| TextSelection {
                anchor: e.to_display(node.edit_value(), e.selection.anchor),
                focus: e.to_display(node.edit_value(), e.selection.focus),
            });
        Some(crate::SemanticNode {
            row_index: properties.and_then(|p| p.row_index),
            column_index: properties.and_then(|p| p.column_index),
            row_count: properties.and_then(|p| p.row_count),
            column_count: properties.and_then(|p| p.column_count),
            sort_direction: properties.and_then(|p| p.sort_direction),
            set_size: properties.and_then(|p| p.set_size),
            position_in_set: properties.and_then(|p| p.position_in_set),
            viewport_overlay: self.is_overlay(id),
            modal: node
                .parent
                .and_then(|p| self.nodes[&p].element.input.as_ref())
                .and_then(|p| p.overlay.as_ref())
                .is_some_and(|p| p.modal),
            id,
            parent: node.parent,
            children: &node.children,
            role,
            label,
            description: properties.and_then(|p| p.description.as_deref()),
            keyboard_shortcut: properties.and_then(|p| p.shortcut.as_deref()),
            placeholder: node.input_options().and_then(|o| o.placeholder.as_deref()),
            bounds: node.bounds,
            content_bounds: node.content_bounds,
            clip_bounds: node.clip_bounds,
            clips_children: node.element.clip,
            value: match node.element.kind {
                ElementKind::Label(_)
                | ElementKind::RichText(_)
                | ElementKind::TextInput { .. } => node.displayed_text(),
                _ if text.is_some() => None,
                _ => properties.and_then(|p| p.value.as_deref()),
            },
            text_revision: text.map_or(node.text_revision, |t| t.revision()),
            selection,
            disabled,
            invalid: properties.is_some_and(|p| p.invalid),
            read_only,
            focusable,
            activatable,
            editable,
            scroll_offset: node.scroll_offset,
            scroll_range: node.scroll_range,
            text_scroll_x: node.editor.as_ref().map_or(0., |e| e.scroll_x),
            selected: properties.and_then(|p| p.selected),
            multiselectable: properties.is_some_and(|p| p.multiselectable),
            checked: properties.and_then(|p| p.checked),
            expanded: properties.and_then(|p| p.expanded),
            level: properties.and_then(|p| p.level),
            numeric_value: properties.and_then(|p| p.numeric),
            adjustable: action && !disabled && properties.is_some_and(|p| p.numeric.is_some()),
            labelled_by: properties
                .and_then(|p| p.labelled_by.as_ref())
                .and_then(|h| self.accessibility_target(h))
                .or_else(|| self.tab_relations(id).0),
            active_descendant: properties
                .and_then(|p| p.active_descendant.as_ref())
                .and_then(|h| self.accessibility_target(h))
                .filter(|target| !self.semantic_disabled(*target)),
            live: properties.and_then(|p| p.live),
            controls: properties
                .and_then(|p| p.controls.as_ref())
                .and_then(|h| self.accessibility_target(h))
                .or_else(|| self.tab_relations(id).1),
            orientation: match self.tab_properties(id) {
                Some(crate::tabs::Properties::List { axis, .. }) => Some(*axis),
                _ => properties
                    .and_then(|p| p.orientation)
                    .or_else(|| self.roving_axis(id)),
            },
            range: self.range_info(id),
            links: self.semantic_link_count(id),
        })
    }
    /// The [`crate::AccessibleText`] of a semantic element, for hosts that publish it
    /// themselves. Its [`crate::SemanticNode::value`] is None.
    pub fn accessible_text(&self, id: ElementId) -> Option<&dyn crate::AccessibleText> {
        self.nodes
            .get(&id)
            .filter(|_| self.semantic_visible(id))?
            .accessible_text()
    }
    #[cfg(feature = "accessibility")]
    pub(crate) fn text_version(&self, id: ElementId) -> Option<crate::semantics::TextVersion> {
        let text = self.nodes.get(&id)?.accessible_text()?;
        Some(crate::semantics::TextVersion {
            id,
            revision: text.revision(),
            lines: text.lines(),
            selection: text.selection(),
        })
    }
    fn semantic_disabled(&self, id: ElementId) -> bool {
        let node = &self.nodes[&id];
        self.range_unavailable(id)
            || node.element.semantics.as_ref().is_some_and(|p| p.disabled)
            || matches!(
                node.element.kind,
                ElementKind::Button { disabled: true, .. }
                    | ElementKind::TextInput { disabled: true, .. }
            )
    }
    // Binding identity changes only during reconciliation. Visibility deliberately
    // stays live: input/overlay and geometry updates need no index rebuild.
    fn refresh_accessibility_handles(&mut self) {
        if self.accessibility_handle_evaluations == self.stats.component_evaluations {
            return;
        }
        self.accessibility_handles.clear();
        self.accessible_texts.clear();
        self.active_sources.clear();
        for id in &self.order {
            let node = &self.nodes[id];
            let Some(semantics) = &node.element.semantics else {
                continue;
            };
            if node.accessible_text().is_some() {
                self.accessible_texts.push(*id);
            }
            if semantics.active_descendant.is_some() {
                self.active_sources.push(*id);
            }
            if let Some(handle) = &semantics.handle {
                self.accessibility_handles
                    .entry(handle.identity())
                    .or_default()
                    .push(*id);
            }
        }
        self.accessibility_handle_evaluations = self.stats.component_evaluations;
    }
    // Layout coordinates exclude scroll offsets: manual scrolling must not reset
    // the highlight, while relocation, changed viewport and ancestor sizing do.
    fn active_reveal_geometry(&self, target: ElementId, viewport: [f32; 2]) -> ActiveReveal {
        let mut path = Vec::new();
        let mut current = Some(target);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            let layout = self.taffy.layout(node.layout);
            let bounds = Bounds {
                x: layout.location.x,
                y: layout.location.y,
                width: layout.size.width,
                height: layout.size.height,
            };
            let content = Bounds {
                x: layout.border.left + layout.padding.left,
                y: layout.border.top + layout.padding.top,
                width: node.content_bounds.width,
                height: node.content_bounds.height,
            };
            // Overlay surfaces are positioned outside Taffy by their anchor.
            let bounds = if node.parent.is_some_and(|p| self.is_overlay(p)) {
                node.bounds
            } else {
                bounds
            };
            path.push((id, bounds, content));
            current = node.parent;
        }
        ActiveReveal {
            target,
            viewport,
            path,
        }
    }
    fn accessibility_target(&self, handle: &crate::AccessibilityHandle) -> Option<ElementId> {
        let mut targets = self
            .accessibility_handles
            .get(&handle.identity())?
            .iter()
            .copied()
            .filter(|id| self.semantic_visible(*id));
        let target = targets.next()?;
        targets.next().is_none().then_some(target)
    }
    /// Logical focus in the semantic tree, retained across native activation changes.
    /// Platform adapters separately track whether the native window has focus.
    pub fn semantic_focus(&self) -> Option<ElementId> {
        self.focused.filter(|id| self.semantic_visible(*id))
    }
    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_base(&self, id: ElementId) -> Result<crate::semantics::Base, UiError> {
        let node = &self.nodes[&id];
        let parent = node.parent.map(|p| &self.nodes[&p]);
        let is_overlay = |node: &Node| {
            let input = node.element.input.as_ref();
            input.is_some_and(|p| p.overlay.is_some())
        };
        let overlay = is_overlay(node) || parent.is_some_and(is_overlay);
        let origin = if overlay {
            [f64::from(node.bounds.x), f64::from(node.bounds.y)]
        } else {
            let layout = self.taffy.layout(node.layout);
            let scroll = parent.map_or([0.; 2], |p| p.scroll_offset);
            // Derive parent-relative coordinates from stable layout, not by subtracting
            // accumulated window bounds. Fractional scrolling must not introduce tiny
            // position changes in every descendant through floating-point cancellation.
            [
                f64::from(layout.location.x) - f64::from(scroll[0]),
                f64::from(layout.location.y) - f64::from(scroll[1]),
            ]
        };
        let plain_kind = match &node.element.kind {
            ElementKind::Scrollbar(_)
            | ElementKind::Splitter(_)
            | ElementKind::TextInput { .. }
            // Named by its content.
            | ElementKind::Button { text: None, .. } => false,
            ElementKind::RichText(rich) => !rich.has_links(),
            _ => true,
        };
        let related = node.element.semantics.as_ref().is_some_and(|p| {
            p.labelled_by.is_some()
                || p.controls.is_some()
                || p.active_descendant.is_some()
                || p.text.is_some()
        });
        let tabs = node
            .element
            .input
            .as_ref()
            .is_some_and(|p| p.tabs.is_some());
        Ok(crate::semantics::Base {
            description: node.semantic_revision,
            text: node.text_revision,
            origin,
            size: [node.bounds.width, node.bounds.height],
            scroll: [node.scroll_offset, node.scroll_range],
            clipped: node.bounds.intersection(node.clip_bounds) != node.bounds,
            plain: plain_kind && !overlay && !related && !tabs && node.editor.is_none(),
        })
    }
    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_key(&self) -> crate::semantics::Key {
        let focused = self.focused.and_then(|id| self.nodes.get(&id));
        let editor = focused.and_then(|n| n.editor.as_ref());
        crate::semantics::Key {
            tree: self.tree,
            viewport: self.viewport,
            evaluations: self.stats.component_evaluations,
            layouts: self.stats.layout_passes,
            geometry: self.geometry_revision,
            focus: self.semantic_focus(),
            link_focus: self.semantic_focus().and(self.focused_link()),
            text_revision: focused.map(|n| n.text_revision),
            selection: editor.map(|e| e.selection),
            composing: editor.is_some_and(|e| e.composition.is_some()),
            texts: (self.accessible_texts.iter())
                .filter_map(|id| self.text_version(*id))
                .collect(),
        }
    }
    /// Applies an assistive action through existing focus/activation/controlled-edit
    /// behavior. Prepare coherent geometry before spatial actions. Value/selection
    /// requests reconcile live properties first; disabled/hidden/stale targets are
    /// ignored. Effects retain their normal host flush boundary.
    pub fn semantic_action(
        &mut self,
        runtime: &mut Runtime,
        action: crate::SemanticAction,
        measure: &mut impl TextMeasure,
    ) -> Result<bool, UiError> {
        self.begin_focus_input();
        self.sync_edit_views(runtime)?;
        let id = action.target();
        if !self.semantic_visible(id) {
            return Ok(false);
        }
        if self.semantic_disabled(id)
            && !matches!(
                action,
                crate::SemanticAction::Scroll { .. } | crate::SemanticAction::ScrollIntoView(_)
            )
        {
            return Ok(false);
        }
        let properties = self.nodes[&id].element.semantics.as_ref();
        let unsupported_collection_action = match action {
            crate::SemanticAction::Expand(_) => properties.and_then(|p| p.expanded) != Some(false),
            crate::SemanticAction::Collapse(_) => properties.and_then(|p| p.expanded) != Some(true),
            crate::SemanticAction::Select(_) => properties.and_then(|p| p.selected).is_none(),
            _ => false,
        };
        if unsupported_collection_action {
            return Ok(false);
        }
        // An open list takes its keys from the combo box, as after a pointer press.
        if let crate::SemanticAction::Activate(_) | crate::SemanticAction::Expand(_) = action
            && properties.and_then(|p| p.role) == Some(crate::SemanticRole::ComboBox)
            && self.geometry_ready
            && self.enabled(id)
        {
            self.change_focus(Some(id));
        }
        let listens = match &action {
            crate::SemanticAction::Activate(_)
            | crate::SemanticAction::Expand(_)
            | crate::SemanticAction::Collapse(_)
            | crate::SemanticAction::Select(_)
            | crate::SemanticAction::SetNumericValue { .. } => true,
            crate::SemanticAction::SetValue { .. } => {
                (self.nodes[&id].accessible_text()).is_some_and(|text| !text.read_only())
            }
            crate::SemanticAction::SetLineSelection {
                text_revision,
                anchor,
                focus,
                ..
            } => self.nodes[&id].accessible_text().is_some_and(|text| {
                let valid = |p: &crate::LinePosition| {
                    text.lines().contains(&p.line) && text.line(p.line).is_char_boundary(p.byte)
                };
                text.revision() == *text_revision && valid(anchor) && valid(focus)
            }),
            _ => false,
        };
        if listens
            && let Some(listener) = self.nodes[&id]
                .element
                .semantics
                .as_ref()
                .and_then(|p| p.action.clone())
        {
            if !self.geometry_ready || !self.input_available(id) {
                return Ok(false);
            }
            if let crate::SemanticAction::SetNumericValue { value, .. } = action
                && !value.is_finite()
            {
                return Ok(false);
            }
            // As in a text input, a new selection takes the focus.
            let mut focused = false;
            if let crate::SemanticAction::SetLineSelection { .. } = action
                && self.enabled(id)
                && self.focused != Some(id)
            {
                self.change_focus(Some(id));
                focused = true;
                self.flush_focus_notifications(runtime)?;
            }
            let changed = runtime.update(|cx| listener.dispatch(&action, cx))? == Dispatch::Handled;
            return Ok(self.run_menu_command(runtime)? | changed | focused);
        }
        match action {
            crate::SemanticAction::Focus(_) => {
                if !self.geometry_ready || !self.enabled(id) {
                    return Ok(false);
                }
                let changed = self.focused != Some(id);
                self.change_focus(Some(id));
                let revealed = self.reveal(id);
                if self.nodes[&id].editor.is_some() {
                    self.update_text_scroll(id, measure)?;
                }
                Ok(self.flush_focus_notifications(runtime)? || changed || revealed)
            }
            // The state was checked above, so a button's toggle expands or collapses.
            crate::SemanticAction::Activate(_)
            | crate::SemanticAction::Expand(_)
            | crate::SemanticAction::Collapse(_) => self.activate(runtime, id),
            crate::SemanticAction::Select(_) | crate::SemanticAction::SetLineSelection { .. } => {
                Ok(false)
            }
            crate::SemanticAction::SetValue {
                value: proposed, ..
            } => {
                let node = &self.nodes[&id];
                let ElementKind::TextInput {
                    value,
                    change: Some(change),
                    read_only: false,
                    disabled: false,
                    ..
                } = &node.element.kind
                else {
                    return Ok(false);
                };
                let proposed = if node.multiline() {
                    multi_line(&proposed)
                } else {
                    single_line(&proposed)
                };
                let old = value.clone();
                let change = change.clone();
                self.cancel_composition(id);
                self.propose_edit(
                    runtime,
                    id,
                    &old,
                    Proposal::new(0..old.len(), &proposed, EditKind::Separate),
                    change,
                )?;
                if self.nodes.get(&id).is_some_and(|n| n.editor.is_some()) {
                    self.update_text_scroll(id, measure)?;
                }
                Ok(true)
            }
            crate::SemanticAction::SetSelection {
                text_revision,
                selection,
                ..
            } => {
                let node = &self.nodes[&id];
                let (ElementKind::TextInput {
                    disabled: false, ..
                }
                | ElementKind::Label(_)
                | ElementKind::RichText(_)) = &node.element.kind
                else {
                    return Ok(false);
                };
                let Some(editor) = node.editor.as_ref() else {
                    return Ok(false);
                };
                if node.text_revision != text_revision || editor.composition.is_some() {
                    return Ok(false);
                }
                // Offsets index the published display text, which is masked for
                // password inputs.
                let display = &editor.display;
                for endpoint in [selection.anchor, selection.focus] {
                    if endpoint.byte_offset > display.len()
                        || boundary(display, endpoint.byte_offset) != endpoint.byte_offset
                    {
                        return Ok(false);
                    }
                }
                let value = node.edit_value();
                let selection = TextSelection {
                    anchor: editor.to_value(value, selection.anchor),
                    focus: editor.to_value(value, selection.focus),
                };
                let changed = node.editor.as_ref().unwrap().selection != selection
                    || self.focused != Some(id);
                self.change_focus(Some(id));
                self.nodes
                    .get_mut(&id)
                    .unwrap()
                    .editor
                    .as_mut()
                    .unwrap()
                    .break_group();
                self.nodes
                    .get_mut(&id)
                    .unwrap()
                    .editor
                    .as_mut()
                    .unwrap()
                    .selection = selection;
                self.caret_visible = true;
                self.update_text_scroll(id, measure)?;
                let revealed = self.geometry_ready && self.reveal(id);
                Ok(self.flush_focus_notifications(runtime)? || changed || revealed)
            }
            crate::SemanticAction::Scroll { offset, .. } => {
                if !self.geometry_ready || offset.iter().any(|v| !v.is_finite()) {
                    return Ok(false);
                }
                let node = self.nodes.get_mut(&id).unwrap();
                if node.element.scroll.is_none() {
                    return Ok(false);
                }
                let next = [
                    offset[0].clamp(0., node.scroll_range[0]),
                    offset[1].clamp(0., node.scroll_range[1]),
                ];
                if !node.set_scroll_offset(next, &mut self.taffy) {
                    return Ok(false);
                }
                self.refresh_geometry()?;
                Ok(true)
            }
            crate::SemanticAction::SetNumericValue { value, .. } => {
                if !value.is_finite() {
                    return Ok(false);
                }
                self.range_value(runtime, id, value, crate::ResizePhase::Accessibility)
            }
            crate::SemanticAction::ScrollIntoView(_) => Ok(self.geometry_ready && self.reveal(id)),
            crate::SemanticAction::FocusLink { link, .. } => {
                self.semantic_link_action(runtime, id, link, false)
            }
            crate::SemanticAction::ActivateLink { link, .. } => {
                self.semantic_link_action(runtime, id, link, true)
            }
        }
    }
    fn activate(&self, runtime: &mut Runtime, id: ElementId) -> Result<bool, UiError> {
        if !self.geometry_ready || !self.enabled(id) {
            return Ok(false);
        }
        let ElementKind::Button {
            listener: Some(listener),
            ..
        } = &self.nodes[&id].element.kind
        else {
            return Ok(false);
        };
        Ok(runtime.update(|cx| listener.dispatch(&ClickEvent, cx))? == Dispatch::Handled)
    }
}

#[path = "animation_dispatch.rs"]
mod animation_dispatch;
#[path = "command_dispatch.rs"]
mod command_dispatch;
#[path = "drag_dispatch.rs"]
mod drag_dispatch;
#[path = "input_dispatch.rs"]
mod input_dispatch;
#[path = "link_dispatch.rs"]
mod link_dispatch;
#[path = "menu_dispatch.rs"]
mod menu_dispatch;
pub use link_dispatch::LinkInfo;
#[path = "overlay_dispatch.rs"]
mod overlay_dispatch;
#[path = "text_client_dispatch.rs"]
mod text_client_dispatch;

#[path = "container_dispatch.rs"]
mod container_dispatch;
use container_dispatch::Builds;
#[path = "memo_dispatch.rs"]
mod memo_dispatch;

#[path = "range_dispatch.rs"]
mod range_dispatch;
#[path = "scroll_motion.rs"]
mod scroll_motion;

#[path = "dock_dispatch.rs"]
pub(crate) mod dock_dispatch;
#[path = "dock_resize.rs"]
mod dock_resize;
#[path = "focus.rs"]
pub(crate) mod focus;
#[path = "paint_state.rs"]
mod paint_state;
#[path = "tab_dispatch.rs"]
mod tab_dispatch;
#[path = "toolbar_dispatch.rs"]
pub(crate) mod toolbar_dispatch;
#[path = "visibility.rs"]
mod visibility;
pub use visibility::ClippedControl;
#[cfg(feature = "devtools")]
#[path = "inspection.rs"]
pub(crate) mod inspection;
#[cfg(feature = "devtools")]
#[path = "inspector.rs"]
mod inspector;

impl crate::Ui {
    /// Publishes intrinsic content heights after layout. There is no user callback
    /// or model mutation here: cache ownership is the viewport's weak placement.
    pub(crate) fn measure_virtual_rows(
        &mut self,
        runtime: &crate::Runtime,
    ) -> Result<HashSet<ElementId>, crate::UiError> {
        let mut changed = HashSet::new();
        self.measured_rows.retain(|id| self.nodes.contains_key(id));
        for id in &self.measured_rows {
            let node = &self.nodes[id];
            if !node.visible {
                continue;
            }
            let Some(row) = node
                .element
                .input
                .as_ref()
                .and_then(|p| p.measured_row.as_ref())
            else {
                continue;
            };
            let Some(child) = node.children.first().and_then(|id| self.nodes.get(id)) else {
                continue;
            };
            let height = self.taffy.layout(child.layout).size.height;
            if !height.is_finite()
                || height <= 0.
                || f64::from(height) > crate::virtual_rows::MAX_EXTENT
            {
                return Err(crate::UiError::InvalidStyle);
            }
            let mut cache = row.cache.borrow_mut();
            let mut updated = cache.environment(
                node.bounds.width,
                self.measurement_generation,
                node.font_size,
                &node.text_style,
            );
            if cache
                .rows
                .height(row.index)
                .is_some_and(|old| (old - height).abs() > 0.25)
            {
                cache.rows.set_height(row.index, height);
                updated = true;
            }
            if !cache.rows.is_valid() {
                return Err(crate::UiError::InvalidStyle);
            }
            if updated {
                runtime.inner.invalidate_mount(cache.reader);
                runtime.inner.frames.borrow_mut().0.insert(cache.reader);
                let mut ancestor = node.parent;
                while let Some(id) = ancestor {
                    let parent = &self.nodes[&id];
                    if parent.element.scroll_handle.is_some() {
                        changed.insert(id);
                        break;
                    }
                    ancestor = parent.parent;
                }
            }
        }
        Ok(changed)
    }
}

#[path = "editing_transfer.rs"]
pub(crate) mod editing_transfer;

#[cfg(test)]
#[path = "placement_tests.rs"]
mod placement_tests;

#[cfg(test)]
#[path = "matching_tests.rs"]
mod matching_tests;
