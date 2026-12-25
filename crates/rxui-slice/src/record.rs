//! What a view, a part or a row wrote, before it changes any element.
//!
//! A run first fills a [`Recorder`]. Only then the elements are compared and changed. So a panic
//! in the middle of a run leaves everything as it was.
use crate::{
    access::Access,
    each::RowSet,
    edit::InputSpec,
    entity::Entity,
    icon::Icon,
    input::{EventState, On},
    movable::Movable,
    popup::PopupSpec,
    refs::ElementRef,
    scene::Paint,
    style::{Look, Size, Style},
    theme::Theme,
    tree::Kind,
    value::{Derived, Value},
    words::{Out, Words},
};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use std::{
    any::{Any, TypeId, type_name},
    cell::RefCell,
    fmt::{self, Write},
    hash::{Hash, Hasher},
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
            Self::Text => {}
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
pub type Run = Rc<dyn Fn(&mut Out) -> Setting>;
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
#[derive(Clone)]
pub(crate) enum Content {
    /// A view. It runs once, and what it reads does not matter.
    Build(Fill),
    Part(Fill),
    /// A part that shows only while the condition is true.
    When(Rc<dyn Fn() -> bool>, Fill),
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
#[derive(Clone)]
pub(crate) struct Node {
    pub kind: Kind,
    /// Index of the parent in the same recording.
    pub parent: u32,
    pub key: Option<u64>,
    pub style: Style,
    pub text: Words,
    pub binds: Vec<(Bound, Site, Target)>,
    pub listeners: Vec<Listener>,
    pub content: Option<Content>,
    pub references: Option<Box<References>>,
    pub input: Option<Box<InputSpec>>,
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
/// The names of one element. A control and the application can both have one.
#[derive(Clone)]
pub(crate) struct References(pub Vec<ElementRef>);

/// Something that a place keeps.
#[derive(Clone)]
pub(crate) struct State {
    /// Contains the place, the key and the type.
    id: u64,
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
fn mix(value: impl Hash) -> u64 {
    let mut hasher = FxHasher::default();
    value.hash(&mut hasher);
    hasher.finish()
}
/// Runs when something appears in a window, or leaves it.
#[derive(Clone)]
pub(crate) struct Hook {
    /// The place of the view or the control.
    pub owner: u64,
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
    states: Vec<State>,
    /// How often each place and each key was used so far.
    uses: FxHashMap<u64, u32>,
    /// The last key of `keep` that no control has taken yet.
    key: Option<u64>,
}
impl Kept {
    /// Counts a use, and returns the number of earlier ones.
    fn count(&mut self, id: u64) -> u32 {
        let uses = self.uses.entry(id).or_default();
        *uses += 1;
        *uses - 1
    }
    fn old(&mut self, id: u64) -> Option<Rc<dyn Any>> {
        // Most runs ask in the order of the last one.
        let (before, after) = self.old.split_at(self.next_old.min(self.old.len()));
        let found = after.iter().position(|s| s.id == id);
        let at = match found {
            Some(at) => before.len() + at,
            None => before.iter().position(|s| s.id == id)?,
        };
        self.next_old = at + 1;
        Some(self.old[at].value.clone())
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
    /// The content of a different variant shares no elements.
    pub(crate) variant: u64,
    /// The variant of the last run.
    pub(crate) last_variant: u64,
}
impl Recorder {
    pub(crate) fn new(states: Vec<State>, around: Around) -> Self {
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
            variant: 0,
            last_variant: 0,
        }
    }
    /// Everything after this belongs to a variant. Another one than last time starts without the
    /// states of the last run.
    pub(crate) fn start_variant(&mut self, variant: u64) {
        self.variant = variant;
        if variant != self.last_variant {
            self.kept.get_mut().old.clear();
        }
    }
    #[track_caller]
    pub(crate) fn add(&mut self, kind: Kind, text: Words) -> &mut Node {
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
            input: None,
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
    /// Makes an element the parent. Returns the former one for [`Self::close`].
    pub(crate) fn open(&mut self, e: u32) -> u32 {
        std::mem::replace(&mut self.parent, e)
    }
    pub(crate) fn close(&mut self, parent: u32) {
        self.parent = parent;
    }
    /// A recorder for the template of a list.
    pub(crate) fn template(&self) -> Self {
        Self::new(Vec::new(), self.around.clone())
    }
    /// The states of this run, for the next one.
    pub(crate) fn take_states(&mut self) -> Vec<State> {
        std::mem::take(&mut self.kept.get_mut().states)
    }
    #[track_caller]
    pub(crate) fn keep<S: Clone + 'static>(
        &self,
        owner: u64,
        key: impl Hash,
        init: impl FnOnce() -> S,
    ) -> S {
        let key = crate::source::hash(key);
        let mut id = mix((owner, key, TypeId::of::<S>()));
        let uses = self.kept.borrow_mut().count(id);
        if uses > 0 {
            report(
                Site::here(),
                "`ui.keep` got the same key and type twice in one part. The later one keeps \
                 something of its own, which it finds by its order. Give it another key",
            );
            id = mix((id, uses));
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
        around: u64,
        key: Option<u64>,
        kind: impl Hash,
        line: &Location<'_>,
    ) -> (u64, u32) {
        let id = match key {
            Some(key) => mix((around, kind, 1u8, key)),
            None => mix((around, kind, 0u8, line.file(), line.line(), line.column())),
        };
        let uses = self.kept.get_mut().count(id);
        (mix((id, uses)), uses)
    }
    /// The place of a control that `ui.add` shows, and whether only its order tells it apart from
    /// others.
    #[track_caller]
    pub(crate) fn added<C>(&mut self, around: u64, key: Option<u64>) -> (u64, bool) {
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
    pub(crate) fn control<S: 'static>(&mut self, around: u64, value: S) -> Entity<S> {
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
pub trait Property<T> {
    /// Converts it.
    fn prop(self) -> Prop<T>;
}
/// What fills a box: a color, a value with one, or a [`Gradient`](crate::Gradient).
pub trait Background {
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
impl<T: Property<Paint>> Background for T {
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
pub trait IntoText {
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
/// The text of an input: a [`Value`] that it writes, or a text that only `on_change` changes.
pub trait InputText {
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
fn show(value: &impl fmt::Display, out: &mut Out) -> Setting {
    // Only a `Display` that reports an error of its own gets here.
    write!(out, "{value}").expect("formatting a value works");
    Setting::Text
}
impl<T: fmt::Display + 'static> IntoText for &Value<T> {
    fn text(self) -> TextSource {
        let value = self.clone();
        TextSource::Bound(Rc::new(move |out| value.with(|v| show(v, out))))
    }
}
impl<T: fmt::Display + 'static> IntoText for &Derived<T> {
    fn text(self) -> TextSource {
        let value = self.clone();
        TextSource::Bound(Rc::new(move |out| value.with(|v| show(v, out))))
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
