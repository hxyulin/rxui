//! What an application writes: views and builders of elements.
use crate::{
    access::RowFact,
    canvas::Canvas,
    each::{RowBind, RowCall, RowFns, RowPart, TypedRows},
    edit::{InputSpec, TextChange},
    entity::{Cx, Entity, Handler},
    focus::{KeyEvent, RawKeyEvent},
    input::{EventState, On, PointerEvent, WheelEvent},
    list::{ListSource, Row},
    movable::Movable,
    native::{MotionEvent, WindowChange},
    record::{
        Bound, Call, Content, Fill, Hook, InputText, IntoText, Listener, Node, Prop, Property,
        Recorder, Run, Setting, Site, Slot, TextSource,
    },
    refs::ElementRef,
    scene::{Paint, VideoId},
    source::hash,
    style::{Align, Justify, Length, Look},
    tree::Kind,
    words::{Out, Words},
};
use std::{any::TypeId, fmt, hash::Hash, marker::PhantomData, rc::Rc};

/// Something that an application shows.
pub trait View: Sized + 'static {
    /// Creates the elements, once for each place where the view is shown.
    ///
    /// A plain field that is read here does not update the screen. Use a [`Value`](crate::Value), or read it
    /// in [`Ui::part`].
    fn build(&self, ui: &mut Ui<'_, Self>);
}

/// Something that takes elements: [`Ui`] or [`RowUi`].
pub trait Surface {
    #[doc(hidden)]
    fn recorder(&mut self) -> &mut Recorder;
    #[doc(hidden)]
    fn bind(&mut self, run: Run, site: SiteOf);
}
/// Hides the private type in [`Surface`].
pub struct SiteOf(Site);

/// Creates the elements of a view or a part of it.
pub struct Ui<'a, V: 'static> {
    rec: &'a mut Recorder,
    entity: &'a Entity<V>,
}
impl<V> fmt::Debug for Ui<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ui")
    }
}
/// Records the row of a list once. All functions get the current row as an argument. What they
/// capture is shared by all rows.
pub struct RowUi<'a, V: 'static, T: 'static> {
    rec: &'a mut Recorder,
    fns: &'a mut RowFns<V, T>,
    /// The templates of the variants so far. None inside of a variant.
    variants: Option<&'a mut Vec<Vec<Node>>>,
}
impl<V, T> fmt::Debug for RowUi<'_, V, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RowUi")
    }
}
impl<V> Surface for Ui<'_, V> {
    fn recorder(&mut self) -> &mut Recorder {
        self.rec
    }
    fn bind(&mut self, run: Run, site: SiteOf) {
        self.rec.last().binds.push((Bound::View(run), site.0));
    }
}
impl<V, T> Surface for RowUi<'_, V, T> {
    fn recorder(&mut self) -> &mut Recorder {
        self.rec
    }
    fn bind(&mut self, run: Run, site: SiteOf) {
        self.bind_row(RowBind::Shared(run), site.0);
    }
}
impl<V, T> RowUi<'_, V, T> {
    fn bind_row(&mut self, bind: RowBind<V, T>, site: Site) {
        count(self.fns.binds.len());
        self.fns.binds.push(bind);
        self.rec.last().binds.push((Bound::Row, site));
    }
    fn listen_row(&mut self, on: On, capture: bool, listener: RowCall<V, T>) {
        let n = count(self.fns.listeners.len());
        self.fns.listeners.push(listener);
        self.rec.last().listeners.push(Listener {
            on,
            capture,
            call: Call::Row(n),
        });
    }
}
fn count(n: usize) -> u16 {
    // The two highest numbers have a meaning of their own.
    assert!(n < 65_000, "a row has too many functions");
    n as u16
}

/// The kinds of elements, for [`Element`].
pub mod kinds {
    macro_rules! kinds {
        ($($(#[$doc:meta])* $name:ident),*) => {$(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $name;
        )*};
    }
    kinds!(
        /// Children side by side or below each other.
        Line,
        /// Children above each other.
        Stack,
        /// A decorated area without children.
        Block,
        /// A text.
        Label,
        /// A text that can be pressed.
        Button,
        /// A text that can be edited.
        Input,
        /// A scroll area.
        Scroll,
        /// An area whose size decides the content, or a list.
        Area,
        /// A group without a place of its own.
        Group,
        /// Content next to an element, above everything else.
        Popup,
        /// Content in the middle of the window, which has to be finished first.
        Dialog
    );
}
/// The builder of an element. `K` is one of [`kinds`], and methods that only make sense for one
/// kind exist only there.
pub struct Element<'u, U: Surface, K> {
    ui: &'u mut U,
    kind: PhantomData<K>,
}
impl<U: Surface, K> fmt::Debug for Element<'_, U, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(std::any::type_name::<K>())
    }
}

