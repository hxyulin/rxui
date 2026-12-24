use crate::{
    Entity, Listener, PaintStyle, StyleColor, TextChangeEvent, TextSubmitEvent, Theme, ViewContext,
    ui::UiError,
};
use std::{cell::RefCell, collections::HashSet, rc::Rc, sync::Arc};
use taffy::{Style, geometry::Size, prelude::*, style::CompactLength};

/// A component that describes its UI from its current state.
///
/// RXUI calls [`Self::view`] again when the state or an entity that the view read has
/// changed. The description owns its data and cannot borrow from `self`.
///
/// ```
/// use rxui::prelude::*;
/// struct Counter { count: u32 }
/// impl View for Counter {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         column().gap(8.)
///             .child(label(format!("Count: {}", self.count)))
///             .child(button("Add").on_click(cx.listener(|this, _, _| this.count += 1)))
///     }
/// }
/// ```
pub trait View: Sized + 'static {
    /// Builds the description for one mounted instance.
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement;
}

/// Converts builders and stateful entities into owned element descriptions.
pub trait IntoElement: Sized {
    /// Converts this value into one description.
    fn into_element(self) -> Element;
    /// Assigns an identity within the parent's sibling scope.
    fn key(self, key: impl Into<Key>) -> Element {
        let mut element = self.into_element();
        element.0.key = Some(key.into());
        element
    }
}

/// Identity scoped to siblings.
///
/// Integer and string keys occupy distinct domains.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Owned string key.
    String(Arc<str>),
    /// Integer key, preserving all supported integer values.
    Integer(i128),
}
impl From<&str> for Key {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}
impl From<String> for Key {
    fn from(value: String) -> Self {
        Self::String(value.into())
    }
}
macro_rules! integer_keys {
    ($($ty:ty),*) => {$ (
        impl From<$ty> for Key {
            fn from(value: $ty) -> Self { Self::Integer(value as i128) }
        }
    )*};
}
integer_keys!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, i128);

/// Default control appearance; explicit paint builders/state patches override it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// Bordered control with neutral state fills, medium-weight text and the
    /// theme's [`crate::Elevation::Control`] shadow.
    #[default]
    Default,
    /// Accent fill without a visible border, for the primary action.
    Primary,
    /// Muted text without a resting fill or border. Hover and press brighten the
    /// text and show a row-like fill.
    Quiet,
    /// Destructive action: danger-colored text and border on no fill, with a
    /// tinted fill while hovered or pressed.
    Danger,
}
/// Theme-resolved default paint of a non-control element; see
/// [`Element::raised`] and [`Element::list_row`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Surface {
    #[default]
    Plain,
    Raised(crate::Elevation),
    Row {
        selected: bool,
    },
    /// A standard control part sized and rounded from the theme's metrics.
    Part(crate::standard::Part),
}
/// Pointer participation of an element and its subtree.
///
/// Keyboard/semantic focus is separate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerEvents {
    /// Controls receive pointer input; passive content lets lower siblings receive clicks.
    #[default]
    Auto,
    /// Ignore this complete subtree for pointer targeting and wheel scrolling.
    None,
    /// Block lower siblings within this element's clipped border box; children still work.
    Block,
}
/// Semantic button activation, shared by pointer and keyboard dispatch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClickEvent;

/// Linear RGBA color used by element painting.
pub type Color = [f32; 4];
/// Axes with retained scroll offsets.
///
/// Like a CSS scroll container, overflow is clipped to the padding box and the end
/// padding is part of the scrollable extent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxes {
    /// Vertical scrolling only.
    Vertical,
    /// Horizontal scrolling only.
    Horizontal,
    /// Both axes.
    Both,
}
impl ScrollAxes {
    pub(crate) fn allowed(self) -> [bool; 2] {
        match self {
            Self::Vertical => [false, true],
            Self::Horizontal => [true, false],
            Self::Both => [true, true],
        }
    }
}

#[derive(Clone)]
pub(crate) enum ElementKind {
    Row,
    Column,
    Stack,
    Scrollbar(Box<crate::controls::ScrollbarProps>),
    Splitter(Box<crate::controls::SplitterProps>),
    Label(String),
    /// Label text with styled spans; see [`rich_text`].
    RichText(Box<crate::typography::RichText>),
    Image(Box<crate::image::Properties>),
    Button {
        text: Option<String>,
        listener: Option<Listener<ClickEvent>>,
        disabled: bool,
    },
    TextInput {
        value: String,
        change: Option<Listener<TextChangeEvent>>,
        disabled: bool,
        read_only: bool,
        /// Submission, placeholder, masking and multiline options; absent for plain
        /// inputs, keeping this variant no larger than the others.
        options: Option<Box<crate::editing::InputOptions>>,
    },
    Component(Rc<dyn crate::ui::Component>),
    Custom(Rc<dyn crate::custom::AnyCustom>),
}

