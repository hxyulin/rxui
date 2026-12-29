//! What a view, a part or a row wrote, before it changes any element.
//!
//! A run first fills a [`Recorder`]. Only then the elements are compared and changed. So a panic
//! in the middle of a run leaves everything as it was.
#[cfg(feature = "hot-reload")]
use crate::hot;
use crate::{
    access::{Access, Checked},
    animation::Motion,
    each::RowSet,
    edit::InputSpec,
    entity::Entity,
    icon::Icon,
    input::{EventState, On},
    key::KeyId,
    movable::Movable,
    popup::PopupSpec,
    refs::ElementRef,
    scene::Color,
    scroll::AreaSpec,
    style::{Look, Size, Style},
    theme::Theme,
    tree::Kind,
    value::{Derived, Value},
    words::{Out, Words},
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    any::{Any, TypeId, type_name},
    borrow::Cow,
    cell::RefCell,
    fmt,
    hash::Hash,
    panic::Location,
    rc::Rc,
};

/// Where something was written. Only debug builds and the feature `devtools` store it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Site(
    #[cfg(any(debug_assertions, feature = "devtools"))] &'static std::panic::Location<'static>,
);
impl Site {
    #[track_caller]
    pub fn here() -> Self {
        Self(
            #[cfg(any(debug_assertions, feature = "devtools"))]
            std::panic::Location::caller(),
        )
    }
    #[cfg(feature = "devtools")]
    pub fn location(self) -> &'static Location<'static> {
        self.0
    }
}
impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(any(debug_assertions, feature = "devtools"))]
        return self.0.fmt(f);
        #[cfg(not(any(debug_assertions, feature = "devtools")))]
        f.write_str("unknown place")
    }
}

/// A mistake in the code of an application, which RXUI also logs. See
/// [`TestUi::warnings`](crate::TestUi::warnings).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Warning {
    /// File, line and column, such as `src/page.rs:12:9`.
    pub place: String,
    /// What is wrong there.
    pub message: String,
}
impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.place, self.message)
    }
}