#[track_caller]
fn add(rec: &mut Recorder, kind: Kind) -> &mut Node {
    rec.add(kind, Words::EMPTY)
}
#[track_caller]
fn add_text(ui: &mut dyn Surface, kind: Kind, text: TextSource) {
    match text {
        TextSource::Fixed(words) => {
            ui.recorder().add(kind, words);
        }
        TextSource::Bound(run) => {
            add(ui.recorder(), kind);
            ui.bind(run, SiteOf(Site::here()));
        }
    }
}
macro_rules! constructors {
    ($($(#[$doc:meta])+ $name:ident $kind:ident $tree:ident;)*) => {$(
        $(#[$doc])+
        #[track_caller]
        pub fn $name(&mut self) -> Element<'_, Self, kinds::$kind> {
            add(self.rec, Kind::$tree);
            self.element()
        }
    )*};
}
macro_rules! elements {
    () => {
        constructors! {
            /// Children side by side.
            row Line Row;
            /// Children below each other.
            column Line Column;
            /// Children above each other, each with an alignment and an offset.
            stack Stack Stack;
            /// A decorated area without children.
            block Block Stack;
            /// Room that takes all that is left in a row or column.
            spacer Block Spacer;
            /// An area that scrolls its children, which are below each other.
            scroll Scroll Scroll;
        }
        /// A text in one line.
        #[track_caller]
        pub fn label(&mut self, text: impl IntoText) -> Element<'_, Self, kinds::Label> {
            add_text(self, Kind::Label, text.text());
            self.element()
        }
        /// A text that can be pressed.
        #[track_caller]
        pub fn button(&mut self, text: impl IntoText) -> Element<'_, Self, kinds::Button> {
            add_text(self, Kind::Button, text.text());
            self.element()
        }
        /// Children above each other on a canvas of a fixed size, which is scaled to the room
        /// there is. A new scale lays out nothing.
        #[track_caller]
        pub fn fit(&mut self, canvas: [f32; 2]) -> Element<'_, Self, kinds::Stack> {
            add(self.rec, Kind::Fit).style.layout.canvas = canvas;
            self.element()
        }
        /// The current picture of a stream, which the backend has. It takes the room that is
        /// left, and the picture keeps its aspect in it. A new picture runs nothing here.
        #[track_caller]
        pub fn video(&mut self, video: VideoId) -> Element<'_, Self, kinds::Block> {
            add(self.rec, Kind::Video).style.look.video = video.0;
            self.element()
        }
        fn element<K>(&mut self) -> Element<'_, Self, K> {
            Element {
                ui: self,
                kind: PhantomData,
            }
        }
    };
}

