//! Every way to quit asks because of changes that nobody saved.
use super::{Check, Checks, Record, here};
use rxui::{
    CloseRequest, Command, Cx, Entity, FileDialog, Key, Menu, MenuBar, MenuItem, TextRole, Ui,
    Value, View, WindowHandle, WindowOptions, controls::menu_bar, theme,
};
use std::rc::Rc;

/// The script starts the program again after this line.
pub const DISCARDED: &str = "ended with Discard";

/// Covers the main window, which has to come to the front.
struct Panel;
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(here(
            "Move this window above the other one, and press Cmd+Q.",
            "Move this window above the other one, and press Ctrl+Q.",
        ))
        .margin(20.)
        .wrap()
        .fill_width();
    }
}

pub struct Document {
    text: Value<String>,
    /// The user does not want the changes.
    is_given_up: bool,
    question: Value<Option<CloseRequest>>,
    chosen: Value<String>,
    open: Command,
    panel: Option<WindowHandle>,
    record: Rc<Record>,
    menu: Check,
    key: Check,
    menu_quit: Check,
    dock_quit: Check,
    button: Check,
    again: Check,
}
impl Document {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let document = Self {
            text: Value::new("Nobody saved this text.".into()),
            is_given_up: false,
            question: Value::default(),
            chosen: Value::default(),
            open: Command::new("Open…").with_shortcut(Key::Char('o').with_command()),
            panel: None,
            record: checks.record.clone(),
            menu: checks.seen(
                "menu",
                here(
                    "Choose “Open…” in the menu “File”, and any file.",
                    "Press Alt alone. Go to “Open…” in the menu “File” with the arrow keys, press Enter, and choose any file.",
                ),
            ),
            key: checks.seen(
                "key",
                here(
                    "Press “Open a panel”, and do what the panel says. This window comes to the front and asks. Press “Cancel” here and below.",
                    "Press “Open a panel”, and do what the panel says. This window comes to the front and asks. Press “Cancel”.",
                ),
            ),
            menu_quit: checks.seen(
                "menu-quit",
                "Choose “Quit” in the menu beside the Apple menu.",
            ),
            dock_quit: checks.seen(
                "dock-quit",
                "Click the icon in the Dock with the second button, and choose “Quit”.",
            ),
            button: checks.seen("button", here(
                    "Press the red button of this window.",
                    "Press the X of this window, and then “Cancel”.",
                )),
            again: checks.seen(
                "again",
                here(
                    "Press Cmd+Q and then “Discard”. The program ends. It starts again here, with the window at the same place.",
                    "Press Ctrl+Q and then “Discard”. The program ends. It starts again here, with the window at the same place.",
                ),
            ),
        };
        if document.record.find(DISCARDED).is_some() {
            document.again.see("the program started again");
        }
        Entity::new_with(move |cx| {
            cx.on_close_request(|this: &mut Self, request, cx| {
                if !this.is_given_up {
                    cx.prevent_default();
                    this.asked(request, cx.modifiers().command());
                }
            });
            document
        })
    }
    pub fn checks(&self) -> Vec<Check> {
        // Only a Mac has these two ways.
        let on_mac = [&self.menu_quit, &self.dock_quit];
        let on_mac = on_mac.into_iter().filter(|_| !cfg!(windows));
        let first = [&self.menu, &self.key].into_iter().chain(on_mac);
        let all = first.chain([&self.button, &self.again]);
        all.cloned().collect()
    }
    fn asked(&mut self, request: &CloseRequest, has_command: bool) {
        // RXUI does not tell who asks to quit, so the order of the steps decides.
        match request.is_quit() {
            false => self.button.see("the window asked"),
            true if has_command => {
                let is_open = self.panel.as_ref().is_some_and(WindowHandle::is_open);
                let panel = if is_open { "with" } else { "without" };
                self.key.see(format!("the key asked, {panel} the panel"));
            }
            true if !self.menu_quit.is_seen() => self.menu_quit.see("asked without a key"),
            true => self.dock_quit.see("asked once more without a key"),
        }
        self.question.set(Some(request.clone()));
    }
    fn discard(&mut self) {
        let Some(request) = self.question.get() else {
            return;
        };
        self.question.set(None);
        self.is_given_up = true;
        self.record.line(DISCARDED);
        // Otherwise the application goes on with it after the red button.
        if let Some(panel) = self.panel.take() {
            panel.close();
        }
        request.repeat();
    }
    fn choose_file(&mut self, cx: &mut Cx<'_, Self>) {
        cx.pick_file(FileDialog::new(), |this, path, _| {
            let Some(path) = path else { return };
            this.menu.see("the dialog gave a file");
            this.chosen.set(path.display().to_string());
        });
    }
    fn open_panel(&mut self, cx: &mut Cx<'_, Self>) {
        match &self.panel {
            Some(panel) if panel.is_open() => panel.focus(),
            _ => {
                let options = WindowOptions::new("Panel").size([420., 260.]);
                self.panel = Some(cx.open_window(options, &Entity::new(Panel)));
            }
        }
    }
    fn set_menus(&mut self, cx: &mut Cx<'_, Self>) {
        let choose = cx.listener(|this: &mut Self, (), cx| this.choose_file(cx));
        let open = MenuItem::command(&self.open).on_click(choose);
        cx.set_menus(MenuBar::standard().menu(Menu::new("File").item(open)));
    }
}
impl View for Document {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(Self::set_menus);
        ui.on_unmount(|this, cx| {
            cx.set_menus(MenuBar::standard());
            if let Some(panel) = this.panel.take() {
                panel.close();
            }
        });
        ui.column().fill_width().gap(12.).show(|ui| {
            ui.add(menu_bar());
            ui.text_input(&self.text)
                .accessibility_label("Document")
                .fill_width();
            ui.button("Open a panel")
                .on_click(|this, cx| this.open_panel(cx));
            ui.label(&self.chosen)
                .color(theme::TEXT_MUTED)
                .wrap()
                .fill_width();
        });
        ui.dialog(&self.question, |_, request, ui| {
            ui.column()
                .padding(20.)
                .gap(16.)
                .radius(theme::RADIUS_LARGE)
                .background(theme::RAISED)
                .border(1.)
                .border_color(theme::RAISED_BORDER)
                .shadow(theme::MODAL_SHADOW)
                .show(|ui| {
                    ui.label(match request.is_quit() {
                        true => "Quit without saving?",
                        false => "Close without saving?",
                    })
                    .text_role(TextRole::Heading);
                    ui.row().gap(8.).show(|ui| {
                        ui.button("Discard")
                            .danger()
                            .on_click(|this, _| this.discard());
                        ui.button("Cancel")
                            .primary()
                            .default_button()
                            .on_click(|this, _| this.question.set(None));
                    });
                });
        })
        .backdrop(theme::SCRIM);
    }
}