thread_local! {
    /// All mistakes of this thread. There is one for each place at most, or one for each window.
    #[cfg(debug_assertions)]
    pub(crate) static WARNINGS: RefCell<Vec<Warning>> = const { RefCell::new(Vec::new()) };
    static REPORTED: RefCell<FxHashSet<(Site, &'static str)>> = RefCell::default();
}
/// Logs a mistake of the application, once for each place.
#[cold]
pub(crate) fn report(site: Site, message: &'static str) {
    if REPORTED.with_borrow_mut(|r| r.insert((site, message))) {
        found_mistake(site, log::Level::Error, message);
    }
}
/// Logs a mistake and keeps it for [`TestUi::warnings`](crate::TestUi::warnings).
pub(crate) fn found_mistake(site: Site, level: log::Level, message: &str) {
    log::log!(level, "{site}: {message}");
    // The inspector does not show its own mistakes as those of the application.
    #[cfg(feature = "devtools")]
    if crate::trace::is_quiet() {
        return;
    }
    #[cfg(debug_assertions)]
    WARNINGS.with_borrow_mut(|all| {
        all.push(Warning {
            place: site.to_string(),
            message: message.to_owned(),
        });
    });
}

/// The result of a binding.
#[derive(Clone, Copy, Debug)]
pub enum Setting {
    /// Nothing of the element changes.
    Nothing,
    /// The text is in the buffer.
    Text,
    Width(Size),
    Height(Size),
    WidthFraction(f32),
    HeightFraction(f32),
    Background(Color),
    Color(Color),
    BorderColor(Color),
    Opacity(f32),
    Translate([f32; 2]),
    Offset([f32; 2]),
    Disabled(bool),
    Inert(bool),
    FontSize(Size),
    LineHeight(f32),
    Radius(Size),
    Border(Size),
    LeadingIcon(Option<Icon>),
    TrailingIcon(Option<Icon>),
    IconSize(Size),
    /// The image is in the buffer.
    Image,
}
impl Setting {
    #[cfg(feature = "devtools")]
    pub(crate) fn target(&self) -> Target {
        match self {
            Self::Nothing => Target::Nothing,
            Self::Text | Self::Image => Target::Text,
            Self::Width(_) | Self::WidthFraction(_) => Target::Width,
            Self::Height(_) | Self::HeightFraction(_) => Target::Height,
            Self::Background(_) => Target::Background,
            Self::Color(_) => Target::Color,
            Self::BorderColor(_) => Target::BorderColor,
            Self::Opacity(_) => Target::Opacity,
            Self::Translate(_) => Target::Translate,
            Self::Offset(_) => Target::Offset,
            Self::Disabled(_) => Target::Disabled,
            Self::Inert(_) => Target::Inert,
            Self::FontSize(_) => Target::FontSize,
            Self::LineHeight(_) => Target::LineHeight,
            Self::Radius(_) => Target::Radius,
            Self::Border(_) => Target::Border,
            Self::LeadingIcon(_) => Target::LeadingIcon,
            Self::TrailingIcon(_) => Target::TrailingIcon,
            Self::IconSize(_) => Target::IconSize,
        }
    }
    /// Writes everything but a text and an image.
    pub(crate) fn apply(self, style: &mut Style) {
        use crate::style::{Length, clean};
        match self {
            Self::Text | Self::Image | Self::Nothing => {}
            Self::Width(w) => style.layout.size[0] = Length::new(Length::FIXED, w.0),
            Self::Height(h) => style.layout.size[1] = Length::new(Length::FIXED, h.0),
            Self::WidthFraction(part) => {
                style.layout.size[0] = Length::new(Length::FRACTION, clean(part));
            }
            Self::HeightFraction(part) => {
                style.layout.size[1] = Length::new(Length::FRACTION, clean(part));
            }
            Self::Background(paint) => {
                style.look.background = paint;
                style.look.changes &= !(Look::DOWN | Look::RIGHT);
            }
            Self::Color(paint) => {
                style.look.color = paint;
                style.look.changes |= Look::TEXT_COLOR;
            }
            Self::BorderColor(paint) => style.look.border_color = paint,
            Self::Opacity(opacity) => style.look.opacity = clean(opacity),
            Self::Translate(by) => style.look.translate = by.map(clean),
            Self::Offset(offset) => style.layout.offset = offset.map(clean),
            Self::Disabled(disabled) => style.look.disabled = disabled.into(),
            Self::Inert(is_inert) => {
                let look = &mut style.look;
                look.focusable = (look.focusable & !Look::INERT) | (is_inert as u32 * Look::INERT);
            }
            Self::FontSize(size) => style.layout.font_size = size.0,
            Self::LineHeight(factor) => style.layout.line_height = clean(factor),
            Self::Radius(radius) => style.look.radii = [radius.0; 4],
            Self::Border(width) => {
                style.look.borders = [width.0; 4];
                style.look.changes &= !Look::SIDES;
            }
            Self::LeadingIcon(icon) => style.layout.icons[0] = Icon::code(icon),
            Self::TrailingIcon(icon) => style.layout.icons[1] = Icon::code(icon),
            Self::IconSize(size) => style.layout.icon_size = size.0,
        }
    }
}
/// What a [`Setting`] changes. If an element gets the same one twice, the last one counts, also if
/// the first one follows something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Nothing,
    /// Also the image of an element.
    Text,
    Width,
    Height,
    Background,
    Color,
    BorderColor,
    Opacity,
    Translate,
    Offset,
    Disabled,
    Inert,
    FontSize,
    LineHeight,
    Radius,
    Border,
    LeadingIcon,
    TrailingIcon,
    IconSize,
}
#[expect(non_upper_case_globals, reason = "they have the names of settings")]
impl Target {
    pub const WidthFraction: Self = Self::Width;
    pub const HeightFraction: Self = Self::Height;
}
/// Computes a property. A text goes into the buffer.
pub trait Bind {
    fn run(&self, out: &mut Out) -> Setting;
    /// The ID of the entity whose plain fields it can read, or zero.
    fn owner(&self) -> u32 {
        0
    }
}
impl<F: Fn(&mut Out) -> Setting> Bind for F {
    fn run(&self, out: &mut Out) -> Setting {
        self(out)
    }
}
/// A binding that gets its view.
pub(crate) struct OfView<V, F> {
    pub entity: Entity<V>,
    pub f: F,
}
impl<V: 'static, F: Fn(&V, &mut Out) -> Setting> Bind for OfView<V, F> {
    #[inline]
    fn run(&self, out: &mut Out) -> Setting {
        self.entity.peek(|view| (self.f)(view, out))
    }
    fn owner(&self) -> u32 {
        self.entity.id()
    }
}
pub type Run = Rc<dyn Bind>;
/// Writes the content of a part.
pub(crate) type Fill = Rc<dyn Fn(&mut Recorder)>;
/// The same for a content that depends on the size of its element.
pub(crate) type SizedFill = Rc<dyn Fn(&mut Recorder, [f32; 2])>;

