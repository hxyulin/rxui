//! A guest list with cross-field validation and a conditional undo panel.
use rxui::{
    controls::{checkbox, field},
    *,
};

#[path = "guest_list/model.rs"]
mod model;

struct GuestList {
    state: Value<model::Guests>,
}

impl GuestList {
    fn new() -> Self {
        Self {
            state: Value::new(model::start()),
        }
    }

    fn address(
        &self,
        ui: &mut Ui<'_, Self>,
        label: &'static str,
        read: fn(&model::Guests) -> String,
        edit: fn(&mut model::Guests, String),
        error: fn(&model::Guests) -> Option<&'static str>,
    ) {
        field(label).error(self.state.derive(error)).show(ui, |ui| {
            ui.text_input(self.state.derive(read))
                .on_propose(move |this, value, _| this.state.update(|s| edit(s, value)))
                .on_submit(|this, _| this.state.update(model::add));
        });
    }
}

impl View for GuestList {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(24.).gap(16.).show(|ui| {
            ui.row().align(Align::Center).show(|ui| {
                ui.label("Guest list").text_role(TextRole::Heading);
                ui.spacer();
                ui.text(|this, out| this.state.with(|s| out.push(&model::summary(s))));
            });
            self.address(
                ui,
                "Email",
                model::email,
                model::edit_email,
                model::email_error,
            );
            self.address(
                ui,
                "Confirm email",
                model::confirmation,
                model::edit_confirmation,
                model::confirmation_error,
            );
            ui.row().justify(Justify::End).show(|ui| {
                ui.button("Add guest")
                    .primary()
                    .disabled(self.state.derive(model::blocked))
                    .on_click(|this, _| this.state.update(model::add));
            });
            ui.when(
                |this| this.state.with(model::has_guests),
                |this, ui| {
                    ui.column().raised().padding(12.).gap(12.).show(|ui| {
                        ui.row().align(Align::Center).gap(8.).show(|ui| {
                            ui.add(
                                checkbox(this.state.derive(model::show_all), "Show all")
                                    .on_propose(ui, |this, value, _| {
                                        this.state.update(|s| model::set_show_all(s, value))
                                    }),
                            );
                            ui.spacer();
                            ui.button("Undo")
                                .on_click(|this, _| this.state.update(model::undo));
                            ui.button("Clear list")
                                .on_click(|this, _| this.state.update(model::reset));
                        });
                        ui.text(|this, out| this.state.with(|s| out.push(&model::details(s))))
                            .wrap();
                    });
                },
            );
        });
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    rxui::dom::WebDom::new("app").spawn(Entity::new(GuestList::new()));
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    let window = WindowOptions::new("Guest list").size([380., 448.]);
    App::new("org.example.guest-list").run_window(window, GuestList::new())
}

#[cfg(not(any(
    all(target_arch = "wasm32", feature = "dom"),
    all(not(target_arch = "wasm32"), feature = "native")
)))]
fn main() {
    let _ = GuestList::new();
    eprintln!("Enable native for desktop or dom for wasm32.");
}

#[test]
fn editing_the_first_address_rechecks_the_second() {
    let mut t = TestUi::new(GuestList::new(), [380., 448.]);
    t.click((Role::TextInput, "Confirm email"));
    t.write("ada@example.org");
    assert!(t.has("The addresses differ"));
    t.key(Key::Enter);
    assert!(t.has("0 guests"));
    t.click((Role::TextInput, "Email"));
    t.write("ada@example.org");
    assert!(!t.has("The addresses differ"));
    t.key(Key::Enter);
    assert!(t.has("1 guest"));
    t.click("Undo");
    assert!(t.has("0 guests"));
    assert!(!t.has("Undo"));
    assert_eq!(t.warnings(), []);
}
