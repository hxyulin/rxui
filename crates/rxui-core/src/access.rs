//! What elements tell assistive technology, such as a screen reader.
//!
//! Most of it is derived: a button has the name of its text, and a field that of the label before
//! it. An element only stores what the application writes. Functions among it do not run before
//! assistive technology asks for the tree, so they cost nothing without it. The tree itself needs
//! the feature `accessibility`.
#![cfg_attr(
    not(feature = "accessibility"),
    expect(
        dead_code,
        reason = "without the tree, nobody reads what elements store"
    )
)]
#[cfg(feature = "accessibility")]
mod action;
#[cfg(feature = "accessibility")]
pub use action::SemanticAction;
#[cfg(feature = "accessibility")]
mod describe;
pub(crate) mod meaning;
pub(crate) use meaning::Facts;
#[cfg(feature = "accessibility")]
pub(crate) mod tree;

use crate::{
    each::{RowGet, RowText},
    entity::Cx,
    follow::Follower,
    list::Row,
    record::{Node, Prop, PropOf, Setting, Site, Text, TextSource, push_few},
    refs::{ElementRef, in_window},
    text_target::TextTarget,
    tree::{Kind, NONE, Tree},
    view::{AnyUi, Element, RowUi, Ui, kinds},
    words::Out,
};
use rustc_hash::FxHashMap;
use std::{fmt, rc::Rc};
#[cfg(feature = "accessibility")]
pub(crate) use tree::AccessTree;

/// What an element is for its user. [`TestUi`](crate::TestUi) finds elements by it, and
/// assistive technology says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
#[non_exhaustive]
pub enum Role {
    /// Without a meaning, such as a row that only arranges others. Assistive technology sees only
    /// what is inside.
    Container,
    Group,
    Form,
    Heading,
    Label,
    /// A part of a text that opens something.
    Link,
    Image,
    Video,
    /// Something drawn, with items inside.
    Canvas,
    Button,
    CheckBox,
    Switch,
    RadioButton,
    RadioGroup,
    Slider,
    Splitter,
    /// How far something is.
    Progress,
    TextInput,
    /// An input with several lines.
    TextArea,
    /// An input that shows dots.
    PasswordInput,
    /// A text input with a popup.
    ComboBox,
    ScrollArea,
    List,
    ListItem,
    /// A list with a selected row.
    ListBox,
    Option,
    Tree,
    TreeItem,
    Table,
    TableRow,
    TableCell,
    ColumnHeader,
    TabList,
    Tab,
    TabPanel,
    Toolbar,
    /// A row with the titles of menus.
    MenuBar,
    Menu,
    MenuItem,
    /// Content next to an element, above everything else.
    Popup,
    Dialog,
    /// An advisory message.
    Status,
    /// An important message.
    Alert,
}
/// How a changed text is announced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Live {
    /// When the screen reader has nothing else to say.
    Polite,
    /// At once.
    Assertive,
}
/// The state of a check box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Checked {
    #[default]
    No,
    Yes,
    Mixed,
}
impl From<bool> for Checked {
    fn from(checked: bool) -> Self {
        if checked { Self::Yes } else { Self::No }
    }
}

