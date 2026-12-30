//! What an application writes: views and builders of elements.
use crate::{
    access::{Role, RowFact},
    binding::Binding,
    canvas::Canvas,
    each::{RowBind, RowCall, RowFns, RowPart, TypedRows},
    edit::{AreaSpec, InputSpec},
    entity::{Cx, Entity, Listener},
    focus::{KeyEvent, RawKeyEvent},
    heights::RowHeight,
    hot,
    icon::Icon,
    image::{Image, ImageFit},
    input::{Cursor, EventState, On, PinchEvent, PointerEvent, WheelEvent},
    key::KeyId,
    list::{Row, StoredList, derive_rows},
    menu_keys::MenuKey,
    movable::Movable,
    native::{MotionEvent, WindowEvent},
    record::{
        Background, Bound, Call, Content, Fill, Filled, Hook, Node, NodeContent, NodeListener,
        OfView, OwnSpec, Prop, PropOf, Recorder, Run, Setting, Shows, Site, Target, Text,
        TextSource, push_few, report,
    },
    refs::ElementRef,
    rows::{AnyList, Shown},
    scene::{Color, VideoSource},
    seal::{CORE, Core, Sealed},
    style::{
        Align, Ellipsis, Gradient, Justify, LayoutStyle, Length, Look, Shadow, Size, TextRole,
        clean,
    },
    text::FontFamily,
    theme::{self, Theme},
    tree::Kind,
    value::Source,
    words::{Out, Words},
};
use std::{fmt, hash::Hash, marker::PhantomData, rc::Rc};

/// Something that an application shows.
///
/// ```
/// use rxui_core::*;
///
/// struct Page {
///     name: Value<String>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.column().padding(16.).gap(8.).show(|ui| {
///             ui.text_input(&self.name);
///             ui.text(|this, out| write!(out, "Hello {}", this.name.get()));
///         });
///     }
/// }
/// ```
pub trait View: Sized + 'static {
    /// Creates the elements, once for each place where the view is shown.
    ///
    /// A plain field that is read here, outside of an inner function, does not update the screen. Use a
    /// [`Value`](crate::Value), or read it in a function such as that of [`Ui::text`] or [`Ui::part`].
    fn build(&self, ui: &mut Ui<'_, Self>);
}

/// A piece of an interface with settings of its own, such as a slider. [`Ui::add`] shows it.
///
/// It is a struct with the settings, and usually comes from a function such as `slider(&value)`. The
/// controls of RXUI and those of an application are made in the same way.
///
/// ```
/// use rxui_core::*;
///
/// struct Badge(Text);
///
/// impl<V: 'static> Control<V> for Badge {
///     fn show(self, ui: &mut Ui<'_, V>) {
///         ui.label(&self.0).padding_x(6.).radius(8.).background(theme::ACCENT_SUBTLE);
///     }
/// }
///
/// fn header<V: 'static>(ui: &mut Ui<'_, V>) {
///     ui.add(Badge("New".into())).margin(4.);
/// }
/// ```
pub trait Control<V: 'static> {
    /// Creates the elements, usually with [`Ui::control`]. What the control remembers comes from
    /// [`Ui::keep`], whose keys belong to this control only.
    fn show(self, ui: &mut Ui<'_, V>);
}

/// Something that takes elements: [`Ui`] or [`RowUi`].
/// Only RXUI implements it.
pub trait AnyUi: Sealed {
    #[doc(hidden)]
    fn recorder(&mut self, _: Core) -> &mut Recorder;
    #[doc(hidden)]
    fn bind(&mut self, _: Core, at: u32, run: Run, site: SiteOf, target: Target);
}
/// Hides the private type in [`AnyUi`].
pub struct SiteOf(Site);
impl fmt::Debug for SiteOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SiteOf").finish_non_exhaustive()
    }
}

/// Creates the elements of a view or a part of it.
pub struct Ui<'a, V: 'static> {
    rec: &'a mut Recorder,
    entity: &'a Entity<V>,
    /// Where `ui.keep` finds something again: the place of the entity, or of a control that is
    /// being added.
    place: KeyId,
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
    of_control: bool,
}
impl<V, T> fmt::Debug for RowUi<'_, V, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RowUi")
    }
}
impl<V> AnyUi for Ui<'_, V> {
    fn recorder(&mut self, _: Core) -> &mut Recorder {
        self.rec
    }
    fn bind(&mut self, _: Core, at: u32, run: Run, site: SiteOf, target: Target) {
        let node = &mut self.rec.nodes[at as usize];
        node.unbind(target);
        node.binds.push((Bound::View(run), site.0, target));
    }
}
impl<V, T> AnyUi for RowUi<'_, V, T> {
    fn recorder(&mut self, _: Core) -> &mut Recorder {
        self.rec
    }
    fn bind(&mut self, _: Core, at: u32, run: Run, site: SiteOf, target: Target) {
        self.bind_row(at, RowBind::Shared(run), site.0, target);
    }
}
impl<V, T> RowUi<'_, V, T> {
    fn bind_row(&mut self, at: u32, bind: RowBind<V, T>, site: Site, target: Target) {
        count(self.fns.binds.len());
        self.fns.binds.push(bind);
        let binds = &mut self.rec.nodes[at as usize].binds;
        binds.push((Bound::Row, site, target));
    }
    #[track_caller]
    fn listen_row(&mut self, at: u32, on: On, capture: bool, listener: RowCall<V, T>) {
        let n = count(self.fns.listeners.len());
        self.fns.listeners.push(listener);
        self.rec.nodes[at as usize].listeners.push(NodeListener {
            on,
            capture,
            of_control: self.of_control,
            call: Call::Row(n),
            site: Site::here(),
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
    pub use crate::access::Placed;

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
        /// Children side by side, in as many lines as they need.
        Wrap,
        /// Children above each other.
        Stack,
        /// Independently retained canvases with a shared pointer target.
        CanvasLayers,
        /// A decorated area without children.
        Block,
        /// A text.
        Label,
        /// A picture in one color.
        Icon,
        /// A picture in full color.
        Image,
        /// A text that can be pressed.
        Button,
        /// A text that can be edited.
        Input,
        /// A text with several lines that can be edited.
        TextArea,
        /// A scroll area.
        Scroll,
        /// An area whose size decides the content.
        Area,
        /// A list that scrolls.
        List,
        /// A group without a place of its own.
        Group,
        /// Content next to an element, above everything else.
        Popup,
        /// Content in the middle of the window, which has to be finished first.
        Dialog,
        /// Content that is always above everything else.
        Overlay,
        /// The outermost element of a [`Control`](crate::Control).
        Control
    );
}
/// The builder of an element. `K` is one of [`kinds`], and methods that only make sense for one
/// kind exist only there.
pub struct Element<'u, U: AnyUi, K> {
    ui: &'u mut U,
    /// Its number in the recorder.
    at: u32,
    kind: PhantomData<K>,
}
impl<U: AnyUi, K> fmt::Debug for Element<'_, U, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(std::any::type_name::<K>())
    }
}

