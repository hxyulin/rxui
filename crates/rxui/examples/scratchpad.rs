//! A plain text editor. The view and editing state are shared across desktop and HTML.
//! Opening a file never writes it. Save copy asks for a destination or starts a download.
use rxui::*;
use std::rc::Rc;

#[derive(PartialEq)]
struct Document {
    name: String,
    text: String,
}

pub(crate) struct Scratchpad {
    original: Value<Rc<Document>>,
    text: Value<String>,
    pending: Value<Option<Rc<Document>>>,
    error: Value<Option<String>>,
}

impl Scratchpad {
    pub(crate) fn new() -> Self {
        Self {
            original: Value::new(Rc::new(Document {
                name: "Untitled.txt".into(),
                text: String::new(),
            })),
            text: Value::default(),
            pending: Value::default(),
            error: Value::default(),
        }
    }

    fn edited(&self) -> bool {
        self.original
            .with(|file| self.text.with(|text| *text != file.text))
    }

    fn receive(&self, name: String, text: String) {
        self.error.set(None);
        // Browser text areas use LF even for a file from Windows.
        let file = Rc::new(Document {
            name,
            text: text.replace("\r\n", "\n").replace('\r', "\n"),
        });
        if self.edited() {
            self.pending.set(Some(file));
        } else {
            self.load(file);
        }
    }

    fn load(&self, file: Rc<Document>) {
        self.text.set(file.text.clone());
        self.original.set(file);
    }
}

impl View for Scratchpad {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill().show(|ui| {
            ui.row()
                .align(Align::Center)
                .padding(12.)
                .gap(8.)
                .show(|ui| {
                    ui.button("Open…")
                        .leading_icon(Icon::FOLDER_OPEN)
                        .on_click(files::open);
                    ui.text(|this, out| this.original.with(|file| out.push(&file.name)))
                        .fill_width();
                    ui.button("Save copy")
                        .leading_icon(Icon::DOWNLOAD)
                        .primary()
                        .on_click(files::save);
                });
            ui.when_some(&self.error, |_, error, ui| {
                ui.label(error.as_str())
                    .color(theme::DANGER)
                    .padding_x(12.)
                    .margin_bottom(8.);
            });
            ui.text_area(&self.text)
                .accessibility_label("Document")
                .monospace()
                .font_size(14.)
                .line_height(1.6)
                .padding(16.)
                .radius(0.)
                .border(0.)
                .fill();
            ui.row()
                .align(Align::Center)
                .padding(12.)
                .gap(8.)
                .show(|ui| {
                    ui.text(|this, out| {
                        this.text.with(|text| {
                            let lines = 1 + text.bytes().filter(|b| *b == b'\n').count();
                            let words = text.split_whitespace().count();
                            write!(
                                out,
                                "{lines} line{} · {words} word{}",
                                if lines == 1 { "" } else { "s" },
                                if words == 1 { "" } else { "s" }
                            )
                        })
                    })
                    .color(theme::TEXT_MUTED);
                    ui.spacer();
                    ui.text(|this, out| out.push(if this.edited() { "Edited" } else { "" }))
                        .color(theme::FOCUS);
                });
        });
        ui.dialog(&self.pending, |_, file, ui| {
            ui.column()
                .raised()
                .padding(16.)
                .gap(12.)
                .width(328.)
                .show(|ui| {
                    ui.label("Discard your edits?").text_role(TextRole::Heading);
                    ui.label(format!("Open {} in place of this text.", file.name))
                        .wrap();
                    ui.row().gap(8.).justify(Justify::End).show(|ui| {
                        ui.button("Cancel")
                            .default_button()
                            .on_click(|this, _| this.pending.set(None));
                        ui.button("Discard and open").danger().on_click(|this, _| {
                            if let Some(file) = this.pending.take() {
                                this.load(file);
                            }
                        });
                    });
                });
        })
        .backdrop(theme::SCRIM);
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
mod files {
    use super::*;
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen(module = "/examples/scratchpad.js")]
    extern "C" {
        fn pick(done: JsValue);
        fn download(name: &str, text: &str);
    }

    pub(super) fn open(_: &mut Scratchpad, cx: &mut Cx<'_, Scratchpad>) {
        let editor = cx.entity().downgrade();
        pick(Closure::once_into_js(
            move |name: String, text: String, failed: bool| {
                if let Some(editor) = editor.upgrade() {
                    editor.read(|s| {
                        if failed {
                            s.error
                                .set(Some("Could not read the file as UTF-8.".into()));
                        } else if !name.is_empty() {
                            s.receive(name, text);
                        }
                    });
                }
            },
        ));
    }
    pub(super) fn save(editor: &mut Scratchpad, _: &mut Cx<'_, Scratchpad>) {
        editor
            .original
            .with(|file| editor.text.with(|text| download(&file.name, text)));
    }
}

#[cfg(not(all(target_arch = "wasm32", feature = "dom")))]
mod files {
    use super::*;
    pub(super) fn open(_: &mut Scratchpad, cx: &mut Cx<'_, Scratchpad>) {
        cx.pick_file(FileDialog::new(), |_, path, cx| {
            let Some(path) = path else { return };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            cx.spawn_blocking(
                move || std::fs::read_to_string(path),
                move |this, result, _| match result {
                    Ok(Ok(text)) => this.receive(name, text),
                    _ => this
                        .error
                        .set(Some("Could not read the file as UTF-8.".into())),
                },
            )
            .detach();
        });
    }
    pub(super) fn save(editor: &mut Scratchpad, cx: &mut Cx<'_, Scratchpad>) {
        let dialog = FileDialog::new().file_name(&editor.original.get().name);
        let text = editor.text.get();
        cx.save_file(dialog, move |_, path, cx| {
            let Some(path) = path else { return };
            cx.spawn_blocking(
                move || std::fs::write(path, text),
                |this, result, _| {
                    this.error.set(
                        (!matches!(result, Ok(Ok(())))).then(|| "Could not save the copy.".into()),
                    );
                },
            )
            .detach();
        });
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    dom::WebDom::new("app").spawn(Entity::new(Scratchpad::new()));
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    App::new("org.example.scratchpad").run_window(
        WindowOptions::new("Scratchpad").size([720., 540.]),
        Scratchpad::new(),
    )
}

#[cfg(not(any(
    all(not(target_arch = "wasm32"), feature = "native"),
    all(target_arch = "wasm32", feature = "dom")
)))]
fn main() {
    let _ = Scratchpad::new();
    eprintln!("Enable native for desktop or dom for wasm32.");
}

#[test]
fn opening_a_file_preserves_edits_until_confirmed() {
    let view = Entity::new(Scratchpad::new());
    let mut ui = TestUi::of(&view, [420., 460.]);
    view.read(|s| {
        s.text.set("Unsaved".into());
        s.receive("Draft.txt".into(), "One\r\ntwo".into());
    });
    ui.settle();
    ui.click("Cancel");
    assert!(ui.has("Unsaved"));
    view.read(|s| s.receive("Draft.txt".into(), "One\r\ntwo".into()));
    ui.settle();
    ui.click("Discard and open");
    assert!(ui.has("2 lines · 2 words"));
    view.read(|s| assert!(!s.edited()));
}
