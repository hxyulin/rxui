// Flux compiles this small subset of the RXUI builder with the application.
// The host supplies the function pointers. Closures stay Rust until MIR lowering.
use std::any::Any;
use std::fmt::Write;

struct Value<T> {
    value: T,
}

// These two host intrinsics preserve the identity of a Value across Clone.
// The slot itself stays an ordinary object observed by reactive.mjs.
fn rx_share<T>(slot: &T) -> T {
    unreachable!()
}
fn rx_same<T>(a: &T, b: &T) -> bool {
    unreachable!()
}

impl<T> Clone for Value<T> {
    fn clone(&self) -> Self {
        rx_share(self)
    }
}
impl<T> PartialEq for Value<T> {
    fn eq(&self, other: &Self) -> bool {
        rx_same(self, other)
    }
}

impl<T> Value<T> {
    fn new(value: T) -> Self {
        rx_share(&Self { value })
    }
    fn get(&self) -> T
    where
        T: Clone,
    {
        self.value.clone()
    }
    fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.value)
    }
    fn set(&self, value: T)
    where
        T: PartialEq,
    {
        if self.value != value {
            let mut handle = self.clone();
            handle.value = value;
        }
    }
    fn update<R>(&self, write: impl FnOnce(&mut T) -> R) -> R {
        let mut handle = self.clone();
        write(&mut handle.value)
    }
}

impl<T: Default> Default for Value<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl Value<bool> {
    fn toggle(&self) {
        self.set(!self.get());
    }
}

