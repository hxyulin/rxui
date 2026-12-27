//! A form that checks what the user writes.
use rxui::{controls::field, *};

/// What the user wrote into one field, and what is wrong with it.
struct Entry {
    text: Value<String>,
    mistake: Derived<Option<&'static str>>,
}

impl Entry {
    fn new(check: impl Fn(&str) -> Option<&'static str> + 'static) -> Self {
        let text = Value::new(String::new());
        let mistake = text.derive(move |text| check(text));
        Self { text, mistake }
    }
}

pub(crate) struct SignUp {
    name: Entry,
    email: Entry,
    age: Entry,
    /// The user pressed the button, so mistakes show from now on.
    is_checked: Value<bool>,
    done: Value<Option<String>>,
}

impl SignUp {
    pub(crate) fn new() -> Self {
        Self {
            name: Entry::new(|name| name.trim().is_empty().then_some("Enter your name")),
            email: Entry::new(|email| match email.split_once('@') {
                Some((user, host)) if !user.is_empty() && host.contains('.') => None,
                _ => Some("Enter an address such as ada@example.org"),
            }),
            age: Entry::new(|age| match age.parse::<u32>() {
                Ok(18..=120) => None,
                Ok(_) => Some("You have to be 18 or older"),
                Err(_) => Some("Enter your age"),
            }),
            is_checked: Value::new(false),
            done: Value::new(None),
        }
    }
    fn submit(&mut self) {
        self.is_checked.set(true);
        let entries = [&self.name, &self.email, &self.age];
        if entries.iter().all(|entry| entry.mistake.get().is_none()) {
            self.done.set(Some(self.name.text.get()));
        }
    }
    /// A label, an input for the characters that `accepts` allows, and the mistake.
    fn field(&self, ui: &mut Ui<'_, Self>, name: &str, entry: &Entry, accepts: fn(char) -> bool) {
        let mistake = (&entry.mistake, &self.is_checked)
            .derive(|mistake, is_checked| mistake.filter(|_| *is_checked));
        let text = entry.text.clone();
        field(name).error(&mistake).show(ui, |ui| {
            ui.text_input(&entry.text)
                .on_propose(move |_, new, _| {
                    if new.chars().all(accepts) {
                        text.set(new);
                    }
                })
                .on_submit(|this, _| this.submit());
        });
    }
}

impl View for SignUp {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(24.).gap(16.).show(|ui| {
            ui.label("Create an account").text_role(TextRole::Heading);
            self.field(ui, "Name", &self.name, |_| true);
            self.field(ui, "Email", &self.email, |c| c != ' ');
            self.field(ui, "Age", &self.age, |c| c.is_ascii_digit());
            ui.row().justify(Justify::End).show(|ui| {
                ui.button("Sign up")
                    .primary()
                    .on_click(|this, _| this.submit());
            });
        });
        ui.dialog(&self.done, |_, name, ui| {
            ui.column().raised().padding(24.).gap(16.).show(|ui| {
                ui.label(format!("Welcome, {name}!"));
                ui.button("Close")
                    .default_button()
                    .on_click(|this, _| this.done.set(None));
            });
        })
        .backdrop(theme::SCRIM);
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    rxui::dom::WebDom::new("app").spawn(Entity::new(SignUp::new()));
}

#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "dom")))]
fn main() {
    rxui::web::WebCanvas::new("app")
        .rendering(Rendering::Gpu)
        .font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .spawn(|| Entity::new(SignUp::new()));
}

#[cfg(not(any(
    all(target_arch = "wasm32", any(feature = "dom", feature = "web")),
    all(not(target_arch = "wasm32"), feature = "native")
)))]
fn main() {
    let _ = SignUp::new();
    eprintln!("Enable native for desktop. For wasm32, enable dom or web.");
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    App::new("org.example.sign-up").run(|cx| {
        let options = WindowOptions::new("Sign up").size([360., 420.]);
        cx.open_window(options, &Entity::new(SignUp::new()));
    })
}

#[test]
fn mistakes_show_after_the_first_try() {
    let mut t = TestUi::new(SignUp::new(), [360., 420.]);
    assert!(!t.has("Enter your name"));
    t.click("Sign up");
    assert!(t.has("Enter your name") && t.has("Enter your age"));
    t.click((Role::TextInput, "Name"));
    t.write("Ada");
    assert!(!t.has("Enter your name"));
    t.click((Role::TextInput, "Email"));
    t.write("ada@example.org");
    t.click((Role::TextInput, "Age"));
    t.write("x");
    t.write("36");
    t.key(Key::Enter);
    assert!(t.has("Welcome, Ada!"));
    t.key(Key::Enter);
    assert!(!t.has(Role::Dialog));
    assert_eq!(t.warnings(), []);
}