/// A description of one piece of UI and its children.
///
/// Functions such as [`column()`], [`label`] and [`button`] create elements, and builder
/// methods set their layout, paint, input and accessibility. When a view is evaluated
/// again, an element with the same kind and key keeps its state, such as focus and
/// scroll offset.
///
/// The `on_*` builders add listeners and never replace earlier ones; see [`Listener`]
/// for their order and combined result.
#[must_use = "attach the element to a parent or return it from View::view"]
#[derive(Clone)]
pub struct Element(pub(crate) Box<ElementData>);
/// The fields of an [`Element`], on the heap because builder calls move elements.
#[derive(Clone)]
pub(crate) struct ElementData {
    pub(crate) key: Option<Key>,
    pub(crate) kind: ElementKind,
    pub(crate) children: Vec<Element>,
    pub(crate) style: Style,
    pub(crate) paint: PaintStyle,
    pub(crate) background_gradient: Option<crate::LinearGradient>,
    pub(crate) states: Option<Box<crate::theme::StateStyles>>,
    pub(crate) theme: Option<Theme>,
    pub(crate) font_size: Option<f32>,
    pub(crate) text_style: Option<Box<crate::typography::Overrides>>,
    pub(crate) text_shadow: Option<crate::TextShadow>,
    pub(crate) layout_overrides: u8,
    pub(crate) button_variant: ButtonVariant,
    pub(crate) surface: Surface,
    pub(crate) z_index: i32,
    pub(crate) pointer_events: PointerEvents,
    pub(crate) inert: bool,
    pub(crate) opacity: f32,
    pub(crate) clip: bool,
    pub(crate) scroll: Option<ScrollAxes>,
    pub(crate) scroll_behavior: crate::ScrollBehavior,
    pub(crate) scroll_handle: Option<crate::ScrollHandle>,
    pub(crate) text_editing: Option<Box<crate::ui::editing_transfer::Properties>>,
    pub(crate) semantics: Option<Box<crate::semantics::Properties>>,
    pub(crate) input: Option<Box<crate::input::InputProperties>>,
}
thread_local! {
    /// Blank data of replaced descriptions. A view describes about as many elements as it
    /// replaces, so the next description needs no allocation.
    static SPARE: RefCell<Vec<Box<ElementData>>> = const { RefCell::new(Vec::new()) };
}
impl ElementData {
    fn new(kind: ElementKind) -> Self {
        Self {
            key: None,
            kind,
            children: Vec::new(),
            style: Style {
                // Absolute children anchor to their parent by default in RXUI.
                position: Position::Relative,
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                ..Style::default()
            },
            paint: PaintStyle::new(),
            background_gradient: None,
            states: None,
            theme: None,
            font_size: None,
            text_style: None,
            text_shadow: None,
            layout_overrides: 0,
            button_variant: ButtonVariant::Default,
            surface: Surface::Plain,
            z_index: 0,
            pointer_events: PointerEvents::Auto,
            inert: false,
            opacity: 1.,
            clip: false,
            scroll: None,
            scroll_behavior: crate::ScrollBehavior::platform(),
            scroll_handle: None,
            text_editing: None,
            semantics: None,
            input: None,
        }
    }
    /// Drops the content and keeps the allocation for [`Element::new`].
    pub(crate) fn recycle(mut self: Box<Self>) {
        // Dropping can run application code that creates elements, so nothing is borrowed.
        *self = Self::new(ElementKind::Row);
        // More than this is too much memory to hold for a view that may never return.
        const LIMIT: usize = 1024;
        let _ = SPARE.try_with(|spare| {
            let mut spare = spare.borrow_mut();
            if spare.len() < LIMIT {
                spare.push(self);
            }
        });
    }
    /// Whether this description paints like `other`, a compatible one, apart from its
    /// children and where layout puts it. Listeners and semantics do not paint. The caller
    /// compares the two styles, because it needs the answer itself: that is the largest field.
    ///
    /// Every field is named, so that a new one cannot be forgotten here: a wrong `true`
    /// leaves old pixels on the screen.
    pub(crate) fn paints_like(&self, other: &Self, same_style: bool) -> bool {
        let Self {
            key: _,
            kind,
            children: _,
            style: _,
            paint,
            background_gradient,
            states,
            theme,
            font_size,
            text_style,
            text_shadow,
            layout_overrides,
            button_variant,
            surface,
            z_index,
            pointer_events: _,
            inert,
            opacity,
            clip,
            // Scrolling changes geometry, which is compared where it is written.
            scroll: _,
            scroll_behavior: _,
            scroll_handle: _,
            text_editing: _,
            semantics: _,
            input,
        } = self;
        // Selection makes a label an editor. Overlays, focus and docking show through
        // geometry and interaction state.
        let selectable = |input: &Option<Box<crate::input::InputProperties>>| {
            input.as_ref().is_some_and(|p| p.selectable)
        };
        kind.paints_like(&other.kind)
            && same_style
            && *paint == other.paint
            && *background_gradient == other.background_gradient
            && *states == other.states
            && *theme == other.theme
            && *font_size == other.font_size
            && *text_style == other.text_style
            && *text_shadow == other.text_shadow
            && *layout_overrides == other.layout_overrides
            && *button_variant == other.button_variant
            && *surface == other.surface
            && *z_index == other.z_index
            && *inert == other.inert
            && *opacity == other.opacity
            && *clip == other.clip
            && selectable(input) == selectable(&other.input)
    }
}
impl ElementKind {
    fn paints_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Row, Self::Row)
            | (Self::Column, Self::Column)
            | (Self::Stack, Self::Stack)
            // The view's own content is compared when it is built.
            | (Self::Component(_), Self::Component(_)) => true,
            (Self::Scrollbar(a), Self::Scrollbar(b)) => {
                let crate::controls::ScrollbarProps {
                    handle,
                    axis,
                    min_thumb,
                    // Decides layout, which is compared after it is computed.
                    overflow: _,
                } = &**a;
                handle.id() == b.handle.id() && *axis == b.axis && *min_thumb == b.min_thumb
            }
            (Self::Splitter(a), Self::Splitter(b)) => {
                let crate::controls::SplitterProps {
                    axis,
                    position,
                    min_first,
                    min_second,
                    divider,
                    resize,
                    dock,
                } = &**a;
                *axis == b.axis
                    && *position == b.position
                    && *min_first == b.min_first
                    && *min_second == b.min_second
                    && *divider == b.divider
                    && resize.is_some() == b.resize.is_some()
                    && *dock == b.dock
            }
            (Self::Label(a), Self::Label(b)) => a == b,
            (Self::RichText(a), Self::RichText(b)) => {
                let crate::typography::RichText {
                    text,
                    spans,
                    link_ranges,
                    links,
                } = &**a;
                *text == b.text
                    && *spans == b.spans
                    && *link_ranges == b.link_ranges
                    && links.iter().map(|l| l.accent).eq(b.links.iter().map(|l| l.accent))
            }
            (Self::Image(a), Self::Image(b)) => a == b,
            (
                Self::Button {
                    text,
                    listener,
                    disabled,
                },
                Self::Button {
                    text: other_text,
                    listener: other_listener,
                    disabled: other_disabled,
                },
            ) => {
                text == other_text
                    && listener.is_some() == other_listener.is_some()
                    && disabled == other_disabled
            }
            (
                Self::TextInput {
                    value,
                    change,
                    disabled,
                    read_only,
                    options,
                },
                Self::TextInput {
                    value: other_value,
                    change: other_change,
                    disabled: other_disabled,
                    read_only: other_read_only,
                    options: other_options,
                },
            ) => {
                let look = |options: &Option<Box<crate::editing::InputOptions>>| {
                    options.as_deref().map(|o| {
                        let crate::editing::InputOptions {
                            on_submit: _,
                            placeholder,
                            password,
                            multiline,
                            shortcut: _,
                        } = o;
                        (placeholder.clone(), *password, *multiline)
                    })
                };
                value == other_value
                    && change.is_some() == other_change.is_some()
                    && disabled == other_disabled
                    && read_only == other_read_only
                    && look(options) == look(other_options)
            }
            (Self::Custom(a), Self::Custom(b)) => a.paint_eq(&**b),
            _ => false,
        }
    }
}
impl IntoElement for Element {
    fn into_element(self) -> Element {
        self
    }
}
impl IntoElement for String {
    fn into_element(self) -> Element {
        label(self)
    }
}
impl IntoElement for &str {
    fn into_element(self) -> Element {
        label(self)
    }
}
impl IntoElement for &String {
    fn into_element(self) -> Element {
        label(self.clone())
    }
}
impl<T: View> IntoElement for Entity<T> {
    fn into_element(self) -> Element {
        Element::new(ElementKind::Component(Rc::new(crate::ui::ViewEntity(self))))
    }
}
impl Element {
    pub(crate) fn new(kind: ElementKind) -> Self {
        let spare = SPARE.try_with(|spare| spare.borrow_mut().pop());
        Self(match spare {
            Ok(Some(mut data)) => {
                data.kind = kind;
                data
            }
            _ => Box::new(ElementData::new(kind)),
        })
    }
    fn control_defaults(&mut self, input: bool) {
        let theme = Theme::default();
        let metrics = theme.sizes();
        let [x, y] = if input {
            [metrics.input_padding_x, metrics.input_padding_y]
        } else {
            [metrics.button_padding_x, metrics.button_padding_y]
        };
        self.0.style.padding = taffy::geometry::Rect {
            left: length(x),
            right: length(x),
            top: length(y),
            bottom: length(y),
        };
        let border = metrics.border_width;
        self.0.style.border = taffy::geometry::Rect {
            left: length(border),
            right: length(border),
            top: length(border),
            bottom: length(border),
        };
        if input {
            self.0.style.size.width = length(metrics.input_width);
            self.0.style.size.height = length(metrics.input_height);
        }
    }
    /// Appends a child. Leaf elements reject children during preparation.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.0.children.push(child.into_element());
        self
    }
    /// Appends children in description order; dynamic collections should use stable keys.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.0
            .children
            .extend(children.into_iter().map(IntoElement::into_element));
        self
    }
    /// Includes/excludes this element in focus navigation. Controls default true;
    /// other elements default false. Focus does not create button/text defaults.
    pub fn focusable(mut self, value: bool) -> Self {
        self.0.input.get_or_insert_with(Default::default).focusable = Some(value);
        self
    }
    /// Includes/excludes this element in Tab traversal without disabling pointer,
    /// programmatic or assistive focus. Focusable controls default to true.
    pub fn tab_stop(mut self, value: bool) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .focus
            .get_or_insert_with(Default::default)
            .tab_stop = Some(value);
        self
    }
    /// Associates a built-in input with an application-owned document identity.
    /// Changing the document key resets its editing session, even for equal bytes;
    /// version changes alone preserve valid selection/history.
    pub fn text_editing_identity(mut self, identity: crate::TextEditingIdentity) -> Self {
        self.0
            .text_editing
            .get_or_insert_with(Default::default)
            .identity = Some(identity);
        self
    }
    /// Binds a weak queued capture handle. Multiple live bindings are ambiguous.
    pub fn text_editing_handle(mut self, handle: crate::TextEditingHandle) -> Self {
        self.0
            .text_editing
            .get_or_insert_with(Default::default)
            .handle = Some(handle);
        self
    }
    /// Restores a queued committed snapshot once it becomes ready. Pending captures
    /// survive destination-first preparation; inspect failures through the ticket.
    pub fn restore_text_editing(mut self, capture: crate::TextEditingCapture) -> Self {
        self.0
            .text_editing
            .get_or_insert_with(Default::default)
            .restore = Some(capture);
        self
    }
    /// Binds a placement-local focus reference. Containers restore a remembered
    /// eligible descendant; leaf controls receive focus directly.
    pub fn focus_handle(mut self, handle: crate::FocusHandle) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .focus
            .get_or_insert_with(Default::default)
            .handle = Some(handle);
        self
    }
    /// Remembers focus within a group and optionally cycles keyboard traversal.
    /// Scope membership does not make the container itself focusable.
    pub fn focus_scope(mut self, scope: crate::FocusScope) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .focus
            .get_or_insert_with(Default::default)
            .scope = Some(scope);
        self
    }
    /// Makes this container a roving focus group, such as a toolbar: one Tab stop
    /// that remembers its last focused item, with arrow keys along `axis`, Home and
    /// End moving between the Tab stops inside it. The arrow keys wrap. They are a
    /// default action, so an item's key listener can prevent them, and a text input
    /// keeps them for its caret.
    ///
    /// This includes [`Self::focus_scope`] with [`crate::FocusScope::Group`] and
    /// publishes `axis` as the group's orientation.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let tools = row()
    ///     .roving_focus(Axis::Horizontal)
    ///     .accessibility_role(SemanticRole::Toolbar)
    ///     .accessibility_label("Alignment")
    ///     .children(["Left", "Center", "Right"].map(button));
    /// ```
    pub fn roving_focus(mut self, axis: crate::Axis) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .focus
            .get_or_insert_with(Default::default)
            .roving = Some(axis);
        self.focus_scope(crate::FocusScope::Group)
    }
    /// Exposes selected state for semantic tabs/options, without changing control
    /// behavior or appearance. The stock tabs builder sets this automatically.
    pub fn accessibility_selected(mut self, selected: bool) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .selected = Some(selected);
        self
    }
    /// Native cursor while this element is targeted or owns capture.
    pub fn cursor(mut self, value: crate::Cursor) -> Self {
        self.0.input.get_or_insert_with(Default::default).cursor = Some(value);
        self
    }
    /// Marks a custom title bar or other window-moving area. A primary press on it,
    /// outside any interactive descendant, starts a native window move in the
    /// native host, and a double press toggles maximization. Hosts query
    /// `Ui::window_drag_region_at`; headless placements only record the flag.
    pub fn window_drag_region(mut self) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .window_drag_region = true;
        self
    }
    /// Registers a pointer down listener in the target/bubble route.
    pub fn on_pointer_down(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[0], listener);
        self
    }
    /// Registers a pointer down listener in the capture route.
    pub fn on_pointer_down_capture(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[4], listener);
        self
    }
    /// Registers a pointer move listener in the target/bubble route.
    pub fn on_pointer_move(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[1], listener);
        self
    }
    /// Registers a pointer move listener in the capture route.
    pub fn on_pointer_move_capture(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[5], listener);
        self
    }
    /// Registers a pointer up listener in the target/bubble route.
    pub fn on_pointer_up(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[2], listener);
        self
    }
    /// Registers a pointer up listener in the capture route.
    pub fn on_pointer_up_capture(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[6], listener);
        self
    }
    /// Registers a pointer cancel listener in the target/bubble route.
    pub fn on_pointer_cancel(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[3], listener);
        self
    }
    /// Registers a pointer cancel listener in the capture route.
    pub fn on_pointer_cancel_capture(mut self, listener: Listener<crate::PointerInput>) -> Self {
        Listener::append(&mut self.input_mut().pointer[7], listener);
        self
    }
    /// Registers an enter/leave listener. It runs when the pointer's hit target moves
    /// into or out of this element's subtree, and with a leave when the pointer leaves
    /// the window or the element stops taking input. The listener also makes this
    /// element a pointer target, like the pointer listeners.
    pub fn on_hover(mut self, listener: Listener<crate::HoverEvent>) -> Self {
        Listener::append(&mut self.input_mut().hover, listener);
        self
    }
    /// Runs when focus enters or leaves this element or its descendants.
    ///
    /// It does not make the element focusable. Moving focus between two descendants does not
    /// notify their common ancestors. Focus leaves from the innermost element outward and
    /// enters from the outermost inward. A change between keyboard and pointer focus also
    /// notifies.
    ///
    /// Listeners run after the focus change, during input or the next preparation. A focus
    /// request made in one applies in a later preparation pass. Removing the focused element
    /// notifies its listeners, unless their component is gone. Deactivating the window blurs
    /// the focused element, and activating it again restores the focus. Dropping the whole
    /// `Ui` notifies nothing.
    pub fn on_focus_change(mut self, listener: Listener<crate::FocusEvent>) -> Self {
        Listener::append(&mut self.input_mut().focus_change, listener);
        self
    }
    /// Registers a wheel listener in the target/bubble route. It runs before default
    /// container scrolling, which `WheelInput::prevent_default` suppresses.
    pub fn on_wheel(mut self, listener: Listener<crate::WheelInput>) -> Self {
        Listener::append(&mut self.input_mut().wheel, listener);
        self
    }
    /// Registers a listener for trackpad pinches in the target/bubble route. Nothing
    /// scrolls or zooms by default. See `PinchInput` for the zoom it asks for.
    ///
    /// macOS reports pinches, and browsers do on every platform. A browser reports
    /// Ctrl with a mouse wheel in the same way.
    pub fn on_pinch(mut self, listener: Listener<crate::PinchInput>) -> Self {
        Listener::append(&mut self.input_mut().pinch, listener);
        self
    }
    /// Routes keys normally but suppresses keyboard defaults while focus is in
    /// this subtree (or this is the root with no focus). This includes shortcuts,
    /// control activation, focus traversal, Escape cancellation and text/IME input.
    /// Use key capture listeners to collect input independently of the focused child.
    pub fn raw_keyboard(mut self, raw: bool) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .raw_keyboard = raw;
        self
    }
    /// Registers a key down listener in the target/bubble route.
    pub fn on_key_down(mut self, listener: Listener<crate::KeyInput>) -> Self {
        Listener::append(&mut self.input_mut().key[0], listener);
        self
    }
    /// Registers a key down listener in the capture route.
    pub fn on_key_down_capture(mut self, listener: Listener<crate::KeyInput>) -> Self {
        Listener::append(&mut self.input_mut().key[2], listener);
        self
    }
    /// Registers a key up listener in the target/bubble route.
    pub fn on_key_up(mut self, listener: Listener<crate::KeyInput>) -> Self {
        Listener::append(&mut self.input_mut().key[1], listener);
        self
    }
    /// Registers a key up listener in the capture route.
    pub fn on_key_up_capture(mut self, listener: Listener<crate::KeyInput>) -> Self {
        Listener::append(&mut self.input_mut().key[3], listener);
        self
    }
    fn input_mut(&mut self) -> &mut crate::input::InputProperties {
        self.0.input.get_or_insert_with(Default::default)
    }
    fn text_client(&mut self) -> &mut crate::input::TextClient {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .text
            .get_or_insert_with(Default::default)
    }
    /// Makes this element receive typed text while it is focused.
    ///
    /// Committed text reaches [`Self::on_text_insert`] listeners: typed characters, IME
    /// commits and the default Paste. IME composition reaches [`Self::on_ime`] listeners. The
    /// native host enables the platform IME and places its candidate window at
    /// [`Self::ime_cursor_area`].
    ///
    /// Either value also makes the element focusable unless `.focusable(...)` was already
    /// called. A read-only editor can therefore pass `false` without losing focus.
    ///
    /// Key events route first. A key-down listener that calls `prevent_default` suppresses the
    /// text of that key, and on Tab it suppresses focus traversal. Text inputs, text areas and
    /// selectable labels ignore this flag. See
    /// [Text input clients](https://github.com/hxyulin/rxui/blob/main/docs/custom-elements.md#text-input-clients).
    pub fn text_input_client(mut self, value: bool) -> Self {
        self.text_client().enabled = value;
        let input = self.0.input.as_mut().expect("text client properties");
        input.focusable.get_or_insert(true);
        self
    }
    /// Registers a committed-text listener in the target/bubble route from the
    /// focused text input client. It runs once per typed character sequence, IME
    /// commit or paste; see [`crate::TextInsertInput`].
    pub fn on_text_insert(mut self, listener: Listener<crate::TextInsertInput>) -> Self {
        Listener::append(&mut self.text_client().insert, listener);
        self
    }
    /// Registers an IME composition listener in the target/bubble route from the
    /// composing text input client: preedit updates and cancellations, see
    /// [`crate::ImeEvent`].
    pub fn on_ime(mut self, listener: Listener<crate::ImeInput>) -> Self {
        Listener::append(&mut self.text_client().ime, listener);
        self
    }
    /// The text input client's caret rectangle, in logical units relative to this
    /// element's border box, where the platform IME places its candidate window.
    /// Update it from the view as the caret moves. Without it, the content box is
    /// used. Values must be finite with non-negative size.
    pub fn ime_cursor_area(mut self, area: crate::Bounds) -> Self {
        let client = self.text_client();
        client.ime_area = Some(area);
        client.ime_area_provider = None;
        self
    }
    /// Reads a text input client's measured caret rectangle when the host queries
    /// IME geometry, including after custom preparation in the current frame.
    /// This avoids rebuilding a view or requesting another frame solely to publish
    /// a caret measured by `CustomElement::prepare`. The callback reads
    /// application-owned geometry; it must not mutate the UI or request a frame.
    ///
    /// Rectangles use logical units relative to this element's border box, like
    /// [`Self::ime_cursor_area`]. `None` uses the content box. Values must be finite
    /// with non-negative size. The last area setter wins. Hosts may query before
    /// custom preparation too, so retain the latest available rectangle.
    pub fn ime_cursor_area_with(
        mut self,
        provider: impl Fn() -> Option<crate::Bounds> + 'static,
    ) -> Self {
        let client = self.text_client();
        client.ime_area = None;
        client.ime_area_provider = Some(std::rc::Rc::new(provider));
        self
    }
    /// Fades this element and its descendants together, from 0 (invisible) to 1 (opaque).
    ///
    /// The value must be finite and in `0..=1`. Layout, hit testing and accessibility do not
    /// change, so use `inert` or [`PointerEvents`] to stop input. A value between 0 and 1
    /// draws the subtree into an offscreen layer; 0 skips painting. The native application
    /// handles these layers. A custom host calls `UiPainter::compose` instead of
    /// `UiPainter::paint`.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.0.opacity = opacity;
        self
    }
    /// How this element's paint moves to a new appearance.
    ///
    /// Hover, press, focus, disabled, theme and explicit paint changes interpolate colors,
    /// radii, focus width and shadow. Layout and text never animate. Buttons, text inputs and
    /// elements with state styles default to [`crate::Transition::Theme`]. Other elements
    /// animate only theme changes unless this is set. On a popover or modal it also selects
    /// the enter and exit motion.
    ///
    /// It needs a host that drives `Runtime::begin_frame`, as the native application does. See
    /// [Implicit state transitions](https://github.com/hxyulin/rxui/blob/main/docs/animation.md#implicit-state-transitions).
    pub fn transition(mut self, transition: crate::Transition) -> Self {
        self.0
            .states
            .get_or_insert_with(Default::default)
            .transition = Some(transition);
        self
    }
    /// Snaps paint changes immediately, as `.transition(Transition::None)`. Use it
    /// when the view animates this element's paint itself.
    pub fn no_transition(self) -> Self {
        self.transition(crate::Transition::None)
    }
    /// Paint this complete subtree after lower-z siblings. Equal values preserve description order.
    /// Every parent scopes its children's order; z does not affect layout, Tab or semantics.
    pub fn z_index(mut self, value: i32) -> Self {
        self.0.z_index = value;
        self
    }
    /// Pointer participation, independently of keyboard/assistive focus or painting.
    pub fn pointer_events(mut self, value: PointerEvents) -> Self {
        self.0.pointer_events = value;
        self
    }
    /// Disables pointer, keyboard and assistive interaction for this subtree and excludes
    /// it from semantics, while preserving layout, painting, state and retained identity.
    /// Use on background content while an overlay owns interaction. Focus/capture is cleared;
    /// restoring the subtree does not automatically restore focus.
    pub fn inert(mut self, inert: bool) -> Self {
        self.0.inert = inert;
        self
    }
    /// Fixed dimensions in logical units.
    pub fn size(self, width: f32, height: f32) -> Self {
        self.width(width).height(height)
    }
    /// Width as a fraction of the containing block (1.0 is 100%).
    pub fn width_percent(mut self, fraction: f32) -> Self {
        self.0.layout_overrides |= 2;
        self.0.style.size.width = percent(fraction);
        self
    }
    /// Height as a fraction of the containing block (1.0 is 100%).
    pub fn height_percent(mut self, fraction: f32) -> Self {
        self.0.layout_overrides |= 4;
        self.0.style.size.height = percent(fraction);
        self
    }
    /// Width from the content and the parent's alignment, which undoes an earlier
    /// width. On a control it also replaces the theme's default width.
    pub fn width_auto(mut self) -> Self {
        self.0.layout_overrides |= 2;
        self.0.style.size.width = auto();
        self
    }
    /// Height from the content and the parent's alignment, which undoes an earlier
    /// height. On a control it also replaces the theme's default height.
    pub fn height_auto(mut self) -> Self {
        self.0.layout_overrides |= 4;
        self.0.style.size.height = auto();
        self
    }
    /// Minimum width in logical units; zero permits flex shrinking below intrinsic content.
    pub fn min_width(mut self, value: f32) -> Self {
        self.0.style.min_size.width = length(value);
        self
    }
    /// Minimum height in logical units.
    pub fn min_height(mut self, value: f32) -> Self {
        self.0.style.min_size.height = length(value);
        self
    }
    /// Maximum width in logical units.
    pub fn max_width(mut self, value: f32) -> Self {
        self.0.style.max_size.width = length(value);
        self
    }
    /// Maximum height in logical units.
    pub fn max_height(mut self, value: f32) -> Self {
        self.0.style.max_size.height = length(value);
        self
    }
    /// Maximum width as a fraction of the containing block (1.0 is 100%).
    pub fn max_width_percent(mut self, fraction: f32) -> Self {
        self.0.style.max_size.width = percent(fraction);
        self
    }
    /// Maximum height as a fraction of the containing block (1.0 is 100%). It has no
    /// effect while the height of the containing block follows its content.
    pub fn max_height_percent(mut self, fraction: f32) -> Self {
        self.0.style.max_size.height = percent(fraction);
        self
    }
    /// Share of positive free space along a flex parent's main axis. Default is zero.
    pub fn flex_grow(mut self, value: f32) -> Self {
        self.0.style.flex_grow = value;
        self
    }
    /// Shrink factor along a flex parent's main axis. RXUI defaults to zero, and to
    /// one for a scroll container along its scrolling axis without a fixed size.
    pub fn flex_shrink(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 16;
        self.0.style.flex_shrink = value;
        self
    }
    /// Initial main-axis size for flex distribution, in logical units.
    pub fn flex_basis(mut self, value: f32) -> Self {
        self.0.style.flex_basis = length(value);
        self
    }
    /// Override the parent's cross-axis alignment (vertical in a stack).
    pub fn align_self(mut self, value: AlignSelf) -> Self {
        self.0.style.align_self = Some(value);
        self
    }
    /// Horizontal child alignment for a stack/grid container.
    pub fn justify_items(mut self, value: AlignItems) -> Self {
        self.0.style.justify_items = value;
        self
    }
    /// Horizontal alignment of this element in a stack/grid parent.
    pub fn justify_self(mut self, value: AlignSelf) -> Self {
        self.0.style.justify_self = Some(value);
        self
    }
    /// Horizontal padding; vertical padding remains unchanged.
    pub fn padding_x(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding.left = length(value);
        self.0.style.padding.right = length(value);
        self
    }
    /// Left padding; all other sides remain unchanged.
    pub fn padding_left(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding.left = length(value);
        self
    }
    /// Right padding; all other sides remain unchanged.
    pub fn padding_right(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding.right = length(value);
        self
    }
    /// Top padding; all other sides remain unchanged.
    pub fn padding_top(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding.top = length(value);
        self
    }
    /// Bottom padding; all other sides remain unchanged.
    pub fn padding_bottom(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding.bottom = length(value);
        self
    }
    /// Vertical padding; horizontal padding remains unchanged.
    pub fn padding_y(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding.top = length(value);
        self.0.style.padding.bottom = length(value);
        self
    }
    /// Uniform external spacing. Negative margins are supported.
    pub fn margin(mut self, value: f32) -> Self {
        self.0.style.margin = taffy::geometry::Rect {
            left: length(value),
            right: length(value),
            top: length(value),
            bottom: length(value),
        };
        self
    }
    /// Horizontal external spacing.
    pub fn margin_x(mut self, value: f32) -> Self {
        self.0.style.margin.left = length(value);
        self.0.style.margin.right = length(value);
        self
    }
    /// Vertical external spacing.
    pub fn margin_y(mut self, value: f32) -> Self {
        self.0.style.margin.top = length(value);
        self.0.style.margin.bottom = length(value);
        self
    }
    /// Left external spacing; all other sides remain unchanged.
    pub fn margin_left(mut self, value: f32) -> Self {
        self.0.style.margin.left = length(value);
        self
    }
    /// Right external spacing; all other sides remain unchanged.
    pub fn margin_right(mut self, value: f32) -> Self {
        self.0.style.margin.right = length(value);
        self
    }
    /// Top external spacing; all other sides remain unchanged.
    pub fn margin_top(mut self, value: f32) -> Self {
        self.0.style.margin.top = length(value);
        self
    }
    /// Bottom external spacing; all other sides remain unchanged.
    pub fn margin_bottom(mut self, value: f32) -> Self {
        self.0.style.margin.bottom = length(value);
        self
    }
    /// Left margin that takes the free space on its axis. It pushes this
    /// element to the right end of a row.
    pub fn margin_left_auto(mut self) -> Self {
        self.0.style.margin.left = auto();
        self
    }
    /// Right margin that takes the free space on its axis. It pushes the
    /// siblings after this element to the right end of a row.
    pub fn margin_right_auto(mut self) -> Self {
        self.0.style.margin.right = auto();
        self
    }
    /// Top margin that takes the free space on its axis. It pushes this
    /// element to the bottom of a column.
    pub fn margin_top_auto(mut self) -> Self {
        self.0.style.margin.top = auto();
        self
    }
    /// Bottom margin that takes the free space on its axis. It pushes the
    /// siblings after this element to the bottom of a column.
    pub fn margin_bottom_auto(mut self) -> Self {
        self.0.style.margin.bottom = auto();
        self
    }
    /// Left and right margins that share the free space, which centers this element
    /// horizontally. In a column the element keeps its own width instead of stretching.
    pub fn margin_x_auto(self) -> Self {
        self.margin_left_auto().margin_right_auto()
    }
    /// Top and bottom margins that share the free space, which centers this element
    /// vertically. In a row the element keeps its own height instead of stretching.
    pub fn margin_y_auto(self) -> Self {
        self.margin_top_auto().margin_bottom_auto()
    }
    /// Removes this element from flow. Insets anchor it in its parent's containing block.
    pub fn absolute(mut self) -> Self {
        self.0.style.position = Position::Absolute;
        self
    }
    /// Restores flow participation. Insets offset its placement while retaining its flow slot.
    pub fn relative(mut self) -> Self {
        self.0.style.position = Position::Relative;
        self
    }
    /// Left inset/relative offset in logical units.
    pub fn left(mut self, value: f32) -> Self {
        self.0.style.inset.left = length(value);
        self
    }
    /// Right inset/relative offset in logical units.
    pub fn right(mut self, value: f32) -> Self {
        self.0.style.inset.right = length(value);
        self
    }
    /// Top inset/relative offset in logical units.
    pub fn top(mut self, value: f32) -> Self {
        self.0.style.inset.top = length(value);
        self
    }
    /// Bottom inset/relative offset in logical units.
    pub fn bottom(mut self, value: f32) -> Self {
        self.0.style.inset.bottom = length(value);
        self
    }
    /// Anchors all four edges equally. Auto-sized absolute children stretch between opposite edges.
    pub fn inset(self, value: f32) -> Self {
        self.left(value).right(value).top(value).bottom(value)
    }
    /// Uniform padding in logical units.
    pub fn padding(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 1;
        self.0.style.padding = taffy::geometry::Rect {
            left: length(value),
            right: length(value),
            top: length(value),
            bottom: length(value),
        };
        self
    }
    /// Gap between children in logical units.
    pub fn gap(mut self, value: f32) -> Self {
        self.0.style.gap = Size {
            width: length(value),
            height: length(value),
        };
        self
    }
    /// Vertical gap: between the children of a column, or the lines of a wrapped row.
    pub fn row_gap(mut self, value: f32) -> Self {
        self.0.style.gap.height = length(value);
        self
    }
    /// Horizontal gap: between the children of a row, or the lines of a wrapped column.
    pub fn column_gap(mut self, value: f32) -> Self {
        self.0.style.gap.width = length(value);
        self
    }
    /// Continues a row or column on another line where its children do not fit. A row
    /// needs a bounded width and a column a bounded height. [`Self::gap`] applies between
    /// children and lines; [`Self::row_gap`] and [`Self::column_gap`] set them separately.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let tags = row().fill_width().wrap().column_gap(6.).row_gap(4.)
    ///     .children(["parser", "layout", "text"].map(label));
    /// ```
    pub fn wrap(mut self) -> Self {
        self.0.style.flex_wrap = FlexWrap::Wrap;
        self
    }
    /// Fixed width in logical units.
    pub fn width(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 2;
        self.0.style.size.width = length(value);
        self
    }
    /// Fixed height in logical units.
    pub fn height(mut self, value: f32) -> Self {
        self.0.layout_overrides |= 4;
        self.0.style.size.height = length(value);
        self
    }
    /// Fills the parent's content width.
    pub fn fill_width(mut self) -> Self {
        self.0.layout_overrides |= 2;
        self.0.style.size.width = percent(1.);
        self
    }
    /// Fills the parent's content height.
    pub fn fill_height(mut self) -> Self {
        self.0.layout_overrides |= 4;
        self.0.style.size.height = percent(1.);
        self
    }
    /// Cross-axis child alignment.
    pub fn align_items(mut self, value: AlignItems) -> Self {
        self.0.style.align_items = value;
        self
    }
    /// Main-axis child distribution.
    pub fn justify_content(mut self, value: JustifyContent) -> Self {
        self.0.style.justify_content = value;
        self
    }
    /// Local background fill, literal linear RGBA or a semantic theme token.
    pub fn background(mut self, value: impl Into<StyleColor>) -> Self {
        self.0.paint = self.0.paint.background(value);
        self.0.background_gradient = None;
        self
    }
    /// Fills this element's rounded background with an element-relative linear gradient.
    ///
    /// The gradient replaces the solid fill, including interaction-state fills.
    /// A later [`Self::background`] or [`Self::no_background`] removes the gradient.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let panel = column().radius(8.).background_gradient(LinearGradient::new(
    ///     [0., 0.], [1., 0.],
    ///     [(0., rgb8(30, 57, 81)), (1., rgba8(30, 57, 81, 0))],
    /// ));
    /// ```
    pub fn background_gradient(mut self, gradient: crate::LinearGradient) -> Self {
        self.0.background_gradient = Some(gradient);
        self
    }
    /// Inherited text color. Tokens resolve in each descendant's nearest theme.
    /// Changing color does not invalidate text measurement.
    pub fn color(mut self, value: impl Into<StyleColor>) -> Self {
        self.0.paint = self.0.paint.color(value);
        self
    }
    /// Paints an offset silhouette behind this label or rich text.
    /// The shadow is local to the element and shares its clips and opacity.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let ammo = label("24").color([1.; 4])
    ///     .text_shadow(TextShadow::new(rgba8(0, 0, 0, 224)).offset(1., 2.));
    /// ```
    pub fn text_shadow(mut self, shadow: crate::TextShadow) -> Self {
        self.0.text_shadow = Some(shadow);
        self
    }
    /// Inherited text size in logical units. Changing effective size invalidates measurement.
    pub fn font_size(mut self, value: f32) -> Self {
        self.0.font_size = Some(value);
        self
    }
    /// Inherited size and weight of a step on the theme's type scale, resolved in
    /// this element's theme and again on theme switches. An explicit
    /// [`Self::font_size`] or [`Self::font_weight`] on the same element wins.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let header = column()
    ///     .child(label("Settings").text_role(TextRole::Title))
    ///     .child(label("Changes apply immediately").text_role(TextRole::Caption));
    /// ```
    pub fn text_role(mut self, role: crate::TextRole) -> Self {
        self.text_overrides().role = Some(role);
        self
    }
    /// Inherited preferred font family. Load named families through the painter's fonts.
    pub fn font_family(mut self, family: impl Into<crate::FontFamily>) -> Self {
        self.text_overrides().family = Some(family.into());
        self
    }
    /// Inherited font weight in `1..=1000`.
    pub fn font_weight(mut self, weight: crate::FontWeight) -> Self {
        self.text_overrides().weight = Some(weight);
        self
    }
    /// Inherited font slope.
    pub fn font_style(mut self, style: crate::FontStyle) -> Self {
        self.text_overrides().style = Some(style);
        self
    }
    /// Inherited line height as a multiple of the font size. The theme default is 1.4.
    pub fn line_height(mut self, multiple: f32) -> Self {
        self.text_overrides().line_height = Some(multiple);
        self
    }
    /// Inherited line alignment within a text leaf's content width. Text only moves
    /// when the leaf is wider than its text, for example with `fill_width`.
    pub fn text_align(mut self, align: crate::TextAlign) -> Self {
        self.text_overrides().align = Some(align);
        self
    }
    /// Inherited text overflow policy for labels and button captions: wrapping, a
    /// line limit, or one line with an ellipsis at its start, middle or end. Set
    /// `min_width(0.)` on flex items that must shrink below their intrinsic text
    /// width. Inputs and selectable labels keep their editing behavior.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let result = column()
    ///     .child(label("src/text/buffer.rs").text_overflow(TextOverflow::EllipsisMiddle))
    ///     .child(label("A longer description").text_overflow(TextOverflow::Lines(2)));
    /// ```
    pub fn text_overflow(mut self, overflow: crate::TextOverflow) -> Self {
        self.text_overrides().overflow = Some(overflow);
        self
    }
    /// Inherited value of an OpenType feature: 0 turns it off, 1 turns it on, and some
    /// features select an alternate by number. Descendants inherit each tag until they
    /// set it themselves. Features the font lacks have no effect.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let code = label("a != b").font_feature(*b"liga", 0).font_feature(*b"calt", 0);
    /// let elapsed = label("12:07").font_feature(*b"tnum", 1); // Digits of equal width.
    /// ```
    pub fn font_feature(mut self, tag: [u8; 4], value: u32) -> Self {
        crate::typography::set_feature(&mut self.text_overrides().features, tag, value);
        self
    }
    fn text_overrides(&mut self) -> &mut crate::typography::Overrides {
        self.0.text_style.get_or_insert_with(Default::default)
    }
    /// Overrides the theme for this complete placement subtree, including components.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.0.theme = Some(theme);
        self
    }
    /// Installs a paint patch. Fields provided by the patch overwrite earlier builders;
    /// omitted fields preserve them. Text color inherits; other paint properties stay local.
    pub fn paint_style(mut self, style: PaintStyle) -> Self {
        if style.background.is_some() {
            self.0.background_gradient = None;
        }
        self.0.paint.merge(style);
        self
    }
    /// Removes the default/local fill, including a control's theme fill.
    pub fn no_background(mut self) -> Self {
        self.0.paint = self.0.paint.no_background();
        self.0.background_gradient = None;
        self
    }
    /// Uniform border included in layout. Color is literal or theme-bound.
    pub fn border(mut self, width: f32, color: impl Into<StyleColor>) -> Self {
        self.0.layout_overrides |= 8;
        self.0.style.border = taffy::geometry::Rect {
            left: length(width),
            right: length(width),
            top: length(width),
            bottom: length(width),
        };
        self.0.paint = self.0.paint.border_color(color);
        self
    }
    /// Top border width, included in layout. Other sides keep their widths.
    /// Pair with [`Self::border_color`] or [`Self::border`] for a painted color.
    pub fn border_top(mut self, width: f32) -> Self {
        self.0.layout_overrides |= 8;
        self.0.style.border.top = length(width);
        self
    }
    /// Right border width, included in layout. Other sides keep their widths.
    pub fn border_right(mut self, width: f32) -> Self {
        self.0.layout_overrides |= 8;
        self.0.style.border.right = length(width);
        self
    }
    /// Bottom border width, included in layout. Other sides keep their widths.
    pub fn border_bottom(mut self, width: f32) -> Self {
        self.0.layout_overrides |= 8;
        self.0.style.border.bottom = length(width);
        self
    }
    /// Left border width, included in layout. Other sides keep their widths.
    pub fn border_left(mut self, width: f32) -> Self {
        self.0.layout_overrides |= 8;
        self.0.style.border.left = length(width);
        self
    }
    /// Border color for every side, literal or theme-bound; widths are unchanged.
    pub fn border_color(mut self, color: impl Into<StyleColor>) -> Self {
        self.0.paint = self.0.paint.border_color(color);
        self
    }
    /// Colors of the top, right, bottom and left border sides, literal or theme-bound.
    pub fn border_colors(
        mut self,
        top: impl Into<StyleColor>,
        right: impl Into<StyleColor>,
        bottom: impl Into<StyleColor>,
        left: impl Into<StyleColor>,
    ) -> Self {
        self.0.paint = self.0.paint.border_colors(top, right, bottom, left);
        self
    }
    /// Uniform painted corner radius. Rounds descendant painting and hit testing
    /// on a clipping element.
    pub fn radius(mut self, radius: f32) -> Self {
        self.0.paint = self.0.paint.radius(radius);
        self
    }
    /// Per-corner painted radii, clockwise from the top-left.
    pub fn corner_radii(
        mut self,
        top_left: f32,
        top_right: f32,
        bottom_right: f32,
        bottom_left: f32,
    ) -> Self {
        self.0.paint = self
            .0
            .paint
            .corner_radii(top_left, top_right, bottom_right, bottom_left);
        self
    }
    /// Blurred box shadow behind the background, following the corner radii. Accepts
    /// a literal [`crate::BoxShadow`] or a theme [`crate::Elevation`].
    pub fn shadow(mut self, shadow: impl Into<crate::StyleShadow>) -> Self {
        self.0.paint = self.0.paint.shadow(shadow);
        self
    }
    /// The nearest theme's shadow for `level`, re-resolved on theme switches. Flat
    /// levels, such as every level of the high-contrast preset, paint no shadow.
    pub fn elevation(mut self, level: crate::Elevation) -> Self {
        self.0.paint = self.0.paint.elevation(level);
        self
    }
    /// Paint-only hovered-control patch, applied after ordinary explicit overrides.
    pub fn hover_style(mut self, style: PaintStyle) -> Self {
        self.0
            .states
            .get_or_insert_with(Default::default)
            .hover
            .merge(style);
        self
    }
    /// Paint-only pressed-control patch. Pressed takes precedence over hover.
    pub fn pressed_style(mut self, style: PaintStyle) -> Self {
        self.0
            .states
            .get_or_insert_with(Default::default)
            .pressed
            .merge(style);
        self
    }
    /// Paint-only disabled-control patch. Disabled takes precedence over pointer states.
    pub fn disabled_style(mut self, style: PaintStyle) -> Self {
        self.0
            .states
            .get_or_insert_with(Default::default)
            .disabled
            .merge(style);
        self
    }
    /// Clips descendant painting and hit testing to this element's content box.
    /// With corner radii, descendant painting and hit testing are also rounded.
    pub fn clip(mut self) -> Self {
        self.0.clip = true;
        self.0.style.overflow = taffy::geometry::Point {
            x: taffy::Overflow::Hidden,
            y: taffy::Overflow::Hidden,
        };
        self
    }
    /// Publishes this scroll viewport through a placement-scoped reference.
    /// Use one binding per handle per UI; distinct windows may share the handle.
    pub fn scroll_handle(mut self, handle: crate::ScrollHandle) -> Self {
        self.0.scroll_handle = Some(handle);
        self
    }
    /// How this scroll container moves for discrete wheel steps and programmatic
    /// commands; [`crate::ScrollBehavior::platform`] by default.
    pub fn scroll_behavior(mut self, behavior: crate::ScrollBehavior) -> Self {
        self.0.scroll_behavior = behavior;
        self
    }
    /// Retained vertical scrolling. Content scrolls under the padding, which stays
    /// reachable at both ends. In a column the container shrinks to the space its
    /// siblings leave, unless it has a fixed height or an explicit
    /// [`Self::flex_shrink`]. Elsewhere, give it a bounded height.
    pub fn scroll_y(self) -> Self {
        self.scrolling(ScrollAxes::Vertical)
    }
    /// Retained horizontal scrolling. In a row the container shrinks to the space its
    /// siblings leave, as [`Self::scroll_y`] does in a column. Elsewhere, give it a
    /// bounded width.
    pub fn scroll_x(self) -> Self {
        self.scrolling(ScrollAxes::Horizontal)
    }
    /// Retained scrolling on both axes, within a bounded container.
    pub fn scroll(self) -> Self {
        self.scrolling(ScrollAxes::Both)
    }
    fn scrolling(mut self, axes: ScrollAxes) -> Self {
        self.0.clip = true;
        self.0.scroll = Some(axes);
        let [x, y] = axes.allowed();
        self.0.style.overflow = taffy::geometry::Point {
            x: if x {
                taffy::Overflow::Scroll
            } else {
                taffy::Overflow::Hidden
            },
            y: if y {
                taffy::Overflow::Scroll
            } else {
                taffy::Overflow::Hidden
            },
        };
        self
    }
    /// Full Taffy flex style customization, before validation and reconciliation.
    /// Changed box fields become explicit theme overrides. To freeze a field equal
    /// to its existing default, use its dedicated builder (padding/width/height/border).
    /// Use clip/scroll builders for retained clipping/interaction. Taffy overflow
    /// settings alone do not enable those behaviors or text alignment.
    pub fn layout(mut self, f: impl FnOnce(&mut Style)) -> Self {
        let before = self.0.style.clone();
        f(&mut self.0.style);
        if before.padding != self.0.style.padding {
            self.0.layout_overrides |= 1;
        }
        if before.size.width != self.0.style.size.width {
            self.0.layout_overrides |= 2;
        }
        if before.size.height != self.0.style.size.height {
            self.0.layout_overrides |= 4;
        }
        if before.border != self.0.style.border {
            self.0.layout_overrides |= 8;
        }
        if before.flex_shrink != self.0.style.flex_shrink {
            self.0.layout_overrides |= 16;
        }
        self
    }
    /// Chooses default button paint, independent of dimensions or interaction.
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        assert!(
            matches!(self.0.kind, ElementKind::Button { .. }),
            "variant requires a button"
        );
        self.0.button_variant = variant;
        self
    }
    /// Paints a floating surface at `level`: the theme's raised fill, a 1-unit
    /// [`crate::ThemeColor::RaisedBorder`] border, the large corner radius and the level's shadow, all
    /// resolved in the nearest theme and again on theme switches. Explicit paint
    /// builders override each part. Popovers, menus and dialogs use it.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let card = column().padding(12.).raised(Elevation::Popover).child(label("Details"));
    /// ```
    pub fn raised(mut self, level: crate::Elevation) -> Self {
        if self.0.layout_overrides & 8 == 0 {
            self = self.layout(|s| {
                s.border = taffy::geometry::Rect {
                    left: length(1.),
                    right: length(1.),
                    top: length(1.),
                    bottom: length(1.),
                }
            });
        }
        self.0.surface = Surface::Raised(level);
        self
    }
    /// Paints this element as a row of a list, tree or menu.
    ///
    /// The row has no box at rest. It uses [`crate::ThemeColor::RowHover`] while hovered,
    /// pressed or showing keyboard focus. When `selected`, it uses
    /// [`crate::ThemeColor::RowSelected`] while focus is within the row's list and
    /// [`crate::ThemeColor::RowSelectedInactive`] otherwise. The list is the nearest focusable
    /// ancestor, or else the nearest scrolling one.
    ///
    /// Text keeps its color and the focus ring is drawn inside the row. A button row drops its
    /// variant's fill and border; a [`ButtonVariant::Danger`] row keeps its danger text. Hover
    /// needs a pointer target, such as a button or an element with a pointer listener.
    ///
    /// Without an explicit height or minimum height, the row is at least
    /// [`crate::ThemeMetrics::row_height`] tall; without explicit padding it has
    /// `row_padding_x` on each side and none vertically.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// struct Files { names: Vec<String>, selected: usize }
    /// impl View for Files {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         let mut list = column();
    ///         for (index, name) in self.names.iter().enumerate() {
    ///             list = list.child(button(name.clone()).key(index)
    ///                 .list_row(index == self.selected)
    ///                 .on_click(cx.listener(move |this, _, _| this.selected = index)));
    ///         }
    ///         list
    ///     }
    /// }
    /// ```
    pub fn list_row(mut self, selected: bool) -> Self {
        self.0.surface = Surface::Row { selected };
        self
    }
    /// Image aspect mapping into its content box.
    pub fn fit(mut self, fit: crate::ImageFit) -> Self {
        self.image_properties().fit = fit;
        self
    }
    /// Image alignment (0 start, 0.5 center, 1 end) for contain space or cover crop.
    pub fn image_align(mut self, x: f32, y: f32) -> Self {
        self.image_properties().align = [x, y];
        self
    }
    /// Normalized source crop `[u, v, width, height]`, contained in 0..1.
    pub fn source_region(mut self, uv: [f32; 4]) -> Self {
        self.image_properties().uv = uv;
        self
    }
    /// Image tint, literal or theme-bound; independent of inherited text color.
    pub fn tint(mut self, color: impl Into<StyleColor>) -> Self {
        self.image_properties().tint = color.into();
        self
    }
    /// Image sampling; bindings are cached by source and sampling options.
    pub fn filter(mut self, filter: crate::ImageFilter) -> Self {
        self.image_properties().filter = filter;
        self
    }
    /// Explicit source alpha encoding for application textures/custom shaders.
    pub fn image_alpha(mut self, alpha: crate::ImageAlpha) -> Self {
        self.image_properties().alpha = alpha;
        self
    }
    fn image_properties(&mut self) -> &mut crate::image::Properties {
        if let ElementKind::Image(props) = &mut self.0.kind {
            props
        } else {
            panic!("image property requires an image element")
        }
    }
    /// Runs when a button is activated.
    ///
    /// A primary click, Enter, Space and assistive technology activate it.
    ///
    /// # Panics
    ///
    /// If the element is not a button. For other elements use [`Self::on_pointer_up`] or wrap
    /// the content in [`button`].
    pub fn on_click(mut self, listener: Listener<ClickEvent>) -> Self {
        if let ElementKind::Button {
            listener: target, ..
        } = &mut self.0.kind
        {
            Listener::append(target, listener);
        } else {
            panic!("on_click requires a button element");
        }
        self
    }
    /// Disables a button or text input and removes it from Tab traversal.
    ///
    /// # Panics
    ///
    /// If the element is neither a button nor a text input.
    pub fn disabled(mut self, disabled: bool) -> Self {
        if let ElementKind::Button {
            disabled: target, ..
        }
        | ElementKind::TextInput {
            disabled: target, ..
        } = &mut self.0.kind
        {
            *target = disabled;
        } else {
            panic!("disabled requires a button or text input");
        }
        self
    }
    /// Runs when the user proposes a new text value.
    ///
    /// Store [`TextChangeEvent::value`] and pass it to the input again to accept the edit.
    /// Without a listener the text can be selected but not edited.
    ///
    /// # Panics
    ///
    /// If the element is not a text input or text area.
    pub fn on_change(mut self, listener: Listener<TextChangeEvent>) -> Self {
        if let ElementKind::TextInput { change, .. } = &mut self.0.kind {
            Listener::append(change, listener);
        } else {
            panic!("on_change requires a text input");
        }
        self
    }
    /// Runs when the user submits the text.
    ///
    /// Enter submits a single-line input. A text area submits with its
    /// [`crate::SubmitShortcut`]. Enter during IME composition does not submit.
    ///
    /// # Panics
    ///
    /// If the element is not a text input or text area.
    pub fn on_submit(mut self, listener: Listener<TextSubmitEvent>) -> Self {
        Listener::append(&mut self.input_options("on_submit").on_submit, listener);
        self
    }
    /// Prevents edits and IME input, and keeps selection and copy available.
    ///
    /// # Panics
    ///
    /// If the element is not a text input or text area.
    pub fn read_only(mut self, value: bool) -> Self {
        if let ElementKind::TextInput { read_only, .. } = &mut self.0.kind {
            *read_only = value;
        } else {
            panic!("read_only requires a text input");
        }
        self
    }
    fn input_options(&mut self, method: &str) -> &mut crate::editing::InputOptions {
        if let ElementKind::TextInput { options, .. } = &mut self.0.kind {
            options.get_or_insert_with(Default::default)
        } else {
            panic!("{method} requires a text input")
        }
    }
    /// Hint shown in the theme's muted text color while the value is empty and no
    /// IME composition is active. Assistive technology receives it as the
    /// placeholder, separately from the accessible name and the empty value.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        let text = text.into();
        self.input_options("placeholder").placeholder = (!text.is_empty()).then_some(text);
        self
    }
    /// Masks the value with one bullet per grapheme. Copy and cut are unavailable,
    /// word movement/deletion and double-click act on the whole value, platform IME
    /// composition is disabled, and assistive technology sees a password field whose
    /// value is the mask. The value itself is still the application's plain text.
    /// Text areas cannot be masked.
    pub fn password(mut self, value: bool) -> Self {
        let options = self.input_options("password");
        assert!(
            !options.multiline,
            "password masking requires a single-line input"
        );
        options.password = value;
        self
    }
    /// Which Enter chord submits a text area; see [`crate::SubmitShortcut`].
    /// Single-line inputs always submit on Enter.
    pub fn submit_shortcut(mut self, shortcut: crate::SubmitShortcut) -> Self {
        self.input_options("submit_shortcut").shortcut = shortcut;
        self
    }
    /// Lets the user select and copy a label's text.
    ///
    /// Dragging, double and triple clicks and Select All select text, and the standard Copy
    /// command copies it. The label then shows the text cursor, but no caret.
    ///
    /// The label takes focus from the pointer but stays out of Tab traversal, unless
    /// `.tab_stop(true)` follows this call. The selection collapses when focus moves
    /// elsewhere. [Links](crate::link) in rich text stay in Tab traversal and show the pointer
    /// cursor.
    pub fn selectable(mut self, value: bool) -> Self {
        assert!(
            matches!(
                self.0.kind,
                ElementKind::Label(_) | ElementKind::RichText(_)
            ),
            "selectable requires a label"
        );
        let links = matches!(&self.0.kind, ElementKind::RichText(rich) if rich.has_links());
        let input = self.0.input.get_or_insert_with(Default::default);
        input.selectable = value;
        // Links make the element focusable on their own.
        input.focusable = (value || !links).then_some(value);
        input.cursor = value.then_some(crate::Cursor::Text);
        if value && !links {
            self = self.tab_stop(false);
        }
        self
    }
    /// Accessible name, separate from displayed text/value. Buttons default to
    /// their caption; text inputs should supply a meaningful name explicitly.
    /// A name makes a decorative [`crate::icon`] visible to assistive technology.
    pub fn accessibility_label(mut self, label: impl Into<Arc<str>>) -> Self {
        let icon = self.is_icon();
        let semantics = self.0.semantics.get_or_insert_with(Default::default);
        semantics.label = Some(label.into());
        semantics.hidden &= !icon;
        self
    }
    /// Binds a reference for accessible labels or composite highlights. Bind a
    /// handle to at most one element in each UI placement.
    pub fn accessibility_handle(mut self, handle: crate::AccessibilityHandle) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).handle = Some(handle);
        self
    }
    /// Names this control through another semantic element. Missing, hidden,
    /// removed or ambiguous targets omit the relationship.
    pub fn accessibility_labelled_by(mut self, label: crate::AccessibilityHandle) -> Self {
        let icon = self.is_icon();
        let semantics = self.0.semantics.get_or_insert_with(Default::default);
        semantics.labelled_by = Some(label);
        semantics.hidden &= !icon;
        self
    }
    /// Exposes a composite control's highlighted option while focus stays on the
    /// control. Disabled targets are omitted. A changed target is revealed through
    /// scroll ancestors after layout; unchanged highlights preserve manual scrolling.
    pub fn accessibility_active_descendant(mut self, target: crate::AccessibilityHandle) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .active_descendant = Some(target);
        self
    }
    /// Associates this control with content it operates, such as a combo box's
    /// popup list. Missing, hidden or ambiguous targets omit the relationship.
    pub fn accessibility_controls(mut self, target: crate::AccessibilityHandle) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .controls = Some(target);
        self
    }
    /// Publishes disabled state for a custom semantic widget. This does not
    /// suppress ordinary input listeners; the widget must enforce its own policy.
    pub fn accessibility_disabled(mut self, disabled: bool) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .disabled = disabled;
        self
    }
    /// Announces changes to this region's text/value without moving focus. Mount
    /// the region before updating its content. Announcements are atomic (the full
    /// region) and depend on the native adapter and assistive technology.
    pub fn accessibility_live(mut self, priority: crate::LivePoliteness) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).live = Some(priority);
        self
    }
    /// Supplemental accessibility help, independent of the control's value.
    pub fn accessibility_description(mut self, description: impl Into<Arc<str>>) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .description = Some(description.into());
        self
    }
    /// Keyboard shortcut that performs this element's action, published to
    /// assistive technology separately from the name. A
    /// [`crate::MenuItem`] sets it from its command's first shortcut.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let save = Shortcut::primary("s");
    /// let item = button("Save").accessibility_shortcut(save.label());
    /// ```
    pub fn accessibility_shortcut(mut self, shortcut: impl Into<Arc<str>>) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .shortcut = Some(shortcut.into());
        self
    }
    /// Override inferred semantics, for example a heading, form or list container.
    /// This does not add focus or interaction to an otherwise passive element.
    pub fn accessibility_role(mut self, role: crate::SemanticRole) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).role = Some(role);
        self
    }
    /// Accessible value text, such as a combo box's current choice or a slider's
    /// formatted value. Labels and text inputs otherwise expose their text.
    pub fn accessibility_value(mut self, value: impl Into<Arc<str>>) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).value = Some(value.into());
        self
    }
    /// The text, caret and selection of an editor that paints itself, for assistive
    /// technology. The role defaults to [`crate::SemanticRole::MultilineTextInput`], and
    /// the text takes the place of [`Self::accessibility_value`].
    ///
    /// With [`Self::on_semantic_action`], assistive technology can also move the caret and
    /// replace the text: the listener receives `SemanticAction::SetLineSelection` and
    /// `SemanticAction::SetValue`. Labels, captions and text inputs publish their own text
    /// and ignore this.
    pub fn accessibility_text(mut self, text: Rc<dyn crate::AccessibleText>) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).text = Some(text);
        self
    }
    /// Check state for a check box, radio button or switch role.
    pub fn accessibility_checked(mut self, checked: impl Into<crate::Checked>) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .checked = Some(checked.into());
        self
    }
    /// Expanded state for a combo box, tree item or other disclosure. An element that
    /// can be activated also offers the matching `Expand` or `Collapse` action: a
    /// button's click listener must toggle the state, and an `on_semantic_action`
    /// listener receives the action itself.
    pub fn accessibility_expanded(mut self, expanded: bool) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .expanded = Some(expanded);
        self
    }
    /// Hierarchy level starting at 1, such as a tree item's depth or a heading level.
    pub fn accessibility_level(mut self, level: usize) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).level = Some(level);
        self
    }
    /// Zero-based position of an option, tree item or other item within its set,
    /// including unmounted items. Give the set's size with
    /// [`Self::accessibility_set_size`].
    pub fn accessibility_position_in_set(mut self, index: usize) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .position_in_set = Some(index);
        self
    }
    /// Number of items in a set, including unmounted ones. Set it on each item, or on
    /// a list container.
    pub fn accessibility_set_size(mut self, size: usize) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .set_size = Some(size);
        self
    }
    /// Whether a list box, tree or other collection accepts several selected items.
    pub fn accessibility_multiselectable(mut self, multiselectable: bool) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .multiselectable = multiselectable;
        self
    }
    /// Direction of a list box, slider or other composite control. Tab lists and
    /// [`Self::roving_focus`] groups publish their own.
    pub fn accessibility_orientation(mut self, axis: crate::Axis) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .orientation = Some(axis);
        self
    }
    /// Zero-based row index of a table row or cell, including virtualized rows.
    pub fn accessibility_row_index(mut self, index: usize) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .row_index = Some(index);
        self
    }
    /// Zero-based column index of a table cell, including virtualized columns.
    pub fn accessibility_column_index(mut self, index: usize) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .column_index = Some(index);
        self
    }
    /// Numeric value and range for a slider, progress indicator or similar role.
    /// Values must be finite with `min <= max` and a positive step.
    pub fn accessibility_numeric_value(mut self, value: crate::NumericValue) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .numeric = Some(value);
        self
    }
    /// Handles assistive activation and value changes for an element without built-in behavior.
    ///
    /// Use it for a custom check box or slider. The listener receives
    /// [`SemanticAction::Activate`](crate::SemanticAction::Activate) for an assistive click and
    /// [`SemanticAction::SetNumericValue`](crate::SemanticAction::SetNumericValue) for a new
    /// value, including increments by the numeric step. It replaces the built-in handling of
    /// those two actions on this element.
    ///
    /// Some elements receive more actions:
    ///
    /// - Mounted collection items receive `Select`.
    /// - Disclosures receive `Expand` and `Collapse` where their properties support them.
    /// - Elements with [`Self::accessibility_text`] receive `SetLineSelection` and `SetValue`.
    ///
    /// Pointer and keyboard input still use the ordinary listeners.
    pub fn on_semantic_action(mut self, listener: Listener<crate::SemanticAction>) -> Self {
        Listener::append(
            &mut self.0.semantics.get_or_insert_with(Default::default).action,
            listener,
        );
        self
    }
    /// Marks a control's value as invalid. Assistive technology reads the state,
    /// and a text input or button draws its border in [`crate::ThemeColor::Danger`]
    /// unless it is disabled. [`crate::field`] sets it while it shows an error.
    pub fn accessibility_invalid(mut self, invalid: bool) -> Self {
        self.0
            .semantics
            .get_or_insert_with(Default::default)
            .invalid = invalid;
        self
    }
    /// Excludes this complete subtree from semantics without changing its painting
    /// or ordinary input behavior. Assistive actions cannot target hidden descendants.
    pub fn accessibility_hidden(mut self, hidden: bool) -> Self {
        self.0.semantics.get_or_insert_with(Default::default).hidden = hidden;
        self
    }
    #[cfg(test)]
    pub(crate) fn validate(&self) -> Result<(), UiError> {
        self.0.validate()
    }
}
impl ElementData {
    /// Whether this scroll container shrinks in a flex parent with `direction`. A size
    /// that follows its content would leave it nothing to scroll.
    pub(crate) fn scroll_shrinks(&self, direction: FlexDirection) -> bool {
        let Some([x, y]) = self.scroll.map(ScrollAxes::allowed) else {
            return false;
        };
        let (scrolls, size) = match direction {
            FlexDirection::Row | FlexDirection::RowReverse => (x, self.style.size.width),
            FlexDirection::Column | FlexDirection::ColumnReverse => (y, self.style.size.height),
        };
        scrolls
            && self.layout_overrides & 16 == 0
            && size.into_raw().tag() != taffy::CompactLength::LENGTH_TAG
    }
    pub(crate) fn validate(&self) -> Result<(), UiError> {
        if let Some(input) = &self.input {
            if let Some(p) = &input.overlay
                && (!p.gap.is_finite()
                    || p.gap < 0.
                    || !p.margin.is_finite()
                    || p.margin < 0.
                    || p.anchor.as_ref().is_some_and(|a| !a.finite()))
            {
                return Err(UiError::InvalidOverlay);
            }
            for (i, action) in input.commands.iter().enumerate() {
                if input.commands[..i].iter().any(|a| a.kind == action.kind) {
                    return Err(UiError::AmbiguousCommand);
                }
            }
        }
        if self
            .input
            .as_ref()
            .and_then(|p| p.dock.as_ref())
            .is_some_and(|p| !p.valid())
        {
            return Err(UiError::InvalidDockConfiguration);
        }
        let finite = |v: CompactLength| v.is_auto() || v.value().is_finite();
        let nonnegative = |v: CompactLength| finite(v) && (v.is_auto() || v.value() >= 0.);
        let s = &self.style;
        let edges = |r: &taffy::Rect<LengthPercentage>| {
            nonnegative(r.left.into_raw())
                && nonnegative(r.right.into_raw())
                && nonnegative(r.top.into_raw())
                && nonnegative(r.bottom.into_raw())
        };
        let offsets = |r: &taffy::Rect<LengthPercentageAuto>| {
            finite(r.left.into_raw())
                && finite(r.right.into_raw())
                && finite(r.top.into_raw())
                && finite(r.bottom.into_raw())
        };
        if matches!(&self.kind, ElementKind::Splitter(p) if !p.valid())
            || matches!(&self.kind, ElementKind::Scrollbar(p) if !p.min_thumb.is_finite() || p.min_thumb <= 0.)
        {
            return Err(UiError::InvalidRangeControl);
        }
        if self.scroll_handle.is_some() && self.scroll.is_none() {
            return Err(UiError::InvalidScrollHandle);
        }
        if !self.opacity.is_finite() || !(0. ..=1.).contains(&self.opacity) {
            return Err(UiError::InvalidOpacity);
        }
        if let Some(n) = self.semantics.as_ref().and_then(|p| p.numeric)
            && (![n.value, n.min, n.max].iter().all(|v| v.is_finite())
                || n.min > n.max
                || n.step.is_some_and(|s| !s.is_finite() || s <= 0.))
        {
            return Err(UiError::InvalidStyle);
        }
        if self.font_size.is_some_and(|v| !v.is_finite() || v <= 0.)
            || self.text_style.as_ref().is_some_and(|t| !t.valid())
            || self.text_shadow.is_some_and(|shadow| !shadow.valid())
            || self
                .background_gradient
                .as_ref()
                .is_some_and(|gradient| !gradient.valid())
            || !nonnegative(s.size.width.into_raw())
            || !nonnegative(s.size.height.into_raw())
            || !nonnegative(s.min_size.width.into_raw())
            || !nonnegative(s.min_size.height.into_raw())
            || !nonnegative(s.max_size.width.into_raw())
            || !nonnegative(s.max_size.height.into_raw())
            || !nonnegative(s.flex_basis.into_raw())
            || [s.flex_grow, s.flex_shrink, s.scrollbar_width]
                .iter()
                .any(|v| !v.is_finite() || *v < 0.)
            || s.aspect_ratio.is_some_and(|v| !v.is_finite() || v <= 0.)
            || !edges(&s.padding)
            || !edges(&s.border)
            || !offsets(&s.margin)
            || !offsets(&s.inset)
            || !nonnegative(s.gap.width.into_raw())
            || !nonnegative(s.gap.height.into_raw())
        {
            return Err(UiError::InvalidStyle);
        }
        let valid_track = |track: &taffy::style::TrackSizingFunction| {
            let valid = |v: CompactLength| v.is_intrinsic() || nonnegative(v);
            valid(track.min.into_raw()) && valid(track.max.into_raw())
        };
        let valid_template = |track: &taffy::style::GridTemplateComponent<String>| match track {
            taffy::style::GridTemplateComponent::Single(track) => valid_track(track),
            taffy::style::GridTemplateComponent::Repeat(repeat) => {
                !repeat.tracks.is_empty() && repeat.tracks.iter().all(valid_track)
            }
        };
        if !s
            .grid_template_rows
            .iter()
            .chain(&s.grid_template_columns)
            .all(valid_template)
            || !s
                .grid_auto_rows
                .iter()
                .chain(&s.grid_auto_columns)
                .all(valid_track)
        {
            return Err(UiError::InvalidStyle);
        }
        if let ElementKind::Image(props) = &self.kind {
            props.validate()?;
        }
        if let Some(tabs) = self.input.as_ref().and_then(|p| p.tabs.as_ref()) {
            tabs.validate()?;
        }
        self.paint.validate()?;
        if let Some(states) = &self.states {
            states.hover.validate()?;
            states.pressed.validate()?;
            states.disabled.validate()?;
        }
        if let Some(theme) = &self.theme {
            theme.validate()?;
        }
        if let ElementKind::TextInput { value, options, .. } = &self.kind
            && crate::editing::has_control(value, options.as_ref().is_some_and(|o| o.multiline))
        {
            return Err(UiError::InvalidTextValue);
        }
        if let ElementKind::RichText(rich) = &self.kind
            && !rich.spans.iter().all(|(_, style)| style.valid())
        {
            return Err(UiError::InvalidStyle);
        }
        if !self.children.is_empty()
            && matches!(
                self.kind,
                ElementKind::Label(_)
                    | ElementKind::RichText(_)
                    | ElementKind::Scrollbar(_)
                    | ElementKind::Splitter(_)
                    | ElementKind::Button { text: Some(_), .. }
                    | ElementKind::Image(_)
                    | ElementKind::TextInput { .. }
                    | ElementKind::Component(_)
                    | ElementKind::Custom(_)
            )
        {
            return Err(UiError::LeafChildren);
        }
        if self.scroll.is_some()
            && !matches!(
                self.kind,
                ElementKind::Row | ElementKind::Column | ElementKind::Stack
            )
        {
            return Err(UiError::InvalidStyle);
        }
        if self.surface == Surface::Part(crate::standard::Part::IconButton)
            && !self
                .semantics
                .as_ref()
                .is_some_and(|p| p.label.is_some() || p.labelled_by.is_some() || p.hidden)
        {
            return Err(UiError::MissingAccessibleName);
        }
        if matches!(self.kind, ElementKind::Button { .. }) && self.children.iter().any(has_control)
        {
            return Err(UiError::NestedControl);
        }
        // Comparing a few keys is cheaper than hashing them.
        let mut keys = (self.children.len() > 16).then(HashSet::new);
        for (index, child) in self.children.iter().enumerate() {
            if let Some(key) = &child.0.key
                && match &mut keys {
                    Some(keys) => !keys.insert(key),
                    None => (self.children[..index].iter()).any(|c| c.0.key.as_ref() == Some(key)),
                }
            {
                return Err(UiError::DuplicateKey(key.clone()));
            }
            child.0.validate()?;
        }
        Ok(())
    }
}

