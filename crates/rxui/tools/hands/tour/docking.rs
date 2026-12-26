//! Tabs of a dock go to other places and to other windows, and a file comes from the Finder.
use super::{Check, Checks, here};
use rxui::{Align, DragEvent, Entity, Files, Ui, Value, View, controls::*, derive, theme};

const NOTE: &str = "note";

/// A panel with state that has to move with it.
struct Note {
    text: Value<String>,
    count: Value<u32>,
}
impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().padding(12.).gap(10.).show(|ui| {
            ui.text_input(&self.text)
                .placeholder("Write a word")
                .fill_width();
            ui.row().gap(10.).align(Align::Center).show(|ui| {
                ui.button("Count")
                    .on_click(|this, _| this.count.update(|n| *n += 1));
                ui.label(&self.count).tabular();
            });
        });
    }
}
struct Plain(&'static str);
impl View for Plain {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(self.0).margin(12.).color(theme::TEXT_MUTED);
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    Left,
    Right,
}
impl Place {
    fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}
pub struct Docking {
    dock: DockState,
    /// The box below the file that the user holds.
    over: Value<Option<Place>>,
    /// The name of the last file, and its box.
    dropped: Value<Option<(Place, String)>>,
    inside: Check,
    outside: Check,
    state: Check,
    file: Check,
}
impl Docking {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let mut layout = DockLayout::from(DockNode::row(
            SplitPosition::Fraction(0.5),
            DockNode::tabs([NOTE, "plan"]),
            DockNode::tabs(["log"]),
        ));
        layout.windows.push(DockWindow {
            node: DockNode::tabs(["parts"]),
            size: [340., 240.],
            position: None,
        });
        let dock = DockState::new(layout);
        let note = Note {
            text: Value::default(),
            count: Value::new(0),
        };
        dock.add(NOTE, DockPanel::new("Note", &Entity::new(note)));
        for (name, title, text) in [
            ("plan", "Plan", "Nothing is planned"),
            ("log", "Log", "Nothing happened"),
            ("parts", "Parts", "No parts"),
        ] {
            dock.add(name, DockPanel::new(title, &Entity::new(Plain(text))));
        }
        let page = Self {
            over: Value::default(),
            dropped: Value::default(),
            inside: checks.seen(
                "inside",
                "Write a word in “Note” and press “Count”. Drag the tab “Note” to the lower edge of “Log”.",
            ),
            outside: checks.seen(
                "outside",
                "Drag the tab “Note” into the window “Parts”, or out of all windows. Move that window first if it covers this one.",
            ),
            state: checks.judged("state", "The word and the number went along each time."),
            file: checks.seen(
                "file",
                here(
                    "Drag a file from the Finder to the right box. Only the box below the pointer lights up.",
                    "Drag a file from the Explorer to the right box. Only the box below the pointer lights up.",
                ),
            ),
            dock: dock.clone(),
        };
        let places = derive(move || dock.layout());
        let start = places.get();
        let page = Entity::new(page);
        page.update(|_, cx| {
            cx.on_change(&places, move |this: &mut Self, now, _| {
                this.look(&start, &now);
            });
        });
        page
    }
    fn look(&self, start: &DockLayout, now: &DockLayout) {
        let has = |window: &DockWindow| window.node.panels().contains(&NOTE);
        if now.windows.iter().any(has) {
            self.outside.see("the panel is in another window");
        } else if now.windows.len() == 1 && now.main.panels() != start.main.panels() {
            self.inside.see("the panel has another place");
        }
    }
    pub fn checks(&self) -> Vec<Check> {
        [&self.inside, &self.outside, &self.state, &self.file]
            .map(Check::clone)
            .to_vec()
    }
    fn drop_files(&self, place: Place, e: &DragEvent<Files>) {
        let paths = &e.payload.paths;
        let name = paths.first().and_then(|path| path.file_name());
        let name = name.map_or(String::new(), |name| name.to_string_lossy().into_owned());
        self.dropped.set(Some((place, name)));
        let [x, y] = e.local;
        // The name of the file stays out of the results.
        let text = format!(
            "{} in the {} box at {x:.0}, {y:.0}",
            paths.len(),
            place.name()
        );
        self.file.see(text);
    }
    fn show_box(&self, place: Place, ui: &mut Ui<'_, Self>) {
        let color = self.over.derive(move |over| match *over == Some(place) {
            true => theme::ACCENT_SUBTLE,
            false => theme::BACKGROUND,
        });
        ui.stack()
            .key(place)
            .fill_width()
            .height(64.)
            .radius(theme::RADIUS)
            .border(1.)
            .border_color(theme::BORDER)
            .background(color)
            .on_drag_over(move |this, _: &DragEvent<Files>, _| this.over.set(Some(place)))
            .on_drag_leave(|this, _| this.over.set(None))
            .on_drop(move |this, e: &DragEvent<Files>, _| this.drop_files(place, e))
            .show(|ui| {
                ui.text(move |this, out| {
                    this.dropped.with(|dropped| match dropped {
                        Some((at, name)) if *at == place => out.push(name),
                        _ => out.push(match place {
                            Place::Left => "Left",
                            Place::Right => "Right",
                        }),
                    })
                })
                .align_self(Align::Center, Align::Center);
            });
    }
}
impl View for Docking {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().gap(12.).show(|ui| {
            ui.stack()
                .fill_width()
                .fill_height()
                .border(1.)
                .border_color(theme::DIVIDER)
                .background(theme::BACKGROUND)
                .show(|ui| {
                    ui.add(dock(&self.dock));
                });
            ui.row().fill_width().gap(12.).show(|ui| {
                self.show_box(Place::Left, ui);
                self.show_box(Place::Right, ui);
            });
        });
    }
}