#[derive(Clone)]
pub(crate) enum Bound {
    View(Run),
    /// The bindings of a [`RowSet`] have the same order as those of its nodes.
    Row,
}
#[derive(Clone)]
pub(crate) enum Call {
    View(Rc<dyn Fn(&EventState)>),
    /// Number of the listener in the [`RowSet`].
    Row(u16),
}
#[derive(Clone)]
pub(crate) struct NodeListener {
    pub on: On,
    pub capture: bool,
    /// Written inside of a control, so a click that it gets ends there.
    pub of_control: bool,
    pub call: Call,
    pub site: Site,
}
/// The condition of a part.
#[derive(Clone)]
pub(crate) struct Shows {
    pub run: Rc<dyn Fn() -> bool>,
    /// The ID of the entity whose plain fields it can read.
    pub owner: u32,
}
#[derive(Clone)]
pub(crate) enum NodeContent {
    /// A view. It runs once, and what it reads does not matter.
    Build(Fill),
    Part(Fill),
    /// A part that shows only while the condition is true.
    When(Shows, Fill),
    Sized(SizedFill),
    Canvas(crate::canvas::Draw),
    Popup(Rc<PopupSpec>),
    /// The nodes of each template, and the functions of all.
    Each(Rc<Vec<Vec<Node>>>, Rc<dyn RowSet>),
    Movable(Movable),
    /// Number of the part in the [`RowSet`].
    Row(u16),
}
pub(crate) const NO_PARENT: u32 = u32::MAX;
/// What the application wrote for elements of some kinds.
#[derive(Clone)]
pub(crate) enum OwnSpec {
    Input(InputSpec),
    /// For a scroll area or a list.
    Area(AreaSpec),
}
#[derive(Clone)]
pub(crate) struct Node {
    pub kind: Kind,
    /// Index of the parent in the same recording.
    pub parent: u32,
    pub key: Option<KeyId>,
    pub style: Style,
    pub text: Words,
    pub binds: Vec<(Bound, Site, Target)>,
    pub listeners: Vec<NodeListener>,
    pub content: Option<NodeContent>,
    pub references: Option<Box<References>>,
    pub own: Option<Box<OwnSpec>>,
    pub access: Option<Rc<Access>>,
    pub site: Site,
    /// A container that waits for its children.
    #[cfg(debug_assertions)]
    pub needs_show: bool,
    /// The application chose a width of the border, which can be 0.
    #[cfg(debug_assertions)]
    pub has_border: bool,
}
impl Node {
    /// Drops the functions for a property that gets another one, or a fixed value.
    pub fn unbind(&mut self, target: Target) {
        if !self.binds.is_empty() {
            // Those of a row are numbered.
            self.binds
                .retain(|b| b.2 != target || matches!(b.0, Bound::Row));
        }
    }
}
/// Adds to a list that has at most `few` items in most elements. The first `push` would make room
/// for four.
pub(crate) fn push_few<T>(list: &mut Vec<T>, few: usize, item: T) {
    if list.is_empty() {
        list.reserve_exact(few);
    }
    list.push(item);
}
/// What few elements have.
#[derive(Clone, Default)]
pub(crate) struct References {
    /// The names of the element. A control and the application can both have one.
    pub names: Vec<ElementRef>,
    pub motion: Option<Rc<Motion>>,
}

