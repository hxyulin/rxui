//! A list of notes. Each note opens in a window of its own. The guide builds this program.
use rxui::*;

struct Note {
    title: Value<String>,
    text: Value<String>,
    window: Option<WindowHandle>,
}

impl Note {
    fn new(title: &str) -> Entity<Self> {
        Entity::new(Self {
            title: Value::new(title.into()),
            text: Value::default(),
            window: None,
        })
    }
}

impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(16.).gap(8.).show(|ui| {
            ui.text_input(&self.title).placeholder("Title");
            ui.text_area(&self.text).placeholder("Text").fill_height();
        });
    }
}

struct Notes {
    notes: ListValue<Entity<Note>>,
    title: Value<String>,
}

impl Notes {
    fn new() -> Self {
        Self {
            notes: ListValue::from(vec![Note::new("Shopping"), Note::new("Ideas")]),
            title: Value::default(),
        }
    }
    fn add(&mut self) {
        let title = self.title.get();
        if !title.is_empty() {
            self.notes.push(Note::new(&title));
            self.title.set(String::new());
        }
    }
    fn open(note: &Entity<Note>, cx: &mut Cx<'_, Self>) {
        let (title, window) = note.read(|note| (note.title.clone(), note.window.clone()));
        match window {
            Some(window) if window.is_open() => window.focus(),
            _ => {
                let options = WindowOptions::new(&title).size([360., 280.]);
                let window = cx.open_window(options, note);
                note.update(|note, _| note.window = Some(window));
            }
        }
    }
}

impl View for Notes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(16.).gap(8.).show(|ui| {
            ui.row().gap(8.).show(|ui| {
                ui.text_input(&self.title)
                    .placeholder("New note")
                    .on_submit(|this, _| this.add())
                    .fill_width();
                ui.button("Add")
                    .bind_disabled(|this| this.title.with(String::is_empty))
                    .on_click(|this, _| this.add());
            });
            ui.list(&self.notes, 36., |ui| {
                ui.row().fill_height().align(Align::Center).show(|ui| {
                    ui.text(|_, note, out| note.read(|note| out.push(&note.title.get())))
                        .fill_width();
                    ui.button("Open")
                        .on_click(|_, note, cx| Self::open(note, cx));
                });
            })
            .fill_height();
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.notes").run(|cx| {
        let notes = Entity::new(Notes::new());
        cx.open_window(WindowOptions::new("Notes").size([360., 480.]), &notes);
    })
}

#[test]
fn a_new_title_shows_in_both_windows() {
    let mut t = TestUi::new(Notes::new(), [360., 480.]);
    let main = t.current();
    t.click((Role::TextInput, "New note"));
    t.write("Plan");
    t.key(Key::Enter);
    t.click(Find::text("Open").nth(2));
    let note = t.windows().into_iter().find(|id| *id != main);
    t.switch_to(note.expect("the window of the note"));
    t.click((Role::TextInput, "Title"));
    t.write("s");
    t.switch_to(main);
    t.find("Plans");
    // The second click opens no other window.
    t.click(Find::text("Open").nth(2));
    assert_eq!(t.windows().len(), 2);
    assert_eq!(t.warnings(), []);
}