impl<'a, V: 'static> Ui<'a, V> {
    pub(crate) fn new(rec: &'a mut Recorder, entity: &'a Entity<V>) -> Self {
        Self { rec, entity }
    }
    elements!();

    /// A text that `f` writes. It runs again when a value that it reads changes.
    #[track_caller]
    pub fn text(
        &mut self,
        f: impl Fn(&V, &mut Out) -> fmt::Result + 'static,
    ) -> Element<'_, Self, kinds::Label> {
        let run = self.writes(f);
        add_text(self, Kind::Label, TextSource::Bound(run));
        self.element()
    }
    fn writes(&self, f: impl Fn(&V, &mut Out) -> fmt::Result + 'static) -> Run {
        let entity = self.entity.clone();
        Rc::new(move |out| {
            entity
                .peek(|view| f(view, out))
                .expect("formatting a text works");
            Setting::Text
        })
    }
    /// An input whose text `f` writes, like [`Self::text`]. Only [`Element::on_change`] can change
    /// it.
    #[track_caller]
    pub fn text_input_with(
        &mut self,
        f: impl Fn(&V, &mut Out) -> fmt::Result + 'static,
    ) -> Element<'_, Self, kinds::Input> {
        let run = self.writes(f);
        add_text(self, Kind::Input, TextSource::Bound(run));
        self.rec.last().input = Some(Box::default());
        self.element()
    }
    #[track_caller]
    pub(crate) fn group<K>(&mut self, content: Content) -> Element<'_, Self, K> {
        add(self.rec, Kind::Group).content = Some(content);
        self.element()
    }
    /// Shows another view here. One view can be shown in several places.
    #[track_caller]
    pub fn view<W: View>(&mut self, view: &Entity<W>) -> Element<'_, Self, kinds::Group> {
        let key = u64::from(view.id());
        let mut group: Element<'_, Self, kinds::Group> = self.group(Content::Build(build(view)));
        // Another view must not get the elements of this one.
        group.node().key = Some(key);
        group
    }
    /// Shows a movable here, and takes it from the place where it was. If several places ask for the
    /// same one, the last to run has it, and the others show nothing.
    ///
    /// It behaves like [`Self::stack`] in the layout.
    #[track_caller]
    pub fn movable(&mut self, movable: &Movable) -> Element<'_, Self, kinds::Group> {
        let key = u64::from(movable.id());
        let mut group = self.group(Content::Movable(movable.clone()));
        group.node().key = Some(key);
        group
    }
    /// A text in one line that can be edited. Without [`Element::on_change`], it writes the
    /// value that it shows.
    #[track_caller]
    pub fn text_input(&mut self, text: impl InputText) -> Element<'_, Self, kinds::Input> {
        let (text, spec) = text.source();
        add_text(self, Kind::Input, text);
        self.rec.last().input = Some(Box::new(spec));
        self.element()
    }
    /// Runs `f` again when a value, a view or a list that it reads changes, or after
    /// `cx.notify()`. Only differences change the elements.
    #[track_caller]
    pub fn part(
        &mut self,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let entity = self.entity.clone();
        self.group(Content::Part(Rc::new(move |rec| {
            entity.read(|view| f(view, &mut Ui::new(rec, &entity)));
        })))
    }
    /// Shows content while `condition` is true. The content runs again only if the result
    /// changes, or like a part for what it reads itself.
    ///
    /// The condition follows the values that it reads. A plain field needs [`Self::part`].
    #[track_caller]
    pub fn when(
        &mut self,
        condition: impl Fn(&V) -> bool + 'static,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let (entity, view) = (self.entity.clone(), self.entity.clone());
        let condition = Rc::new(move || view.peek(&condition));
        let fill = Rc::new(move |rec: &mut Recorder| {
            entity.read(|view| f(view, &mut Ui::new(rec, &entity)));
        });
        self.group(Content::When(condition, fill))
    }
    /// Shows all rows of a list. `f` runs once and records a row.
    #[track_caller]
    pub fn each<T: 'static>(
        &mut self,
        list: impl ListSource<T>,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> Element<'_, Self, kinds::Group> {
        let content = self.template(&list, f);
        self.group(content)
    }
    /// Shows the rows of a list that are in or near the visible area. It scrolls, and all rows
    /// have the same height.
    ///
    /// # Panics
    /// If the height is not a positive number.
    #[track_caller]
    pub fn list<T: 'static>(
        &mut self,
        list: impl ListSource<T>,
        row_height: f32,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> Element<'_, Self, kinds::Area> {
        assert!(
            row_height > 0. && row_height.is_finite(),
            "the height of a row is positive, not {row_height}"
        );
        let content = self.template(&list, f);
        let node = add(self.rec, Kind::List);
        node.style.layout.row_height = row_height;
        node.content = Some(content);
        self.element()
    }
    fn template<T: 'static>(
        &mut self,
        list: &impl ListSource<T>,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> Content {
        let mut rec = self.rec.template();
        let mut fns = RowFns::default();
        let mut variants = Vec::new();
        f(&mut RowUi {
            rec: &mut rec,
            fns: &mut fns,
            variants: Some(&mut variants),
        });
        let rows = TypedRows::new(self.entity.clone(), list.list(), fns);
        variants.push(rec.nodes);
        Content::Each(Rc::new(variants), Rc::new(rows))
    }
    /// Shows content that depends on the size of its area. `f` runs again if the size changes,
    /// or like a part.
    #[track_caller]
    pub fn sized(
        &mut self,
        f: impl Fn(&V, [f32; 2], &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Area> {
        let entity = self.entity.clone();
        add(self.rec, Kind::Sized).content = Some(Content::Sized(Rc::new(move |rec, size| {
            entity.read(|view| f(view, size, &mut Ui::new(rec, &entity)));
        })));
        self.element()
    }

    /// An area for lines, arcs, polygons, texts and charts. `f` draws all of them again if the
    /// size changes, or when something that it reads changes, as in [`Self::part`]. A
    /// [`Series`](crate::Series) that it draws can grow without that.
    ///
    /// It never changes the layout, and nothing shows outside of the area. Without a size of its
    /// own, it takes the room that is left.
    #[track_caller]
    pub fn canvas(
        &mut self,
        f: impl Fn(&V, &mut Canvas) + 'static,
    ) -> Element<'_, Self, kinds::Area> {
        let entity = self.entity.clone();
        add(self.rec, Kind::Canvas).content = Some(Content::Canvas(Rc::new(move |canvas| {
            entity.read(|view| f(view, canvas));
        })));
        self.element()
    }

    /// Something that belongs to this place of the view, usually a [`Value`](crate::Value) or an
    /// [`ElementRef`]. `init` runs only the first time. Later runs of the part or the view get a
    /// clone of the same thing. It ends with the part of the view that uses it.
    ///
    /// Controls share the keys of the part that they are in. A control that calls this gets a key
    /// from its caller.
    ///
    /// # Panics
    /// If the same part uses a key twice for the same type.
    pub fn keep<S: Clone + 'static>(&mut self, key: impl Hash, init: impl FnOnce() -> S) -> S {
        self.rec.keep(self.entity.place().scope, key, init)
    }
    /// Creates elements whose listeners and parts get `value` instead of the view.
    ///
    /// `value` is made again in each run of the part around it, so it always has the current
    /// arguments. What has to stay comes from [`Self::keep`].
    pub fn control<S: 'static>(&mut self, value: S, f: impl FnOnce(&mut Ui<'_, S>)) {
        let place = self.rec.control(self.entity.place(), TypeId::of::<S>());
        f(&mut Ui::new(self.rec, &Entity::of_control(value, place)));
    }
    /// The view or the control that listeners get.
    pub fn entity(&self) -> &Entity<V> {
        self.entity
    }
    /// Makes a listener of this view that a control can call.
    pub fn handler<E: 'static>(
        &mut self,
        f: impl Fn(&mut V, E, &mut Cx<'_, V>) + 'static,
    ) -> Handler<E> {
        Handler::new(self.entity, f)
    }
    /// Makes content of this view that a control can show with [`Self::insert`].
    pub fn content(&mut self, f: impl Fn(&V, &mut Ui<'_, V>) + 'static) -> Slot {
        let entity = self.entity.clone();
        Slot(Rc::new(move |rec| {
            entity.read(|view| f(view, &mut Ui::new(rec, &entity)));
        }))
    }
    /// Shows content of another view here.
    pub fn insert(&mut self, content: &Slot) {
        (content.0)(self.rec);
    }
    /// Runs `f` when this view or control appears in a window. It runs after
    /// the elements exist, and before they show for the first time.
    ///
    /// A view that is shown in two places appears twice.
    pub fn on_mount(&mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) {
        self.hook(false, f);
    }
    /// Runs `f` when this view or control left a window.
    pub fn on_unmount(&mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) {
        self.hook(true, f);
    }
    fn hook(&mut self, leaves: bool, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) {
        let entity = self.entity.clone();
        self.rec.hooks.push(Hook {
            owner: self.entity.place().owner,
            leaves,
            call: Rc::new(move || entity.update_for(None, |view, cx| f(view, cx))),
        });
    }
    /// Width and height of the window. A part that calls this follows them.
    pub fn window_size(&self) -> [f32; 2] {
        self.rec.window_size.get()
    }
}
pub(crate) fn build<V: View>(view: &Entity<V>) -> Fill {
    let view = view.clone();
    Rc::new(move |rec| view.peek(|v| v.build(&mut Ui::new(rec, &view))))
}
impl<V: 'static, T: 'static> RowUi<'_, V, T> {
    pub(crate) fn add_fact(&mut self, fact: RowFact<V, T>) -> u16 {
        self.fns.facts.push(fact);
        count(self.fns.facts.len() - 1)
    }
    elements!();

    /// Gives rows of one kind a template of their own. What is written after all variants is the
    /// template of the other rows.
    ///
    /// A row uses the first variant whose condition is true. The condition gets only the data of
    /// the row, and it does not follow values. If the data is replaced and has another
    /// variant, the row gets new elements.
    ///
    /// # Panics
    /// If it is not at the start of the template, or in another variant.
    pub fn variant(
        &mut self,
        condition: impl Fn(&T) -> bool + 'static,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) {
        let variants = self.variants.as_deref_mut();
        let variants = variants.expect("a variant of a row does not contain another one");
        assert!(
            self.rec.nodes.is_empty(),
            "`ui.variant` comes before the elements of the other rows"
        );
        assert!(variants.len() < 255, "a list has too many variants of rows");
        self.fns.variants.push(Box::new(condition));
        f(&mut RowUi {
            rec: self.rec,
            fns: self.fns,
            variants: None,
        });
        variants.push(std::mem::take(&mut self.rec.nodes));
    }

    /// A text that `f` writes for each row.
    #[track_caller]
    pub fn text(
        &mut self,
        f: impl Fn(&V, &Row<T>, &mut Out) -> fmt::Result + 'static,
    ) -> Element<'_, Self, kinds::Label> {
        add(self.rec, Kind::Label);
        self.bind_row(RowBind::Text(Box::new(f)), Site::here());
        self.element()
    }
    /// Free code for each row. It runs again like [`Ui::part`], or when the row changes.
    #[track_caller]
    pub fn part(
        &mut self,
        f: impl Fn(&V, &Row<T>, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        self.group(RowPart {
            condition: None,
            fill: Box::new(f),
        })
    }
    /// Content for rows for which `condition` is true.
    #[track_caller]
    pub fn when(
        &mut self,
        condition: impl Fn(&V, &Row<T>) -> bool + 'static,
        f: impl Fn(&V, &Row<T>, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        self.group(RowPart {
            condition: Some(Box::new(condition)),
            fill: Box::new(f),
        })
    }
    #[track_caller]
    fn group(&mut self, part: RowPart<V, T>) -> Element<'_, Self, kinds::Group> {
        let n = count(self.fns.parts.len());
        self.fns.parts.push(Rc::new(part));
        add(self.rec, Kind::Group).content = Some(Content::Row(n));
        self.element()
    }
}