/// Something that a place keeps.
#[derive(Clone)]
pub(crate) struct State {
    /// Contains the place, the key and the type.
    id: KeyId,
    value: Rc<dyn Any>,
}
/// Names the lines of the controls among the states of a part. They are the last one.
#[cfg(feature = "hot-reload")]
fn lines_id() -> KeyId {
    KeyId::join("the lines of the controls")
}
/// Puts the former values of controls back, unless the run counts.
#[derive(Default)]
pub(crate) struct Undo(Vec<Box<dyn FnOnce()>>);
impl Undo {
    /// The run counts. This drops the former values.
    pub fn forget(&mut self) {
        self.0.clear();
    }
}
impl Drop for Undo {
    fn drop(&mut self) {
        while let Some(undo) = self.0.pop() {
            undo();
        }
    }
}
/// Runs when something appears in a window, or leaves it.
#[derive(Clone)]
pub(crate) struct Hook {
    /// The place of the view or the control.
    pub owner: KeyId,
    pub leaves: bool,
    pub call: Rc<dyn Fn()>,
}
/// What places keep. It is apart from the rest, so that the arguments of `ui.add` can use
/// `ui.keep`.
#[derive(Default)]
struct Kept {
    /// States of the last run.
    old: Vec<State>,
    /// Where the next one of them probably is.
    next_old: usize,
    /// How often one was far from there, and then the place of each.
    far: u32,
    index: Option<FxHashMap<KeyId, usize>>,
    states: Vec<State>,
    /// How often each place and each key was used so far.
    uses: FxHashMap<KeyId, u32>,
    /// The last key of `keep` that no control has taken yet.
    key: Option<KeyId>,
    #[cfg(feature = "hot-reload")]
    lines: hot::Lines,
}
impl Kept {
    /// Counts a use, and returns the number of earlier ones.
    fn count(&mut self, id: KeyId) -> u32 {
        let uses = self.uses.entry(id).or_default();
        *uses += 1;
        *uses - 1
    }
    fn old(&mut self, id: KeyId) -> Option<Rc<dyn Any>> {
        // Most runs ask in the order of the last one.
        let near = self.old.get(self.next_old).is_some_and(|s| s.id == id);
        let at = if near { self.next_old } else { self.far(id)? };
        self.next_old = at + 1;
        Some(self.old[at].value.clone())
    }
    fn far(&mut self, id: KeyId) -> Option<usize> {
        /// Fewer searches are cheaper than an index.
        const FEW: u32 = 4;
        if self.old.is_empty() {
            return None;
        }
        self.far += 1;
        if self.far <= FEW {
            crate::siblings::count_steps(self.old.len());
            return self.old.iter().position(|s| s.id == id);
        }
        let all = || self.old.iter().enumerate();
        let index = (self.index).get_or_insert_with(|| all().map(|(at, s)| (s.id, at)).collect());
        index.get(&id).copied()
    }
}
/// The key of the item that a content belongs to.
pub(crate) type Variant = Rc<dyn Any>;
/// Whether a content still belongs to the same item.
pub(crate) fn is_same_variant(a: &Option<Variant>, b: &Option<Variant>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Rc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    }
}
/// What parts can read of the window that shows them.
#[derive(Clone)]
pub(crate) struct Around {
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    pub dom: bool,
    pub size: Value<[f32; 2]>,
    pub scale_factor: Value<f32>,
    pub theme: Value<Theme>,
}
/// Collects elements in the order of the calls, parents before their children.
pub struct Recorder {
    pub(crate) view_id: Option<u32>,
    pub(crate) nodes: Vec<Node>,
    parent: u32,
    kept: RefCell<Kept>,
    pub(crate) hooks: Vec<Hook>,
    pub(crate) undo: Undo,
    /// The element of the last control of `ui.add`, if only its order tells it apart from others.
    pub(crate) repeated: Option<u32>,
    pub(crate) around: Around,
    /// The queue of the window or the movable that gets the content.
    pub(crate) home: u16,
    /// The content of a different variant shares no elements.
    pub(crate) variant: Option<Variant>,
    /// The variant of the last run.
    pub(crate) last_variant: Option<Variant>,
}
impl fmt::Debug for Recorder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recorder").finish_non_exhaustive()
    }
}
impl Recorder {
    pub(crate) fn new(
        #[cfg_attr(not(feature = "hot-reload"), allow(unused_mut))] mut states: Vec<State>,
        around: Around,
        home: u16,
    ) -> Self {
        #[cfg(feature = "hot-reload")]
        let lines = states.pop_if(|s| s.id == lines_id());
        Self {
            view_id: None,
            nodes: Vec::new(),
            parent: NO_PARENT,
            kept: RefCell::new(Kept {
                old: states,
                #[cfg(feature = "hot-reload")]
                lines: lines
                    .and_then(|s| s.value.downcast().ok())
                    .map_or_else(Default::default, hot::Lines::after),
                ..Kept::default()
            }),
            hooks: Vec::new(),
            undo: Undo::default(),
            repeated: None,
            around,
            home,
            variant: None,
            last_variant: None,
        }
    }
    /// Everything after this belongs to a variant. Another one than last time starts without the
    /// states of the last run. `is_same` compares with that one, and `store` makes the
    /// key that stays.
    pub(crate) fn start_variant<Q, K: 'static>(
        &mut self,
        key: Q,
        is_same: impl FnOnce(&K, &Q) -> bool,
        store: impl FnOnce(Q) -> K,
    ) {
        let last = self.last_variant.take();
        let same = last.filter(|last| last.downcast_ref().is_some_and(|last| is_same(last, &key)));
        if same.is_none() {
            let kept = self.kept.get_mut();
            kept.old.clear();
            kept.index = None;
            #[cfg(feature = "hot-reload")]
            kept.lines.forget();
        }
        self.variant = Some(same.unwrap_or_else(|| Rc::new(store(key))));
    }
    #[track_caller]
    pub(crate) fn add(&mut self, kind: Kind, text: Words) -> &mut Node {
        if self.nodes.len() == self.nodes.capacity() && self.nodes.len() >= 64 {
            // A growing list is copied, and a node is large. The list lives only until its elements
            // exist, so fewer copies are worth the room.
            self.nodes.reserve(self.nodes.len() * 3);
        }
        self.nodes.push(Node {
            kind,
            parent: self.parent,
            key: None,
            style: kind.style(),
            text,
            binds: Vec::new(),
            listeners: Vec::new(),
            content: None,
            references: None,
            own: kind
                .scrolls()
                .then(|| Box::new(OwnSpec::Area(AreaSpec::default()))),
            access: None,
            site: Site::here(),
            #[cfg(debug_assertions)]
            needs_show: false,
            #[cfg(debug_assertions)]
            has_border: false,
        });
        self.last()
    }
    /// The last element.
    pub(crate) fn last(&mut self) -> &mut Node {
        self.nodes
            .last_mut()
            .expect("a builder exists only after its element")
    }
    /// The last element with the same parent that shows something here, or else the parent.
    pub(crate) fn node_before(&self) -> Option<usize> {
        let is_before =
            |n: &Node| n.parent == self.parent && !matches!(n.content, Some(NodeContent::Popup(_)));
        let before = self.nodes.iter().rposition(is_before);
        before.or((self.parent != NO_PARENT).then_some(self.parent as usize))
    }
    /// Makes an element the parent. Returns the former one for [`Self::close`].
    pub(crate) fn open(&mut self, e: u32) -> u32 {
        std::mem::replace(&mut self.parent, e)
    }
    pub(crate) fn close(&mut self, parent: u32) {
        self.parent = parent;
    }
    /// A recorder for the template of a list.
    pub(crate) fn template(&self) -> Self {
        Self::new(Vec::new(), self.around.clone(), self.home)
    }
    /// The states of this run, for the next one.
    pub(crate) fn take_states(&mut self) -> Vec<State> {
        let kept = self.kept.get_mut();
        #[cfg(feature = "hot-reload")]
        kept.states.extend(kept.lines.take().map(|ids| State {
            id: lines_id(),
            value: ids,
        }));
        std::mem::take(&mut kept.states)
    }
    #[track_caller]
    pub(crate) fn keep<S: Clone + 'static>(
        &self,
        owner: KeyId,
        key: impl Hash,
        init: impl FnOnce() -> S,
    ) -> S {
        let key = KeyId::of(key);
        let mut id = KeyId::join((owner, key, TypeId::of::<S>()));
        let uses = self.kept.borrow_mut().count(id);
        if uses > 0 {
            report(
                Site::here(),
                "`ui.keep` got the same key and type twice in one part. The later one keeps \
                 something of its own, which it finds by its order. Give it another key",
            );
            id = KeyId::join((id, uses));
        }
        let old = self.kept.borrow_mut().old(id);
        // This is code of the application, which can keep something else.
        let value = old.unwrap_or_else(|| Rc::new(init()));
        let kept = value
            .downcast_ref::<S>()
            .expect("the ID contains the type")
            .clone();
        let all = &mut *self.kept.borrow_mut();
        all.key = Some(key);
        all.states.push(State { id, value });
        kept
    }
    /// The place of something in `around`, which finds it again in the next run: by its key, or by
    /// the line that writes it. Also returns how often this run had the same one before.
    fn place(
        &mut self,
        around: KeyId,
        key: Option<KeyId>,
        kind: impl Hash,
        line: &Location<'_>,
    ) -> (KeyId, u32) {
        let id = match key {
            Some(key) => KeyId::join((around, kind, 1u8, key)),
            None => {
                #[cfg(feature = "hot-reload")]
                let group = KeyId::join((around, &kind));
                let id = KeyId::join((around, kind, 0u8, line.file(), line.line(), line.column()));
                #[cfg(feature = "hot-reload")]
                let id = self.kept.get_mut().lines.id(group, id);
                id
            }
        };
        let uses = self.kept.get_mut().count(id);
        match uses {
            0 => (id, 0),
            _ => (KeyId::join((id, uses)), uses),
        }
    }
    /// The place of a control that `ui.add` shows, and whether only its order tells it apart from
    /// others.
    #[track_caller]
    pub(crate) fn added<C>(&mut self, around: KeyId, key: Option<KeyId>) -> (KeyId, bool) {
        // A key of the application is not one of the control.
        self.kept.get_mut().key = None;
        let line = Location::caller();
        let (place, uses) = self.place(around, key, type_name::<C>(), line);
        if key.is_some() && uses > 0 {
            report(
                Site::here(),
                "`ui.add_keyed` got the same key twice in one part. The later control is found by \
                 its order. Give it another key",
            );
        }
        (place, key.is_none() && uses > 0)
    }
    /// The state of a control, which stays the same entity with a new value in each run. So what
    /// belongs to it goes on, and gets the new value.
    ///
    /// A key of `keep` directly before it finds it again. Without one, its line does.
    #[track_caller]
    pub(crate) fn control<S: 'static>(&mut self, around: KeyId, value: S) -> Entity<S> {
        let key = self.kept.get_mut().key.take();
        let (place, _) = self.place(around, key, TypeId::of::<S>(), Location::caller());
        let known = self.kept.get_mut().old(place).and_then(Entity::from_state);
        let entity = match known {
            Some(entity) => {
                let old = entity.replace(value);
                let again = entity.clone();
                self.undo.0.push(Box::new(move || drop(again.replace(old))));
                entity
            }
            None => Entity::of_control(value, place),
        };
        let value = entity.state();
        self.kept.get_mut().states.push(State { id: place, value });
        entity
    }
}