/// One property. The text of the first three is in the buffer.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fact {
    Label,
    Description,
    Tooltip,
    Value,
    Checked(Checked),
    Selected(bool),
    Active(bool),
    Expanded(Option<bool>),
    Number(f64),
    Level(u32),
    Invalid(bool),
    Hidden(bool),
}
#[derive(Clone)]
pub(crate) enum FactRun {
    /// The same for all rows, if it is in a row.
    Shared(Rc<dyn Fn(&mut Out) -> Fact>),
    /// Number of the function in the [`crate::each::RowSet`].
    Row(u16),
}
type ItemsRun = Rc<dyn Fn(&mut AccessibilityItems)>;
/// Everything that an application wrote for one element.
#[derive(Clone, Default)]
pub(crate) struct Access {
    pub role: Option<Role>,
    pub live: Option<Live>,
    pub level: Option<u32>,
    pub is_modal: bool,
    /// Rows with this can be selected, so their list is a list box.
    pub is_selectable: bool,
    /// Least and largest number, and a step.
    pub range: Option<[f64; 3]>,
    pub labelled_by: Option<ElementRef>,
    pub controls: Option<ElementRef>,
    /// Whether one of the functions says the name.
    pub is_named: bool,
    /// Whether one of them says the tooltip.
    pub has_tooltip: bool,
    pub facts: Vec<(FactRun, Site)>,
    pub items: Option<ItemsRun>,
    // Only link the DOM bridge into applications that describe a drawing.
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    pub dom_items: Option<fn(&wasm_bindgen::JsValue, &Access)>,
    pub change: Option<Rc<dyn Fn(f64)>>,
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    pub dom_commit: Option<Rc<dyn Fn()>>,
    pub press: Option<Rc<dyn Fn(u32)>>,
    /// The element takes typed text.
    pub text: Option<TextTarget>,
}

impl Access {
    fn note(&mut self, fact: Fact) {
        self.is_named |= matches!(fact, Fact::Label);
        self.has_tooltip |= matches!(fact, Fact::Tooltip);
    }
}

/// A part of an element that draws itself. See [`Element::accessibility_items`].
#[derive(Clone, Debug, PartialEq)]
pub struct AccessibilityItem {
    pub(crate) key: u32,
    pub(crate) role: Role,
    pub(crate) rect: [f32; 4],
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) selected: Option<bool>,
    pub(crate) can_press: bool,
}
impl AccessibilityItem {
    /// The name.
    pub fn label(&mut self, label: impl Into<String>) -> &mut Self {
        self.label = label.into();
        self
    }
    /// The value beside the name.
    pub fn value(&mut self, value: impl Into<String>) -> &mut Self {
        self.value = value.into();
        self
    }
    /// Whether it is selected. AccessibilityItems without a call of this cannot be.
    pub fn selected(&mut self, selected: bool) -> &mut Self {
        self.selected = Some(selected);
        self
    }
    /// Lets [`Element::on_accessibility_press`] get this item.
    pub fn pressable(&mut self) -> &mut Self {
        self.can_press = true;
        self
    }
}
/// Collects the parts of an element that draws itself.
#[derive(Debug, Default)]
pub struct AccessibilityItems {
    pub(crate) size: [f32; 2],
    pub(crate) all: Vec<AccessibilityItem>,
    pub(crate) active: Option<u32>,
}
impl AccessibilityItems {
    /// Width and height of the element.
    pub fn size(&self) -> [f32; 2] {
        self.size
    }
    /// Adds a part. `key` names it as long as it exists. `rect` is left, top, width and height
    /// from the top left of the element.
    ///
    /// # Panics
    /// If `key` is 2^29 or larger. A key that is used twice is ignored the second time.
    pub fn add(&mut self, key: u32, role: Role, rect: [f32; 4]) -> &mut AccessibilityItem {
        assert!(key < 1 << 29, "the key {key} of an item is too large");
        self.all.push(AccessibilityItem {
            key,
            role,
            rect,
            label: String::new(),
            value: String::new(),
            selected: None,
            can_press: false,
        });
        self.all.last_mut().expect("it was just added")
    }
    /// The part that a screen reader reads while the element has the keyboard focus.
    pub fn active(&mut self, key: u32) {
        self.active = Some(key);
    }
}