trait View: Sized {
    fn build(&self, ui: &mut Ui<'_, Self>);
}

enum Align {
    Start,
    Center,
    End,
}
enum TextRole {
    Body,
    Caption,
    Heading,
    Subheading,
    Title,
}
struct Out {
    buf: String,
}
impl Out {
    fn push(&mut self, s: &str) -> std::fmt::Result {
        self.buf.push_str(s);
        Ok(())
    }
    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> std::fmt::Result {
        self.buf.write_fmt(args)
    }
}

struct Ui<'a, V> {
    view: &'a V,
    node: fn(&str, &str),
    prop: fn(&str, &str),
    number: fn(&str, f32),
    event: fn(&str, Box<dyn Fn(&mut V, &mut Cx<'_, V>)>),
    check: fn(&dyn Any),
    disable: fn(Box<dyn Fn() -> bool>),
    field: fn(&Value<String>),
    error: fn(Box<dyn Fn() -> Option<&'static str>>),
    propose: fn(Box<dyn Fn(&mut V, String, ())>),
    read: fn(&str, Box<dyn Fn(&V) -> String>),
    region: fn(Box<dyn Fn(&V) -> bool>, Box<dyn Fn(&V, &mut Ui<'a, V>)>),
    each: fn(&dyn Any, &dyn Any),
    select: fn(&Value<Option<u32>>),
    paint: fn(Box<dyn Fn(&V, &mut Canvas<'_>)>),
    reference: fn(&ElementRef),
    hook: fn(bool, Box<dyn Fn(&mut V, &mut Cx<'_, V>)>),
    attach: fn(&dom::Host, &str, Box<dyn Fn(&mut V, &str, &str, &mut Cx<'_, V>)>),
}

// A row template is recorded once. Every callback receives the current item.
trait Collection<T>: Any {}
impl<T: 'static> Collection<T> for Value<Vec<T>> {}
impl<T: 'static> Collection<T> for Derived<Vec<T>> {}

struct RowUi<'a, V, T> {
    key: Box<dyn Fn(&T) -> String>,
    steps: Vec<RowStep<'a, V, T>>,
}
struct RowStep<'a, V, T> {
    op: &'static str,
    value: String,
    number: f32,
    part: Option<Box<dyn Fn(&V, &T, &mut Ui<'a, V>)>>,
    read: Option<Box<dyn Fn(&V, &T) -> String>>,
    action: Option<Box<dyn Fn(&mut V, &T, &mut Cx<'_, V>)>>,
}
impl<'a, V: 'static, T: 'static> RowUi<'a, V, T> {
    fn push(&mut self, op: &'static str, value: &str) -> &mut RowStep<'a, V, T> {
        self.steps.push(RowStep {
            op,
            value: value.to_owned(),
            number: 0.,
            part: None,
            read: None,
            action: None,
        });
        self.steps.last_mut().unwrap()
    }
    fn part(&mut self, f: impl Fn(&V, &T, &mut Ui<'a, V>) + 'static) {
        self.push("part", "").part = Some(Box::new(f));
    }
    fn row(&mut self) -> &mut Self {
        self.push("row", "");
        self
    }
    fn button(&mut self, label: &str) -> &mut Self {
        self.push("button", label);
        self
    }
    fn align(&mut self, a: Align) -> &mut Self {
        self.push(
            "align",
            match a {
                Align::Start => "start",
                Align::Center => "center",
                Align::End => "end",
            },
        );
        self
    }
    fn fill_width(&mut self) -> &mut Self {
        self.push("fill-width", "").number = 1.;
        self
    }
    fn gap(&mut self, n: f32) -> &mut Self {
        self.push("gap", "").number = n;
        self
    }
    fn wrap(&mut self) -> &mut Self {
        self.push("wrap", "");
        self
    }
    fn show(&mut self, f: impl FnOnce(&mut Self)) {
        self.push("enter", "");
        f(self);
        self.push("exit", "");
    }
    fn bind(
        &mut self,
        kind: &'static str,
        f: impl Fn(&V, &T, &mut Out) -> std::fmt::Result + 'static,
    ) -> &mut Self {
        self.push(kind, "").read = Some(Box::new(move |v, item| {
            let mut out = Out { buf: String::new() };
            let _ = f(v, item, &mut out);
            out.buf
        }));
        self
    }
    fn text(&mut self, f: impl Fn(&V, &T, &mut Out) -> std::fmt::Result + 'static) -> &mut Self {
        self.push("label", "");
        self.bind("text", f)
    }
    fn bind_text(
        &mut self,
        f: impl Fn(&V, &T, &mut Out) -> std::fmt::Result + 'static,
    ) -> &mut Self {
        self.bind("text", f)
    }
    fn bind_accessibility_label(
        &mut self,
        f: impl Fn(&V, &T, &mut Out) -> std::fmt::Result + 'static,
    ) -> &mut Self {
        self.bind("aria-label", f)
    }
    fn on_click(&mut self, f: impl Fn(&mut V, &T, &mut Cx<'_, V>) + 'static) -> &mut Self {
        self.push("click", "").action = Some(Box::new(f));
        self
    }
}
struct Row<T> {
    id: u32,
    data: T,
}
impl<T> Clone for Row<T> {
    fn clone(&self) -> Self {
        rx_share(self)
    }
}
impl<T> Row<T> {
    fn id(row: &Self) -> u32 {
        row.id
    }
}
impl<T> std::ops::Deref for Row<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}
type DerivedList<T> = Derived<Vec<Row<T>>>;
struct ListValue<T> {
    items: Value<Vec<Row<T>>>,
    next: Value<u32>,
}
impl<T: 'static> ListValue<T> {
    fn from(items: Vec<T>) -> Self {
        let list = Self {
            items: Value::new(Vec::new()),
            next: Value::new(0),
        };
        for item in items {
            list.push(item);
        }
        list
    }
    fn push(&self, data: T) -> u32 {
        let id = self.next.get();
        self.next.set(id + 1);
        self.items.update(|rows| rows.push(Row { id, data }));
        id
    }
    fn update(&self, id: u32, mutate: impl FnOnce(&mut T)) {
        self.items.update(|rows| {
            for row in rows {
                if row.id == id {
                    mutate(&mut row.data);
                    break;
                }
            }
        });
    }
    fn derive_list(&self, f: impl Fn(&mut Vec<Row<T>>) + 'static) -> DerivedList<T> {
        self.items.derive(move |rows| {
            let mut items = rows.clone();
            f(&mut items);
            items
        })
    }
    fn derive<R>(&self, f: impl Fn(&[Row<T>]) -> R + 'static) -> Derived<R> {
        self.items.derive(move |rows| f(rows))
    }
}
struct Selection {
    current: Value<Option<u32>>,
}
impl Selection {
    fn new() -> Self {
        Self {
            current: Value::new(None),
        }
    }
}
struct Entity<T> {
    data: T,
}
impl<T> Entity<T> {
    fn new(data: T) -> Self {
        Self { data }
    }
    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.data)
    }
}
impl<T> PartialEq for Entity<T> {
    fn eq(&self, other: &Self) -> bool {
        rx_same(self, other)
    }
}

impl<'a, V: 'static> Ui<'a, V> {
    fn list<T: 'static>(
        &mut self,
        source: &DerivedList<T>,
        size: f32,
        build: impl FnOnce(&mut RowUi<'static, V, Row<T>>),
    ) -> &mut Self {
        self.add_node("list", "");
        (self.number)("item-height", size);
        let mut row = RowUi {
            key: Box::new(|r: &Row<T>| r.id.to_string()),
            steps: Vec::new(),
        };
        build(&mut row);
        (self.each)(source, &row);
        self
    }
    fn selection(&mut self, s: &Selection) -> &mut Self {
        (self.select)(&s.current);
        self
    }
}

impl<'a, V: 'static> Ui<'a, V> {
    fn each_by<T: 'static, K: ToString>(
        &mut self,
        source: &impl Collection<T>,
        key: impl Fn(&T) -> K + 'static,
        build: impl FnOnce(&mut RowUi<'static, V, T>),
    ) -> &mut Self {
        self.add_node("group", "");
        let mut row = RowUi {
            key: Box::new(move |item| key(item).to_string()),
            steps: Vec::new(),
        };
        build(&mut row);
        (self.each)(source, &row);
        self
    }
    fn add_node(&mut self, kind: &str, name: &str) -> &mut Self {
        (self.node)(kind, name);
        self
    }
    fn row(&mut self) -> &mut Self {
        self.add_node("row", "")
    }
    fn column(&mut self) -> &mut Self {
        self.add_node("column", "")
    }
    fn stack(&mut self) -> &mut Self {
        self.add_node("stack", "")
    }
    fn scroll(&mut self) -> &mut Self {
        self.add_node("scroll", "")
    }
    fn spacer(&mut self) -> &mut Self {
        self.add_node("spacer", "")
    }
    fn label(&mut self, title: impl Label) -> &mut Self {
        title.add_label(self);
        self
    }
    fn button(&mut self, title: impl Into<String>) -> &mut Self {
        self.add_node("button", &title.into())
    }
    fn text_input(&mut self, value: impl Source<String>) -> &mut Self {
        self.add_node("input", "");
        if let Some(slot) = value.slot() {
            (self.field)(&slot);
        } else {
            let source = value.source();
            (self.read)("text", Box::new(move |_| source.get()));
        }
        self
    }
    fn show(&mut self, build: impl FnOnce(&mut Self)) {
        (self.node)("enter", "");
        build(self);
        (self.node)("exit", "");
    }
    fn on_click(&mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> &mut Self {
        (self.event)("click", Box::new(f));
        self
    }
    fn on_submit(&mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) -> &mut Self {
        (self.event)("submit", Box::new(f));
        self
    }
    fn text(&mut self, f: impl Fn(&V, &mut Out) -> std::fmt::Result + 'static) -> &mut Self {
        self.add_node("label", "").bind_text(f)
    }
    fn read_text(
        &mut self,
        kind: &str,
        f: impl Fn(&V, &mut Out) -> std::fmt::Result + 'static,
    ) -> &mut Self {
        (self.read)(
            kind,
            Box::new(move |v| {
                let mut out = Out { buf: String::new() };
                let _ = f(v, &mut out);
                out.buf
            }),
        );
        self
    }
    fn bind_text(&mut self, f: impl Fn(&V, &mut Out) -> std::fmt::Result + 'static) -> &mut Self {
        self.read_text("text", f)
    }
    fn bind_accessibility_label(
        &mut self,
        f: impl Fn(&V, &mut Out) -> std::fmt::Result + 'static,
    ) -> &mut Self {
        self.read_text("aria-label", f)
    }
    fn when(
        &mut self,
        show: impl Fn(&V) -> bool + 'static,
        fill: impl Fn(&V, &mut Self) + 'static,
    ) -> &mut Self {
        self.add_node("group", "");
        (self.region)(Box::new(show), Box::new(fill));
        self
    }
    fn part(&mut self, fill: impl Fn(&V, &mut Self) + 'static) -> &mut Self {
        self.when(|_| true, fill)
    }
    fn padding(&mut self, n: f32) -> &mut Self {
        (self.number)("padding", n);
        self
    }
    fn gap(&mut self, n: f32) -> &mut Self {
        (self.number)("gap", n);
        self
    }
    fn width(&mut self, n: f32) -> &mut Self {
        (self.number)("width", n);
        self
    }
    fn height(&mut self, n: f32) -> &mut Self {
        (self.number)("height", n);
        self
    }
    fn fill_width(&mut self) -> &mut Self {
        (self.number)("fill-width", 1.);
        self
    }
    fn fill_height(&mut self) -> &mut Self {
        (self.number)("fill-height", 1.);
        self
    }
    fn fill(&mut self) -> &mut Self {
        self.fill_width().fill_height()
    }
    fn primary(&mut self) -> &mut Self {
        (self.prop)("style", "primary");
        self
    }
    fn text_role(&mut self, role: TextRole) -> &mut Self {
        (self.prop)(
            "style",
            match role {
                TextRole::Body => "label",
                TextRole::Caption => "caption",
                TextRole::Heading => "heading",
                TextRole::Subheading => "subheading",
                TextRole::Title => "title",
            },
        );
        self
    }
    fn accessibility_label(&mut self, s: impl Into<String>) -> &mut Self {
        (self.prop)("aria-label", &s.into());
        self
    }
    fn placeholder(&mut self, s: &str) -> &mut Self {
        (self.prop)("placeholder", s);
        self
    }
    fn align(&mut self, a: Align) -> &mut Self {
        (self.prop)(
            "align",
            match a {
                Align::Start => "start",
                Align::Center => "center",
                Align::End => "end",
            },
        );
        self
    }
}

// Values and projections share the input and list APIs.
struct Derived<T> {
    read: std::rc::Rc<dyn Fn() -> T>,
}
impl<T> Clone for Derived<T> {
    fn clone(&self) -> Self {
        Self {
            read: self.read.clone(),
        }
    }
}
impl<T> Derived<T> {
    fn get(&self) -> T {
        (self.read)()
    }
}
impl<T: 'static> Value<T> {
    fn derive<R>(&self, f: impl Fn(&T) -> R + 'static) -> Derived<R> {
        let source = self.clone();
        Derived {
            read: std::rc::Rc::new(move || source.with(&f)),
        }
    }
    fn take(&self) -> T
    where
        T: Default,
    {
        self.update(|v| std::mem::take(v))
    }
}
trait Pair<A, B> {
    fn derive<R>(&self, f: impl Fn(&A, &B) -> R + 'static) -> Derived<R>;
}
impl<A: 'static, B: 'static> Pair<A, B> for (&Derived<A>, &Value<B>) {
    fn derive<R>(&self, f: impl Fn(&A, &B) -> R + 'static) -> Derived<R> {
        let a = self.0.clone();
        let b = self.1.clone();
        Derived {
            read: std::rc::Rc::new(move || b.with(|value| f(&a.get(), value))),
        }
    }
}
enum Justify {
    Start,
    Center,
    End,
}
mod theme {
    pub const BACKGROUND: &str = "background";
    pub const SURFACE: &str = "surface";
    pub const ACCENT: &str = "accent";
    pub const SCRIM: &str = "scrim";
    pub const DANGER: &str = "danger";
    pub const FOCUS: &str = "focus";
    pub const TEXT_MUTED: &str = "muted";
}
struct Field {
    label: String,
    error: Box<dyn Fn() -> Option<&'static str>>,
}
fn field(label: &str) -> Field {
    Field {
        label: label.to_owned(),
        error: Box::new(|| None),
    }
}
trait Source<T> {
    fn slot(&self) -> Option<Value<T>> {
        None
    }
    fn source(&self) -> Derived<T>;
}
impl<T: Clone + 'static> Source<T> for &Value<T> {
    fn slot(&self) -> Option<Value<T>> {
        Some((*self).clone())
    }
    fn source(&self) -> Derived<T> {
        self.derive(|v| v.clone())
    }
}
impl<T> Source<T> for Derived<T> {
    fn source(&self) -> Derived<T> {
        self.clone()
    }
}
impl<T> Source<T> for &Derived<T> {
    fn source(&self) -> Derived<T> {
        (*self).clone()
    }
}
impl Field {
    fn error(mut self, e: impl Source<Option<&'static str>>) -> Self {
        let source = e.source();
        self.error = Box::new(move || source.get());
        self
    }
    fn show<V: 'static>(self, ui: &mut Ui<'_, V>, build: impl FnOnce(&mut Ui<'_, V>)) {
        ui.add_node("field", &self.label);
        ui.show(build);
        (ui.error)(self.error);
    }
}
impl<'a, V: 'static> Ui<'a, V> {
    fn on_propose(&mut self, f: impl Fn(&mut V, String, ()) + 'static) -> &mut Self {
        (self.propose)(Box::new(f));
        self
    }
    fn justify(&mut self, j: Justify) -> &mut Self {
        (self.prop)(
            "justify",
            match j {
                Justify::Start => "start",
                Justify::Center => "center",
                Justify::End => "end",
            },
        );
        self
    }
    fn raised(&mut self) -> &mut Self {
        (self.prop)("style", "raised");
        self
    }
    fn default_button(&mut self) -> &mut Self {
        (self.prop)("data-default", "");
        self
    }
    fn backdrop(&mut self, paint: &str) -> &mut Self {
        (self.prop)("backdrop", paint);
        self
    }
    fn dialog<T: 'static>(
        &mut self,
        source: &Value<Option<T>>,
        f: impl Fn(&V, &T, &mut Self) + 'static,
    ) -> &mut Self {
        self.add_node("dialog", "");
        let value = source.clone();
        let content = source.clone();
        let dismiss = source.clone();
        (self.event)(
            "cancel",
            Box::new(move |_, _| dismiss.update(|slot| *slot = None)),
        );
        (self.region)(
            Box::new(move |_| value.with(|v| v.is_some())),
            Box::new(move |v, ui| {
                content.with(|slot| {
                    if let Some(item) = slot {
                        f(v, item, ui);
                    }
                })
            }),
        );
        self
    }
}

// A browser callback receives a fresh context and runs in the same write
// transaction as a click.
#[derive(Clone, PartialEq)]
struct TextFile {
    name: String,
    text: String,
}
struct Cx<'a, V> {
    view: &'a V,
    request: fn(&str, Option<&ElementRef>),
    pick: fn(&str, Box<dyn Fn(&mut V, Result<Option<TextFile>, String>, &mut Cx<'_, V>)>),
}
impl<V> Cx<'_, V> {
    fn focus(&mut self, element: &ElementRef) {
        (self.request)("focus", Some(element));
    }
    fn reveal(&mut self, element: &ElementRef) {
        (self.request)("reveal", Some(element));
    }
    fn blur(&mut self) {
        (self.request)("blur", None);
    }
    fn pick_text_file(
        &mut self,
        accept: &str,
        f: impl Fn(&mut V, Result<Option<TextFile>, String>, &mut Cx<'_, V>) + 'static,
    ) {
        (self.pick)(accept, Box::new(f));
    }
    // Flux strings already live in the JavaScript heap.
    fn pick_text_source(
        &mut self,
        accept: &str,
        f: impl Fn(&mut V, Result<Option<TextFile>, String>, &mut Cx<'_, V>) + 'static,
    ) {
        (self.pick)(accept, Box::new(f));
    }
}
fn rx_download(name: &str, text: &str) {
    unreachable!()
}
fn rx_send(host: &dom::Host, action: &str, args: &[&str]) {
    unreachable!()
}
mod dom {
    pub type TextFile = super::TextFile;
    #[derive(Default)]
    pub struct Host {}
    impl Host {
        pub fn send(&self, action: &str, args: &[&str]) {
            super::rx_send(self, action, args);
        }
    }
    pub fn download_text(name: &str, text: &str) {
        super::rx_download(name, text)
    }
}
struct Icon;
impl Icon {
    const FOLDER_OPEN: &'static str = "folder";
    const DOWNLOAD: &'static str = "download";
    const SEARCH: &'static str = "search";
    const FILE_TEXT: &'static str = "file-text";
    const CHEVRON_DOWN: &'static str = "chevron-down";
    const CHEVRON_UP: &'static str = "chevron-up";
    const X: &'static str = "x";
}
impl<'a, V: 'static> Ui<'a, V> {
    fn when_some<T: 'static>(
        &mut self,
        source: &Value<Option<T>>,
        f: impl Fn(&V, &T, &mut Self) + 'static,
    ) -> &mut Self {
        let test = source.clone();
        let value = source.clone();
        self.when(
            move |_| test.with(|v| v.is_some()),
            move |v, ui| {
                value.with(|slot| {
                    if let Some(item) = slot {
                        f(v, item, ui);
                    }
                })
            },
        )
    }
    fn text_area(&mut self, value: &Value<String>) -> &mut Self {
        self.add_node("textarea", "");
        (self.field)(value);
        self
    }
    fn leading_icon(&mut self, icon: &str) -> &mut Self {
        (self.prop)("icon", icon);
        self
    }
    fn color(&mut self, color: &str) -> &mut Self {
        (self.prop)("color", color);
        self
    }
    fn danger(&mut self) -> &mut Self {
        (self.prop)("style", "danger");
        self
    }
    fn monospace(&mut self) -> &mut Self {
        (self.prop)("font", "mono");
        self
    }
    fn wrap(&mut self) -> &mut Self {
        (self.prop)("wrap", "");
        self
    }
    fn padding_x(&mut self, n: f32) -> &mut Self {
        (self.number)("padding_x", n);
        self
    }
    fn margin_bottom(&mut self, n: f32) -> &mut Self {
        (self.number)("margin_bottom", n);
        self
    }
    fn border(&mut self, n: f32) -> &mut Self {
        (self.number)("border", n);
        self
    }
    fn font_size(&mut self, n: f32) -> &mut Self {
        (self.number)("font_size", n);
        self
    }
    fn radius(&mut self, n: f32) -> &mut Self {
        (self.number)("radius", n);
        self
    }
    fn line_height(&mut self, n: f32) -> &mut Self {
        (self.number)("line_height", n);
        self
    }
}

trait Control<V: 'static> {
    fn show(self, ui: &mut Ui<'_, V>);
}
fn rx_control<'a, V, S>(ui: &Ui<'a, V>, value: S) -> Ui<'a, S> {
    unreachable!()
}
impl<'a, V: 'static> Ui<'a, V> {
    fn is_dom(&self) -> bool {
        true
    }
    fn add(&mut self, control: impl Control<V>) -> &mut Self {
        control.show(self);
        self
    }
    fn control<S: 'static>(&mut self, value: S, build: impl FnOnce(&S, &mut Ui<'_, S>)) {
        let mut child = rx_control(self, value);
        let value = child.view;
        build(value, &mut child);
    }
}
impl<V: 'static, T: 'static> RowUi<'_, V, T> {
    fn add<C: Control<V>>(&mut self, make: impl Fn(&V, &T) -> C + 'static) {
        self.part(move |v, item, ui| {
            ui.add(make(v, item));
        });
    }
}
struct Checkbox<V> {
    state: Derived<bool>,
    label: String,
    action: Option<Box<dyn Fn(&mut V, bool, ())>>,
}
fn checkbox<V>(source: impl Source<bool>, name: &str) -> Checkbox<V> {
    let action = source.slot().map(|slot| {
        Box::new(move |_: &mut V, value: bool, _: ()| slot.set(value))
            as Box<dyn Fn(&mut V, bool, ())>
    });
    Checkbox {
        state: source.source(),
        label: name.to_owned(),
        action,
    }
}
impl<V> Checkbox<V> {
    fn on_propose(mut self, _ui: &Ui<'_, V>, f: impl Fn(&mut V, bool, ()) + 'static) -> Self {
        self.action = Some(Box::new(f));
        self
    }
}
impl<V: 'static> Control<V> for Checkbox<V> {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.add_node("checkbox", &self.label);
        (ui.check)(&self);
    }
}
impl<'a, V: 'static> Ui<'a, V> {
    fn disabled(&mut self, value: impl Source<bool>) -> &mut Self {
        let source = value.source();
        (self.disable)(Box::new(move || source.get()));
        self
    }
    fn reference(&mut self, target: &ElementRef) -> &mut Self {
        (self.reference)(target);
        self
    }
    fn bound(&mut self, target: Option<ElementRef>) -> &mut Self {
        if target.is_some() {
            panic!("element reference capture requires WebDom");
        }
        self
    }
}
impl<V, T> RowUi<'_, V, T> {
    fn bound(&mut self, target: Option<ElementRef>) -> &mut Self {
        if target.is_some() {
            panic!("element reference capture requires WebDom");
        }
        self
    }
}
// A cloned reference must resolve to the same node across partial rebuilds.
#[derive(Default)]
struct ElementRef {}
impl ElementRef {
    fn new() -> Self {
        Self::default()
    }
}
impl Clone for ElementRef {
    fn clone(&self) -> Self {
        rx_share(self)
    }
}
trait AnyUi {}
struct Element<'a, U, K> {
    ui: &'a U,
    kind: K,
}
impl<U, K> Element<'_, U, K> {
    fn reference(self, _: &ElementRef) -> Self {
        panic!("element reference capture requires WebDom")
    }
}
mod rxui {
    pub mod dom {
        pub struct DomApp;
        pub struct Node;
        impl DomApp {
            pub fn element(&self, _: &crate::ElementRef) -> Option<Node> {
                unreachable!()
            }
        }
        impl Node {
            pub fn has_attribute(&self, _: &str) -> bool {
                unreachable!()
            }
            pub fn set_attribute(&self, _: &str, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
    }
}

trait Label {
    fn add_label<V: 'static>(self, ui: &mut Ui<'_, V>);
}
impl Label for &str {
    fn add_label<V: 'static>(self, ui: &mut Ui<'_, V>) {
        ui.add_node("label", self);
    }
}
impl Label for String {
    fn add_label<V: 'static>(self, ui: &mut Ui<'_, V>) {
        ui.add_node("label", &self);
    }
}
impl Label for &String {
    fn add_label<V: 'static>(self, ui: &mut Ui<'_, V>) {
        ui.add_node("label", self);
    }
}
impl Label for &Value<String> {
    fn add_label<V: 'static>(self, ui: &mut Ui<'_, V>) {
        let value = self.clone();
        ui.add_node("label", "");
        (ui.read)("text", Box::new(move |_| value.get()));
    }
}
impl<V: 'static> Ui<'_, V> {
    fn attach(
        &mut self,
        host: &dom::Host,
        name: &str,
        receive: impl Fn(&mut V, &str, &str, &mut Cx<'_, V>) + 'static,
    ) -> &mut Self {
        (self.attach)(host, name, Box::new(receive));
        self
    }
    fn document(&mut self) -> &mut Self {
        self.add_node("textarea", "")
    }
    fn icon_button(&mut self, icon: &str, name: &str) -> &mut Self {
        self.add_node("button", "");
        (self.prop)("style", "icon-button");
        self.leading_icon(icon).accessibility_label(name)
    }
    fn quiet(&mut self) -> &mut Self {
        (self.prop)("style", "quiet");
        self
    }
    fn font_weight(&mut self, n: u16) -> &mut Self {
        (self.number)("weight", n as f32);
        self
    }
    fn padding_y(&mut self, n: f32) -> &mut Self {
        (self.number)("padding_y", n);
        self
    }
    fn background(&mut self, color: &str) -> &mut Self {
        (self.prop)("background", color);
        self
    }
}

impl<V: 'static> Ui<'_, V> {
    fn canvas(&mut self, draw: impl Fn(&V, &mut Canvas<'_>) + 'static) -> &mut Self {
        self.stack().fill();
        (self.paint)(Box::new(draw));
        self
    }
    fn on_mount(&mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) {
        (self.hook)(false, Box::new(f));
    }
    fn on_unmount(&mut self, f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static) {
        (self.hook)(true, Box::new(f));
    }
}

#[derive(Clone, Copy)]
struct Color {
    r: u8,
    g: u8,
    b: u8,
    a: u8,
}
impl Color {
    const NONE: Self = Self::rgba(0, 0, 0, 0);
    const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }
    const fn hex(color: u32) -> Self {
        Self::rgb((color >> 16) as u8, (color >> 8) as u8, color as u8)
    }
}
#[derive(Clone, Copy)]
struct Stroke {
    width: f32,
    color: Color,
    flat: bool,
}
impl Stroke {
    const fn new(width: f32, color: Color) -> Self {
        Self {
            width,
            color,
            flat: false,
        }
    }
    const fn flat(mut self) -> Self {
        self.flat = true;
        self
    }
}
struct Canvas<'a> {
    scale: f32,
    size: &'a [f32; 2],
    rectangle: fn([f32; 4], f32, Color, f32),
    round: fn([f32; 2], f32, Color, f32),
    segment: fn([f32; 2], [f32; 2], Stroke),
}
impl Canvas<'_> {
    fn scale_factor(&self) -> f32 {
        self.scale
    }
    fn size(&self) -> [f32; 2] {
        *self.size
    }
    fn fill_rect(&mut self, bounds: [f32; 4], radius: f32, color: Color) {
        (self.rectangle)(bounds, radius, color, 0.)
    }
    fn rect(&mut self, bounds: [f32; 4], radius: f32, stroke: Stroke) {
        if stroke.width > 0. {
            (self.rectangle)(bounds, radius, stroke.color, stroke.width)
        }
    }
    fn fill_circle(&mut self, center: [f32; 2], radius: f32, color: Color) {
        (self.round)(center, radius, color, 0.)
    }
    fn circle(&mut self, center: [f32; 2], radius: f32, stroke: Stroke) {
        if stroke.width > 0. {
            (self.round)(center, radius, stroke.color, stroke.width)
        }
    }
    fn line(&mut self, from: [f32; 2], to: [f32; 2], stroke: Stroke) {
        if stroke.width > 0. {
            (self.segment)(from, to, stroke)
        }
    }
}
