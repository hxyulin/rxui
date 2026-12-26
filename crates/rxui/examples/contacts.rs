//! A list with a search, details of the chosen row, and undo.
use rxui_slice::*;

#[derive(Clone, PartialEq)]
struct Contact {
    name: String,
    phone: String,
}

/// What an undo does.
enum Step {
    Insert(usize, Row<Contact>),
    Change(RowId, Contact),
}

struct Contacts {
    contacts: ListValue<Contact>,
    search: Value<String>,
    shown: DerivedList<Contact>,
    selection: Selection,
    undo: Vec<Step>,
    delete: Command,
    revert: Command,
}

impl Contacts {
    fn new() -> Self {
        let contacts: ListValue<Contact> =
            [("Ada", "555 01"), ("Grace", "555 02"), ("Linus", "555 03")]
                .map(|(name, phone)| Contact {
                    name: name.into(),
                    phone: phone.into(),
                })
                .into();
        let search = Value::new(String::new());
        let shown = contacts.derive_list({
            let search = search.clone();
            move |rows| {
                let text = search.get().to_lowercase();
                rows.retain(|contact| contact.name.to_lowercase().contains(&text));
                rows.sort_by(|a, b| a.name.cmp(&b.name));
            }
        });
        Self {
            contacts,
            search,
            shown,
            selection: Selection::new(),
            undo: Vec::new(),
            delete: Command::new("Delete").with_shortcut(Key::Backspace.with_command()),
            revert: Command::new("Undo").with_shortcut(Key::Char('z').with_command()),
        }
    }
    fn delete(&mut self, cx: &mut Cx<'_, Self>) {
        let Some(id) = self.selection.get() else {
            return;
        };
        if let (Some(index), Some(row)) = (self.contacts.position(id), self.contacts.take(id)) {
            self.undo.push(Step::Insert(index, row));
            cx.notify();
        }
    }
    fn rename(&mut self, id: RowId, name: String, cx: &mut Cx<'_, Self>) {
        if let Some(old) = self.contacts.find(id) {
            self.undo.push(Step::Change(id, (*old).clone()));
            self.contacts.update(id, |contact| contact.name = name);
            cx.notify();
        }
    }
    fn undo(&mut self, cx: &mut Cx<'_, Self>) {
        match self.undo.pop() {
            Some(Step::Insert(index, row)) => {
                let id = self.contacts.insert_row(index, row);
                self.selection.set(Some(id));
            }
            Some(Step::Change(id, old)) => {
                self.contacts.update(id, |contact| *contact = old);
            }
            None => {}
        }
        cx.notify();
    }
}

impl View for Contacts {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .fill_width()
            .fill_height()
            .on_command_when(
                &self.delete,
                |this| this.selection.get().is_some(),
                |this, cx| this.delete(cx),
            )
            .on_command_when(
                &self.revert,
                |this| !this.undo.is_empty(),
                |this, cx| this.undo(cx),
            )
            .show(|ui| {
                ui.column().width(200.).padding(12.).gap(8.).show(|ui| {
                    ui.text_input(&self.search).placeholder("Search");
                    ui.list(&self.shown, 28., |ui| {
                        ui.text(|_, contact, out| out.push(&contact.name));
                    })
                    .selection(&self.selection)
                    .fill_height();
                });
                ui.column().fill_width().padding(12.).gap(8.).show(|ui| {
                    ui.switch(&self.selection.derive(|id| id), |_, id, ui| {
                        let Some(id) = *id else {
                            ui.label("Choose a contact").color(theme::TEXT_MUTED);
                            return;
                        };
                        ui.text_input_with(move |this, out| {
                            this.contacts
                                .find(id)
                                .map_or(Ok(()), |row| out.push(&row.name))
                        })
                        .accessibility_label("Name")
                        .on_propose(move |this, name, cx| this.rename(id, name, cx));
                        ui.text(move |this, out| {
                            this.contacts
                                .find(id)
                                .map_or(Ok(()), |row| out.push(&row.phone))
                        });
                    });
                    ui.spacer();
                    ui.row().gap(8.).show(|ui| {
                        ui.button("Undo").command(&self.revert);
                        ui.button("Delete").danger().command(&self.delete);
                    });
                });
            });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.contacts").run(|cx| {
        let options = WindowOptions::new("Contacts").size([560., 400.]);
        cx.open_window(options, &Entity::new(Contacts::new()));
    })
}

#[test]
fn a_deleted_contact_comes_back() {
    let mut t = TestUi::new(Contacts::new(), [560., 400.]);
    assert!(t.find("Delete").is_disabled);
    t.click((Role::TextInput, "Search"));
    t.write("gr");
    assert!(!t.has("Ada"));
    t.click("Grace");
    t.find("555 02");
    t.click("Delete");
    assert!(!t.has("Grace") && t.has("Choose a contact"));
    t.key(Key::Char('z').with_command());
    t.find("555 02");
    assert_eq!(t.warnings(), []);
}
#[test]
fn a_new_name_can_be_undone() {
    let mut t = TestUi::new(Contacts::new(), [560., 400.]);
    t.click("Linus");
    t.click((Role::TextInput, "Name"));
    t.write("!");
    assert_eq!(
        t.read(|this| this.contacts.get(2).unwrap().name.clone()),
        "Linus!"
    );
    t.click("Undo");
    t.find((Role::TextInput, "Name"));
    assert_eq!(
        t.read(|this| this.contacts.get(2).unwrap().name.clone()),
        "Linus"
    );
}