/// Lays out children from left to right with flexbox.
///
/// ```
/// use rxui::prelude::*;
/// let actions = row().gap(8.).child(button("Cancel")).child(button("Save"));
/// ```
pub fn row() -> Element {
    let mut element = Element::new(ElementKind::Row);
    element.0.style.flex_direction = FlexDirection::Row;
    element
}
/// Lays out children from top to bottom with flexbox.
///
/// ```
/// use rxui::prelude::*;
/// let form = column().padding(16.).gap(8.).child(label("Name")).child(label("Email"));
/// ```
pub fn column() -> Element {
    Element::new(ElementKind::Column)
}
/// Places children on top of each other.
///
/// The stack is as large as its largest in-flow child; absolute children do not affect its
/// size. Later children paint above earlier ones, and `z_index` changes that order.
/// `align_items` places children vertically and `justify_items` horizontally.
///
/// ```
/// use rxui::prelude::*;
/// let panel = stack().size(320., 200.)
///     .child(column().fill_width().fill_height().background(ThemeColor::Surface))
///     .child(button("Close").absolute().top(8.).right(8.).z_index(1));
/// ```
pub fn stack() -> Element {
    let mut element = Element::new(ElementKind::Stack);
    element.0.style.display = Display::Grid;
    element.0.style.align_items = AlignItems::START;
    element.0.style.justify_items = AlignItems::START;
    element
}
/// Shows plain text in one style.
///
/// It wraps at the available width. Use [`rich_text`] for mixed styles.
///
/// ```
/// use rxui::prelude::*;
/// let title = label("Settings").text_role(TextRole::Heading);
/// ```
pub fn label(text: impl Into<String>) -> Element {
    Element::new(ElementKind::Label(text.into()))
}
/// Shows one paragraph of text made from styled spans.
///
/// Spans can set the family, size, weight, slope, color, underline and strikethrough.
/// Attributes that a span does not set come from the element. Theme colors follow theme
/// switches. Layout, wrapping and selection work as for [`label`]. Assistive technology
/// receives the plain text.
///
/// Spans made with [`crate::link`] or [`crate::TextSpan::link`] are links: Tab
/// stops activated by click, Enter or assistive Click, published as Link nodes.
///
/// ```
/// use rxui::prelude::*;
/// let status = rich_text([
///     span("Build "),
///     span("failed").bold().color(ThemeColor::Accent),
///     span(" in "),
///     span("src/main.rs").monospace().underline(),
/// ]);
/// ```
pub fn rich_text(spans: impl IntoIterator<Item = impl Into<crate::TextSpan>>) -> Element {
    Element::new(ElementKind::RichText(Box::new(
        crate::typography::RichText::new(spans.into_iter().map(Into::into)),
    )))
}
/// Creates a button from a caption or other content.
///
/// Use `button(row().child(...))` for an icon with text. The content cannot contain
/// controls. Its labels supply the accessible name; name an icon-only button with
/// `accessibility_label`. Text inherits the button's color in each state unless it has a
/// color of its own.
///
/// A caption is centered vertically when the button is taller than the text. Composed
/// content follows flex alignment. A button made from a string accepts no children:
/// preparation fails.
///
/// ```
/// use rxui::prelude::*;
/// let pixels = Image::from_rgba8(1, 1, vec![255; 4]).unwrap();
/// let action = button(row().gap(8.)
///     .child(image(pixels).width(16.).height(16.).accessibility_hidden(true))
///     .child(label("Save")))
///     .variant(ButtonVariant::Primary);
/// ```
pub fn button(content: impl IntoElement) -> Element {
    let content = content.into_element();
    let plain = matches!(content.0.kind, ElementKind::Label(_))
        && content.0.style == Element::new(ElementKind::Label(String::new())).0.style
        && content.0.paint == PaintStyle::default()
        && content.0.font_size.is_none()
        && content.0.text_style.is_none()
        && content.0.key.is_none()
        && content.0.semantics.is_none()
        && content.0.theme.is_none()
        && content.0.states.is_none()
        && content.0.surface == Surface::Plain
        && content.0.children.is_empty()
        && !content.0.clip
        && content.0.scroll.is_none()
        && content.0.layout_overrides == 0
        && content.0.z_index == 0
        && content.0.pointer_events == PointerEvents::Auto
        && !content.0.inert
        && content.0.opacity == 1.
        && content.0.input.is_none()
        && content.0.scroll_handle.is_none();
    let (text, children) = if plain {
        let ElementKind::Label(text) = content.0.kind else {
            unreachable!()
        };
        (Some(text), Vec::new())
    } else {
        (None, vec![content])
    };
    let mut element = Element::new(ElementKind::Button {
        text,
        listener: None,
        disabled: false,
    });
    element.0.children = children;
    element.control_defaults(false);
    element
}