/// What the elements know about assistive technology.
#[derive(Default)]
pub(crate) struct Changes {
    /// Elements that changed, with [`CHILDREN`] if their children did. None while nobody uses it.
    pub queue: Option<Vec<u32>>,
    /// The birth number of the functions of each element, and the signature of what they read.
    /// All windows share this and [`Self::written`].
    pub signatures: FxHashMap<u32, (u32, u32)>,
    /// What the application wrote for elements that are not in rows. Few have something, so this
    /// is not in [`crate::tree::Extra`], where each element would pay for it. That of a popup or a
    /// dialog is with the group that holds it.
    pub written: FxHashMap<u32, Rc<Access>>,
}
impl Changes {
    /// Whether functions still follow what they read with this number.
    pub fn follows(&self, f: Follower) -> bool {
        self.signatures
            .get(&f.element)
            .is_some_and(|s| s.0 == f.birth)
    }
    /// Forgets an element that is gone.
    #[inline]
    pub fn forget(&mut self, e: u32) {
        if !self.written.is_empty() {
            self.written.remove(&e);
        }
        if !self.signatures.is_empty() {
            self.signatures.remove(&e);
        }
    }
}
/// Marks an element in the queue whose children changed. Elements have smaller numbers.
pub(crate) const CHILDREN: u32 = 1 << 31;

impl Tree {
    /// Notes that an element changed, if assistive technology is active.
    #[inline]
    pub fn note(&mut self, e: u32) {
        if self.access.queue.is_some() {
            self.note_now(e);
        }
    }
    #[cold]
    #[inline(never)]
    fn note_now(&mut self, e: u32) {
        if let Some(queue) = &mut self.access.queue {
            queue.push(e);
        }
    }
    /// Notes that a parent got a child, or lost one.
    #[inline]
    pub fn note_children(&mut self, parent: u32) {
        if self.access.queue.is_some() {
            self.note_children_now(parent);
        }
    }
    #[cold]
    #[inline(never)]
    fn note_children_now(&mut self, mut parent: u32) {
        if self.heads[parent as usize].kind == Kind::Group {
            parent = self.parent(parent);
        }
        if parent == NONE {
            return;
        }
        // An element without children is perhaps only decoration, which its parent leaves out.
        let around = self.parent(parent);
        if let Some(queue) = &mut self.access.queue {
            queue.push(parent | CHILDREN);
            if around != NONE {
                queue.push(around | CHILDREN);
            }
        }
    }
    /// Notes the element that a popup is next to.
    pub fn note_anchor(&mut self, holder: u32) {
        if self.access.queue.is_some() {
            self.note(self.anchor(holder));
        }
    }
    /// Notes an element and everything inside, also in its popups.
    pub fn note_all(&mut self, e: u32) {
        if self.access.queue.is_none() {
            return;
        }
        self.note(e);
        let mut child = self.links[e as usize].first;
        while child != NONE {
            self.note_all(child);
            child = self.links[child as usize].next;
        }
        if let Some(popup) = self.popup_of(e) {
            self.note_all(popup);
        }
    }
}

fn access(node: &mut Node) -> &mut Access {
    Rc::make_mut(node.access.get_or_insert_default())
}
fn text_fact(text: Text, fact: Fact) -> FactRun {
    FactRun::Shared(match text.0 {
        TextSource::Fixed(words) => Rc::new(move |out| {
            out.push(words.as_str()).expect("a buffer takes any text");
            fact
        }),
        TextSource::Bound(run) => Rc::new(move |out| {
            let Setting::Text = run.run(out) else {
                unreachable!("a text gives a text")
            };
            fact
        }),
    })
}
fn fact<T: Clone + 'static>(value: Prop<T>, make: fn(T) -> Fact) -> FactRun {
    FactRun::Shared(match value.0 {
        PropOf::Fixed(value) => Rc::new(move |_| make(value.clone())),
        PropOf::Bound(f) => Rc::new(move |_| make(f())),
    })
}

