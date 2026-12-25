//! What a view, a part or a row wrote, before it changes any element.
//!
//! A run first fills a [`Recorder`]. Only then the elements are compared and changed. So a panic
//! in the middle of a run leaves everything as it was.
use crate::{
    each::RowSet,
    edit::InputSpec,
    entity::Place,
    input::{EventState, On},
    movable::Movable,
    popup::PopupSpec,
    refs::ElementRef,
    scene::Paint,
    style::Style,
    tree::Kind,
    value::{Derived, Map, Value},
    words::{Out, Words},
};
use std::{
    any::{Any, TypeId},
    fmt::{self, Write},
    hash::{DefaultHasher, Hash, Hasher},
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

/// The result of a binding.
#[derive(Clone, Copy, Debug)]
pub enum Setting {
    /// The text is in the buffer.
    Text,
    Width(f32),
    Height(f32),
    WidthFraction(f32),
    HeightFraction(f32),
    Background(Paint),
    Color(Paint),
    BorderColor(Paint),
    Opacity(f32),
    Translate([f32; 2]),
    Offset([f32; 2]),
    Disabled(bool),
    FontSize(f32),
    LineHeight(f32),
    Radius(f32),
    Border(f32),
}
impl Setting {
    /// Writes everything but the text.
    pub(crate) fn apply(self, style: &mut Style) {
        use crate::style::Length;
        match self {
            Self::Text => {}
            Self::Width(w) => style.layout.size[0] = Length::new(Length::FIXED, w),
            Self::Height(h) => style.layout.size[1] = Length::new(Length::FIXED, h),
            Self::WidthFraction(part) => {
                style.layout.size[0] = Length::new(Length::FRACTION, part);
            }
            Self::HeightFraction(part) => {
                style.layout.size[1] = Length::new(Length::FRACTION, part);
            }
            Self::Background(paint) => style.look.background = paint,
            Self::Color(paint) => style.look.color = paint,
            Self::BorderColor(paint) => style.look.border_color = paint,
            Self::Opacity(opacity) => style.look.opacity = opacity,
            Self::Translate(by) => style.look.translate = by,
            Self::Offset(offset) => style.layout.offset = offset,
            Self::Disabled(disabled) => style.look.disabled = disabled.into(),
            Self::FontSize(size) => style.layout.font_size = size,
            Self::LineHeight(factor) => style.layout.line_height = factor,
            Self::Radius(radius) => style.look.radius = radius,
            Self::Border(width) => style.look.border = width,
        }
    }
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
    pub call: Call,
}
#[derive(Clone)]
pub(crate) enum Content {
    /// A view. It runs once, and what it reads does not matter.
    Build(Fill),
    Part(Fill),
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
    pub binds: Vec<(Bound, Site)>,
    pub listeners: Vec<Listener>,
    pub content: Option<Content>,
    pub reference: Option<ElementRef>,
    pub input: Option<Box<InputSpec>>,
    pub site: Site,
}

#[derive(Clone)]
pub(crate) struct State {
    /// Scope, key and type.
    key: (u32, u64, TypeId),
    value: Rc<dyn Any>,
}
/// Runs when something appears in a window, or leaves it.
#[derive(Clone)]
pub(crate) struct Hook {
    /// [`Place::owner`] of the view or the control.
    pub owner: u64,
    pub leaves: bool,
    pub call: Rc<dyn Fn()>,
}
/// Collects elements in the order of the calls, parents before their children.
pub struct Recorder {
    pub(crate) nodes: Vec<Node>,
    parent: u32,
    /// States of the last run.
    old: Vec<State>,
    pub(crate) states: Vec<State>,
    pub(crate) hooks: Vec<Hook>,
    /// [`Place::owner`] of the controls so far.
    controls: Vec<u64>,
    /// The last key of `keep` that no control has taken yet.
    key: Option<u64>,
    pub(crate) window_size: Value<[f32; 2]>,
    /// The content of a different variant shares no elements.
    pub(crate) variant: u64,
    /// The variant of the last run.
    pub(crate) last_variant: u64,
}
impl Recorder {
    pub(crate) fn new(states: Vec<State>, window_size: Value<[f32; 2]>) -> Self {
        Self {
            nodes: Vec::new(),
            parent: NO_PARENT,
            old: states,
            states: Vec::new(),
            hooks: Vec::new(),
            controls: Vec::new(),
            key: None,
            window_size,
            variant: 0,
            last_variant: 0,
        }
    }
    /// Everything after this belongs to a variant. Another one than last time starts without the
    /// states of the last run.
    pub(crate) fn start_variant(&mut self, variant: u64) {
        self.variant = variant;
        if variant != self.last_variant {
            self.old.clear();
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
            reference: None,
            input: None,
            site: Site::here(),
        });
        self.last()
    }
    /// The element that a builder changes.
    pub(crate) fn last(&mut self) -> &mut Node {
        self.nodes
            .last_mut()
            .expect("a builder exists only after its element")
    }
    /// Makes the last element the parent. Returns the former one for [`Self::close`].
    pub(crate) fn open(&mut self) -> u32 {
        std::mem::replace(&mut self.parent, self.nodes.len() as u32 - 1)
    }
    pub(crate) fn close(&mut self, parent: u32) {
        self.parent = parent;
    }
    /// A recorder for the template of a list.
    pub(crate) fn template(&self) -> Self {
        Self::new(Vec::new(), self.window_size.clone())
    }
    pub(crate) fn keep<S: Clone + 'static>(
        &mut self,
        scope: u32,
        key: impl Hash,
        init: impl FnOnce() -> S,
    ) -> S {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let key = (scope, hasher.finish(), TypeId::of::<S>());
        assert!(
            !self.states.iter().any(|s| s.key == key),
            "`ui.keep` got the same key and type twice in one part"
        );
        let old = self.old.iter().find(|s| s.key == key);
        let value = old.map_or_else(|| Rc::new(init()) as Rc<dyn Any>, |s| s.value.clone());
        let kept = value
            .downcast_ref::<S>()
            .expect("the key contains the type")
            .clone();
        self.key = Some(key.1);
        self.states.push(State { key, value });
        kept
    }
    /// The place of the next control. A key of `keep` directly before it finds it again in the
    /// next run. Without one, its type and its order do.
    pub(crate) fn control(&mut self, around: Place, kind: TypeId) -> Place {
        let mut hasher = DefaultHasher::new();
        (around.owner, kind, self.key.take()).hash(&mut hasher);
        let mut owner = hasher.finish();
        while self.controls.contains(&owner) {
            owner = owner.wrapping_add(1);
        }
        self.controls.push(owner);
        Place {
            scope: around.scope,
            owner,
        }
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
/// What a builder accepts for a property: a fixed value, a [`Value`], a [`Derived`] or a
/// [`Map`]. Values can be borrowed or moved.
pub trait Property<T> {
    /// Converts it.
    fn prop(self) -> Prop<T>;
}
macro_rules! fixed {
    ($($t:ty),*) => {$(impl Property<$t> for $t {
        fn prop(self) -> Prop<$t> { Prop::Fixed(self) }
    })*};
}
fixed!(f32, [f32; 2], Paint, bool);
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
impl<T> Property<T> for Map<T> {
    fn prop(self) -> Prop<T> {
        Prop::Bound(self.0)
    }
}

/// A text for [`IntoText`].
pub enum TextSource {
    Fixed(Words),
    Bound(Run),
}
/// What a label accepts: a text, formatted arguments, a [`Value`], a [`Derived`] or a [`Map`].
/// Values can be borrowed or moved.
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
impl InputText for Map<String> {
    fn source(self) -> (TextSource, InputSpec) {
        (self.text(), InputSpec::default())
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
impl<T: fmt::Display + 'static> IntoText for Map<T> {
    fn text(self) -> TextSource {
        TextSource::Bound(Rc::new(move |out| show(&(self.0)(), out)))
    }
}