#[track_caller]
fn add(rec: &mut Recorder, kind: Kind) -> &mut Node {
    rec.add(kind, Words::EMPTY)
}
#[track_caller]
fn add_text(ui: &mut dyn AnyUi, kind: Kind, text: TextSource) {
    match text {
        TextSource::Fixed(words) => {
            ui.recorder(CORE).add(kind, words);
        }
        TextSource::Bound(run) => {
            add(ui.recorder(CORE), kind);
            let at = ui.recorder(CORE).nodes.len() as u32 - 1;
            ui.bind(CORE, at, run, SiteOf(Site::here()), Target::Text);
        }
    }
}
#[track_caller]
fn add_image(ui: &mut dyn AnyUi, image: Prop<Option<Image>>) {
    match image.0 {
        PropOf::Fixed(image) => {
            ui.recorder(CORE).add(Kind::Image, Words::of_image(image));
        }
        PropOf::Bound(f) => {
            add(ui.recorder(CORE), Kind::Image);
            let at = ui.recorder(CORE).nodes.len() as u32 - 1;
            let run = Rc::new(move |out: &mut Out| {
                out.image = f();
                Setting::Image
            });
            ui.bind(CORE, at, run, SiteOf(Site::here()), Target::Text);
        }
    }
}
macro_rules! constructors {
    ($($(#[$doc:meta])+ $name:ident $kind:ident $tree:ident;)*) => {$(
        $(#[$doc])+
        #[track_caller]
        pub fn $name(&mut self) -> Element<'_, Self, kinds::$kind> {
            let _node = add(self.rec, Kind::$tree);
            #[cfg(debug_assertions)]
            {
                _node.needs_show = matches!(stringify!($kind), "Line" | "Wrap" | "Stack" | "Scroll");
            }
            self.element()
        }
    )*};
}
/// Room above and below the lines of a text area.
const AREA_PADDING: f32 = 4.;
macro_rules! elements {
    () => {
        constructors! {
            /// Children side by side.
            row Line Row;
            /// Children below each other.
            column Line Column;
            /// Children side by side, in as many lines as their widths need, such as tags. A child
            /// that is too wide for the rest of a line starts the next one. The lines do not share
            /// columns.
            ///
            /// In a row, the container takes at most the width that the others leave. A child with
            /// [`fill_width`](Element::fill_width) gets a line of its own, and one with
            /// [`fill_height`](Element::fill_height) is as high as its line. All children exist, so a
            /// long list needs [`Ui::list`].
            wrap Wrap Wrap;
            /// Children above each other, each with an alignment and an offset.
            stack Stack Stack;
            /// A decorated area without children.
            block Block Stack;
            /// Room that takes all that is left in a row or column.
            spacer Block Spacer;
            /// An area that scrolls its children, which are below each other.
            scroll Scroll Scroll;
        }
        /// A horizontal line one logical pixel high in the theme's divider color.
        /// For a vertical line in a row, use `ui.divider().width(1.).fill_height()`.
        #[track_caller]
        pub fn divider(&mut self) -> Element<'_, Self, kinds::Block> {
            self.block()
                .fill_width()
                .height(1.)
                .background(theme::DIVIDER)
        }
        /// Equal columns in row order, with each row as tall as its tallest child.
        /// The grid divides the available width after padding and gaps. With no
        /// width limit the widest child determines the column width. Use
        /// [`Element::fill_width`] to fill a cell. Zero columns means one.
        #[track_caller]
        pub fn grid(&mut self, columns: u32) -> Element<'_, Self, kinds::Wrap> {
            let mut grid = self.wrap();
            grid.node().style.layout.columns = columns.max(1);
            grid
        }

        /// A text in one line.
        #[track_caller]
        pub fn label(&mut self, text: impl Into<Text>) -> Element<'_, Self, kinds::Label> {
            add_text(self, Kind::Label, text.into().0);
            self.element()
        }
        /// A text that can be pressed.
        #[track_caller]
        pub fn button(&mut self, text: impl Into<Text>) -> Element<'_, Self, kinds::Button> {
            add_text(self, Kind::Button, text.into().0);
            self.element()
        }
        /// A button with custom content side by side. `name` is its accessible name.
        /// Use `show` for labels, icons and other noninteractive content. Enter and Space
        /// activate it just like [`Self::button`]. See also [`Element::roving_focus`].
        #[track_caller]
        pub fn row_button(&mut self, name: impl Into<Text>) -> Element<'_, Self, kinds::Line> {
            self.row()
                .pressable()
                .accessibility_role(Role::Button)
                .accessibility_label(name)
                .align(Align::Center)
                .gap(6.)
                .min_height(theme::CONTROL_HEIGHT)
                .padding_x(theme::CONTROL_PADDING)
                .radius(theme::RADIUS_SMALL)
                .hover_background(theme::ROW_HOVER)
                .pressed_background(theme::CONTROL_PRESSED)
        }
        /// A picture in one color, which is [`theme::TEXT`] by default. Without
        /// [`accessibility_label`](Element::accessibility_label), it is a decoration that a screen
        /// reader leaves out.
        #[track_caller]
        pub fn icon(
            &mut self,
            icon: impl Into<Prop<Option<Icon>>>,
        ) -> Element<'_, Self, kinds::Icon> {
            add(self.rec, Kind::Label);
            let element = self.element();
            set(
                element.ui,
                element.at,
                icon.into(),
                Setting::LeadingIcon,
                Target::LeadingIcon,
            );
            element
        }
        /// A [quiet](Element::quiet) square button with an icon. The name is for screen readers.
        #[track_caller]
        pub fn icon_button(
            &mut self,
            icon: impl Into<Prop<Option<Icon>>>,
            name: impl Into<Text>,
        ) -> Element<'_, Self, kinds::Button> {
            add(self.rec, Kind::Button);
            let mut button: Element<'_, Self, kinds::Button> = self.element();
            let layout = &mut button.node().style.layout;
            layout.padding = [0.; 4];
            layout.min[0] = theme::CONTROL_HEIGHT.0;
            button.quiet().leading_icon(icon).accessibility_label(name)
        }
        /// Children above each other on a canvas of a fixed size, which is scaled to the room
        /// there is. A new scale lays out nothing.
        #[track_caller]
        pub fn scaled(&mut self, canvas: [f32; 2]) -> Element<'_, Self, kinds::Stack> {
            add(self.rec, Kind::Fit).style.layout.canvas = canvas.map(clean);
            self.element()
        }
        /// The current picture of a stream. It takes the room that is left, and the picture keeps
        /// its aspect in it. A new picture runs nothing here.
        ///
        /// Keep the stream in the view, because a hidden element does not. Before the first
        /// picture, and for a stream that is gone, this shows what is behind it. The log has an
        /// error for a stream that is gone.
        ///
        /// With the CPU on macOS and Wayland, the window system shows the picture itself, and a
        /// window shows one video. The log has an error for a further one, which is left out.
        #[track_caller]
        pub fn video(&mut self, video: &impl VideoSource) -> Element<'_, Self, kinds::Block> {
            add(self.rec, Kind::Video).style.look.video = video.video_id().0;
            self.element()
        }
        /// A picture in full color. It is as large as the image has pixels, or as its [`width`] and
        /// [`height`]. With only one of them, or a maximum, it keeps its proportions.
        /// [`fit`](Element::fit) decides the rest. Without an image, this shows nothing.
        ///
        /// It belongs to the elements around it like a [`block`](Self::block): others can be below
        /// and above, and it has a background, a border and a radius. Without
        /// [`accessibility_label`](Element::accessibility_label), it is a decoration that a screen
        /// reader leaves out.
        ///
        /// [`width`]: Element::width
        /// [`height`]: Element::height
        ///
        /// ```
        /// # extern crate rxui_core as rxui;
        /// use rxui::{Image, ImageFit, Ui, Value, View};
        ///
        /// struct Person {
        ///     photo: Value<Option<Image>>,
        /// }
        /// impl View for Person {
        ///     fn build(&self, ui: &mut Ui<'_, Self>) {
        ///         ui.image(&self.photo)
        ///             .width(48.)
        ///             .height(48.)
        ///             .radius(24.)
        ///             .fit(ImageFit::Cover)
        ///             .accessibility_label("Photo");
        ///     }
        /// }
        /// ```
        #[track_caller]
        pub fn image(
            &mut self,
            image: impl Into<Prop<Option<Image>>>,
        ) -> Element<'_, Self, kinds::Image> {
            add_image(self, image.into());
            self.element()
        }
        /// The builder of the last element.
        pub(crate) fn element<K>(&mut self) -> Element<'_, Self, K> {
            let at = self.rec.nodes.len() as u32 - 1;
            Element {
                ui: self,
                at,
                kind: PhantomData,
            }
        }
    };
}

