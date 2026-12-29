//! Text files, each in a window of its own, with menus, dialogs and a question before closing.
use rxui::{controls::*, *};
use std::{fs, path::PathBuf};

/// The same commands work in all windows.
#[derive(Clone)]
struct Commands {
    new: Command,
    open: Command,
    save: Command,
    save_as: Command,
}

impl Commands {
    fn new() -> Self {
        let key = |letter| Key::Char(letter).with_command();
        Self {
            new: Command::new("New").with_shortcut(key('n')),
            open: Command::new("Open…").with_shortcut(key('o')),
            save: Command::new("Save").with_shortcut(key('s')),
            save_as: Command::new("Save as…").with_shortcut(key('s').with_shift()),
        }
    }
    fn menu(&self) -> Menu {
        Menu::new("File")
            .item(MenuItem::command(&self.new))
            .item(MenuItem::command(&self.open))
            .separator()
            .item(MenuItem::command(&self.save))
            .item(MenuItem::command(&self.save_as))
    }
}

struct Document {
    commands: Commands,
    path: Value<Option<PathBuf>>,
    text: Value<String>,
    /// The text in the file.
    saved: Value<String>,
    is_modified: Derived<bool>,
    title: Derived<String>,
    mistake: Value<Option<String>>,
    /// The user has to decide about the changes.
    question: Value<Option<CloseRequest>>,
    is_given_up: bool,
    /// The window closes after saving.
    closing: Option<CloseRequest>,
}

impl Document {
    fn new(commands: Commands, path: Option<PathBuf>, text: String) -> Entity<Self> {
        Entity::new_with(|cx| {
            cx.on_close_request(Self::ask);
            let path = Value::new(path);
            let saved = Value::new(text.clone());
            let text = Value::new(text);
            // Another window can cancel Quit after this one chose Discard.
            cx.on_change(&text, |this, _, _| this.is_given_up = false);
            let is_modified = (&text, &saved).derive(|text, saved| text != saved);
            let title = (&path, &is_modified).derive(|path, is_modified| {
                let name = path.as_ref().and_then(|path| path.file_name());
                let name = name.map_or("Untitled".into(), |name| name.to_string_lossy());
                format!("{name}{}", if *is_modified { " •" } else { "" })
            });
            Self {
                commands,
                path,
                text,
                saved,
                is_modified,
                title,
                mistake: Value::new(None),
                question: Value::new(None),
                is_given_up: false,
                closing: None,
            }
        })
    }
    fn open_window<V: 'static>(document: &Entity<Self>, cx: &mut Cx<'_, V>) {
        let title = document.read(|document| document.title.clone());
        cx.open_window(WindowOptions::new(&title).size([640., 480.]), document);
    }

    /// The window or the application should close.
    fn ask(&mut self, request: &CloseRequest, cx: &mut Cx<'_, Self>) {
        if self.is_modified.get() && !self.is_given_up {
            cx.prevent_default();
            self.question.set(Some(request.clone()));
        }
    }
    fn decide(&mut self, saves: bool, cx: &mut Cx<'_, Self>) {
        let request = self.question.take();
        if saves {
            self.closing = request;
            self.save(cx);
        } else if let Some(request) = request {
            self.is_given_up = true;
            request.repeat();
        }
    }

    fn open(&mut self, cx: &mut Cx<'_, Self>) {
        let dialog = FileDialog::new().filter("Text", ["txt", "md", "rs", "toml"]);
        cx.pick_file(dialog, |_, path, cx| {
            let Some(path) = path else {
                return;
            };
            let file = path.clone();
            cx.spawn_blocking(
                move || fs::read_to_string(file),
                move |this, text, cx| match text {
                    Ok(Ok(text)) => {
                        let document = Self::new(this.commands.clone(), Some(path), text);
                        Self::open_window(&document, cx);
                    }
                    Ok(Err(error)) => this.mistake.set(Some(error.to_string())),
                    Err(error) => this.mistake.set(Some(error.to_string())),
                },
            )
            .detach();
        });
    }
    fn save(&mut self, cx: &mut Cx<'_, Self>) {
        match self.path.get() {
            Some(path) => self.write(path, cx),
            None => self.save_as(cx),
        }
    }
    fn save_as(&mut self, cx: &mut Cx<'_, Self>) {
        let dialog = FileDialog::new().file_name("Untitled.txt");
        cx.save_file(dialog, |this, path, cx| match path {
            Some(path) => this.write(path, cx),
            None => this.closing = None,
        });
    }
    fn write(&mut self, path: PathBuf, cx: &mut Cx<'_, Self>) {
        let text = self.text.get();
        let (file, bytes) = (path.clone(), text.clone());
        cx.spawn_blocking(
            move || fs::write(file, bytes),
            move |this, result, _| {
                let closing = this.closing.take();
                match result {
                    Ok(Ok(())) => {
                        this.path.set(Some(path));
                        this.saved.set(text);
                        this.mistake.set(None);
                        // It asks again, because the text can have changed since.
                        if let Some(request) = closing {
                            request.repeat();
                        }
                    }
                    Ok(Err(error)) => this.mistake.set(Some(error.to_string())),
                    Err(error) => this.mistake.set(Some(error.to_string())),
                }
            },
        )
        .detach();
    }
}

