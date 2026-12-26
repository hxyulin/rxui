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

const PANELS: [(&str, &str, Icon, &str); 5] = [
    ("files", "Files", Icon::FOLDER, "main.rs\nmenu.rs"),
    (
        "main",
        "main.rs",
        Icon::FILE_TEXT,
        "fn main() {\n    menu::show();\n}",
    ),
    ("menu", "menu.rs", Icon::FILE, "pub fn show() {}"),
    (
        "terminal",
        "Terminal",
        Icon::TERMINAL,
        "$ cargo test\ntest result: ok",
    ),
    ("problems", "Problems", Icon::CIRCLE_ALERT, "No problems"),
];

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
        for (name, title, icon, text) in PANELS {
            let panel = DockPanel::new(title, &Entity::new(Panel(text)));
            dock.add(name, panel.icon(icon).modified(name == "main"));
        }
        Self { dock }
    }
}

impl View for Docks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let panels = toolbar(|bar| {
            for (name, title, icon, _) in PANELS {
                let dock = self.dock.clone();
                let visible = derive(move || dock.is_visible(name));
                let item = MenuItem::new(title).icon(icon).checked(visible);
                bar.item(item.on_click(ui, move |this, _| {
                    this.dock.open(name);
                }));
            }
            bar.separator();
            bar.item(
                MenuItem::new("Open all panels")
                    .icon(Icon::LAYOUT_GRID)
                    .on_click(ui, |this, _| {
                        for (name, ..) in PANELS {
                            this.dock.open(name);
                        }
                    }),
            );
            bar.item(
                MenuItem::new("Reset layout")
                    .icon(Icon::ROTATE_CCW)
                    .on_click(ui, |this, _| {
                        this.dock.reset();
                    }),
            );
        })
        .vertical();
        ui.row().fill().background(theme::SURFACE).show(|ui| {
            ui.add(panels).fill_height().accessibility_label("Panels");
            ui.divider().width(1.).fill_height();
            let empty = ui.content(|_, ui| {
                ui.label("No panel is open").padding(12.);
            });
            ui.add(dock(&self.dock).empty(empty)).fill();
        });
    }
}
