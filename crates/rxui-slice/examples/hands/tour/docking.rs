//! Tabs of a dock go to other places and to a second window, and a file comes from the Finder.
#[path = "../../shared/dock.rs"]
mod dock;

use super::{Check, Checks};
use dock::{Axis, Dock, DockArea, Layout};
use rxui_slice::{
    Align, Cx, DragEvent, Entity, Files, Ui, Value, View, WindowHandle, WindowOptions, derive,
    theme,
};
use std::rc::Rc;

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
/// The other window with a part of the dock.
struct Second {
    dock: Rc<Dock>,
    area: Entity<DockArea>,
    is_open: Value<bool>,
}
impl View for Second {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // The user can close it at any time.
        ui.on_unmount(|this, _| {
            this.dock.send_home(1, 0);
            this.is_open.set(false);
        });
        ui.stack().fill_width().fill_height().show(|ui| {
            ui.view(&self.area);
        });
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
    dock: Rc<Dock>,
    areas: [Entity<DockArea>; 2],
    second: Option<WindowHandle>,
    is_open: Value<bool>,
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
        let dock = Rc::new(Dock::default());
        let note = Note {
            text: Value::default(),
            count: Value::new(0),
        };
        dock.add(NOTE, "Note", &Entity::new(note), true);
        dock.add(
            "plan",
            "Plan",
            &Entity::new(Plain("Nothing is planned")),
            true,
        );
        dock.add("log", "Log", &Entity::new(Plain("Nothing happened")), true);
        dock.add("parts", "Parts", &Entity::new(Plain("No parts")), true);
        let (left, right) = (Layout::tabs(&[NOTE, "plan"]), Layout::tabs(&["log"]));
        dock.add_area(Layout::split(Axis::Row, 0.5, left, right));
        dock.add_area(Layout::tabs(&["parts"]));
        let page = Self {
            areas: [0, 1].map(|area| Entity::new(DockArea::new(&dock, area))),
            second: None,
            is_open: Value::new(false),
            over: Value::default(),
            dropped: Value::default(),
            inside: checks.seen(
                "inside",
                "Write a word in “Note” and press “Count”. Drag the tab “Note” to the lower edge of “Log”.",
            ),
            outside: checks.seen(
                "outside",
                "Drag the tab “Note” into the window “Second”. Move that window first if it covers this one.",
            ),
            state: checks.judged("state", "The word and the number went along each time."),
            file: checks.seen(
                "file",
                "Drag a file from the Finder to the right box. Only the box below the pointer lights up.",
            ),
            dock: dock.clone(),
        };
        let places = derive(move || [dock.layout(0), dock.layout(1)]);
        let start = places.get();
        let page = Entity::new(page);
        page.update(|_, cx| {
            cx.on_change(&places, move |this: &mut Self, now, _| {
                this.look(&start, &now);
            });
        });
        page
    }
    fn look(&self, start: &[Layout; 2], now: &[Layout; 2]) {
        // The window closed, which brings its panels here too.
        if !self.is_open.get() {
            return;
        }
        let has = |layout: &Layout| layout.panels().iter().any(|p| p == NOTE);
        if has(&now[1]) {
            self.outside.see("the panel is in the second window");
        } else if now[0].panels() != start[0].panels() {
            self.inside.see("the panel has another place");
        }
    }
    pub fn checks(&self) -> Vec<Check> {
        [&self.inside, &self.outside, &self.state, &self.file]
            .map(Check::clone)
            .to_vec()
    }
    fn open_second(&mut self, cx: &mut Cx<'_, Self>) {
        let second = Second {
            dock: self.dock.clone(),
            area: self.areas[1].clone(),
            is_open: self.is_open.clone(),
        };
        self.is_open.set(true);
        let options = WindowOptions::new("Second").size([340., 240.]);
        self.second = Some(cx.open_window(options.saved_as("second"), &Entity::new(second)));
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
        ui.on_mount(|this, cx| this.open_second(cx));
        ui.on_unmount(|this, _| {
            if let Some(second) = this.second.take() {
                second.close();
            }
        });
        ui.column().fill_width().fill_height().gap(12.).show(|ui| {
            ui.stack()
                .fill_width()
                .fill_height()
                .border(1.)
                .border_color(theme::DIVIDER)
                .background(theme::BACKGROUND)
                .show(|ui| {
                    ui.view(&self.areas[0]);
                });
            ui.when(
                |this| !this.is_open.get(),
                |_, ui| {
                    ui.button("Open the second window")
                        .on_click(|this, cx| this.open_second(cx));
                },
            );
            ui.row().fill_width().gap(12.).show(|ui| {
                self.show_box(Place::Left, ui);
                self.show_box(Place::Right, ui);
            });
        });
    }
}
