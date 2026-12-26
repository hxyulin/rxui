//! A form that checks what the user writes.
use rxui_slice::*;

#[derive(Default)]
struct SignUp {
    name: Value<String>,
    email: Value<String>,
    age: Value<String>,
    /// The user pressed the button, so mistakes show from now on.
    is_checked: Value<bool>,
    done: Value<Option<String>>,
}

impl SignUp {
    fn name_error(&self) -> Option<&'static str> {
        self.name
            .with(|name| name.trim().is_empty().then_some("Enter your name"))
    }
    fn email_error(&self) -> Option<&'static str> {
        self.email.with(|email| match email.split_once('@') {
            Some((user, host)) if !user.is_empty() && host.contains('.') => None,
            _ => Some("Enter an address such as ada@example.org"),
        })
    }
    fn age_error(&self) -> Option<&'static str> {
        self.age.with(|age| match age.parse::<u32>() {
            Ok(18..=120) => None,
            Ok(_) => Some("You have to be 18 or older"),
            Err(_) => Some("Enter your age"),
        })
    }
    fn is_valid(&self) -> bool {
        self.name_error()
            .or(self.email_error())
            .or(self.age_error())
            .is_none()
    }
    fn submit(&mut self) {
        self.is_checked.set(true);
        if self.is_valid() {
            self.done.set(Some(self.name.get()));
        }
    }
}

/// A label, an input, and what is wrong with it.
fn field(
    ui: &mut Ui<'_, SignUp>,
    name: &'static str,
    value: &Value<String>,
    error: fn(&SignUp) -> Option<&'static str>,
    accepts: fn(char) -> bool,
) {
    let value = value.clone();
    ui.column().gap(4.).show(|ui| {
        ui.label(name).font_weight(600);
        ui.text_input(&value)
            .accessibility_label(name)
            .bind_accessibility_invalid(move |this| this.is_checked.get() && error(this).is_some())
            .on_propose(move |_, text, _| {
                if text.chars().all(accepts) {
                    value.set(text);
                }
            })
            .on_submit(|this, _| this.submit());
        ui.when(
            move |this| this.is_checked.get() && error(this).is_some(),
            move |_, ui| {
                ui.text(move |this, out| out.push(error(this).unwrap_or_default()))
                    .color(theme::DANGER)
                    .accessibility_live(Live::Polite);
            },
        );
    });
}

impl View for SignUp {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(24.).gap(16.).width(360.).show(|ui| {
            ui.label("Create an account").text_role(TextRole::Heading);
            field(ui, "Name", &self.name, SignUp::name_error, |_| true);
            field(ui, "Email", &self.email, SignUp::email_error, |c| c != ' ');
            field(ui, "Age", &self.age, SignUp::age_error, |c| {
                c.is_ascii_digit()
            });
            ui.row().show(|ui| {
                ui.spacer();
                ui.button("Sign up")
                    .primary()
                    .on_click(|this, _| this.submit());
            });
        });
        ui.dialog(&self.done, |_, name, ui| {
            ui.column().padding(24.).gap(16.).show(|ui| {
                ui.label(format!("Welcome, {name}!"));
                ui.button("Close")
                    .default_button()
                    .on_click(|this, _| this.done.set(None));
            });
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.sign-up").run(|cx| {
        let options = WindowOptions::new("Sign up").size([360., 420.]);
        cx.open_window(options, &Entity::new(SignUp::default()));
    })
}

#[test]
fn mistakes_show_after_the_first_try() {
    let mut t = TestUi::new(SignUp::default(), [360., 420.]);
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