/// Elements of an application that a control shows, from [`Ui::content`](crate::Ui::content). They
/// belong to the view that made them.
///
/// To use this content as a [`View`](crate::View), wrap it in [`Entity::new`]. For example,
/// a [`Movable`] can retain a page's input selection and undo history while it is hidden.
/// Keep the movable in [`Ui::keep`](crate::Ui::keep) outside the switching part. Storing it
/// in the entity that made the content would keep that entity alive indefinitely.
#[derive(Clone)]
pub struct Content(pub(crate) Fill);
impl crate::View for Content {
    fn build(&self, ui: &mut crate::Ui<'_, Self>) {
        ui.insert(self);
    }
}
impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Content").finish_non_exhaustive()
    }
}

/// A property that a control stores and passes on: `slider.width(impl Into<Prop<f32>>)`.
///
/// A builder takes the same for each property: a fixed value, a [`Value`] or a [`Derived`]. Values can
/// be borrowed or moved. For a function of the view, use the `bind_` methods, such as
/// [`bind_width`](crate::Element::bind_width).
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Color, Prop, Value};
/// struct Lamp { color: Prop<Color> }
/// fn lamp(color: impl Into<Prop<Color>>) -> Lamp {
///     Lamp { color: color.into() }
/// }
/// let color = Value::new(Color::hex(0xff8800));
/// lamp(&color);
/// lamp(Color::NONE);
/// ```
pub struct Prop<T>(pub(crate) PropOf<T>);
pub(crate) enum PropOf<T> {
    /// Never changes.
    Fixed(T),
    /// Runs again when a value that it reads changes.
    Bound(Rc<dyn Fn() -> T>),
}
impl<T: Clone> Clone for Prop<T> {
    fn clone(&self) -> Self {
        Self(match &self.0 {
            PropOf::Fixed(value) => PropOf::Fixed(value.clone()),
            PropOf::Bound(f) => PropOf::Bound(f.clone()),
        })
    }
}
impl<T: fmt::Debug> fmt::Debug for Prop<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            PropOf::Fixed(value) => f.debug_tuple("Prop").field(value).finish(),
            PropOf::Bound(_) => f.write_str("Prop(..)"),
        }
    }
}
impl<T> Prop<T> {
    pub(crate) fn bound(f: impl Fn() -> T + 'static) -> Self {
        Self(PropOf::Bound(Rc::new(f)))
    }
}
impl<T: Clone> Prop<T> {
    /// The value now, for a control that calculates with it. A part or a binding that calls this
    /// follows the values behind it.
    pub fn get(&self) -> T {
        self.now()
    }
    /// The value now. What runs follows the values behind it.
    pub(crate) fn now(&self) -> T {
        match &self.0 {
            PropOf::Fixed(value) => value.clone(),
            PropOf::Bound(f) => f(),
        }
    }
}
impl<T> From<T> for Prop<T> {
    fn from(value: T) -> Self {
        Self(PropOf::Fixed(value))
    }
}
impl<T: Clone> From<&Prop<T>> for Prop<T> {
    fn from(prop: &Prop<T>) -> Self {
        prop.clone()
    }
}
macro_rules! followed {
    ($($source:ident)*) => {$(
        impl<T: Clone + 'static> From<&$source<T>> for Prop<T> {
            fn from(value: &$source<T>) -> Self {
                value.clone().into()
            }
        }
        impl<T: Clone + 'static> From<$source<T>> for Prop<T> {
            fn from(value: $source<T>) -> Self {
                Self::bound(move || value.get())
            }
        }
    )*};
}
followed!(Value Derived);
/// Some properties also take another type that converts, such as a number for a size.
macro_rules! converted {
    ($from:ty, $to:ty: $($source:ty)*) => {
        impl From<$from> for Prop<$to> {
            fn from(value: $from) -> Self {
                Self(PropOf::Fixed(value.into()))
            }
        }
        $(impl From<$source> for Prop<$to> {
            fn from(value: $source) -> Self {
                let value = value.clone();
                Self::bound(move || value.get().into())
            }
        })*
    };
}
converted!(f32, Size: &Value<f32> Value<f32> &Derived<f32> Derived<f32>);
converted!(bool, Checked: &Value<bool> Value<bool> &Derived<bool> Derived<bool>);
converted!(Icon, Option<Icon>: &Value<Icon> Value<Icon> &Derived<Icon> Derived<Icon>);

