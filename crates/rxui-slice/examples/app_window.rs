//! An application with several windows, menus, and changes that nobody saved.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example app_window
//! ```
//!
//! What to look at: write into the text and close the window in any way. The window asks first, and
//! quitting asks too. "Tear off" puts the counter into a new window with its state. Closing that
//! window brings it back. The windows open where they were.
//!
//! `--backend cpu|gpu` selects what draws. With `--listen`, each line of the standard input is a
//! command, and the answer is the state of the application. A script can play the user that way.
use rxui_slice::{
    CloseRequest, ColorScheme, Command, Cx, Entity, FileDialog, Key, Listener, Menu, MenuBar,
    MenuItem, Movable, Ui, Value, View, WindowHandle, WindowOptions, scene::Color,
};
use std::fmt::Write;

#[path = "shared/backend.rs"]
mod backend;
#[path = "shared/usage.rs"]
mod usage;

const BLUE: Color = Color::rgba(50, 90, 170, 255);
const DARK: Color = Color::rgba(34, 38, 48, 255);

/// What can be in the main window or in one of its own. It stands for a device that has to stop.
struct Counter {
    count: Value<u32>,
    note: Value<String>,
}
impl Drop for Counter {
    fn drop(&mut self) {
        println!("the device stopped");
    }
}
impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .padding(12.)
            .gap(10.)
            .width(280.)
            .radius(8.)
            .background(DARK)
            .show(|ui| {
                ui.row().gap(10.).show(|ui| {
                    button(ui, "Count").on_click(|this, _| this.count.update(|n| *n += 1));
                    ui.label(&self.count).font_size(24.);
                });
                ui.text_input(&self.note).placeholder("Note of the panel");
            });
    }
}
/// The window of a panel that was torn off.
struct Own {
    panel: Movable,
    is_torn: Value<bool>,
}
impl View for Own {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // However the window ends, the main window gets the panel.
        ui.on_unmount(|this, _| this.is_torn.set(false));
        ui.column().padding(12.).show(|ui| {
            ui.movable(&self.panel);
        });
    }
}

