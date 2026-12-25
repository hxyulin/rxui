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
mod describe;
#[cfg(feature = "accessibility")]
pub(crate) mod tree;

use crate::{
    each::{RowGet, RowText},
    entity::Cx,
    list::Row,
    record::{IntoText, Node, Prop, Property, Setting, TextSource},
    refs::ElementRef,
    refs::in_window,
    tree::{Kind, NONE, Tree},
    view::{Element, RowUi, Surface, Ui, kinds},
    words::Out,
};
use rustc_hash::FxHashMap;
use std::{fmt, rc::Rc};
#[cfg(feature = "accessibility")]
pub(crate) use tree::AccessTree;

/// The binding number of the functions of an element for assistive technology.
pub(crate) const ACCESS: u16 = u16::MAX - 2;

/// What an element is for assistive technology.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
#[non_exhaustive]
pub enum Role {
    Group,
    Form,
    Heading,
    Label,
    Image,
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
    ComboBox,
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
    Menu,
    MenuItem,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(missing_docs, reason = "the names say it")]
pub enum Checked {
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
    Value,
    Checked(Checked),
    Selected(bool),
    Expanded(bool),
    Number(f64),
    Invalid(bool),
    Hidden(bool),
}
#[derive(Clone)]
pub(crate) enum FactRun {
    /// The same for all rows, if it is in a row.
    Shared(Rc<dyn Fn(&mut Out) -> Fact>),
    /// Number of the function in the [`crate::each::RowSet`], which gives a selected state.
    Selected(u16),
    Row(u16),
}
type ItemsRun = Rc<dyn Fn(&mut Items)>;
/// Everything that an application wrote for one element.
#[derive(Clone, Default)]
pub(crate) struct Access {
    pub role: Option<Role>,
    pub live: Option<Live>,
    pub level: Option<u32>,
    pub is_modal: bool,
    /// Least and largest number, and a step.
    pub range: Option<[f64; 3]>,
    pub labelled_by: Option<ElementRef>,
    pub controls: Option<ElementRef>,
    pub facts: Vec<FactRun>,
    pub items: Option<ItemsRun>,
    pub change: Option<Rc<dyn Fn(f64)>>,
    pub press: Option<Rc<dyn Fn(u32)>>,
}
impl Access {
    /// Whether rows with this have a selected state.
    pub fn is_selectable(&self) -> bool {
        self.facts.iter().any(|f| matches!(f, FactRun::Selected(_)))
    }
}