macro_rules! numbers {
    ($($(#[$doc:meta])+ $name:ident($($arg:ident: $t:ty),*) $node:ident $body:block)*) => {$(
        $(#[$doc])+
        pub fn $name(mut self, $($arg: $t),*) -> Self {
            let $node = self.node();
            $body
            self
        }
    )*};
}
#[track_caller]
fn set<T: 'static>(ui: &mut dyn Surface, prop: Prop<T>, make: fn(T) -> Setting) {
    match prop {
        Prop::Fixed(value) => make(value).apply(&mut ui.recorder().last().style),
        Prop::Bound(f) => ui.bind(Rc::new(move |_| make(f())), SiteOf(Site::here())),
    }
}
macro_rules! properties {
    ($($(#[$doc:meta])+ $name:ident $t:ty, $setting:ident;)*) => {$(
        $(#[$doc])+
        #[track_caller]
        pub fn $name(self, value: impl Property<$t>) -> Self {
            set(self.ui, value.prop(), Setting::$setting);
            self
        }
    )*};
}
impl<'u, U: Surface, K> Element<'u, U, K> {
    pub(crate) fn ui(&mut self) -> &mut U {
        self.ui
    }
    pub(crate) fn node(&mut self) -> &mut Node {
        self.ui.recorder().last()
    }
    properties! {
        /// A fixed width.
        width f32, Width;
        /// A fixed height.
        height f32, Height;
        /// A part of the limit, from 0 to 1.
        width_fraction f32, WidthFraction;
        /// A part of the limit, from 0 to 1.
        height_fraction f32, HeightFraction;
        /// Color of the text.
        color Paint, Color;
        /// Moves the element from its place in a stack, which lays the stack out again.
        offset [f32; 2], Offset;
        /// Radius of the corners.
        radius f32, Radius;
    }
    /// Width of the border, inside the element.
    #[track_caller]
    pub fn border(mut self, width: impl Property<f32>) -> Self {
        let width = width.prop();
        if matches!(width, Prop::Bound(_)) {
            self.node().style.look.changes = 1;
        }
        set(self.ui, width, Setting::Border);
        self
    }
    /// Fill color.
    #[track_caller]
    pub fn background(self, value: impl Property<Paint>) -> Self {
        self.box_color(value.prop(), Setting::Background)
    }
    /// Color of the border, which also needs [`Self::border`].
    #[track_caller]
    pub fn border_color(self, value: impl Property<Paint>) -> Self {
        self.box_color(value.prop(), Setting::BorderColor)
    }
    #[track_caller]
    fn box_color(mut self, prop: Prop<Paint>, make: fn(Paint) -> Setting) -> Self {
        if matches!(prop, Prop::Bound(_)) {
            self.node().style.look.changes = 1;
        }
        set(self.ui, prop, make);
        self
    }
    /// Multiplies the alpha of the element and its content. A change writes only one entry.
    #[track_caller]
    pub fn opacity(mut self, value: impl Property<f32>) -> Self {
        self.node().style.look.grouped = 1;
        set(self.ui, value.prop(), Setting::Opacity);
        self
    }
    /// Moves the element on the screen without layout. A change writes only one entry.
    #[track_caller]
    pub fn translate(mut self, value: impl Property<[f32; 2]>) -> Self {
        self.node().style.look.grouped = 1;
        set(self.ui, value.prop(), Setting::Translate);
        self
    }
    /// Whether the element and its content get no input. They look paler, and a click on them does
    /// not reach the elements around them either.
    ///
    /// The keyboard focus stays if it is there already, so an input that is disabled during a
    /// request can go on afterwards. Until then, keys go to the elements around it.
    #[track_caller]
    pub fn disabled(mut self, value: impl Property<bool>) -> Self {
        self.node().style.look.grouped = 1;
        set(self.ui, value.prop(), Setting::Disabled);
        self
    }
    /// Lets `reference` name this element.
    pub fn reference(mut self, reference: &ElementRef) -> Self {
        self.node().reference = Some(reference.clone());
        self
    }
    /// Whether the element can have the keyboard focus. Buttons and inputs can by themselves.
    pub fn focusable(mut self, focusable: bool) -> Self {
        let look = &mut self.node().style.look;
        look.focusable = look.focusable & Look::DEFAULT_BUTTON | if focusable { 1 } else { 2 };
        self
    }
    /// Finds this element again when a part or a view runs again, even if its place differs.
    pub fn key(mut self, key: impl Hash) -> Self {
        self.node().key = Some(hash(key));
        self
    }
    numbers! {
        /// Takes the width that is left, or the whole width if it is not in a row.
        fill_width() node { node.style.layout.size[0] = Length::new(Length::FILL, 1.); }
        /// Takes the height that is left, or the whole height if it is not in a column.
        fill_height() node { node.style.layout.size[1] = Length::new(Length::FILL, 1.); }
        /// Like [`Self::fill_width`], with a part of the room that grows with `weight`.
        fill_width_weight(weight: f32) node {
            node.style.layout.size[0] = Length::new(Length::FILL, weight);
        }
        /// Like [`Self::fill_height`], with a part of the room that grows with `weight`.
        fill_height_weight(weight: f32) node {
            node.style.layout.size[1] = Length::new(Length::FILL, weight);
        }
        /// As wide as the content, but at most as wide as the room that is left.
        shrink() node { node.style.layout.size[0] = Length::new(Length::SHRINK, 0.); }
        /// As high as the content, but at most as high as the room that is left.
        shrink_height() node { node.style.layout.size[1] = Length::new(Length::SHRINK, 0.); }
        /// The smallest width. It wins over the largest one.
        min_width(width: f32) node { node.style.layout.min[0] = width; }
        /// The smallest height. It wins over the largest one.
        min_height(height: f32) node { node.style.layout.min[1] = height; }
        /// The largest width.
        max_width(width: f32) node { node.style.layout.max[0] = width; }
        /// The largest height.
        max_height(height: f32) node { node.style.layout.max[1] = height; }
        /// Room around the element.
        margin(all: f32) node { node.style.layout.margin = [all; 4]; }
        /// Room around the element: left, top, right and bottom.
        margins(sides: [f32; 4]) node { node.style.layout.margin = sides; }
        /// Room inside the element.
        padding(all: f32) node { node.style.layout.padding = [all; 4]; }
        /// Room inside the element: left, top, right and bottom.
        paddings(sides: [f32; 4]) node { node.style.layout.padding = sides; }
        /// Place in the room that a parent has, horizontally and vertically. A row or column
        /// only uses the one across its direction. A container without a size then fits its
        /// content.
        align_self(x: Align, y: Align) node {
            node.style.layout.align_self = [x.code(), y.code()];
        }
        /// A shadow with the standard deviation `blur`.
        shadow(blur: f32, color: Paint) node {
            node.style.look.shadow = blur;
            node.style.look.shadow_color = color;
        }
        /// Fill color under the pointer.
        hover_background(color: Paint) node { node.style.look.hover_background = color; }
        /// Fill color while pressed.
        pressed_background(color: Paint) node { node.style.look.pressed_background = color; }
        /// Color of the border when a key gave the focus to the element.
        focus_border(color: Paint) node { node.style.look.focus_border = color; }
        /// Cuts content outside of the element.
        clip() node { node.style.look.clip = 1; }
    }
}
/// Kinds that have a text.
macro_rules! text_methods {
    ($($kind:ident)*) => {$(
        impl<U: Surface> Element<'_, U, kinds::$kind> {
            properties! {
                /// Size of the font.
                font_size f32, FontSize;
                /// Distance between lines, as a factor of the font size. The distance is a
                /// whole number of logical pixels.
                line_height f32, LineHeight;
            }
            numbers! {
                /// Place of the text in the element, if there is more room than it needs. Each
                /// line of a wrapped text has it by itself.
                text_align(align: Align) node { node.style.layout.align = align.code(); }
                /// Weight of the font, such as 400 or 700.
                weight(weight: u16) node { node.style.layout.weight = weight.into(); }
                /// All digits have the same width.
                tabular() node { node.style.layout.tabular = 1; }
                /// Breaks lines instead of cutting the text, if the width is limited.
                wrap() node { node.style.layout.wrap = 1; }
            }
        }
    )*};
}
text_methods!(Label Button Input);
impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
    /// The view or the control that listeners get.
    pub(crate) fn view(&self) -> &Entity<V> {
        self.ui.entity
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Input> {
    fn spec(&mut self) -> &mut InputSpec {
        let spec = self.node().input.as_mut();
        spec.expect("an input has its functions")
    }
    /// Gets each edit instead of the value. Directly afterwards, the input shows its value, so
    /// the listener decides what the edit becomes.
    pub fn on_change(mut self, f: impl Fn(&mut V, TextChange, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.ui.entity.clone();
        self.spec().change = Some(Rc::new(move |change| {
            entity.update_for(None, |view, cx| f(view, change, cx));
        }));
        self
    }
    /// Runs `f` for Enter. The key then goes nowhere else.
    ///
    /// Without this, Enter goes to the elements around the input, and to the default button of a
    /// dialog.
    pub fn on_submit(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.ui.entity.clone();
        self.listen(
            On::Submit,
            false,
            Rc::new(move |event| entity.update_for(Some(event), |view, cx| f(view, cx))),
        )
    }
    /// A text that is visible while the input is empty.
    pub fn placeholder(mut self, text: &str) -> Self {
        text.clone_into(&mut self.spec().placeholder);
        self
    }
}
impl<U: Surface> Element<'_, U, kinds::Button> {
    /// Enter presses this button if nothing else in the dialog around it uses the key.
    pub fn default_button(mut self) -> Self {
        self.node().style.look.focusable |= Look::DEFAULT_BUTTON;
        self
    }
}
macro_rules! line_methods {
    ($($kind:ident)*) => {$(
        impl<U: Surface> Element<'_, U, kinds::$kind> {
            numbers! {
                /// Room between two children.
                gap(gap: f32) node { node.style.layout.gap = gap; }
                /// Place of the children across the direction. Containers without a size then
                /// fit their content instead of filling the parent.
                align(align: Align) node { node.style.layout.align = align.code(); }
                /// Place of the children along the direction.
                justify(justify: Justify) node { node.style.layout.justify = justify as u32; }
            }
        }
    )*};
}
line_methods!(Line Scroll);
macro_rules! parents {
    ($($kind:ident)*) => {$(
        impl<U: Surface> Element<'_, U, kinds::$kind> {
            /// Creates the children.
            pub fn show(self, f: impl FnOnce(&mut U)) {
                let parent = self.ui.recorder().open();
                f(self.ui);
                self.ui.recorder().close(parent);
            }
        }
    )*};
}
parents!(Line Stack Scroll);

macro_rules! listeners {
    ($($(#[$doc:meta])+ $name:ident $event:ty, $on:ident $capture:literal $get:ident;)*) => {
        /// Listeners of a view.
        impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
            fn listen(self, on: On, capture: bool, call: Rc<dyn Fn(&EventState)>) -> Self {
                self.ui.rec.last().listeners.push(Listener {
                    on,
                    capture,
                    call: Call::View(call),
                });
                self
            }
            fn listen_click(
                self,
                capture: bool,
                f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let entity = self.ui.entity.clone();
                self.listen(On::Click, capture, Rc::new(move |event| {
                    entity.update_for(Some(event), |view, cx| f(view, cx));
                }))
            }
            /// The primary button was pressed and released on the element.
            pub fn on_click(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_click(false, f)
            }
            /// Like [`Self::on_click`], before the elements inside get the event.
            pub fn on_click_capture(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_click(true, f)
            }
            $($(#[$doc])+
            pub fn $name(
                self,
                f: impl Fn(&mut V, &$event, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let entity = self.ui.entity.clone();
                self.listen(On::$on, $capture, Rc::new(move |event| {
                    entity.update_for(Some(event), |view, cx| f(view, &event.$get(), cx));
                }))
            })*
        }
        /// Listeners of a row. They get the current row.
        impl<V: 'static, T: 'static, K> Element<'_, RowUi<'_, V, T>, K> {
            fn listen_click(
                self,
                capture: bool,
                f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let call: RowCall<V, T> = Box::new(move |view, row, _, cx| f(view, row, cx));
                self.ui.listen_row(On::Click, capture, call);
                self
            }
            /// The primary button was pressed and released on the element.
            pub fn on_click(self, f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_click(false, f)
            }
            /// Like [`Self::on_click`], before the elements inside get the event.
            pub fn on_click_capture(
                self,
                f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                self.listen_click(true, f)
            }
            $($(#[$doc])+
            pub fn $name(
                self,
                f: impl Fn(&mut V, &Row<T>, &$event, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                self.ui.listen_row(On::$on, $capture, Box::new(move |view, row, event, cx| {
                    f(view, row, &event.$get(), cx);
                }));
                self
            })*
        }
    };
}
listeners! {
    /// A button was pressed.
    on_pointer_down PointerEvent, Down false pointer;
    /// Like [`Self::on_pointer_down`], before the elements inside get the event.
    on_pointer_down_capture PointerEvent, Down true pointer;
    /// The pointer moved over the element, or anywhere after `cx.capture_pointer()`.
    on_pointer_move PointerEvent, Move false pointer;
    /// A button was released.
    on_pointer_up PointerEvent, Up false pointer;
    /// The wheel moved. `cx.prevent_default()` stops scrolling.
    on_wheel WheelEvent, Wheel false wheel;
    /// Like [`Self::on_wheel`], before the elements inside get the event.
    on_wheel_capture WheelEvent, Wheel true wheel;
    /// The pointer came onto the element, or left it.
    on_hover bool, Hover false inside;
    /// A key was pressed while the element, or one inside it, has the focus.
    /// `cx.prevent_default()` stops what the key usually does.
    on_key KeyEvent, Key false key;
    /// Like [`Self::on_key`], before the elements inside get the event.
    on_key_capture KeyEvent, Key true key;
    /// A key went down or up, at its place on the keyboard. This comes before [`Self::on_key`],
    /// for applications that read held keys, such as a game. `cx.prevent_default()` stops
    /// everything else that the key does: listeners, text, shortcuts and moving the focus.
    ///
    /// All events of a held key go to the elements that got its press. The release also comes when
    /// the window loses the focus or the pointer lock ends, and also to an element that became
    /// disabled. So no key stays held.
    on_raw_key RawKeyEvent, RawKey false raw_key;
    /// The mouse moved while the pointer is locked, see [`crate::WindowHandle::lock_pointer`]. The
    /// events go to the element with the focus and those around it, or to the outermost element.
    /// Each movement comes alone, with its own time.
    on_motion MotionEvent, Motion false motion;
    /// The focus, the pointer lock or fullscreen of the window changed. Each element that listens
    /// gets this, wherever the focus is.
    on_window WindowChange, Window false window;
    /// The keyboard focus came to the element or into it, or left it.
    on_focus bool, Focus false inside;
}
macro_rules! bindings {
    ([$($k:ident)?] $kind:ty; $($(#[$doc:meta])+ $name:ident $t:ty, $row:ident $setting:ident $($mark:ident)?;)*) => {
        /// Properties that a function of the view computes. It runs again when a value that it
        /// reads changes.
        impl<V: 'static $(, $k)?> Element<'_, Ui<'_, V>, $kind> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name(self, f: impl Fn(&V) -> $t + 'static) -> Self {
                $(self.ui.rec.last().style.look.$mark = 1;)?
                let entity = self.ui.entity.clone();
                let run: Run = Rc::new(move |_| Setting::$setting(entity.peek(&f)));
                self.ui.bind(run, SiteOf(Site::here()));
                self
            })*
        }
        /// Properties that a function computes for each row.
        impl<V: 'static, T: 'static $(, $k)?> Element<'_, RowUi<'_, V, T>, $kind> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name(self, f: impl Fn(&V, &Row<T>) -> $t + 'static) -> Self {
                $(self.ui.rec.last().style.look.$mark = 1;)?
                self.ui.bind_row(RowBind::$row(Box::new(f), Setting::$setting), Site::here());
                self
            })*
        }
    };
}
bindings! {
    [K] K;
    /// See [`Self::width`].
    bind_width f32, Number Width;
    /// See [`Self::height`].
    bind_height f32, Number Height;
    /// See [`Self::width_fraction`].
    bind_width_fraction f32, Number WidthFraction;
    /// See [`Self::height_fraction`].
    bind_height_fraction f32, Number HeightFraction;
    /// See [`Self::color`].
    bind_color Paint, Paint Color;
    /// See [`Self::offset`].
    bind_offset [f32; 2], Pair Offset;
    /// See [`Self::radius`].
    bind_radius f32, Number Radius;
    /// See [`Self::border`].
    bind_border f32, Number Border changes;
    /// See [`Self::background`].
    bind_background Paint, Paint Background changes;
    /// See [`Self::border_color`].
    bind_border_color Paint, Paint BorderColor changes;
    /// See [`Self::opacity`].
    bind_opacity f32, Number Opacity grouped;
    /// See [`Self::translate`].
    bind_translate [f32; 2], Pair Translate grouped;
    /// See [`Self::disabled`].
    bind_disabled bool, Bool Disabled grouped;
}
macro_rules! text_bindings {
    ($($kind:ident)*) => {$(bindings! {
        [] kinds::$kind;
        /// See [`Self::font_size`].
        bind_font_size f32, Number FontSize;
        /// See [`Self::line_height`].
        bind_line_height f32, Number LineHeight;
    })*};
}
text_bindings!(Label Button Input);
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Button> {
    /// The text, as a function of the view writes it. It replaces that of [`Ui::button`].
    #[track_caller]
    pub fn bind_text(self, f: impl Fn(&V, &mut Out) -> fmt::Result + 'static) -> Self {
        let run = self.ui.writes(f);
        self.ui.bind(run, SiteOf(Site::here()));
        self
    }
}
impl<V: 'static, T: 'static> Element<'_, RowUi<'_, V, T>, kinds::Button> {
    /// The text for each row. It replaces that of [`RowUi::button`].
    #[track_caller]
    pub fn bind_text(self, f: impl Fn(&V, &Row<T>, &mut Out) -> fmt::Result + 'static) -> Self {
        self.ui.bind_row(RowBind::Text(Box::new(f)), Site::here());
        self
    }
}