/// An element kind with its own place in the layout. Groups such as `ui.part` have none.
///
/// Use `K: kinds::Placed` in helpers that set a tooltip or accessibility label on
/// an `Element<'_, U, K>`. Only RXUI implements this trait.
pub trait Placed: crate::seal::Sealed {}
impl Placed for kinds::Line {}
impl crate::seal::Sealed for kinds::Line {}
impl Placed for kinds::Wrap {}
impl crate::seal::Sealed for kinds::Wrap {}
impl Placed for kinds::Stack {}
impl crate::seal::Sealed for kinds::Stack {}
impl Placed for kinds::Block {}
impl crate::seal::Sealed for kinds::Block {}
impl Placed for kinds::Label {}
impl Placed for kinds::Image {}
impl crate::seal::Sealed for kinds::Image {}
impl Placed for kinds::Icon {}
impl crate::seal::Sealed for kinds::Icon {}
impl crate::seal::Sealed for kinds::Label {}
impl Placed for kinds::Button {}
impl crate::seal::Sealed for kinds::Button {}
impl Placed for kinds::Input {}
impl crate::seal::Sealed for kinds::Input {}
impl Placed for kinds::TextArea {}
impl crate::seal::Sealed for kinds::TextArea {}
impl Placed for kinds::Scroll {}
impl crate::seal::Sealed for kinds::Scroll {}
impl Placed for kinds::CanvasLayers {}
impl crate::seal::Sealed for kinds::CanvasLayers {}
impl Placed for kinds::Area {}
impl crate::seal::Sealed for kinds::Area {}
impl Placed for kinds::List {}
impl crate::seal::Sealed for kinds::List {}
impl Placed for kinds::Popup {}
impl crate::seal::Sealed for kinds::Popup {}
impl Placed for kinds::Overlay {}
impl crate::seal::Sealed for kinds::Overlay {}
impl Placed for kinds::Dialog {}
impl crate::seal::Sealed for kinds::Dialog {}
impl Placed for kinds::Control {}
impl crate::seal::Sealed for kinds::Control {}