/// A part of an element that draws itself. See [`Element::accessibility_items`].
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub(crate) key: u32,
    pub(crate) role: Role,
    pub(crate) rect: [f32; 4],
    pub(crate) label: String,
    pub(crate) value: String,
    pub(crate) selected: Option<bool>,
    pub(crate) can_press: bool,
}
impl Item {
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
    /// Whether it is selected. Items without a call of this cannot be.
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
pub struct Items {
    pub(crate) all: Vec<Item>,
    pub(crate) active: Option<u32>,
}
impl Items {
    /// Adds a part. `key` names it as long as it exists. `rect` is left, top, width and height
    /// from the top left of the element.
    ///
    /// # Panics
    /// If `key` is 2^29 or larger. A key that is used twice is ignored the second time.
    pub fn add(&mut self, key: u32, role: Role, rect: [f32; 4]) -> &mut Item {
        assert!(key < 1 << 29, "the key {key} of an item is too large");
        self.all.push(Item {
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
    /// What the functions of each element read last. They follow it with the birth number of the
    /// element, so [`crate::window`] knows them as it knows the bindings of rows.
    pub signatures: FxHashMap<u32, u32>,
    /// What the application wrote for elements that are not in rows. Few have something, so this
    /// is not in [`crate::tree::Extra`], where each element would pay for it.
    pub written: FxHashMap<u32, Rc<Access>>,
}
impl Changes {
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
fn text_fact(text: impl IntoText, fact: Fact) -> FactRun {
    FactRun::Shared(match text.text() {
        TextSource::Fixed(words) => Rc::new(move |out| {
            out.push(words.as_str()).expect("a buffer takes any text");
            fact
        }),
        TextSource::Bound(run) => Rc::new(move |out| {
            let Setting::Text = run(out) else {
                unreachable!("a text gives a text")
            };
            fact
        }),
    })
}
fn fact<T: Clone + 'static>(value: impl Property<T>, make: fn(T) -> Fact) -> FactRun {
    FactRun::Shared(match value.prop() {
        Prop::Fixed(value) => Rc::new(move |_| make(value.clone())),
        Prop::Bound(f) => Rc::new(move |_| make(f())),
    })
}

/// Elements with a place of their own. Groups, such as `ui.part`, have none.
pub trait Placed {}
impl Placed for kinds::Line {}
impl Placed for kinds::Stack {}
impl Placed for kinds::Block {}
impl Placed for kinds::Label {}
impl Placed for kinds::Button {}
impl Placed for kinds::Input {}
impl Placed for kinds::Scroll {}
impl Placed for kinds::Area {}

macro_rules! texts {
    ($($(#[$doc:meta])+ $name:ident $fact:ident;)*) => {$(
        $(#[$doc])+
        pub fn $name(self, text: impl IntoText) -> Self {
            self.fact(text_fact(text, Fact::$fact))
        }
    )*};
}
macro_rules! states {
    ($($(#[$doc:meta])+ $name:ident $t:ty, $make:expr;)*) => {$(
        $(#[$doc])+
        pub fn $name(self, value: impl Property<$t>) -> Self {
            self.fact(fact(value, $make))
        }
    )*};
}
/// What assistive technology gets. Functions and values here run only while it is active.
impl<U: Surface, K: Placed> Element<'_, U, K> {
    fn access(&mut self) -> &mut Access {
        access(self.node())
    }
    fn fact(mut self, fact: FactRun) -> Self {
        self.access().facts.push(fact);
        self
    }
    /// What the element is. Without this, its kind decides.
    pub fn accessibility_role(mut self, role: Role) -> Self {
        self.access().role = Some(role);
        self
    }
    texts! {
        /// The name, for elements without a text that says it, such as a button with an icon.
        accessibility_label Label;
        /// Help beside the name.
        accessibility_description Description;
        /// The value of a control that is not a text input.
        accessibility_value Value;
    }
    states! {
        /// Whether a check box, a switch or a radio button is on.
        accessibility_checked bool, |on| Fact::Checked(on.into());
        /// Whether what the element opens is open.
        accessibility_expanded bool, Fact::Expanded;
        /// Whether the value cannot be used.
        accessibility_invalid bool, Fact::Invalid;
        /// Whether assistive technology skips the element and its content. Everybody else can
        /// still use them.
        accessibility_hidden bool, Fact::Hidden;
    }
    /// The number of a slider or a progress, from `least` to `most`. Assistive technology moves
    /// it by `step`, if there is a listener with [`Self::on_accessibility_change`].
    pub fn accessibility_number(
        mut self,
        value: impl Property<f32>,
        [least, most]: [f32; 2],
        step: f32,
    ) -> Self {
        self.access().range = Some([least, most, step].map(f64::from));
        self.fact(fact(value, |v| Fact::Number(f64::from(v))))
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
    pub fn accessibility_items(mut self, f: impl Fn(&V, &mut Items) + 'static) -> Self {
        let entity = self.ui().entity().clone();
        self.access().items = Some(Rc::new(move |items| entity.read(|view| f(view, items))));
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
}
impl<V, T> RowFact<V, T> {
    pub fn run(&self, view: &V, row: &Row<T>, out: &mut Out) -> Fact {
        match self {
            Self::Text(f, fact) => {
                f(view, row, out).expect("formatting a text works");
                *fact
            }
            Self::Bool(f, make) => make(f(view, row)),
        }
    }
}
/// The same for each row. These functions run only while assistive technology is active.
impl<V: 'static, T: 'static, K: Placed> Element<'_, RowUi<'_, V, T>, K> {
    fn row_fact(mut self, fact: RowFact<V, T>) -> Self {
        let n = self.ui().add_fact(fact);
        self.fact(FactRun::Row(n))
    }
    /// Whether the row is selected. A list whose rows have this is a list box.
    pub fn bind_accessibility_selected(
        mut self,
        f: impl Fn(&V, &Row<T>) -> bool + 'static,
    ) -> Self {
        let n = self
            .ui()
            .add_fact(RowFact::Bool(Box::new(f), Fact::Selected));
        self.fact(FactRun::Selected(n))
    }
    /// Whether a check box in the row is on.
    pub fn bind_accessibility_checked(self, f: impl Fn(&V, &Row<T>) -> bool + 'static) -> Self {
        self.row_fact(RowFact::Bool(Box::new(f), |on| Fact::Checked(on.into())))
    }
    /// Whether what the row opens is open.
    pub fn bind_accessibility_expanded(self, f: impl Fn(&V, &Row<T>) -> bool + 'static) -> Self {
        self.row_fact(RowFact::Bool(Box::new(f), Fact::Expanded))
    }
    /// The name.
    pub fn bind_accessibility_label(
        self,
        f: impl Fn(&V, &Row<T>, &mut Out) -> fmt::Result + 'static,
    ) -> Self {
        self.row_fact(RowFact::Text(Box::new(f), Fact::Label))
    }
}

/// Calls a listener of an application for a window.
pub(crate) fn call(window: u16, f: impl FnOnce()) {
    in_window(window, || {
        f();
        crate::entity::run_deferred();
    });
}
