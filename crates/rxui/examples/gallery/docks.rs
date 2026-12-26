//! The page with panels that the user can move.
use rxui::{controls::*, *};

/// A panel with one text.
struct Panel(&'static str);

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(self.0)
            .monospace()
            .wrap()
            .selectable()
            .padding(12.);
    }
}

pub(crate) struct Docks {
    dock: DockState,
}

impl Docks {
    pub fn new() -> Self {
        let editors = DockNode::column(
            SplitPosition::Fraction(0.65),
            DockNode::tabs(["main", "menu"]),
            DockNode::tabs(["terminal", "problems"]),
        );
        let files = DockNode::tabs(["files"]);
        let dock = DockState::new(DockNode::row(SplitPosition::Pixels(220.), files, editors));
        for (name, title, icon, text) in [
            ("files", "Files", Icon::FOLDER, "main.rs\nmenu.rs"),
            (
                "main",
                "main.rs",
                Icon::FILE_TEXT,
                "fn main() {\n    menu::show();\n}",
            ),
            ("menu", "menu.rs", Icon::FILE_TEXT, "pub fn show() {}"),
            (
                "terminal",
                "Terminal",
                Icon::TERMINAL,
                "$ cargo test\ntest result: ok",
            ),
            ("problems", "Problems", Icon::CIRCLE_ALERT, "No problems"),
        ] {
            let panel = DockPanel::new(title, &Entity::new(Panel(text)));
            dock.add(name, panel.icon(icon).modified(name == "main"));
        }
        Self { dock }
    }
}

impl View for Docks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().show(|ui| {
            ui.row().padding(8.).gap(8.).show(|ui| {
                ui.button("Open all panels").on_click(|this, _| {
                    for name in ["files", "main", "menu", "terminal", "problems"] {
                        this.dock.open(name);
                    }
                });
                ui.button("First layout")
                    .on_click(|this, _| this.dock.reset());
            });
            let empty = ui.content(|_, ui| {
                ui.label("No panel is open").padding(12.);
            });
            ui.add(dock(&self.dock).empty(empty))
                .fill_width()
                .fill_height();
        });
    }
}