impl View for Document {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill()
            .on_command(&self.commands.new, |this, cx| {
                let document = Self::new(this.commands.clone(), None, String::new());
                Self::open_window(&document, cx);
            })
            .on_command(&self.commands.open, Self::open)
            .on_command_when(
                &self.commands.save,
                |this| this.is_modified.get(),
                Self::save,
            )
            .on_command(&self.commands.save_as, Self::save_as)
            .show(|ui| {
                // macOS shows the menus at the top of the screen.
                ui.add(menu_bar());
                ui.when_some(&self.mistake, |_, mistake, ui| {
                    ui.add(
                        callout(Tone::Danger, mistake)
                            .on_dismiss(ui, |this, _| this.mistake.set(None)),
                    )
                    .margin(8.);
                });
                ui.text_area(&self.text)
                    .monospace()
                    .border(0.)
                    .radius(0.)
                    .padding(12.)
                    .fill_height()
                    .accessibility_label("Text");
            });
        ui.dialog(&self.question, |this, _, ui| {
            ui.column()
                .raised()
                .width(380.)
                .padding(20.)
                .gap(12.)
                .show(|ui| {
                    ui.label("Save the changes?").text_role(TextRole::Heading);
                    ui.label(&this.title).color(theme::TEXT_MUTED);
                    ui.row().gap(8.).show(|ui| {
                        ui.button("Discard")
                            .danger()
                            .on_click(|this, cx| this.decide(false, cx));
                        ui.spacer();
                        ui.button("Cancel")
                            .on_click(|this, _| this.question.set(None));
                        ui.button("Save")
                            .primary()
                            .default_button()
                            .on_click(|this, cx| this.decide(true, cx));
                    });
                });
        })
        .backdrop(theme::SCRIM);
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.editor").run(|cx| {
        let commands = Commands::new();
        let menus = MenuBar::new().menu(commands.menu());
        cx.set_menus(menus.menu(Menu::edit()).menu(Menu::window()));
        Document::open_window(&Document::new(commands, None, String::new()), cx);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> TestUi<Document> {
        let document = Document::new(Commands::new(), None, String::new());
        TestUi::of(&document, [640., 480.])
    }

    #[test]
    fn a_saved_text_is_in_the_file() {
        let path = std::env::temp_dir().join(format!("rxui-editor-{}.txt", std::process::id()));
        let mut t = start();
        t.click((Role::TextArea, "Text"));
        t.write("Hello");
        assert_eq!(t.read(|this| this.title.get()), "Untitled •");
        t.key(Key::Char('s').with_command());
        t.choose_files([&path]);
        t.finish_tasks();
        assert!(!t.read(|this| this.is_modified.get()));
        let text = fs::read_to_string(&path);
        fs::remove_file(&path).expect("the file exists");
        assert_eq!(text.expect("it has text"), "Hello");
    }

    #[test]
    fn a_changed_text_asks_before_the_window_closes() {
        let mut t = start();
        assert!(t.request_close());

        let mut t = start();
        t.click((Role::TextArea, "Text"));
        t.write("Hello");
        assert!(!t.request_close());
        t.click("Cancel");
        assert!(!t.request_close());
        t.click("Discard");
        t.settle();
        assert_eq!(t.windows().len(), 0);
    }

    #[test]
    fn discarding_during_a_cancelled_quit_does_not_discard_later_edits() {
        let mut t = start();
        t.click((Role::TextArea, "Text"));
        t.write("First");
        t.key(Key::Char('n').with_command());
        let [first, second] = t.windows()[..].try_into().unwrap();
        t.window_event(WindowEvent::Focus(false));
        t.switch_to(second);
        t.window_event(WindowEvent::Focus(true));
        t.click((Role::TextArea, "Text"));
        t.write("Second");
        assert!(!t.request_quit());
        t.click("Discard");
        t.switch_to(first);
        t.click("Cancel");
        t.switch_to(second);
        t.click((Role::TextArea, "Text"));
        t.write("New edits");
        assert!(!t.request_close());
        t.click("Cancel");
        assert_eq!(t.windows(), [first, second]);
    }

    #[test]
    fn a_file_that_is_missing_shows_a_message() {
        let mut t = start();
        t.key(Key::Char('o').with_command());
        t.choose_files(["/this/file/is/missing.txt"]);
        t.finish_tasks();
        t.click((Role::Button, "Dismiss"));
        assert_eq!(t.windows().len(), 1);
    }

    #[test]
    fn a_new_text_gets_its_own_window() {
        let mut t = start();
        t.key(Key::Char('n').with_command());
        assert_eq!(t.windows().len(), 2);
        assert_eq!(t.warnings(), []);
    }
}
