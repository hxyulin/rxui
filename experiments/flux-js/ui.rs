// Flux compiles this small subset of the RXUI builder with the application.
// The host supplies the function pointers. Closures stay Rust until MIR lowering.
use std::any::Any;
use std::fmt::Write;

struct Value<T> {
    value: T,
}

// These two host intrinsics preserve the identity of a Value across Clone.
// The slot itself stays an ordinary object observed by reactive.mjs.
fn rx_share<T>(slot: &Value<T>) -> Value<T> {
    unreachable!()
}
fn rx_same<T>(a: &Value<T>, b: &Value<T>) -> bool {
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
        Self { value }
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
    event: fn(&str, Box<dyn Fn(&mut V, ())>),
    field: fn(&Value<String>),
    read: fn(&str, Box<dyn Fn(&V) -> String>),
    region: fn(Box<dyn Fn(&V) -> bool>, Box<dyn Fn(&V, &mut Ui<'a, V>)>),
    each: fn(&dyn Any, &dyn Any),
}

struct RowUi<V, T> {
    key: Box<dyn Fn(&T) -> String>,
    parts: Vec<Box<dyn Fn(&V, &T, &mut Ui<'_, V>)>>,
}
impl<V, T> RowUi<V, T> {
    fn part(&mut self, f: impl Fn(&V, &T, &mut Ui<'_, V>) + 'static) {
        self.parts.push(Box::new(f));
    }
}

impl<'a, V: 'static> Ui<'a, V> {
    fn each_by<T: 'static, K: ToString>(
        &mut self,
        source: &Value<Vec<T>>,
        key: impl Fn(&T) -> K + 'static,
        build: impl FnOnce(&mut RowUi<V, T>),
    ) -> &mut Self {
        self.add_node("group", "");
        let mut row = RowUi {
            key: Box::new(move |item| key(item).to_string()),
            parts: Vec::new(),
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
    fn label(&mut self, title: impl Into<String>) -> &mut Self {
        self.add_node("label", &title.into())
    }
    fn button(&mut self, title: impl Into<String>) -> &mut Self {
        self.add_node("button", &title.into())
    }
    fn text_input(&mut self, value: &Value<String>) -> &mut Self {
        self.add_node("input", "");
        (self.field)(value);
        self
    }
    fn show(&mut self, build: impl FnOnce(&mut Self)) {
        (self.node)("enter", "");
        build(self);
        (self.node)("exit", "");
    }
    fn on_click(&mut self, f: impl Fn(&mut V, ()) + 'static) -> &mut Self {
        (self.event)("click", Box::new(f));
        self
    }
    fn on_submit(&mut self, f: impl Fn(&mut V, ()) + 'static) -> &mut Self {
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