impl<'a, V: 'static> Ui<'a, V> {
    /// Whether the view is building real HTML elements in a WebDom mount.
    pub fn is_dom(&self) -> bool {
        #[cfg(all(target_arch = "wasm32", feature = "dom"))]
        {
            self.rec.around.dom
        }
        #[cfg(not(all(target_arch = "wasm32", feature = "dom")))]
        {
            false
        }
    }
    pub(crate) fn new(rec: &'a mut Recorder, entity: &'a Entity<V>) -> Self {
        Self::at(rec, entity, entity.place())
    }
    /// A function that fills a part of what is written here.
    pub(crate) fn fill(&self, f: impl Fn(&V, &mut Ui<'_, V>) + 'static) -> Fill {
        let (entity, place) = (self.entity.clone(), self.place);
        Rc::new(move |rec| {
            entity.read(|view| f(view, &mut Ui::at(rec, &entity, place)));
        })
    }
    /// Continues at a place that [`Self::place`] gave.
    pub(crate) fn at(rec: &'a mut Recorder, entity: &'a Entity<V>, place: KeyId) -> Self {
        entity.show_in(rec.home);
        Self { rec, entity, place }
    }
    pub(crate) fn place(&self) -> KeyId {
        self.place
    }
    /// The number in the recorder of the element that a popup written now would be next to.
    pub(crate) fn node_before(&self) -> Option<usize> {
        self.rec.node_before()
    }
    /// Whether this is the inside of a control.
    pub(crate) fn is_control(&self) -> bool {
        self.place != KeyId::of_id(self.entity.id())
    }
    elements!();

    /// A text that `f` writes. It runs again when a value that it reads changes, or after
    /// `cx.notify()`.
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
        Rc::new(OfView {
            entity: self.entity.clone(),
            f: move |view: &V, out: &mut Out| {
                f(view, out).expect("formatting a text works");
                Setting::Text
            },
        })
    }
    /// An input whose text `f` writes, like [`Self::text`]. Only [`Element::on_propose`] can change
    /// it.
    #[track_caller]
    pub fn text_input_with(
        &mut self,
        f: impl Fn(&V, &mut Out) -> fmt::Result + 'static,
    ) -> Element<'_, Self, kinds::Input> {
        let run = self.writes(f);
        add_text(self, Kind::Input, TextSource::Bound(run));
        self.rec.last().own = Some(Box::new(OwnSpec::Input(InputSpec::default())));
        self.element()
    }
    #[track_caller]
    pub(crate) fn group<K>(&mut self, content: NodeContent) -> Element<'_, Self, K> {
        add(self.rec, Kind::Group).content = Some(content);
        self.element()
    }
    /// Shows another view here. One view can be shown in several places.
    #[track_caller]
    pub fn view<W: View>(&mut self, view: &Entity<W>) -> Element<'_, Self, kinds::Group> {
        let key = KeyId::of_id(view.id());
        let mut group: Element<'_, Self, kinds::Group> =
            self.group(NodeContent::Build(build(view)));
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
        let key = KeyId::of_id(movable.id());
        let mut group = self.group(NodeContent::Movable(movable.clone()));
        group.node().key = Some(key);
        group
    }
    /// A text in one line that can be edited. Without [`Element::on_propose`], it writes the
    /// value that it shows.
    #[track_caller]
    pub fn text_input(
        &mut self,
        text: impl Into<Binding<String>>,
    ) -> Element<'_, Self, kinds::Input> {
        let (text, spec) = text.into().input();
        add_text(self, Kind::Input, text.0);
        self.rec.last().own = Some(Box::new(OwnSpec::Input(spec)));
        self.element()
    }
    /// A text in several lines that can be edited, like [`Self::text_input`]. Long lines wrap.
    ///
    /// It grows with its text, see [`Element::max_lines`]. Enter breaks the line, and Tab goes to the
    /// next element. The canvas and desktop hosts copy the string on each edit. WebDom edits a
    /// directly bound value in place. A proposal listener always receives the whole string.
    #[track_caller]
    pub fn text_area(
        &mut self,
        text: impl Into<Binding<String>>,
    ) -> Element<'_, Self, kinds::TextArea> {
        let (text, spec) = text.into().input();
        self.area_element(text.0, spec)
    }
    pub(crate) fn area_element(
        &mut self,
        text: TextSource,
        mut spec: InputSpec,
    ) -> Element<'_, Self, kinds::TextArea> {
        spec.area = Some(AreaSpec {
            lines: [3, u32::MAX],
            submits_with_enter: false,
        });
        add_text(self, Kind::Input, text);
        let node = self.rec.last();
        node.own = Some(Box::new(OwnSpec::Input(spec)));
        // One line is in the middle of the height. Several need room above and below.
        [node.style.layout.padding[1], node.style.layout.padding[3]] = [AREA_PADDING; 2];
        self.element()
    }
    /// Runs `f` again when a value, a view or a list that it reads changes, or after
    /// `cx.notify()`. Only differences change the elements.
    #[track_caller]
    pub fn part(
        &mut self,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let fill = self.fill(f);
        self.group(NodeContent::Part(fill))
    }
    /// Shows content while `condition` is true. The content runs again only if the result
    /// changes, or like a part for what it reads itself.
    ///
    /// The condition follows the values that it reads. After a change of a plain field, call
    /// `cx.notify()`.
    #[track_caller]
    pub fn when(
        &mut self,
        condition: impl Fn(&V) -> bool + 'static,
        f: impl Fn(&V, &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        let view = self.entity.clone();
        let condition = Shows {
            owner: view.id(),
            run: Rc::new(move || view.peek(&condition)),
        };
        let fill = self.fill(f);
        self.group(NodeContent::When(condition, fill))
    }
    /// Shows all rows of a list. `f` runs once and records a row.
    #[track_caller]
    pub fn each<T: 'static>(
        &mut self,
        list: impl StoredList<T>,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> Element<'_, Self, kinds::Group> {
        // These rows lay themselves out.
        let content = self.template(Shown::List(list.list(CORE)), 0.1.into(), f);
        self.group(content)
    }
    /// Shows a vector as a list. `key` names each item, so that its row stays when others come or go.
    /// Same as [`Self::each`] with [`Value::derive_list_by`](crate::Value::derive_list_by), which see.
    #[track_caller]
    pub fn each_by<S: Source<Item = Vec<T>>, T: Clone + PartialEq + 'static, K: Hash + Eq>(
        &mut self,
        source: &S,
        key: impl Fn(&T) -> K + 'static,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> Element<'_, Self, kinds::Group> {
        self.each(&derive_rows(source, key), f)
    }
    /// Shows the rows of a list that are in or near the visible area. It scrolls. The list is a
    /// [`ListValue`](crate::ListValue), a [`DerivedList`](crate::DerivedList), or a [`LazyList`](crate::LazyList), whose
    /// rows are not in memory.
    ///
    /// `row_height` is a number if all rows have the same height. Otherwise see [`RowHeight`].
    /// When rows before the visible ones come and go, those keep their place, unless the list is
    /// at its start.
    ///
    /// # Panics
    /// If a height is not a positive number, or if a [`LazyList`](crate::LazyList) has a
    /// [`RowHeight::by`].
    #[track_caller]
    pub fn list<T: 'static>(
        &mut self,
        list: impl AnyList<T>,
        row_height: impl Into<RowHeight<T>>,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> Element<'_, Self, kinds::List> {
        let row_height = row_height.into();
        let guess = row_height.guess();
        let content = self.template(list.shown(), row_height, f);
        let node = add(self.rec, Kind::List);
        node.style.layout.row_height = guess.0;
        node.content = Some(content);
        self.element()
    }
    fn template<T: 'static>(
        &mut self,
        list: Shown<T>,
        height: RowHeight<T>,
        f: impl FnOnce(&mut RowUi<'_, V, T>),
    ) -> NodeContent {
        let mut rec = self.rec.template();
        let mut fns = RowFns::default();
        let mut variants = Vec::new();
        f(&mut RowUi {
            rec: &mut rec,
            fns: &mut fns,
            variants: Some(&mut variants),
            of_control: self.is_control(),
        });
        let rows = TypedRows::new(self.entity.clone(), self.place, list, height.0, fns);
        variants.push(rec.nodes);
        NodeContent::Each(Rc::new(variants), Rc::new(rows))
    }
    /// Shows content that depends on the size of its area. `f` runs again if the size changes,
    /// or like a part.
    #[track_caller]
    pub fn sized(
        &mut self,
        f: impl Fn(&V, [f32; 2], &mut Ui<'_, V>) + 'static,
    ) -> Element<'_, Self, kinds::Area> {
        let (entity, place) = (self.entity.clone(), self.place);
        add(self.rec, Kind::Sized).content = Some(NodeContent::Sized(Rc::new(move |rec, size| {
            entity.read(|view| f(view, size, &mut Ui::at(rec, &entity, place)));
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
        f: impl Fn(&V, &mut Canvas<'_>) + 'static,
    ) -> Element<'_, Self, kinds::Area> {
        let entity = self.entity.clone();
        add(self.rec, Kind::Canvas).content = Some(NodeContent::Canvas(Rc::new(move |canvas| {
            entity.read(|view| f(view, canvas));
        })));
        self.element()
    }

    /// A stack of independently retained drawings with one set of pointer listeners.
    /// Add layers from back to front with [`Element::layer`]. Each layer fills the
    /// content area and tracks its own reads, just like [`Self::canvas`].
    /// The topmost hit in any layer supplies [`PointerEvent::target`](crate::PointerEvent::target).
    ///
    /// Give the stack a size with `.fill()` or explicit dimensions.
    #[track_caller]
    pub fn canvas_layers(&mut self) -> Element<'_, Self, kinds::CanvasLayers> {
        add(self.rec, Kind::Stack).style.look.focusable |= Look::CANVAS_LAYERS;
        self.element()
    }

    /// Shows a control. The builder changes its outermost element, which is the first one that the
    /// control creates. A property that is set here replaces the one that the control set, and
    /// listeners get events together with those of the control.
    ///
    /// The control finds its state again by the line that adds it. If a line adds several, as in a
    /// loop, their order decides. If the order can change, use [`Self::add_keyed`].
    #[track_caller]
    pub fn add(&mut self, control: impl Control<V>) -> Element<'_, Self, kinds::Control> {
        self.add_control(None, control)
    }
    /// Like [`Self::add`], for a control in a loop. `key` finds its elements and its state again when
    /// the order or the number of controls changes. It has to differ from those of the other
    /// controls that the same line adds.
    ///
    /// [`Element::key`] comes too late for this, because the control has its state already.
    #[track_caller]
    pub fn add_keyed(
        &mut self,
        key: impl Hash,
        control: impl Control<V>,
    ) -> Element<'_, Self, kinds::Control> {
        self.add_control(Some(KeyId::of(key)), control)
    }
    #[track_caller]
    fn add_control<C: Control<V>>(
        &mut self,
        key: Option<KeyId>,
        control: C,
    ) -> Element<'_, Self, kinds::Control> {
        let (place, is_repeated) = self.rec.added::<C>(self.place, key);
        let at = self.rec.nodes.len();
        let repeated = is_repeated.then_some(at as u32);
        control.show(&mut Ui::at(self.rec, self.entity, place));
        if self.rec.nodes.len() == at {
            report(
                Site::here(),
                "a control created no element, so nothing can be set for it",
            );
            add(self.rec, Kind::Stack);
        }
        // The tools show the line that adds the control, and not one in the control.
        #[cfg(feature = "devtools")]
        {
            self.rec.nodes[at].site = Site::here();
        }
        self.rec.repeated = repeated;
        if let Some(key) = key {
            let parent = self.rec.nodes[at].parent;
            let nodes = self.rec.nodes[at..].iter_mut();
            for (n, node) in nodes.filter(|n| n.parent == parent).enumerate() {
                // Tests find the first one by the key itself.
                node.key = Some(if n == 0 {
                    key
                } else {
                    KeyId::join((key, n, node.key))
                });
            }
        }
        Element {
            ui: self,
            at: at as u32,
            kind: PhantomData,
        }
    }

    /// Something that belongs to this place of the view, usually a [`Value`](crate::Value) or an
    /// [`ElementRef`]. `init` runs only the first time. Later runs of the part or the view get a
    /// clone of the same thing. It ends with the part of the view that uses it.
    ///
    /// It also keeps the first state of something else: `ui.keep("start", || self.count.get())`
    /// does not change afterwards, and debug builds do not warn about it.
    ///
    /// Each control has keys of its own. If one part uses a key twice for the same type, this is
    /// reported, and the second one keeps something of its own.
    ///
    /// Two keys with the same [`Hash`] are the same key. With a derived one, they are then also equal.
    #[track_caller]
    pub fn keep<S: Clone + 'static>(&self, key: impl Hash, init: impl FnOnce() -> S) -> S {
        self.rec.keep(self.place, key, init)
    }
    /// Creates elements whose listeners and parts get `value` instead of the view. `f` gets it too.
    ///
    /// `value` is made again in each run of the part around it, so it always has the current
    /// arguments. What has to stay comes from [`Self::keep`]. Senders, tasks and
    /// [`Cx::on_change`] belong to the place of the control. They go on when the value is made
    /// again, and then get the new one.
    #[track_caller]
    pub fn control<S: 'static>(&mut self, value: S, f: impl FnOnce(&S, &mut Ui<'_, S>)) {
        let entity = self.rec.control(self.place, value);
        entity.peek(|value| f(value, &mut Ui::new(self.rec, &entity)));
    }
    /// The view or the control that listeners get.
    pub fn entity(&self) -> &Entity<V> {
        self.entity
    }
    /// Makes a listener of this view that a control can call. It does not keep this view, and does
    /// nothing after its end.
    pub fn listener<E: 'static>(
        &self,
        f: impl Fn(&mut V, E, &mut Cx<'_, V>) + 'static,
    ) -> Listener<E> {
        Listener::new(self.entity.downgrade(), f)
    }
    /// Makes content of this view that a control can show with [`Self::insert`].
    ///
    /// Like a [`Self::part`], it runs again after each `cx.notify()` of this view, because `f` can
    /// read any plain field. For content that needs little of a large view, use
    /// [`Self::content_from`].
    pub fn content(&self, f: impl Fn(&V, &mut Ui<'_, V>) + 'static) -> Content {
        Content(self.fill(f))
    }
    /// Makes content that depends only on what `select` takes from this view, such as a key or a
    /// tuple of fields. `select` runs after each `cx.notify()` of the view and for the values that
    /// it reads. `f` runs again only if the result differs, or for the values that it reads itself.
    ///
    /// `f` does not get the view, so it cannot miss a change of a plain field. Listeners and
    /// bindings inside still get the view, and `ui.entity().read(..)` follows its notifications.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{TestUi, Ui, View};
    ///
    /// struct Page { file: u32, has_dialog: bool }
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         let editor = ui.content_from(|this| this.file, |file, ui| {
    ///             // Not again when `has_dialog` changes.
    ///             ui.label(format!("File {file}"));
    ///         });
    ///         ui.insert(&editor);
    ///     }
    /// }
    /// let mut t = TestUi::new(Page { file: 1, has_dialog: false }, [300., 200.]);
    /// t.update(|page, cx| {
    ///     page.file = 2;
    ///     cx.notify();
    /// });
    /// assert!(t.has("File 2"));
    /// ```
    #[track_caller]
    pub fn content_from<K: PartialEq + 'static>(
        &self,
        select: impl Fn(&V) -> K + 'static,
        f: impl Fn(&K, &mut Ui<'_, V>) + 'static,
    ) -> Content {
        let (entity, place) = (self.entity.clone(), self.place);
        let key = crate::derive({
            let entity = entity.clone();
            move || entity.read(&select)
        });
        Content(Rc::new(move |rec| {
            key.with(|key| f(key, &mut Ui::at(rec, &entity, place)));
        }))
    }
    /// Shows content of another view here. It is a part of its own: it runs again for what it
    /// reads, or if the code that made it runs again, but not if only the control does.
    #[track_caller]
    pub fn insert(&mut self, content: &Content) {
        self.group::<kinds::Group>(NodeContent::Part(content.0.clone()));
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
            owner: self.place,
            leaves,
            call: Rc::new(move || entity.update_for(None, |view, cx| f(view, cx))),
        });
    }
    /// Width and height of the window. A part that calls this follows them.
    pub fn window_size(&self) -> [f32; 2] {
        self.rec.around.size.get()
    }
    /// The theme of the window, for calculations: `ui.theme().size(theme::ROW_HEIGHT) * 2.`. A part
    /// that calls this runs again with another theme or density. A property does not need it, because
    /// it takes the names.
    pub fn theme(&self) -> Theme {
        self.rec.around.theme.get()
    }
}
pub(crate) fn build<V: View>(view: &Entity<V>) -> Fill {
    let view = view.clone();
    Rc::new(move |rec| {
        rec.view_id = Some(view.id());
        crate::trace::builds::<V>();
        view.peek(|v| hot::call(|| v.build(&mut Ui::new(rec, &view))));
    })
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
            of_control: self.of_control,
        });
        variants.push(std::mem::take(&mut self.rec.nodes));
    }

    /// Names the rows that [`Element::selection`](crate::Element::selection) can choose, such as
    /// all but the headings of groups. The pointer, the keys, ranges and "select all" skip the
    /// others. Those also get no background under the pointer, and assistive technology hears
    /// nothing about choosing them.
    ///
    /// The condition gets only the data of the row, and it does not follow values. It does not
    /// limit what the application selects. A range in a [`LazyList`](crate::LazyList) makes the
    /// data of all its rows for this. In [`Ui::each`], it does nothing.
    ///
    /// # Panics
    /// If it is in a [`Self::variant`].
    pub fn selectable_by(&mut self, condition: impl Fn(&T) -> bool + 'static) {
        assert!(
            self.variants.is_some(),
            "`ui.selectable_by` is for all rows, so it is outside of the variants"
        );
        self.fns.can_choose = Some(Box::new(condition));
    }

    /// A text that `f` writes for each row.
    #[track_caller]
    pub fn text(
        &mut self,
        f: impl Fn(&V, &Row<T>, &mut Out) -> fmt::Result + 'static,
    ) -> Element<'_, Self, kinds::Label> {
        add(self.rec, Kind::Label);
        let at = self.rec.nodes.len() as u32 - 1;
        self.bind_row(at, RowBind::Text(Box::new(f)), Site::here(), Target::Text);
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
    /// Shows a control in each row: `ui.add(|_, item| checkbox(&item.on, "Done"))`. `f` makes it for
    /// one row, and runs again like [`Self::part`].
    ///
    /// Each row has a control of its own, with its own [`Ui::keep`]. That ends when the row leaves
    /// the visible area of [`Ui::list`], unless something goes on in it, such as an open popup. So
    /// what has to stay belongs to the item. For properties of the control, such as a width, write
    /// [`Self::part`] with [`Ui::add`].
    #[track_caller]
    pub fn add<C: Control<V>>(
        &mut self,
        f: impl Fn(&V, &Row<T>) -> C + 'static,
    ) -> Element<'_, Self, kinds::Group> {
        self.part(move |view, row, ui| {
            ui.add(f(view, row));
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
        add(self.rec, Kind::Group).content = Some(NodeContent::Row(n));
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
fn set<T: 'static>(
    ui: &mut dyn AnyUi,
    at: u32,
    prop: Prop<T>,
    make: fn(T) -> Setting,
    target: Target,
) {
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    crate::icon::register_dom_paths(target);
    match prop.0 {
        PropOf::Fixed(value) => {
            let node = &mut ui.recorder(CORE).nodes[at as usize];
            node.unbind(target);
            make(value).apply(&mut node.style);
        }
        PropOf::Bound(f) => {
            let run = Rc::new(move |_: &mut Out| make(f()));
            ui.bind(CORE, at, run, SiteOf(Site::here()), target);
        }
    }
}
macro_rules! properties {
    ($($(#[$doc:meta])+ $name:ident $t:ty, $setting:ident;)*) => {$(
        $(#[$doc])+
        #[track_caller]
        pub fn $name(self, value: impl Into<Prop<$t>>) -> Self {
            set(self.ui, self.at, value.into(), Setting::$setting, Target::$setting);
            self
        }
    )*};
}
impl<'u, U: AnyUi, K> Element<'u, U, K> {
    pub(crate) fn ui(&mut self) -> &mut U {
        self.ui
    }
    pub(crate) fn node(&mut self) -> &mut Node {
        &mut self.ui.recorder(CORE).nodes[self.at as usize]
    }
    /// The element and all that was recorded after it. For a control, this is what it consists of.
    pub(crate) fn nodes_inside(&mut self) -> &mut [Node] {
        &mut self.ui.recorder(CORE).nodes[self.at as usize..]
    }
    properties! {
        /// A fixed width.
        width Size, Width;
        /// A fixed height.
        height Size, Height;
        /// A part of the limit, from 0 to 1.
        width_fraction f32, WidthFraction;
        /// A part of the limit, from 0 to 1.
        height_fraction f32, HeightFraction;
        /// Color of the text. On a container, labels and icons without their own color
        /// inherit it. Buttons and inputs keep their control colors.
        color Color, Color;
        /// Moves the element from its place in a stack, which lays the stack out again.
        offset [f32; 2], Offset;
        /// Radius of the corners. An element that cuts its content, such as a scroll area, cuts at
        /// these too.
        radius Size, Radius;
    }
    /// Width of the border, inside the element.
    #[track_caller]
    pub fn border(mut self, width: impl Into<Prop<Size>>) -> Self {
        let width: Prop<Size> = width.into();
        #[cfg(debug_assertions)]
        {
            self.node().has_border = true;
        }
        if matches!(width.0, PropOf::Bound(_)) {
            self.node().style.look.changes |= 1;
        }
        set(self.ui, self.at, width, Setting::Border, Target::Border);
        self
    }
    /// The look of what lies above a page: background, border, corners and shadow. A
    /// [popup](Ui::popup) and a [dialog](Ui::dialog) have no look of their own, so give this to the
    /// outermost element of their content. Later calls change parts of it.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// # use rxui::{Ui, Value, View};
    /// struct Page {
    ///     is_open: Value<bool>,
    /// }
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.button("Help").on_click(|this, _| this.is_open.set(true));
    ///         ui.popup(&self.is_open, |_, ui| {
    ///             ui.column().raised().padding(12.).show(|ui| {
    ///                 ui.label("Press a button to start");
    ///             });
    ///         });
    ///     }
    /// }
    /// ```
    #[track_caller]
    pub fn raised(self) -> Self {
        self.background(theme::RAISED)
            .border(1.)
            .border_color(theme::RAISED_BORDER)
            .radius(theme::RADIUS_LARGE)
            .shadow(theme::POPOVER_SHADOW)
    }
    /// Fill color, or a [`Gradient`].
    #[track_caller]
    pub fn background(mut self, fill: impl Into<Background>) -> Self {
        match fill.into().0 {
            Filled::Color(color) => self.box_color(color, Setting::Background, Target::Background),
            Filled::Gradient(Gradient { colors, direction }) => {
                let node = self.node();
                node.unbind(Target::Background);
                let look = &mut node.style.look;
                [look.background, look.background_end] = colors;
                look.changes = look.changes & !(Look::DOWN | Look::RIGHT) | direction;
                self
            }
        }
    }
    /// Color of the border, which also needs [`Self::border`].
    #[track_caller]
    pub fn border_color(self, value: impl Into<Prop<Color>>) -> Self {
        self.box_color(value.into(), Setting::BorderColor, Target::BorderColor)
    }
    #[track_caller]
    fn box_color(mut self, prop: Prop<Color>, make: fn(Color) -> Setting, target: Target) -> Self {
        if matches!(prop.0, PropOf::Bound(_)) {
            self.node().style.look.changes |= 1;
        }
        set(self.ui, self.at, prop, make, target);
        self
    }
    /// Multiplies the alpha of the element and its content. A change writes only one entry.
    #[track_caller]
    pub fn opacity(mut self, value: impl Into<Prop<f32>>) -> Self {
        self.node().style.look.grouped = 1;
        set(
            self.ui,
            self.at,
            value.into(),
            Setting::Opacity,
            Target::Opacity,
        );
        self
    }
    /// Moves the element on the screen without layout. A change writes only one entry.
    #[track_caller]
    pub fn translate(mut self, value: impl Into<Prop<[f32; 2]>>) -> Self {
        self.node().style.look.grouped = 1;
        set(
            self.ui,
            self.at,
            value.into(),
            Setting::Translate,
            Target::Translate,
        );
        self
    }
    /// Whether the element and its content get no input. They look paler, and a click on them does
    /// not reach the elements around them either.
    ///
    /// The keyboard focus stays if it is there already, so an input that is disabled during a
    /// request can go on afterwards. Until then, keys go to the elements around it.
    #[track_caller]
    pub fn disabled(mut self, value: impl Into<Prop<bool>>) -> Self {
        self.node().style.look.grouped = 1;
        set(
            self.ui,
            self.at,
            value.into(),
            Setting::Disabled,
            Target::Disabled,
        );
        self
    }
    /// Whether the element and its content get no input, as with [`Self::disabled`]. They look as
    /// always and are not announced as disabled. Use it for content behind a lesson or an overlay.
    ///
    /// It shows no tooltip either. A wheel still scrolls.
    #[track_caller]
    pub fn inert(self, value: impl Into<Prop<bool>>) -> Self {
        set(
            self.ui,
            self.at,
            value.into(),
            Setting::Inert,
            Target::Inert,
        );
        self
    }
    /// Lets `reference` name this element, beside others that name it already.
    pub fn reference(mut self, reference: &ElementRef) -> Self {
        let names = &mut self.node().references.get_or_insert_default().names;
        names.reserve_exact(1);
        names.push(reference.clone());
        self
    }
    /// Whether the element can have the keyboard focus. Buttons and inputs can by themselves.
    pub fn focusable(mut self, focusable: bool) -> Self {
        let look = &mut self.node().style.look;
        look.focusable = look.focusable & !Look::TAKES_FOCUS | if focusable { 1 } else { 2 };
        self
    }
    /// Whether Tab stops at the element, if it can have the focus. Without it, a click,
    /// [`Cx::focus`](crate::Cx::focus) and assistive technology still give it the focus, and Tab goes
    /// on from there.
    ///
    /// Use it for what another key reaches, such as the parts of a control that arrow keys move
    /// between, or for a second way to something that Tab reaches already. It says nothing about
    /// the elements inside.
    pub fn tab_stop(mut self, stops: bool) -> Self {
        let look = &mut self.node().style.look;
        look.focusable = look.focusable & !Look::NO_TAB | if stops { 0 } else { Look::NO_TAB };
        self
    }
    /// Makes the element act as a button: it can have the keyboard focus, Enter and Space click it,
    /// and a click that its [`on_click`](Element::on_click) gets ends there. It keeps its look.
    ///
    /// With the role of a checkbox, a switch or a radio button, only Space clicks it. Enter then
    /// presses the [`default_button`](Element::default_button) of the dialog. See
    /// [`accessibility_role`](Element::accessibility_role).
    ///
    /// `ui.row().pressable().on_click(..).show(..)` is a button with any content.
    pub fn pressable(mut self) -> Self {
        let look = &mut self.node().style.look;
        look.focusable = look.focusable & !Look::TAKES_FOCUS | 1 | Look::PRESSABLE;
        self
    }
    /// Whether the pointer can reach the element and its content. Without it, a label above a button
    /// takes the click of the button.
    pub fn pointer_events(mut self, on: bool) -> Self {
        let look = &mut self.node().style.look;
        look.focusable = look.focusable & !Look::NO_POINTER | if on { 0 } else { Look::NO_POINTER };
        self
    }
    /// Lets the user select and copy this text, or the texts of all labels inside of a container.
    ///
    /// Buttons and inputs inside keep their own use of the pointer. A window has one selection, which
    /// ends with a press elsewhere, or when a label at one of its ends goes or gets another text. In a
    /// [`Ui::list`], only rows near the visible area can be part of it.
    ///
    /// A drag that selects something is no click for the elements around.
    pub fn selectable(mut self) -> Self {
        self.node().style.look.focusable |= Look::SELECTABLE;
        self
    }
    /// The shape of the pointer above the element, unless something inside has its own. While an
    /// element has captured the pointer, its shape counts.
    pub fn cursor(mut self, cursor: Cursor) -> Self {
        let look = &mut self.node().style.look;
        let others = look.focusable & !Look::CURSORS;
        look.focusable = others | (cursor as u32 + 1) << Look::CURSOR;
        self
    }
    /// Finds this element again when a part or a view runs again, even if its place differs. Two keys
    /// with the same [`Hash`] are the same key.
    ///
    /// A control in a loop needs [`Ui::add_keyed`] instead.
    #[track_caller]
    pub fn key(mut self, key: impl Hash) -> Self {
        if self.ui.recorder(CORE).repeated == Some(self.at) {
            report(
                Site::here(),
                "`key` comes too late for the state of a control in a loop. Use `ui.add_keyed`",
            );
        }
        self.node().key = Some(KeyId::of(key));
        self
    }
    numbers! {
        /// Takes the width that is left, or the whole width if it is not in a row.
        fill_width() node {
            node.unbind(Target::Width); node.style.layout.size[0] = Length::new(Length::FILL, 1.); }
        /// Takes the height that is left, or the whole height if it is not in a column.
        fill_height() node {
            node.unbind(Target::Height); node.style.layout.size[1] = Length::new(Length::FILL, 1.); }
        /// Takes the room that is left in both directions: [`Self::fill_width`] and
        /// [`Self::fill_height`].
        fill() node {
            node.unbind(Target::Width);
            node.unbind(Target::Height);
            node.style.layout.size = [Length::new(Length::FILL, 1.); 2];
        }
        /// Like [`Self::fill_width`], with a part of the room that grows with `weight`.
        fill_width_weight(weight: f32) node {
            node.unbind(Target::Width);
            node.style.layout.size[0] = Length::new(Length::FILL, clean(weight));
        }
        /// Like [`Self::fill_height`], with a part of the room that grows with `weight`.
        fill_height_weight(weight: f32) node {
            node.unbind(Target::Height);
            node.style.layout.size[1] = Length::new(Length::FILL, clean(weight));
        }
        /// As wide as the content, but at most as wide as the room that is left.
        shrink_width() node {
            node.unbind(Target::Width); node.style.layout.size[0] = Length::new(Length::SHRINK, 0.); }
        /// As high as the content, but at most as high as the room that is left.
        shrink_height() node {
            node.unbind(Target::Height); node.style.layout.size[1] = Length::new(Length::SHRINK, 0.); }
        /// The smallest width. It wins over the largest one.
        min_width(width: impl Into<Size>) node { node.style.layout.min[0] = width.into().0; }
        /// The smallest height. It wins over the largest one.
        min_height(height: impl Into<Size>) node { node.style.layout.min[1] = height.into().0; }
        /// The largest width.
        max_width(width: impl Into<Size>) node { node.style.layout.max[0] = width.into().0; }
        /// The largest height.
        max_height(height: impl Into<Size>) node { node.style.layout.max[1] = height.into().0; }
        /// Room around the element.
        margin(all: impl Into<Size>) node { node.style.layout.margin = [all.into().0; 4]; }
        /// Room around the element at the left and the right, beside what [`Self::margin`] set before.
        margin_x(size: impl Into<Size>) node { let size = size.into().0;
            node.style.layout.margin[0] = size;
            node.style.layout.margin[2] = size;
        }
        /// Room around the element at the top and the bottom, beside what [`Self::margin`] set before.
        margin_y(size: impl Into<Size>) node { let size = size.into().0;
            node.style.layout.margin[1] = size;
            node.style.layout.margin[3] = size;
        }
        /// Room around the element at the left, beside what [`Self::margin`] set before.
        margin_left(size: impl Into<Size>) node { node.style.layout.margin[0] = size.into().0; }
        /// Room around the element at the top, beside what [`Self::margin`] set before.
        margin_top(size: impl Into<Size>) node { node.style.layout.margin[1] = size.into().0; }
        /// Room around the element at the right, beside what [`Self::margin`] set before.
        margin_right(size: impl Into<Size>) node { node.style.layout.margin[2] = size.into().0; }
        /// Room around the element at the bottom, beside what [`Self::margin`] set before.
        margin_bottom(size: impl Into<Size>) node { node.style.layout.margin[3] = size.into().0; }
        /// Room inside the element.
        padding(all: impl Into<Size>) node { node.style.layout.padding = [all.into().0; 4]; }
        /// Room inside the element at the left and the right, beside what [`Self::padding`] set before.
        padding_x(size: impl Into<Size>) node { let size = size.into().0;
            node.style.layout.padding[0] = size;
            node.style.layout.padding[2] = size;
        }
        /// Room inside the element at the top and the bottom, beside what [`Self::padding`] set before.
        padding_y(size: impl Into<Size>) node { let size = size.into().0;
            node.style.layout.padding[1] = size;
            node.style.layout.padding[3] = size;
        }
        /// Room inside the element at the left, beside what [`Self::padding`] set before.
        padding_left(size: impl Into<Size>) node { node.style.layout.padding[0] = size.into().0; }
        /// Room inside the element at the top, beside what [`Self::padding`] set before.
        padding_top(size: impl Into<Size>) node { node.style.layout.padding[1] = size.into().0; }
        /// Room inside the element at the right, beside what [`Self::padding`] set before.
        padding_right(size: impl Into<Size>) node { node.style.layout.padding[2] = size.into().0; }
        /// Room inside the element at the bottom, beside what [`Self::padding`] set before.
        padding_bottom(size: impl Into<Size>) node { node.style.layout.padding[3] = size.into().0; }
        /// As high as the content, but at least [`theme::CONTROL_HEIGHT`], as buttons and inputs
        /// are. [`Self::height`] and other sizes replace this rule.
        control_height() node {
            node.unbind(Target::Height);
            node.style.layout.size[1] = Length::new(Length::FIT, theme::CONTROL_HEIGHT.0);
        }
        /// Place in the room that a parent has, horizontally and vertically. A row or column
        /// only uses the one across its direction. A container without a size then fits its
        /// content.
        align_self(x: Align, y: Align) node {
            node.style.layout.align_self = [x.code(), y.code()];
        }
        /// A shadow below the box of the element, such as [`theme::POPOVER_SHADOW`]. An element
        /// has one shadow, so this replaces that of its text.
        shadow(shadow: Shadow) node {
            node.style.look.set_shadow(shadow);
            node.style.look.changes &= !Look::TEXT_SHADOW;
        }
        /// A border only at the top, beside those of other sides. All have one color.
        ///
        /// Such a border ends where a round corner starts. Debug builds report that.
        border_top(width: impl Into<Size>) node { node.style.look.border_side(1, width.into()); }
        /// A border at the right, like [`Self::border_top`].
        border_right(width: impl Into<Size>) node { node.style.look.border_side(2, width.into()); }
        /// A border at the bottom, like [`Self::border_top`].
        border_bottom(width: impl Into<Size>) node { node.style.look.border_side(3, width.into()); }
        /// A border at the left, like [`Self::border_top`].
        border_left(width: impl Into<Size>) node { node.style.look.border_side(0, width.into()); }
        /// Radii of the corners, from the top left clockwise.
        radii(corners: [impl Into<Size>; 4]) node {
            node.unbind(Target::Radius);
            node.style.look.radii = corners.map(|c| c.into().0); }
        /// Fill color under the pointer.
        hover_background(color: Color) node { node.style.look.hover_background = color; }
        /// Fill color while pressed.
        pressed_background(color: Color) node { node.style.look.pressed_background = color; }
        /// Color of the border when a key gave the focus to the element.
        focus_border_color(color: Color) node { node.style.look.focus_border = color; }
        /// Cuts content outside of the element. With a [`radius`](Self::radius), this cuts at the
        /// round corners, inside of the border. The pointer still finds content in the part of a
        /// corner that does not show.
        clip() node { node.style.look.clip = 1; }
    }
}
/// Kinds that have a text.
macro_rules! text_methods {
    ($($kind:ident)*) => {$(
        impl<U: AnyUi> Element<'_, U, kinds::$kind> {
            properties! {
                /// Size of the font.
                font_size Size, FontSize;
                /// Distance between lines, as a factor of the font size. The distance is a
                /// whole number of logical pixels.
                line_height f32, LineHeight;
            }
            numbers! {
                /// Place of the text in the element, if there is more room than it needs. Each
                /// line of a wrapped text has it by itself.
                text_align(align: Align) node { node.style.layout.align = align.code(); }
                /// Weight of the font, such as 400 or 700.
                font_weight(weight: u16) node { node.style.layout.weight = weight.into(); }
                /// The font. All text has [`FontFamily::SANS_SERIF`] by default.
                font_family(family: FontFamily) node {
                    let font = &mut node.style.layout.font;
                    *font = *font & !u32::from(u16::MAX) | u32::from(family.0);
                }
                /// Letters that all have the same width, for code and numbers.
                monospace() node {
                    let font = &mut node.style.layout.font;
                    *font = *font & !u32::from(u16::MAX) | u32::from(FontFamily::MONOSPACE.0);
                }
                /// Slanted letters. A font without them is slanted when it is drawn.
                italic() node { node.style.layout.font |= LayoutStyle::ITALIC; }
                /// All digits have the same width.
                tabular() node { node.style.layout.font |= LayoutStyle::TABULAR; }
                /// Breaks lines instead of cutting the text. Without a width, it also does
                /// [`Self::shrink_width`], so the text is at most as wide as the space that is left.
                wrap() node {
                    let style = &mut node.style.layout;
                    style.font |= LayoutStyle::WRAP;
                    if style.size[0].kind == Length::FIT {
                        style.size[0] = Length::new(Length::SHRINK, 0.);
                    }
                }
            }
        }
    )*};
}
text_methods!(Label Button Input TextArea);
impl<U: AnyUi> Element<'_, U, kinds::Label> {
    /// Breaks lines as [`Self::wrap`], and shows at most this many. The last one then has an
    /// ellipsis, at its end or where [`Self::ellipsis`] says. The largest number is 2,047.
    ///
    /// Assistive technology gets the whole text, and so does the clipboard if the user selects all
    /// of it.
    pub fn max_lines(self, lines: u32) -> Self {
        let mut element = self.wrap();
        let font = &mut element.node().style.layout.font;
        *font = *font & !(u32::MAX << LayoutStyle::LINES)
            | lines.clamp(1, LayoutStyle::MOST_LINES) << LayoutStyle::LINES;
        element
    }
    /// Where a text without enough room is cut, for example
    /// `ui.label(&self.path).ellipsis(Ellipsis::Middle)`. This needs one line, which a label has by
    /// itself, or [`Self::max_lines`], and then it is the place in the last line.
    ///
    /// Without a width, it also does [`Self::shrink_width`], so the text is at most as wide as the
    /// space that is left.
    pub fn ellipsis(mut self, ellipsis: Ellipsis) -> Self {
        let style = &mut self.node().style.layout;
        style.font =
            style.font & !(3 << LayoutStyle::ELLIPSIS) | (ellipsis as u32) << LayoutStyle::ELLIPSIS;
        if style.size[0].kind == Length::FIT {
            style.size[0] = Length::new(Length::SHRINK, 0.);
        }
        self
    }
    /// Sets size and weight for what the text is. A screen reader hears that a subheading, a
    /// heading or a title is a heading.
    pub fn text_role(mut self, role: TextRole) -> Self {
        let layout = &mut self.node().style.layout;
        layout.font_size = role.size().0;
        layout.weight = if role.is_heading() { 600 } else { 400 };
        match role.is_heading() {
            true => self.accessibility_role(Role::Heading),
            false => self,
        }
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::CanvasLayers> {
    /// Adds a retained drawing above the previous layers. Changing a value read by
    /// this layer leaves the geometry of layers that do not read it intact.
    #[track_caller]
    pub fn layer(self, draw: impl Fn(&V, &mut Canvas<'_>) + 'static) -> Self {
        let parent = self.ui.rec.open(self.at);
        self.ui.canvas(draw).fill().pointer_events(false);
        self.ui.rec.close(parent);
        self
    }
}

impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Label> {
    /// A link of the text was clicked, or opened with Enter. `f` gets the number that
    /// [`Out::link`] got. The elements around the label get no click then.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// # use rxui::{Ui, Value, View};
    /// struct Saved {
    ///     path: Value<String>,
    ///     is_open: Value<bool>,
    /// }
    /// const OPEN: u32 = 0;
    /// impl View for Saved {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.text(|this, out| {
    ///             out.push("Saved to ")?;
    ///             out.monospace().push(&this.path.get())?;
    ///             out.push(". ")?;
    ///             out.link(OPEN).push("Open the folder")
    ///         })
    ///         .on_link(|this, link, _| this.is_open.set(link == OPEN));
    ///     }
    /// }
    /// ```
    #[track_caller]
    pub fn on_link(self, f: impl Fn(&mut V, u32, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.ui.entity.clone();
        self.listen(
            On::Link,
            false,
            Rc::new(move |event| {
                entity.update_for(Some(event), |view, cx| f(view, event.link(), cx));
            }),
        )
    }
}
impl<V: 'static, T: 'static> Element<'_, RowUi<'_, V, T>, kinds::Label> {
    /// A link of the text was clicked, or opened with Enter. `f` gets the number that
    /// [`Out::link`] got. The elements around the label get no click then.
    #[track_caller]
    pub fn on_link(self, f: impl Fn(&mut V, &Row<T>, u32, &mut Cx<'_, V>) + 'static) -> Self {
        let call: RowCall<V, T> =
            Box::new(move |view, row, event, cx| f(view, row, event.link(), cx));
        self.ui.listen_row(self.at, On::Link, false, call);
        self
    }
}
impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
    /// The view or the control that listeners get.
    pub(crate) fn view(&self) -> &Entity<V> {
        self.ui.entity
    }
}
macro_rules! input_methods {
    ($($kind:ident)*) => {$(
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::$kind> {
    pub(crate) fn spec(&mut self) -> &mut InputSpec {
        match self.node().own.as_deref_mut() {
            Some(OwnSpec::Input(spec)) => spec,
            _ => unreachable!("an input has its functions"),
        }
    }
    /// Gets the text that the user wants, instead of the value. The application decides what becomes
    /// of it: directly afterwards, the input shows its value.
    ///
    /// Without setting the value there, the input accepts no letter. To react after a change, use
    /// [`Cx::on_change`] with the value.
    pub fn on_propose(mut self, f: impl Fn(&mut V, String, &mut Cx<'_, V>) + 'static) -> Self {
        let entity = self.ui.entity.clone();
        #[cfg(all(target_arch = "wasm32", feature = "dom"))]
        {
            self.spec().dom = None;
        }
        self.spec().propose = Some(Rc::new(move |text| {
            entity.update_for(None, |view, cx| f(view, text, cx));
        }));
        self
    }
    /// Runs `f` for Enter. The key then goes nowhere else.
    ///
    /// Without this, Enter goes to the elements around an input in one line, and to the default button
    /// of a dialog. In a text area, Command (Control on other systems) and Enter submit, see
    /// [`Element::submit_with_enter`].
    #[track_caller]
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
    )*};
}
input_methods!(Input TextArea);
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Input> {
    /// Shows a dot for each character. Nobody can copy the text, input methods do not work, and
    /// assistive technology gets the dots.
    pub fn password(mut self) -> Self {
        self.spec().is_password = true;
        self
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::TextArea> {
    fn area(&mut self) -> &mut AreaSpec {
        self.spec()
            .area
            .as_mut()
            .expect("a text area has its lines")
    }
    /// It is at least this high. Without it, this is 3.
    pub fn min_lines(mut self, lines: u32) -> Self {
        self.area().lines[0] = lines;
        self
    }
    /// With more lines, the text scrolls. Without this, the area is as high as its text, and writes
    /// all of it into the scene. A long text should have it, or a height.
    pub fn max_lines(mut self, lines: u32) -> Self {
        self.area().lines[1] = lines;
        self
    }
    /// Enter submits, as in a chat, and Shift with Enter breaks the line. It needs
    /// [`Self::on_submit`].
    pub fn submit_with_enter(mut self) -> Self {
        self.area().submits_with_enter = true;
        self
    }
}
impl<U: AnyUi> Element<'_, U, kinds::Button> {
    fn kind_of_button(mut self, colors: [Color; 5], weight: u32) -> Self {
        let style = &mut self.node().style;
        [
            style.look.background,
            style.look.border_color,
            style.look.color,
            style.look.hover_background,
            style.look.pressed_background,
        ] = colors;
        style.layout.weight = weight;
        self
    }
    /// The most important action of a window or a dialog, filled with [`theme::ACCENT`].
    pub fn primary(self) -> Self {
        let colors = [
            theme::ACCENT,
            Color::NONE,
            theme::ACCENT_TEXT,
            theme::ACCENT_HOVER,
            theme::ACCENT_PRESSED,
        ];
        self.kind_of_button(colors, 500)
    }
    /// A button without a box until the pointer is there, for example in a toolbar.
    pub fn quiet(self) -> Self {
        let colors = [
            Color::NONE,
            Color::NONE,
            theme::TEXT_MUTED,
            theme::ROW_HOVER,
            theme::CONTROL_PRESSED,
        ];
        self.kind_of_button(colors, 400)
    }
    /// An action that destroys something, in the color [`theme::DANGER`].
    pub fn danger(self) -> Self {
        let colors = [
            theme::CONTROL,
            theme::DANGER.with_alpha(0.44),
            theme::DANGER,
            theme::DANGER_SUBTLE.with_alpha(0.55),
            theme::DANGER_SUBTLE,
        ];
        self.kind_of_button(colors, 500)
    }
    /// Enter presses this button if nothing else in the dialog around it uses the key.
    pub fn default_button(mut self) -> Self {
        self.node().style.look.focusable |= Look::DEFAULT_BUTTON;
        self
    }
}
macro_rules! line_methods {
    ($($kind:ident)*) => {$(
        impl<U: AnyUi> Element<'_, U, kinds::$kind> {
            numbers! {
                /// Room between two children.
                gap(gap: impl Into<Size>) node { node.style.layout.gap = gap.into().0; }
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
impl<U: AnyUi> Element<'_, U, kinds::Line> {
    /// Groups the buttons directly in this row or column into one Tab stop.
    ///
    /// Left and Right move focus in a row, Up and Down in a column. They wrap. Home and End
    /// reach the first and last buttons. Tab returns to the last focused button when possible.
    /// This includes [`pressable`](Self::pressable) elements. Disabled buttons and those with
    /// [`tab_stop(false)`](Self::tab_stop) are skipped. Inputs keep their own Tab stops and keys.
    pub fn roving_focus(mut self) -> Self {
        self.node().style.look.focusable |= Look::ROVING;
        self
    }
    /// Puts the texts of the children of a row on one line, also if their sizes differ. In a column,
    /// this is [`Align::Start`].
    ///
    /// The first line of text in each child counts, also inside of a button, an input or a
    /// container. A child without a text, such as an icon, an image or a scroll area, stands on the
    /// line. A child with [`align_self`](Element::align_self) or
    /// [`fill_height`](Element::fill_height) keeps the place that this gives it.
    pub fn align_baseline(mut self) -> Self {
        self.node().style.layout.align = LayoutStyle::BASELINE;
        self
    }
}
impl<U: AnyUi> Element<'_, U, kinds::Wrap> {
    numbers! {
        /// Room between two children of a line, and between two lines.
        gap(gap: impl Into<Size>) node {
            let gap = gap.into().0;
            (node.style.layout.gap, node.style.layout.row_height) = (gap, gap);
        }
        /// Room between two children of a line.
        gap_x(gap: impl Into<Size>) node { node.style.layout.gap = gap.into().0; }
        /// Room between two lines.
        gap_y(gap: impl Into<Size>) node { node.style.layout.row_height = gap.into().0; }
        /// Place of the children in the height of their line. Without it, containers without a
        /// height are as high as the line.
        align(align: Align) node { node.style.layout.align = align.code(); }
        /// Place of the children along each line.
        justify(justify: Justify) node { node.style.layout.justify = justify as u32; }
    }
}
macro_rules! parents {
    ($($kind:ident)*) => {$(
        impl<U: AnyUi> Element<'_, U, kinds::$kind> {
            /// Creates the children.
            #[cfg_attr(not(debug_assertions), expect(unused_mut))]
            pub fn show(mut self, f: impl FnOnce(&mut U)) {
                #[cfg(debug_assertions)]
                {
                    self.node().needs_show = false;
                }
                let parent = self.ui.recorder(CORE).open(self.at);
                f(self.ui);
                self.ui.recorder(CORE).close(parent);
            }
        }
    )*};
}
parents!(Line Wrap Stack Scroll);

macro_rules! listeners {
    ($($(#[$doc:meta])+ $name:ident $event:ty, $on:ident $capture:literal $get:ident;)*) => {
        /// Listeners of a view.
        impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
            #[track_caller]
            pub(crate) fn listen(mut self, on: On, capture: bool, call: Rc<dyn Fn(&EventState)>) -> Self {
                let of_control = self.ui.is_control();
                let listener = NodeListener {
                    on,
                    capture,
                    of_control,
                    call: Call::View(call),
                    site: Site::here(),
                };
                push_few(&mut self.node().listeners, 1, listener);
                self
            }
            #[track_caller]
            fn listen_plain(
                self,
                on: On,
                capture: bool,
                f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let entity = self.ui.entity.clone();
                self.listen(on, capture, Rc::new(move |event| {
                    entity.update_for(Some(event), |view, cx| f(view, cx));
                }))
            }
            /// The primary button was pressed and released on the element, or a key pressed it.
            ///
            /// A click ends at the control that used it: at a button, at an element with
            /// [`Element::pressable`], and at each listener that a control wrote. Other elements let
            /// it go on to the elements around them.
            ///
            /// A listener gets `&mut V`, so the name of a method fits only if that takes
            /// `&mut self`: `.on_click(Self::save)`. For one with `&self`, the compiler says "type
            /// mismatch in function arguments". Write `.on_click(|this, cx| this.save(cx))` then.
            /// This is the same for all listeners.
            #[track_caller]
            pub fn on_click(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_plain(On::Click, false, f)
            }
            /// Two clicks followed each other. Both reach [`Self::on_click`] before.
            ///
            /// It goes on to the elements around as a click does, but no further than a button.
            #[track_caller]
            pub fn on_double_click(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_plain(On::DoubleClick, false, f)
            }
            /// Like [`Self::on_click`], before the elements inside get the event.
            #[track_caller]
            pub fn on_click_capture(self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_plain(On::Click, true, f)
            }
            /// Runs `f` for exactly this key with exactly these modifiers, such as
            /// `Key::Char('s').with_command()`. Nothing else then uses the key.
            ///
            /// It works while the focus is in this element, at the place of [`Self::on_key`]. A held
            /// key counts once. If a menu shows the shortcut too, use a [`Command`](crate::Command).
            #[track_caller]
            pub fn on_shortcut(
                self,
                shortcut: impl Into<KeyEvent>,
                f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let (entity, shortcut) = (self.ui.entity.clone(), shortcut.into());
                self.listen(On::Key, false, Rc::new(move |event| {
                    if event.takes(shortcut) {
                        entity.update_for(Some(event), |view, cx| f(view, cx));
                    }
                }))
            }
            #[track_caller]
            fn listen_flag(
                self,
                on: On,
                f: impl Fn(&mut V, bool, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let entity = self.ui.entity.clone();
                self.listen(on, false, Rc::new(move |event| {
                    entity.update_for(Some(event), |view, cx| f(view, event.inside(), cx));
                }))
            }
            /// The pointer came onto the element (`true`), or left it.
            #[track_caller]
            pub fn on_hover(self, f: impl Fn(&mut V, bool, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_flag(On::Hover, f)
            }
            /// The keyboard focus came to the element or into it (`true`), or left it.
            #[track_caller]
            pub fn on_focus(self, f: impl Fn(&mut V, bool, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_flag(On::Focus, f)
            }
            /// Assistive technology opens (`true`) or closes the element. Only an element with
            /// [`Self::accessibility_expanded`] gets it, and only if this is a change. Without a
            /// listener, the element gets a click instead.
            #[track_caller]
            pub fn on_accessibility_expand(self, f: impl Fn(&mut V, bool, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_flag(On::Expand, f)
            }
            $($(#[$doc])+
            #[track_caller]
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
            #[track_caller]
            fn listen_plain(
                self,
                on: On,
                capture: bool,
                f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let call: RowCall<V, T> = Box::new(move |view, row, _, cx| f(view, row, cx));
                self.ui.listen_row(self.at, on, capture, call);
                self
            }
            #[track_caller]
            pub(crate) fn listen_row_event(
                self,
                on: On,
                f: impl Fn(&mut V, &Row<T>, &EventState, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                self.ui.listen_row(self.at, on, false, Box::new(f));
                self
            }
            /// The primary button was pressed and released on the element, or a key pressed it.
            ///
            /// A click ends at the control that used it: at a button, at an element with
            /// [`Element::pressable`], and at each listener that a control wrote. Other elements let
            /// it go on to the elements around them.
            #[track_caller]
            pub fn on_click(self, f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_plain(On::Click, false, f)
            }
            /// Two clicks followed each other. Both reach [`Self::on_click`] before.
            ///
            /// It goes on to the elements around as a click does, but no further than a button.
            #[track_caller]
            pub fn on_double_click(self, f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_plain(On::DoubleClick, false, f)
            }
            /// Like [`Self::on_click`], before the elements inside get the event.
            #[track_caller]
            pub fn on_click_capture(
                self,
                f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                self.listen_plain(On::Click, true, f)
            }
            /// Runs `f` for exactly this key with exactly these modifiers, while the focus is in the
            /// row. Nothing else then uses the key.
            #[track_caller]
            pub fn on_shortcut(
                self,
                shortcut: impl Into<KeyEvent>,
                f: impl Fn(&mut V, &Row<T>, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                let shortcut = shortcut.into();
                self.ui.listen_row(self.at, On::Key, false, Box::new(move |view, row, event, cx| {
                    if event.takes(shortcut) {
                        f(view, row, cx);
                    }
                }));
                self
            }
            #[track_caller]
            fn listen_flag(
                self,
                on: On,
                f: impl Fn(&mut V, &Row<T>, bool, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                self.listen_row_event(on, move |view, row, event, cx| f(view, row, event.inside(), cx))
            }
            /// The pointer came onto the element (`true`), or left it.
            #[track_caller]
            pub fn on_hover(self, f: impl Fn(&mut V, &Row<T>, bool, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_flag(On::Hover, f)
            }
            /// The keyboard focus came to the element or into it (`true`), or left it.
            #[track_caller]
            pub fn on_focus(self, f: impl Fn(&mut V, &Row<T>, bool, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_flag(On::Focus, f)
            }
            /// Assistive technology opens (`true`) or closes the row. Only a row with
            /// [`Self::bind_accessibility_expanded`] gets it, and only if this is a change. Without
            /// a listener, the row gets a click instead.
            #[track_caller]
            pub fn on_accessibility_expand(self, f: impl Fn(&mut V, &Row<T>, bool, &mut Cx<'_, V>) + 'static) -> Self {
                self.listen_flag(On::Expand, f)
            }
            $($(#[$doc])+
            #[track_caller]
            pub fn $name(
                self,
                f: impl Fn(&mut V, &Row<T>, &$event, &mut Cx<'_, V>) + 'static,
            ) -> Self {
                self.ui.listen_row(self.at, On::$on, $capture, Box::new(move |view, row, event, cx| {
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
    /// The user asked for a menu: with the second button, with Control and a click on a Mac, or
    /// with the key for it. Then `position` is below the element with the focus.
    ///
    /// Only the closest element with this listener gets it.
    on_context_menu PointerEvent, ContextMenu false pointer;
    /// The wheel moved. `cx.prevent_default()` stops scrolling.
    on_wheel WheelEvent, Wheel false wheel;
    /// Like [`Self::on_wheel`], before the elements inside get the event.
    on_wheel_capture WheelEvent, Wheel true wheel;
    /// A pinch over this element on macOS, in WebCanvas or in an embedding host.
    /// WebCanvas sends Ctrl-wheel as a pinch. Call `cx.prevent_default()` to
    /// consume it instead of zooming the browser page.
    on_pinch PinchEvent, Pinch false pinch;
    /// Like [`Self::on_pinch`], before the elements inside get the event.
    on_pinch_capture PinchEvent, Pinch true pinch;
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
    on_raw_motion MotionEvent, Motion false motion;
    /// The focus, the pointer lock or fullscreen of the window changed. Each element that listens
    /// gets this, wherever the focus is.
    on_window WindowEvent, Window false window;
    /// A key for a menu bar in the window: F10, Alt alone, or Alt with a letter. Each element that
    /// listens gets this, wherever the focus is, until one calls `cx.prevent_default()`. The keys
    /// come only if nothing else used them, and not in a browser. An open dialog keeps F10 and the
    /// letters.
    ///
    /// The control `menu_bar` of `rxui` does all of this. This is for a bar of your own, together
    /// with [`Cx::borrow_focus`]. Give the bar [`Role::MenuBar`](crate::Role::MenuBar): then keys and
    /// commands without a focus go to the next outermost element of the view.
    on_menu_key MenuKey, MenuKey false menu_key;
}
/// Bindings whose functions can give another type, such as a number for a size.
macro_rules! converted_bindings {
    ([$($k:ident)?] $kind:ty; $($(#[$doc:meta])+ $name:ident $t:ty, $row:ident $setting:ident $($mark:ident)?;)*) => {
        /// Properties that a function of the view computes. It runs again when a value that it
        /// reads changes.
        impl<V: 'static $(, $k)?> Element<'_, Ui<'_, V>, $kind> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name<S: Into<$t>>(self, f: impl Fn(&V) -> S + 'static) -> Self {
                #[cfg(all(target_arch="wasm32", feature="dom"))]
                crate::icon::register_dom_paths(Target::$setting);
                $(self.ui.rec.nodes[self.at as usize].style.look.$mark |= 1;)?
                let run: Run = Rc::new(OfView {
                    entity: self.ui.entity.clone(),
                    f: move |view: &V, _: &mut Out| Setting::$setting(f(view).into()),
                });
                self.ui.bind(CORE, self.at, run, SiteOf(Site::here()), Target::$setting);
                self
            })*
        }
        /// Properties that a function computes for each row.
        impl<V: 'static, T: 'static $(, $k)?> Element<'_, RowUi<'_, V, T>, $kind> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name<S: Into<$t>>(self, f: impl Fn(&V, &Row<T>) -> S + 'static) -> Self {
                #[cfg(all(target_arch="wasm32", feature="dom"))]
                crate::icon::register_dom_paths(Target::$setting);
                $(self.ui.rec.nodes[self.at as usize].style.look.$mark |= 1;)?
                let f = Box::new(move |view: &V, row: &Row<T>| f(view, row).into());
                let bind = RowBind::$row(f, Setting::$setting);
                self.ui.bind_row(self.at, bind, Site::here(), Target::$setting);
                self
            })*
        }
    };
}
macro_rules! bindings {
    ([$($k:ident)?] $kind:ty; $($(#[$doc:meta])+ $name:ident $t:ty, $row:ident $setting:ident $($mark:ident)?;)*) => {
        /// Properties that a function of the view computes. It runs again when a value that it
        /// reads changes, or after `cx.notify()`.
        impl<V: 'static $(, $k)?> Element<'_, Ui<'_, V>, $kind> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name(self, f: impl Fn(&V) -> $t + 'static) -> Self {
                $(self.ui.rec.nodes[self.at as usize].style.look.$mark |= 1;)?
                let run: Run = Rc::new(OfView {
                    entity: self.ui.entity.clone(),
                    f: move |view: &V, _: &mut Out| Setting::$setting(f(view)),
                });
                self.ui.bind(CORE, self.at, run, SiteOf(Site::here()), Target::$setting);
                self
            })*
        }
        /// Properties that a function computes for each row.
        impl<V: 'static, T: 'static $(, $k)?> Element<'_, RowUi<'_, V, T>, $kind> {
            $($(#[$doc])+
            #[track_caller]
            pub fn $name(self, f: impl Fn(&V, &Row<T>) -> $t + 'static) -> Self {
                $(self.ui.rec.nodes[self.at as usize].style.look.$mark |= 1;)?
                let bind = RowBind::$row(Box::new(f), Setting::$setting);
                self.ui.bind_row(self.at, bind, Site::here(), Target::$setting);
                self
            })*
        }
    };
}
bindings! {
    [K] K;
    /// See [`Self::width_fraction`].
    bind_width_fraction f32, Number WidthFraction;
    /// See [`Self::height_fraction`].
    bind_height_fraction f32, Number HeightFraction;
    /// See [`Self::color`].
    bind_color Color, Color Color;
    /// See [`Self::offset`].
    bind_offset [f32; 2], Pair Offset;
    /// See [`Self::background`].
    bind_background Color, Color Background changes;
    /// See [`Self::border_color`].
    bind_border_color Color, Color BorderColor changes;
    /// See [`Self::opacity`].
    bind_opacity f32, Number Opacity grouped;
    /// See [`Self::translate`].
    bind_translate [f32; 2], Pair Translate grouped;
    /// See [`Self::disabled`].
    bind_disabled bool, Bool Disabled grouped;
    /// See [`Self::inert`].
    bind_inert bool, Bool Inert;
}
converted_bindings! {
    [K] K;
    /// See [`Self::width`].
    bind_width Size, Size Width;
    /// See [`Self::height`].
    bind_height Size, Size Height;
    /// See [`Self::radius`].
    bind_radius Size, Size Radius;
    /// See [`Self::border`].
    bind_border Size, Size Border changes;
}
macro_rules! text_bindings {
    ($($kind:ident)*) => {$(converted_bindings! {
        [] kinds::$kind;
        /// See [`Self::font_size`].
        bind_font_size Size, Size FontSize;
    }
    bindings! {
        [] kinds::$kind;
        /// See [`Self::line_height`].
        bind_line_height f32, Number LineHeight;
    })*};
}
text_bindings!(Label Button Input TextArea);
macro_rules! icons {
    ($($kind:ident)*) => {$(
        impl<U: AnyUi> Element<'_, U, kinds::$kind> {
            properties! {
                /// An icon before the text, in its color. `None` takes no room.
                leading_icon Option<Icon>, LeadingIcon;
                /// An icon after the text, in its color. `None` takes no room.
                trailing_icon Option<Icon>, TrailingIcon;
                /// Width and height of the icons, [`theme::ICON_SIZE`] by default.
                icon_size Size, IconSize;
            }
        }
        converted_bindings! {
            [] kinds::$kind;
            /// See [`Self::leading_icon`].
            bind_leading_icon Option<Icon>, Icon LeadingIcon;
            /// See [`Self::trailing_icon`].
            bind_trailing_icon Option<Icon>, Icon TrailingIcon;
            /// See [`Self::icon_size`].
            bind_icon_size Size, Size IconSize;
        }
    )*};
}
icons!(Label Button Input);
macro_rules! text_shadows {
    ($($kind:ident)*) => {$(
        impl<U: AnyUi> Element<'_, U, kinds::$kind> {
            /// A shadow of the letters and icons, such as [`theme::TEXT_SHADOW`] above a picture. It
            /// replaces the shadow of the box.
            ///
            /// Each letter needs a second image. Many texts whose size changes fill the texture
            /// for them, so a dark box behind the text is better there.
            pub fn text_shadow(mut self, shadow: Shadow) -> Self {
                let look = &mut self.node().style.look;
                look.set_shadow(shadow);
                look.changes |= Look::TEXT_SHADOW;
                self
            }
        }
    )*};
}
text_shadows!(Label Button);
impl<U: AnyUi> Element<'_, U, kinds::Icon> {
    properties! {
        /// Width and height, [`theme::ICON_SIZE`] by default.
        size Size, IconSize;
    }
}
converted_bindings! {
    [] kinds::Icon;
    /// The icon, instead of that of [`Ui::icon`].
    bind_icon Option<Icon>, Icon LeadingIcon;
    /// See [`Self::size`].
    bind_size Size, Size IconSize;
}
impl<U: AnyUi> Element<'_, U, kinds::Image> {
    /// How the image fits into an element with other proportions, [`ImageFit::Contain`] by default.
    pub fn fit(mut self, fit: ImageFit) -> Self {
        self.node().style.look.video = fit as u32;
        self
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Image> {
    /// The image, instead of that of [`Ui::image`]. `f` runs again when a value that it reads
    /// changes, or after `cx.notify()`.
    #[track_caller]
    pub fn bind_image(self, f: impl Fn(&V) -> Option<Image> + 'static) -> Self {
        let run: Run = Rc::new(OfView {
            entity: self.ui.entity.clone(),
            f: move |view: &V, out: &mut Out| {
                out.image = f(view);
                Setting::Image
            },
        });
        self.ui
            .bind(CORE, self.at, run, SiteOf(Site::here()), Target::Text);
        self
    }
}
impl<V: 'static, T: 'static> Element<'_, RowUi<'_, V, T>, kinds::Image> {
    /// The image for each row, instead of that of [`RowUi::image`].
    #[track_caller]
    pub fn bind_image(self, f: impl Fn(&V, &Row<T>) -> Option<Image> + 'static) -> Self {
        let bind = RowBind::Image(Box::new(f));
        self.ui.bind_row(self.at, bind, Site::here(), Target::Text);
        self
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Button> {
    /// The text, as a function of the view writes it. It replaces that of [`Ui::button`].
    #[track_caller]
    pub fn bind_text(self, f: impl Fn(&V, &mut Out) -> fmt::Result + 'static) -> Self {
        let run = self.ui.writes(f);
        self.ui
            .bind(CORE, self.at, run, SiteOf(Site::here()), Target::Text);
        self
    }
}
impl<V: 'static, T: 'static> Element<'_, RowUi<'_, V, T>, kinds::Button> {
    /// The text for each row. It replaces that of [`RowUi::button`].
    #[track_caller]
    pub fn bind_text(self, f: impl Fn(&V, &Row<T>, &mut Out) -> fmt::Result + 'static) -> Self {
        self.ui.bind_row(
            self.at,
            RowBind::Text(Box::new(f)),
            Site::here(),
            Target::Text,
        );
        self
    }
}