struct Document {
    text: Value<String>,
    saved: Value<String>,
    /// The user does not want the changes. They stay until all windows agreed.
    is_given_up: Value<bool>,
    question: Value<Option<CloseRequest>>,
    message: Value<String>,
    panel: Movable,
    is_torn: Value<bool>,
    own: Option<WindowHandle>,
}
impl Document {
    fn new() -> Self {
        let counter = Counter {
            count: Value::new(0),
            note: Value::default(),
        };
        Self {
            text: Value::new("Some text".into()),
            saved: Value::new("Some text".into()),
            is_given_up: Value::new(false),
            question: Value::new(None),
            message: Value::default(),
            panel: Movable::new(&Entity::new(counter)),
            is_torn: Value::new(false),
            own: None,
        }
    }
    fn is_changed(&self) -> bool {
        self.text.get() != self.saved.get()
    }
    fn save(&mut self, _: &mut Cx<'_, Self>) {
        self.saved.set(self.text.get());
        self.message.set("Saved".into());
    }
    fn tear_off(&mut self, cx: &mut Cx<'_, Self>) {
        if self.is_torn.get() {
            if let Some(own) = &self.own {
                own.focus();
            }
            return;
        }
        self.is_torn.set(true);
        let own = Own {
            panel: self.panel.clone(),
            is_torn: self.is_torn.clone(),
        };
        let options = WindowOptions::new("Panel").size([310., 140.]);
        self.own = Some(cx.open_window(options.saved_as("panel"), &Entity::new(own)));
    }
    fn open(&mut self, cx: &mut Cx<'_, Self>) {
        let dialog = FileDialog::new().filter("Text", ["txt", "md", "rs", "toml"]);
        cx.pick_file(dialog, |this, path, _| {
            this.message.set(match path {
                Some(path) => format!("Chosen: {}", path.display()),
                None => "Nothing chosen".into(),
            });
        });
    }
    /// The answer to the question. The request goes on, and finds nothing left to ask.
    fn answer(&mut self) {
        if let Some(request) = self.question.get() {
            self.question.set(None);
            request.repeat();
        }
    }
    fn state(&self) -> String {
        let question = self.question.get().map(|q| match q.is_quit() {
            true => "quit",
            false => "close",
        });
        let own = self.own.as_ref();
        format!(
            "torn {}, own window {}, question {}, changed {}",
            self.is_torn.get(),
            own.is_some_and(|w| w.is_open()),
            question.unwrap_or("none"),
            self.is_changed(),
        )
    }
    fn command(&mut self, line: String, cx: &mut Cx<'_, Self>) {
        match line.as_str() {
            "tear" => self.tear_off(cx),
            "change" => self.text.update(|text| text.push('!')),
            "close" => cx.window().map_or_else(
                || println!("a command has no window"),
                |window| window.request_close(),
            ),
            "close own" => self.own.iter().for_each(WindowHandle::request_close),
            "quit" => cx.request_quit(),
            "open" => self.open(cx),
            // Quitting does not wait for it, and it opens nothing afterwards.
            "late" => cx
                .spawn_blocking(
                    || std::thread::sleep(std::time::Duration::from_secs(3)),
                    |this, _, cx| this.tear_off(cx),
                )
                .detach(),
            "discard" => {
                self.is_given_up.set(true);
                self.answer();
            }
            "cancel" => self.question.set(None),
            _ => {}
        }
        // After the windows did what they were asked for.
        cx.after(std::time::Duration::from_millis(300), |this, _| {
            println!("{}", this.state());
        })
        .detach();
    }
}
impl View for Document {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let system = ui.system();
        let system = move || {
            let scheme = match system.color_scheme.get() {
                Some(ColorScheme::Dark) => "dark",
                Some(ColorScheme::Light) => "light",
                None => "unknown",
            };
            let motion = system.reduce_motion.get();
            format!("System: {scheme}, less motion: {motion}")
        };
        ui.column().padding(20.).gap(12.).width(640.).show(|ui| {
            ui.label("Text of the document");
            ui.text_input(&self.text).width(400.);
            ui.row().gap(8.).show(|ui| {
                button(ui, "Tear off").on_click(|this, cx| this.tear_off(cx));
                button(ui, "Open file").on_click(|this, cx| this.open(cx));
                button(ui, "Copy text").on_click(|this, cx| {
                    let is_accepted = cx.write_clipboard(&this.text.get());
                    this.message.set(format!("Copied: {is_accepted}"));
                });
                button(ui, "Quit").on_click(|_, cx| cx.request_quit());
            });
            ui.label(&self.message);
            ui.label(rxui_slice::derive(system));
            ui.when(
                |this| !this.is_torn.get(),
                |this, ui| {
                    ui.movable(&this.panel);
                },
            );
        });
        ui.dialog(&self.question, |_, request, ui| {
            let title = match request.is_quit() {
                true => "Quit without saving?",
                false => "Close without saving?",
            };
            ui.column()
                .padding(20.)
                .gap(12.)
                .radius(8.)
                .background(Color::rgba(60, 66, 80, 255))
                .show(|ui| {
                    ui.label(title);
                    ui.row().gap(8.).show(|ui| {
                        button(ui, "Save").on_click(|this, cx| {
                            this.save(cx);
                            this.answer();
                        });
                        button(ui, "Discard").on_click(|this, _| {
                            this.is_given_up.set(true);
                            this.answer();
                        });
                        button(ui, "Cancel").on_click(|this, _| this.question.set(None));
                    });
                });
        })
        .on_close_request(|this, _| this.question.set(None));
    }
}
fn button<'u, 'a, V: 'static>(
    ui: &'u mut Ui<'a, V>,
    text: &'static str,
) -> rxui_slice::Element<'u, Ui<'a, V>, rxui_slice::kinds::Button> {
    ui.button(text)
        .padding(8.)
        .radius(6.)
        .background(BLUE)
        .hover_background(Color::rgba(70, 115, 205, 255))
}
/// The menus of macOS. Their shortcuts work everywhere.
fn set_menus(cx: &mut Cx<'_, Document>) {
    let item = |title, key, run: fn(&mut Document, &mut Cx<'_, Document>)| {
        let run: Listener<()> = cx.listener(move |this, (), cx| run(this, cx));
        let command = Command::new(title).with_shortcut(Key::Char(key).with_command());
        MenuItem::command(&command).on_click(run)
    };
    let file = Menu::new("File")
        .item(item("Open…", 'o', Document::open))
        .item(item("Save", 's', Document::save))
        .item(item("Tear off", 't', Document::tear_off));
    let bar = MenuBar::usual().menu(file);
    cx.set_menus(bar);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = backend::app("org.example.app-window")?;
    let mut host = app.host()?;
    if backend::has("--listen") {
        let mut first = [true; 8];
        host.on_report(move |report| {
            if let rxui_slice::host::Report::Frame { window, .. } = report
                && let Some(is_first) = first.get_mut(window)
                && std::mem::take(is_first)
            {
                println!("window {window} has a frame");
            }
        });
    }
    host.run(|cx| {
        let document = Entity::new_with(|cx| {
            let document = Document::new();
            cx.on_close_request(|this: &mut Document, request, cx| {
                if this.is_changed() && !this.is_given_up.get() {
                    cx.prevent_default();
                    this.question.set(Some(request.clone()));
                }
            });
            // An edit shows that the user goes on.
            cx.on_change(&document.text, |this, _, _| this.is_given_up.set(false));
            document
        });
        document.update(|_, cx| set_menus(cx));
        if backend::has("--listen") {
            let commands = document.update(|_, cx| cx.sender(Document::command));
            std::thread::spawn(move || {
                for line in std::io::stdin().lines().map_while(Result::ok) {
                    if commands.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        let title = document.update(|this, _| {
            let (text, saved) = (this.text.clone(), this.saved.clone());
            rxui_slice::derive(move || {
                let mut title = String::from("Document");
                if text.get() != saved.get() {
                    write!(title, " (changed)").expect("a String takes everything");
                }
                title
            })
        });
        let options = WindowOptions::new(title).size([680., 420.]);
        cx.open_window(options.min_size([400., 300.]).saved_as("main"), &document);
    })?;
    println!("run returned");
    Ok(())
}