macro_rules! texts {
    ($($(#[$doc:meta])+ $name:ident $fact:ident;)*) => {$(
        $(#[$doc])+
        #[track_caller]
        pub fn $name(mut self, text: impl Into<Text>) -> Self {
            self.access().note(Fact::$fact);
            self.say(Fact::$fact, text_fact(text.into(), Fact::$fact))
        }
    )*};
}
macro_rules! states {
    ($($(#[$doc:meta])+ $name:ident $t:ty, $make:expr;)*) => {$(
        $(#[$doc])+
        #[track_caller]
        pub fn $name(self, value: impl Into<Prop<$t>>) -> Self {
            let make: fn($t) -> Fact = $make;
            self.say(make(<$t>::default()), fact(value.into(), make))
        }
    )*};
}
/// What assistive technology gets. Functions and values here run only while it is active.
impl<U: AnyUi, K: Placed> Element<'_, U, K> {
    pub(crate) fn access(&mut self) -> &mut Access {
        access(self.node())
    }
    #[track_caller]
    fn fact(mut self, fact: FactRun) -> Self {
        push_few(&mut self.access().facts, 2, (fact, Site::here()));
        self
    }
    /// Adds one fact. What is said about the value of a control belongs to its input, if it has one:
    /// the frame around an input has no focus, so nobody would hear it there.
    #[track_caller]
    fn say(mut self, what: Fact, run: FactRun) -> Self {
        if !matches!(what, Fact::Invalid(_) | Fact::Description) {
            return self.fact(run);
        }
        let nodes = self.nodes_inside();
        let is_frame = nodes[0].access.as_ref().is_none_or(|a| a.role.is_none());
        let input = nodes.iter().position(|n| n.kind == Kind::Input);
        match input.filter(|_| is_frame) {
            Some(at) => push_few(&mut access(&mut nodes[at]).facts, 2, (run, Site::here())),
            None => return self.fact(run),
        }
        self
    }
    /// What the element is. Without this, its kind decides.
    pub fn accessibility_role(mut self, role: Role) -> Self {
        self.access().role = Some(role);
        self
    }
    texts! {
        /// The name, for elements without a text that says it, such as a button with an icon.
        /// [`TestUi::unnamed`](crate::TestUi::unnamed) finds what needs one.
        accessibility_label Label;
        /// Help beside the name.
        accessibility_description Description;
        /// The value of a control that is not a text input.
        accessibility_value Value;
        /// A text that shows below the element after the pointer or, by a key, the focus was there
        /// for 600 ms. It is also the description for assistive technology, unless there is another
        /// one. An empty text shows nothing.
        ///
        /// A press, a key and the wheel close it. It gets no pointer and no focus. After one closed,
        /// that of the next element shows at once for a short time. Disabled elements show theirs
        /// too. For more than a text, use [`Ui::hover_card`].
        tooltip Tooltip;
    }
    states! {
        /// Whether a check box, a switch or a radio button is on.
        accessibility_checked Checked, Fact::Checked;
        /// Whether it is chosen among others.
        accessibility_selected bool, Fact::Selected;
        /// Whether the keyboard is here, while another element has the focus: the lit entry of a
        /// menu, a select or a list. Assistive technology reads it if the element with the focus
        /// has the popup that this is in, controls the list or is the list.
        accessibility_active bool, Fact::Active;
        /// Whether what the element opens is open.
        accessibility_expanded bool, |is_open| Fact::Expanded(Some(is_open));
        /// Whether the value cannot be used. For a control with an input inside, such as
        /// a number field, this says it at the input.
        accessibility_invalid bool, Fact::Invalid;
        /// Whether assistive technology skips the element and its content. Everybody else can
        /// still use them.
        accessibility_hidden bool, Fact::Hidden;
    }
    /// The number of a slider or a progress, from `least` to `most`. Assistive technology moves
    /// it by `step`, if there is a listener with [`Self::on_accessibility_change`].
    #[track_caller]
    pub fn accessibility_number(
        mut self,
        value: impl Into<Prop<f32>>,
        [least, most]: [f32; 2],
        step: f32,
    ) -> Self {
        self.access().range = Some([least, most, step].map(f64::from));
        self.fact(fact(value.into(), |v| Fact::Number(f64::from(v))))
    }
    /// The depth of a heading or of an entry of a tree. The first one is 1.
    pub fn accessibility_level(mut self, level: u32) -> Self {
        self.access().level = Some(level);
        self
    }
    /// Announces the text of the element when it changes. The element has to exist before that.
    /// Changes between two frames are announced once.
    pub fn accessibility_live(mut self, live: Live) -> Self {
        self.access().live = Some(live);
        self
    }
    /// Hides everything below the popup that this element is in, or is directly in, while it is
    /// open. This does not keep the keyboard focus inside.
    pub fn accessibility_modal(mut self, is_modal: bool) -> Self {
        self.access().is_modal = is_modal;
        self
    }
    /// The element has the name of another one, anywhere in the window.
    pub fn accessibility_labelled_by(mut self, label: &ElementRef) -> Self {
        self.access().labelled_by = Some(label.clone());
        self
    }
    /// The element changes what another one shows. If that is a list, a screen reader reads its
    /// selected row while this element has the keyboard focus, as in a combobox.
    pub fn accessibility_controls(mut self, other: &ElementRef) -> Self {
        self.access().controls = Some(other.clone());
        self
    }
}
impl<V: 'static, K: Placed> Element<'_, Ui<'_, V>, K> {
    /// Describes the parts of an element that draws itself. `f` runs again when a value that it
    /// reads changes.
    /// In WebDom, use this on a block containing the visual. The host exposes its parts
    /// to assistive technology and gives pressable parts native keyboard controls.
    /// Pointer input goes to the drawing itself.
    pub fn accessibility_items(
        mut self,
        f: impl Fn(&V, &mut AccessibilityItems) + 'static,
    ) -> Self {
        let entity = self.ui().entity().clone();
        self.access().items = Some(Rc::new(move |items| entity.read(|view| f(view, items))));
        #[cfg(all(target_arch = "wasm32", feature = "dom"))]
        {
            self.access().dom_items = Some(crate::dom::items::update);
        }
        self
    }
    /// Assistive technology pressed an item of [`Self::accessibility_items`] with this key.
    pub fn on_accessibility_press(
        mut self,
        f: impl Fn(&mut V, u32, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let entity = self.ui().entity().clone();
        self.access().press = Some(Rc::new(move |key| {
            entity.update_for(None, |view, cx| f(view, key, cx));
        }));
        self
    }
    /// Assistive technology chose another number for [`Self::accessibility_number`]. It is within
    /// the limits.
    pub fn on_accessibility_change(
        mut self,
        f: impl Fn(&mut V, f32, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let entity = self.ui().entity().clone();
        self.access().change = Some(Rc::new(move |number| {
            entity.update_for(None, |view, cx| f(view, number as f32, cx));
        }));
        self
    }
}

/// Computes a property of a row for assistive technology.
pub(crate) enum RowFact<V, T> {
    Text(RowText<V, T>, Fact),
    Bool(RowGet<V, T, bool>, fn(bool) -> Fact),
    Checked(RowGet<V, T, Checked>),
    Number(RowGet<V, T, f32>),
    Level(RowGet<V, T, u32>),
    Expanded(RowGet<V, T, Option<bool>>),
}
impl<V, T> RowFact<V, T> {
    pub fn run(&self, view: &V, row: &Row<T>, out: &mut Out) -> Fact {
        match self {
            Self::Text(f, fact) => {
                f(view, row, out).expect("formatting a text works");
                *fact
            }
            Self::Bool(f, make) => make(f(view, row)),
            Self::Checked(f) => Fact::Checked(f(view, row)),
            Self::Number(f) => Fact::Number(f64::from(f(view, row))),
            Self::Level(f) => Fact::Level(f(view, row)),
            Self::Expanded(f) => Fact::Expanded(f(view, row)),
        }
    }
}
macro_rules! bindings {
    ($($(#[$doc:meta])+ $name:ident $make:expr $(, $mark:ident)?;)* texts: $($(#[$text_doc:meta])+ $text:ident $fact:ident;)*) => {
        /// Properties for assistive technology that a function of the view computes. It runs only
        /// while something reads them, and again when a value that it reads changes.
        impl<V: 'static, K: Placed> Element<'_, Ui<'_, V>, K> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name(self, f: impl Fn(&V) -> bool + 'static) -> Self {
                let entity = self.view().clone();
                let make: fn(bool) -> Fact = $make;
                self.say(make(true), FactRun::Shared(Rc::new(move |_| make(entity.read(&f)))))
            })*
            $($(#[$text_doc])+
            #[track_caller]
            pub fn $text(
                mut self,
                f: impl Fn(&V, &mut Out) -> fmt::Result + 'static,
            ) -> Self {
                self.access().note(Fact::$fact);
                let entity = self.view().clone();
                self.say(Fact::$fact, FactRun::Shared(Rc::new(move |out| {
                    entity
                        .read(|view| f(view, out))
                        .expect("formatting a text works");
                    Fact::$fact
                })))
            })*
            /// See [`Self::accessibility_checked`]. The function gives a `bool` or a [`Checked`].
            #[track_caller]
            pub fn bind_accessibility_checked<C: Into<Checked>>(
                self,
                f: impl Fn(&V) -> C + 'static,
            ) -> Self {
                let entity = self.view().clone();
                self.fact(FactRun::Shared(Rc::new(move |_| {
                    Fact::Checked(entity.read(&f).into())
                })))
            }
            /// See [`Self::accessibility_expanded`]. The function gives a `bool`, or an
            /// `Option<bool>` for an element that does not always open something.
            #[track_caller]
            pub fn bind_accessibility_expanded<O: Into<Option<bool>>>(
                self,
                f: impl Fn(&V) -> O + 'static,
            ) -> Self {
                let entity = self.view().clone();
                self.fact(FactRun::Shared(Rc::new(move |_| {
                    Fact::Expanded(entity.read(&f).into())
                })))
            }
            /// See [`Self::accessibility_number`].
            #[track_caller]
            pub fn bind_accessibility_number(
                mut self,
                f: impl Fn(&V) -> f32 + 'static,
                [least, most]: [f32; 2],
                step: f32,
            ) -> Self {
                self.access().range = Some([least, most, step].map(f64::from));
                let entity = self.view().clone();
                self.fact(FactRun::Shared(Rc::new(move |_| {
                    Fact::Number(f64::from(entity.read(&f)))
                })))
            }
        }
        /// The same for each row.
        impl<V: 'static, T: 'static, K: Placed> Element<'_, RowUi<'_, V, T>, K> {
            #[track_caller]
            fn row_fact(mut self, fact: RowFact<V, T>) -> Self {
                let what = match &fact {
                    RowFact::Text(_, what) => *what,
                    RowFact::Bool(_, make) => make(true),
                    _ => Fact::Value,
                };
                let n = self.ui().add_fact(fact);
                self.say(what, FactRun::Row(n))
            }
            $($(#[$doc])+
            #[track_caller]
            #[allow(unused_mut, reason = "only some of them mark the row")]
            pub fn $name(mut self, f: impl Fn(&V, &Row<T>) -> bool + 'static) -> Self {
                $(self.access().$mark = true;)?
                self.row_fact(RowFact::Bool(Box::new(f), $make))
            })*
            $($(#[$text_doc])+
            #[track_caller]
            pub fn $text(
                mut self,
                f: impl Fn(&V, &Row<T>, &mut Out) -> fmt::Result + 'static,
            ) -> Self {
                self.access().note(Fact::$fact);
                self.row_fact(RowFact::Text(Box::new(f), Fact::$fact))
            })*
            /// See [`Self::accessibility_checked`]. The function gives a `bool` or a [`Checked`].
            #[track_caller]
            pub fn bind_accessibility_checked<C: Into<Checked>>(
                self,
                f: impl Fn(&V, &Row<T>) -> C + 'static,
            ) -> Self {
                self.row_fact(RowFact::Checked(Box::new(move |view, row| f(view, row).into())))
            }
            /// See [`Self::accessibility_expanded`]. The function gives a `bool`, or an
            /// `Option<bool>` for rows of which only some open something.
            #[track_caller]
            pub fn bind_accessibility_expanded<O: Into<Option<bool>>>(
                self,
                f: impl Fn(&V, &Row<T>) -> O + 'static,
            ) -> Self {
                self.row_fact(RowFact::Expanded(Box::new(move |view, row| f(view, row).into())))
            }
            /// See [`Self::accessibility_number`].
            #[track_caller]
            pub fn bind_accessibility_number(
                mut self,
                f: impl Fn(&V, &Row<T>) -> f32 + 'static,
                [least, most]: [f32; 2],
                step: f32,
            ) -> Self {
                self.access().range = Some([least, most, step].map(f64::from));
                self.row_fact(RowFact::Number(Box::new(f)))
            }
            /// See [`Self::accessibility_level`].
            #[track_caller]
            pub fn bind_accessibility_level(self, f: impl Fn(&V, &Row<T>) -> u32 + 'static) -> Self {
                self.row_fact(RowFact::Level(Box::new(f)))
            }
        }
    };
}
bindings! {
    /// See [`Self::accessibility_checked`].
    /// See [`Self::accessibility_selected`]. A list whose rows have this is a list box.
    bind_accessibility_selected Fact::Selected, is_selectable;
    /// See [`Self::accessibility_active`]. A list whose rows have this is a list box.
    bind_accessibility_active Fact::Active, is_selectable;
    /// See [`Self::accessibility_invalid`].
    bind_accessibility_invalid Fact::Invalid;
    /// See [`Self::accessibility_hidden`].
    bind_accessibility_hidden Fact::Hidden;
    texts:
    /// See [`Self::accessibility_label`].
    bind_accessibility_label Label;
    /// See [`Self::accessibility_description`].
    bind_accessibility_description Description;
    /// See [`Self::accessibility_value`].
    bind_accessibility_value Value;
    /// See [`Self::tooltip`].
    bind_tooltip Tooltip;
}

/// Calls a listener of an application for a window.
pub(crate) fn call(window: u16, place: u16, f: impl FnOnce()) {
    in_window(window, place, || {
        f();
        crate::entity::run_deferred();
    });
}
