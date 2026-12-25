//! What a view, a part or a row wrote, before it changes any element.
//!
//! A run first fills a [`Recorder`]. Only then the elements are compared and changed. So a panic
//! in the middle of a run leaves everything as it was.
use crate::{
    access::Access,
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
    scene::Paint,
    scroll::AreaSpec,
    seal::Sealed,
    style::{Look, Size, Style},
    theme::Theme,
    tree::Kind,
    value::{Derived, Value},
    words::{Out, Words},
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    any::{Any, TypeId, type_name},
    cell::RefCell,
    fmt::{self, Write},
    hash::Hash,
    panic::Location,
    rc::Rc,
};

/// Where something was written. Only debug builds store it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Site(#[cfg(debug_assertions)] &'static std::panic::Location<'static>);
impl Site {
    #[track_caller]
    pub fn here() -> Self {
        Self(
            #[cfg(debug_assertions)]
            std::panic::Location::caller(),
        )
    }
}
impl fmt::Display for Site {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        #[cfg(debug_assertions)]
        return self.0.fmt(f);
        #[cfg(not(debug_assertions))]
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
    Background(Paint),
    Color(Paint),
    BorderColor(Paint),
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
}
impl Setting {
    /// Writes everything but the text.
    pub(crate) fn apply(self, style: &mut Style) {
        use crate::style::{Length, clean};
        match self {
            Self::Text | Self::Nothing => {}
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
            Self::Color(paint) => style.look.color = paint,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Nothing,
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
pub(crate) struct Listener {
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
pub(crate) enum Content {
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
    pub listeners: Vec<Listener>,
    pub content: Option<Content>,
    pub references: Option<Box<References>>,
    pub own: Option<Box<OwnSpec>>,
    pub access: Option<Rc<Access>>,
    pub site: Site,
}
impl Node {
    /// Drops the functions for a property that gets another one, or a fixed value.
    /// Reports a look that cannot be drawn as it was written.
    #[cfg(debug_assertions)]
    pub fn check_look(&self) {
        if self.style.look.cuts_corner() {
            report(
                self.site,
                "a border on some sides does not follow round corners. It ends where they start",
            );
        }
    }
    pub fn unbind(&mut self, target: Target) {
        if !self.binds.is_empty() {
            // Those of a row are numbered.
            self.binds
                .retain(|b| b.2 != target || matches!(b.0, Bound::Row));
        }
    }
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
    pub size: Value<[f32; 2]>,
    pub theme: Value<Theme>,
}
/// Collects elements in the order of the calls, parents before their children.
pub struct Recorder {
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
impl Recorder {
    pub(crate) fn new(states: Vec<State>, around: Around, home: u16) -> Self {
        Self {
            nodes: Vec::new(),
            parent: NO_PARENT,
            kept: RefCell::new(Kept {
                old: states,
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
            |n: &Node| n.parent == self.parent && !matches!(n.content, Some(Content::Popup(_)));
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
        std::mem::take(&mut self.kept.get_mut().states)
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
            None => KeyId::join((around, kind, 0u8, line.file(), line.line(), line.column())),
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

/// A part of an application that a control shows. It runs with the view that made it.
#[derive(Clone)]
pub struct Slot(pub(crate) Fill);

/// A fixed property, or one that follows something.
pub enum Prop<T> {
    /// Never changes.
    Fixed(T),
    /// Runs again when a value that it reads changes.
    Bound(Rc<dyn Fn() -> T>),
}
impl<T: fmt::Debug> fmt::Debug for Prop<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixed(value) => f.debug_tuple("Fixed").field(value).finish(),
            Self::Bound(_) => f.write_str("Bound"),
        }
    }
}
/// What a builder accepts for a property: a fixed value, a [`Value`] or a [`Derived`]. Values can be
/// borrowed or moved. For a function of the view, use the `bind_` methods, such as
/// [`bind_width`](crate::Element::bind_width).
/// Only RXUI implements it.
pub trait Property<T>: Sealed {
    /// Converts it.
    fn prop(self) -> Prop<T>;
}
/// What fills a box: a color, a value with one, or a [`Gradient`](crate::Gradient).
pub trait Background: Sealed {
    /// Converts it.
    #[doc(hidden)]
    fn fill(self) -> Filled;
}
#[doc(hidden)]
#[expect(missing_debug_implementations, reason = "a function has none")]
pub enum Filled {
    Color(Prop<Paint>),
    Gradient(crate::Gradient),
}
impl<T: Property<Paint> + Sealed> Background for T {
    fn fill(self) -> Filled {
        Filled::Color(self.prop())
    }
}
impl Background for crate::Gradient {
    fn fill(self) -> Filled {
        Filled::Gradient(self)
    }
}
macro_rules! fixed {
    ($($t:ty),*) => {$(impl Property<$t> for $t {
        fn prop(self) -> Prop<$t> { Prop::Fixed(self) }
    })*};
}
fixed!(f32, [f32; 2], Paint, bool, Size, Option<Icon>);
/// Some properties also take another type that converts, such as a number for a size.
macro_rules! converted {
    ($from:ty, $to:ty: $($source:ty)*) => {
        impl Property<$to> for $from {
            fn prop(self) -> Prop<$to> {
                Prop::Fixed(self.into())
            }
        }
        $(impl Property<$to> for $source {
            fn prop(self) -> Prop<$to> {
                let value = self.clone();
                Prop::Bound(Rc::new(move || value.get().into()))
            }
        })*
    };
}
converted!(f32, Size: &Value<f32> Value<f32> &Derived<f32> Derived<f32>);
converted!(Icon, Option<Icon>: &Value<Icon> Value<Icon> &Derived<Icon> Derived<Icon>);
impl<T: Clone + 'static> Property<T> for &Value<T> {
    fn prop(self) -> Prop<T> {
        let value = self.clone();
        Prop::Bound(Rc::new(move || value.get()))
    }
}
impl<T: Clone + 'static> Property<T> for &Derived<T> {
    fn prop(self) -> Prop<T> {
        let value = self.clone();
        Prop::Bound(Rc::new(move || value.get()))
    }
}
impl<T: Clone + 'static> Property<T> for Value<T> {
    fn prop(self) -> Prop<T> {
        (&self).prop()
    }
}
impl<T: Clone + 'static> Property<T> for Derived<T> {
    fn prop(self) -> Prop<T> {
        (&self).prop()
    }
}

/// A text for [`IntoText`].
pub enum TextSource {
    Fixed(Words),
    Bound(Run),
}
/// What a label accepts: a text, formatted arguments, a [`Value`] or a [`Derived`]. Values can be
/// borrowed or moved. [`Ui::text`](crate::Ui::text) takes a function instead.
/// Only RXUI implements it.
pub trait IntoText: Sealed {
    #[doc(hidden)]
    fn text(self) -> TextSource;
}
impl IntoText for &str {
    fn text(self) -> TextSource {
        TextSource::Fixed(Words::new(self))
    }
}
impl IntoText for &String {
    fn text(self) -> TextSource {
        TextSource::Fixed(Words::new(self))
    }
}
impl IntoText for String {
    fn text(self) -> TextSource {
        TextSource::Fixed(Words::new(&self))
    }
}
impl IntoText for fmt::Arguments<'_> {
    fn text(self) -> TextSource {
        match self.as_str() {
            Some(text) => text.text(),
            None => self.to_string().text(),
        }
    }
}
/// The text of an input: a [`Value`] that it writes, or a text that only `on_propose` changes.
/// Only RXUI implements it.
pub trait InputText: Sealed {
    #[doc(hidden)]
    fn source(self) -> (TextSource, InputSpec);
}
impl InputText for &Value<String> {
    fn source(self) -> (TextSource, InputSpec) {
        let value = self.clone();
        let spec = InputSpec {
            write: Some(Rc::new(move |text| value.set(text.to_owned()))),
            ..InputSpec::default()
        };
        (self.text(), spec)
    }
}
impl InputText for &Derived<String> {
    fn source(self) -> (TextSource, InputSpec) {
        (self.text(), InputSpec::default())
    }
}
impl InputText for Value<String> {
    fn source(self) -> (TextSource, InputSpec) {
        (&self).source()
    }
}
impl InputText for Derived<String> {
    fn source(self) -> (TextSource, InputSpec) {
        (&self).source()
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
impl<T: fmt::Display + 'static> IntoText for &Value<T> {
    fn text(self) -> TextSource {
        let value = self.clone();
        TextSource::Bound(Rc::new(move |out: &mut Out| value.with(|v| show(v, out))))
    }
}
impl<T: fmt::Display + 'static> IntoText for &Derived<T> {
    fn text(self) -> TextSource {
        let value = self.clone();
        TextSource::Bound(Rc::new(move |out: &mut Out| value.with(|v| show(v, out))))
    }
}
impl<T: fmt::Display + 'static> IntoText for Value<T> {
    fn text(self) -> TextSource {
        (&self).text()
    }
}
impl<T: fmt::Display + 'static> IntoText for Derived<T> {
    fn text(self) -> TextSource {
        (&self).text()
    }
}
