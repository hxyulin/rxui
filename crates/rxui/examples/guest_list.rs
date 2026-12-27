//! A guest list with cross-field validation and keyed, editable rows.
use bindings::Bound;
use rxui::{
    controls::{checkbox, field},
    *,
};

#[macro_use]
#[path = "guest_list/bindings.rs"]
mod bindings;
#[path = "guest_list/model.rs"]
mod model;

struct GuestList {
    state: Value<model::Guests>,
    plan: bindings::Plan,
}

impl GuestList {
    fn new() -> Self {
        let (initial, plan) = bind!(init: start);
        Self {
            state: Value::new(initial),
            plan,
        }
    }

    fn row(&self, ui: &mut RowUi<'_, Self, String>) {
        ui.row().align(Align::Center).gap(8.).show(|ui| {
            bind!(self, address, row_text: details);
            ui.text(move |this, guest, out| this.state.with(|s| out.push(&row_text(s, guest))))
                .bound(address)
                .fill_width()
                .wrap();

            macro_rules! action {
                ($title:literal, $label:ident, $action:ident) => {{
                    bind!(self, button, row_label: $label, row_click: $action);
                    ui.button($title)
                        .bound(button)
                        .bind_accessibility_label(move |_, guest, out| out.push(&row_label(guest)))
                        .on_click(move |this, guest, _| {
                            this.state.update(|s| row_click(s, guest))
                        });
                }};
            }
            action!("Edit", edit_label, edit_guest);
            action!("Remove", remove_label, remove);
        });
    }

    fn panel(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .raised()
            .fill_height()
            .padding(12.)
            .gap(12.)
            .show(|ui| {
                ui.row().align(Align::Center).gap(8.).show(|ui| {
                    bind!(self, all, checked: show_all, toggle: set_show_all);
                    ui.add(
                        checkbox(self.state.derive(checked), "Show all")
                            .on_propose(ui, move |this, value, _| {
                                this.state.update(|s| toggle(s, value))
                            }),
                    )
                    .bound(all);
                    ui.spacer();
                    bind!(self, undo, click: undo);
                    ui.button("Undo")
                        .bound(undo)
                        .on_click(move |this, _| this.state.update(click));
                    bind!(self, clear, click: reset);
                    ui.button("Clear list")
                        .bound(clear)
                        .on_click(move |this, _| this.state.update(click));
                });
                ui.scroll().fill().show(|ui| {
                    ui.column().gap(8.).show(|ui| {
                        bind!(self, list, each: visible);
                        ui.each_by(&self.state.derive(each), String::clone, |ui| self.row(ui))
                            .bound(list);
                    });
                });
            });
    }
}

impl View for GuestList {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(24.).gap(16.).show(|ui| {
            ui.row().align(Align::Center).show(|ui| {
                ui.label("Guest list").text_role(TextRole::Heading);
                ui.spacer();
                bind!(self, count, text: summary);
                ui.text(move |this, out| this.state.with(|s| out.push(&text(s))))
                    .bound(count);
            });

            macro_rules! address {
                ($label:literal, $read:ident, $write:ident, $check:ident) => {{
                    bind!(self, input, text: $read, edit: $write, error: $check, submit: add);
                    field($label).error(self.state.derive(error)).show(ui, |ui| {
                        ui.text_input(self.state.derive(text))
                            .bound(input)
                            .on_propose(move |this, value, _| this.state.update(|s| edit(s, value)))
                            .on_submit(move |this, _| this.state.update(submit));
                    });
                }};
            }
            address!("Email", email, edit_email, email_error);
            address!(
                "Confirm email",
                confirmation,
                edit_confirmation,
                confirmation_error
            );
            ui.row().justify(Justify::End).show(|ui| {
                bind!(self, add, click: add, disabled: blocked);
                ui.button("Add guest")
                    .bound(add)
                    .primary()
                    .disabled(self.state.derive(disabled))
                    .on_click(move |this, _| this.state.update(click));
            });
            bind!(self, panel, when: has_guests);
            ui.when(move |this| this.state.with(when), Self::panel)
                .bound(panel);
        });
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    let mut view = GuestList::new();
    if web_sys::window().unwrap().location().search().unwrap() == "?capture" {
        // Show each conditional and exactly one example of each row.
        view.plan.capture();
        view.state.update(|s| {
            model::edit_email(s, "sample@example.org".into());
            model::edit_confirmation(s, model::email(s));
            model::add(s);
        });
    }
    let entity = Entity::new(view);
    let app = rxui::dom::WebDom::new("app").mount(entity.clone()).unwrap();
    entity.update(|this, _| this.plan.mark(&app));
    std::mem::forget(app);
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

#[test]
fn actions_follow_the_guest_when_other_rows_leave() {
    let mut t = TestUi::new(GuestList::new(), [380., 560.]);
    for guest in ["ada@example.org", "bea@example.org", "cam@example.org"] {
        t.click((Role::TextInput, "Email"));
        t.write(guest);
        t.click((Role::TextInput, "Confirm email"));
        t.write(guest);
        t.key(Key::Enter);
    }
    assert!(!t.has((Role::Button, "Remove ada@example.org")));
    t.click("Show all");
    t.click((Role::Button, "Remove bea@example.org"));
    assert!(!t.has("bea@example.org"));
    t.click((Role::Button, "Edit cam@example.org"));
    assert_eq!(t.find((Role::TextInput, "Email")).text, "cam@example.org");
    assert_eq!(t.find((Role::TextInput, "Confirm email")).text, "");
    assert!(t.has("1 guest"));
    t.click((Role::Button, "Remove ada@example.org"));
    assert!(t.has("0 guests"));
    assert!(!t.has("Show all"));
    assert_eq!(t.warnings(), []);
}