/// What fills a box: what a [`Prop`] of a [`Color`] takes, or a [`Gradient`](crate::Gradient).
#[derive(Clone, Debug)]
pub struct Background(pub(crate) Filled);
#[derive(Clone, Debug)]
pub(crate) enum Filled {
    Color(Prop<Color>),
    Gradient(crate::Gradient),
}
impl From<crate::Gradient> for Background {
    fn from(gradient: crate::Gradient) -> Self {
        Self(Filled::Gradient(gradient))
    }
}
macro_rules! filled {
    ($($from:ty)*) => {$(impl From<$from> for Background {
        fn from(color: $from) -> Self {
            Self(Filled::Color(color.into()))
        }
    })*};
}
filled!(Color &Value<Color> Value<Color> &Derived<Color> Derived<Color> Prop<Color> &Prop<Color>);
impl From<&Background> for Background {
    fn from(fill: &Background) -> Self {
        fill.clone()
    }
}

/// A control can store a fixed string, a character, formatted arguments, a [`Value`] or a
/// [`Derived`]. It takes `&str`, `String`, `Box<str>` and `Cow<str>` directly.
///
/// Labels, buttons, tooltips, names for screen readers and the title of a window take the same.
/// [`Ui::text`](crate::Ui::text) takes a function instead.
#[derive(Clone)]
pub struct Text(pub(crate) TextSource);
#[derive(Clone)]
pub(crate) enum TextSource {
    Fixed(Words),
    Bound(Run),
}
impl Text {
    /// The text now, for a control that needs it for something else than an element. A part or a
    /// binding that calls this follows the values behind it.
    pub fn get(&self) -> String {
        self.with(str::to_owned)
    }
    /// Reads the current text without copying it into a new string. As with [`get`](Self::get),
    /// a binding follows the values that supply the text.
    pub fn with<R>(&self, read: impl FnOnce(&str) -> R) -> R {
        match &self.0 {
            TextSource::Fixed(words) => read(words.as_str()),
            TextSource::Bound(run) => {
                let mut out = Out::default();
                run.run(&mut out);
                read(out.as_str())
            }
        }
    }
}
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            TextSource::Fixed(words) => f.debug_tuple("Text").field(&words.as_str()).finish(),
            TextSource::Bound(_) => f.write_str("Text(..)"),
        }
    }
}
impl From<&str> for Text {
    fn from(text: &str) -> Self {
        Self(TextSource::Fixed(Words::new(text)))
    }
}
impl From<&String> for Text {
    fn from(text: &String) -> Self {
        text.as_str().into()
    }
}
impl From<String> for Text {
    fn from(text: String) -> Self {
        text.as_str().into()
    }
}
impl From<Box<str>> for Text {
    fn from(text: Box<str>) -> Self {
        text.as_ref().into()
    }
}
impl From<Cow<'_, str>> for Text {
    fn from(text: Cow<'_, str>) -> Self {
        text.as_ref().into()
    }
}
impl From<char> for Text {
    fn from(text: char) -> Self {
        Self::from(&*text.encode_utf8(&mut [0; 4]))
    }
}
impl From<fmt::Arguments<'_>> for Text {
    fn from(text: fmt::Arguments<'_>) -> Self {
        match text.as_str() {
            Some(text) => text.into(),
            None => text.to_string().into(),
        }
    }
}
impl From<&Text> for Text {
    fn from(text: &Text) -> Self {
        text.clone()
    }
}
fn show<T: fmt::Display + 'static>(value: &T, out: &mut Out) -> Setting {
    // The most common type needs no formatting. The compiler knows which branch it is.
    if let Some(text) = (value as &dyn Any).downcast_ref::<String>() {
        out.push(text).expect("a text can always grow");
        return Setting::Text;
    }
    // Only a `Display` that reports an error of its own gets here.
    write!(out, "{value}").expect("formatting a value works");
    Setting::Text
}
macro_rules! shown {
    ($($source:ident)*) => {$(
        impl<T: fmt::Display + 'static> From<&$source<T>> for Text {
            fn from(value: &$source<T>) -> Self {
                value.clone().into()
            }
        }
        impl<T: fmt::Display + 'static> From<$source<T>> for Text {
            fn from(value: $source<T>) -> Self {
                let run = move |out: &mut Out| value.with(|v| show(v, out));
                Self(TextSource::Bound(Rc::new(run)))
            }
        }
    )*};
}
shown!(Value Derived);
