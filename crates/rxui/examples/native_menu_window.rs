//! Native and in-window menu bars with live scoped commands, editing and vetoable lifecycle.
//! Run: cargo run -p rxui --example native_menu_window --features native-menus
use rxui::prelude::*;
use std::{cell::RefCell, collections::HashMap, error::Error, rc::Rc};

struct Save;
impl Command for Save {}
struct NewWindow;
impl Command for NewWindow {}
struct SaveAll;
impl Command for SaveAll {}
struct ShowBar;
impl Command for ShowBar {}
struct PlainText;
impl Command for PlainText {}
struct CodeText;
impl Command for CodeText {}

type Editors = Rc<RefCell<HashMap<rxui::WindowId, rxui::WeakEntity<Editor>>>>;
/// One description for the native bar and the bar in the window.
fn menus() -> MenuBar {
    use rxui::standard_commands::*;
    MenuBar::new()
        .application_menu(
            Menu::new("RXUI")
                .role(NativeMenuRole::About)
                .separator()
                .role(NativeMenuRole::Services)
                .separator()
                .role(NativeMenuRole::Hide)
                .role(NativeMenuRole::HideOthers)
                .role(NativeMenuRole::ShowAll)
                .separator()
                .command::<Quit>("Quit"),
        )
        .menu(
            Menu::new("File")
                .command::<NewWindow>("New Window")
                .command::<Save>("Save Document")
                .separator()
                .submenu(Menu::new("Documents").command::<SaveAll>("Save All Documents"))
                .separator()
                .command::<CloseWindow>("Close Window")
                // Elsewhere, Quit has no application menu to be in.
                .items((!cfg!(target_os = "macos")).then(|| MenuItem::command::<Quit>("Quit"))),
        )
        .menu(
            Menu::new("Edit")
                .command::<Undo>("Undo")
                .command::<Redo>("Redo")
                .separator()
                .command::<Cut>("Cut")
                .command::<Copy>("Copy")
                .command::<Paste>("Paste")
                .separator()
                .command::<SelectAll>("Select All"),
        )
        .menu(
            Menu::new("View")
                .command::<ShowBar>("Menu Bar in Window")
                .separator()
                .section("Text")
                .command::<PlainText>("Plain")
                .command::<CodeText>("Code"),
        )
}
struct Editor {
    text: String,
    saved: String,
    saves: usize,
    status: String,
    bar: bool,
    code: bool,
}
impl Editor {
    fn dirty(&self) -> bool {
        self.text != self.saved
    }
    fn save(&mut self) {
        self.saved = self.text.clone();
        self.saves += 1;
        self.status = format!("Saved {} time(s).", self.saves);
    }
}
impl View for Editor {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let save = cx
            .command(Save, |s, _, _| s.save())
            .label(if self.dirty() {
                "Save Document"
            } else {
                "Save Document (saved)"
            })
            .enabled(self.dirty());
        let bar = cx
            .command(ShowBar, |s, _, _| s.bar = !s.bar)
            .label("Menu Bar in Window")
            .checked(self.bar);
        let plain = cx
            .command(PlainText, |s, _, _| s.code = false)
            .label("Plain")
            .radio(!self.code);
        let code = cx
            .command(CodeText, |s, _, _| s.code = true)
            .label("Code")
            .radio(self.code);
        let font = if self.code {
            FontFamily::Monospace
        } else {
            FontFamily::SansSerif
        };
        let body = column()
            .fill_width()
            .padding(24.)
            .gap(12.)
            .child(label("Native menus and scoped commands").text_role(TextRole::Title))
            .child(
                label(
                    "Use File → New Window to test independent documents and focused-window routing.",
                )
                .color(ThemeColor::TextMuted),
            )
            .child(
                label("Edit → Cut / Copy / Paste / Select All uses this RXUI input.")
                    .color(ThemeColor::TextMuted),
            )
            .child(
                text_input(self.text.clone())
                    .key("document")
                    .font_family(font)
                    .fill_width()
                    .on_change(cx.listener(|s, e: &TextChangeEvent, _| {
                        s.text = e.value.clone();
                        s.status = "Document changed.".into();
                    })),
            )
            .child(
                row()
                    .gap(8.)
                    .child(save.button().variant(ButtonVariant::Primary))
                    .child(button("Request Close").on_click(cx.listener(|_, _, cx| {
                        if let Some(window) = cx.window() {
                            cx.request_close(&window).unwrap();
                        }
                    }))),
            )
            .child(label(if self.dirty() {
                "Unsaved — Close and Quit are vetoed until you save."
            } else {
                "Saved — Close and Quit are allowed."
            }))
            .child(label(self.status.clone()).color(ThemeColor::TextMuted));
        column()
            .fill_width()
            .fill_height()
            .on_command(save)
            .on_command(bar)
            .on_command(plain)
            .on_command(code)
            .children(self.bar.then(|| menu_bar(cx, menus())))
            .child(body)
    }
}
fn open_editor(editors: &Editors, cx: &mut rxui::AppContext<'_>) -> Result<(), ApplicationError> {
    let editor = cx.new(|_| Editor {
        text: "Select me, then use the Edit menu.".into(),
        saved: "Select me, then use the Edit menu.".into(),
        saves: 0,
        status: "Ready.".into(),
        bar: !Application::HAS_NATIVE_MENU_BAR,
        code: false,
    });
    let weak = editor.downgrade();
    let window = cx.open_window(
        WindowOptions::new()
            .title("RXUI — native menu document")
            .size(720., 320.),
        editor,
    )?;
    editors.borrow_mut().retain(|_, e| e.upgrade().is_some());
    editors.borrow_mut().insert(window.id(), weak);
    Ok(())
}
fn main() -> Result<(), Box<dyn Error>> {
    let editors: Editors = Rc::default();
    let closing = editors.clone();
    let quitting = editors.clone();
    let mut registrations = Vec::new();
    Application::new()
        .menu_bar(menus())
        .close_requested(move |window, cx| {
            let editor = closing.borrow().get(&window.id()).and_then(|e| e.upgrade());
            if let Some(editor) = editor
                && editor.read(cx).dirty()
            {
                editor.update(cx, |s, _| {
                    s.status = "Close deferred: save this document first.".into()
                });
                CloseResponse::KeepOpen
            } else {
                CloseResponse::Close
            }
        })
        .quit_requested(move |cx| {
            let live: Vec<_> = quitting
                .borrow()
                .values()
                .filter_map(|e| e.upgrade())
                .collect();
            let dirty = live.iter().any(|e| e.read(cx).dirty());
            if dirty {
                for editor in live {
                    editor.update(cx, |s, _| {
                        s.status =
                            "Quit deferred: use File → Documents → Save All Documents.".into()
                    });
                }
                CloseResponse::KeepOpen
            } else {
                CloseResponse::Close
            }
        })
        .run(|cx| {
            cx.set_keymap(
                Keymap::new()
                    .bind::<Save>(Shortcut::primary("s"))
                    .bind::<NewWindow>(Shortcut::primary("n"))
                    .bind::<SaveAll>(Shortcut::primary("s").shift()),
            );
            let new_editors = editors.clone();
            let new = cx
                .command(NewWindow, move |_, cx| {
                    open_editor(&new_editors, cx).unwrap();
                })
                .label("New Window");
            registrations.push(cx.register_command(&new));
            let save_editors = editors.clone();
            let save_all = cx
                .command(SaveAll, move |_, cx| {
                    let live: Vec<_> = save_editors
                        .borrow()
                        .values()
                        .filter_map(|e| e.upgrade())
                        .collect();
                    for editor in live {
                        editor.update(cx, |s, _| s.save());
                    }
                })
                .label("Save All Documents");
            registrations.push(cx.register_command(&save_all));
            open_editor(&editors, cx)
        })?;
    Ok(())
}