/// Creates a single-line text input that shows `value`.
///
/// The application owns the value: store what [`Element::on_change`] proposes, or the edit
/// has no effect. Without that listener the text can be selected but not edited.
///
/// The value must contain no control characters. Line breaks and tabs that the user types
/// or pastes become spaces. Each placement keeps its own selection, IME composition and
/// undo history. A value that the application changes itself clears that history.
///
/// ```
/// use rxui::prelude::*;
/// struct Form { value: String }
/// impl View for Form {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         text_input(self.value.clone()).key("value")
///             .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
///                 this.value = edit.value.clone();
///             }))
///     }
/// }
/// ```
pub fn text_input(value: impl Into<String>) -> Element {
    let mut element = Element::new(ElementKind::TextInput {
        value: value.into(),
        change: None,
        disabled: false,
        read_only: false,
        options: None,
    });
    element.control_defaults(true);
    element
}

/// Creates a text input for several lines, which shows `value`.
///
/// Changes, selection, history and IME work as in [`text_input`]. The value may contain
/// `\n` and tabs but no other control characters; typed or pasted CRLF and CR become `\n`.
///
/// Text wraps at the content width. The area is at least four lines tall and grows with its
/// content, so put long documents in a scrolling container, which then follows the caret.
/// An explicit height clips overflowing text without scrolling it.
///
/// Enter inserts a line break and the [`crate::SubmitShortcut`] (Primary+Enter by
/// default) submits. Up/Down keep the horizontal caret position, Home/End (Command+
/// Left/Right on macOS) move within the visual line, and Page Up/Down move by the
/// visible height. Tab still moves focus.
///
/// ```
/// use rxui::prelude::*;
/// struct Notes { text: String }
/// impl View for Notes {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         column().scroll_y().height(240.).child(
///             text_area(self.text.clone()).key("notes").fill_width()
///                 .placeholder("Write something")
///                 .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
///                     this.text = edit.value.clone();
///                 })))
///     }
/// }
/// ```
pub fn text_area(value: impl Into<String>) -> Element {
    let mut element = text_input(value);
    let theme = Theme::default();
    let metrics = theme.sizes();
    if let ElementKind::TextInput { options, .. } = &mut element.0.kind {
        options.get_or_insert_with(Default::default).multiline = true;
    }
    element.0.style.size.height = Dimension::auto();
    // Four lines of the default font plus padding and border; an explicit minimum
    // height overrides it.
    element.0.style.min_size.height = length(
        4. * metrics.font_size * metrics.line_height
            + 2. * (metrics.input_padding_y + metrics.border_width),
    );
    element
}

/// Shows an image or a GPU texture.
///
/// One source pixel is one logical unit unless the element has a size. Set a size for
/// high-DPI assets and framebuffer output.
///
/// ```
/// use rxui::prelude::*;
/// let pixels = Image::from_rgba8(2, 1, vec![255; 8]).unwrap();
/// let preview = image(pixels).size(32., 16.).accessibility_label("Preview");
/// ```
pub fn image(source: crate::Image) -> Element {
    Element::new(ElementKind::Image(Box::new(crate::image::Properties::new(
        source,
    ))))
}

fn has_control(element: &Element) -> bool {
    matches!(
        element.0.kind,
        ElementKind::Button { .. }
            | ElementKind::TextInput { .. }
            | ElementKind::Scrollbar(_)
            | ElementKind::Splitter(_)
    ) || element.0.children.iter().any(has_control)
}
