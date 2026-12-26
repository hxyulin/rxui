//! A dialog that finds commands by a few letters of their names.
use rxui::{controls::*, *};
use std::cmp::Reverse;

const SIZES: [f32; 5] = [12., 16., 24., 36., 48.];

/// The content of the window.
pub(crate) struct App {
    show: Command,
    light: Command,
    dark: Command,
    larger: Command,
    smaller: Command,
    /// An index of [`SIZES`].
    size: Value<usize>,
    palette: Value<Option<Entity<Palette>>>,
}

impl App {
    /// The palette is closed.
    pub fn new() -> Self {
        let key = |letter| Key::Char(letter).with_command();
        Self {
            show: Command::new("Show all commands").with_shortcut(key('p').with_shift()),
            light: Command::new("Use the light theme"),
            dark: Command::new("Use the dark theme"),
            larger: Command::new("Make the text larger").with_shortcut(key('+')),
            smaller: Command::new("Make the text smaller").with_shortcut(key('-')),
            size: Value::new(2),
            palette: Value::new(None),
        }
    }
    fn open(&mut self, cx: &mut Cx<'_, Self>) {
        let commands = [&self.light, &self.dark, &self.larger, &self.smaller];
        // The palette is a view of its own, and tells this one what to do.
        let run = cx.listener(|this: &mut Self, command: Command, cx| {
            this.palette.set(None);
            cx.run_command(&command);
        });
        let palette = Palette::new(commands.map(Command::clone), run);
        self.palette.set(Some(Entity::new(palette)));
    }
}

impl View for App {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill_width()
            .fill_height()
            .align(Align::Center)
            .justify(Justify::Center)
            .gap(16.)
            .on_command(&self.show, Self::open)
            .on_command(&self.light, |_, cx| cx.set_theme_mode(ThemeMode::Light))
            .on_command(&self.dark, |_, cx| cx.set_theme_mode(ThemeMode::Dark))
            .on_command_when(
                &self.larger,
                |this| this.size.get() + 1 < SIZES.len(),
                |this, _| this.size.update(|size| *size += 1),
            )
            .on_command_when(
                &self.smaller,
                |this| this.size.get() > 0,
                |this, _| this.size.update(|size| *size -= 1),
            )
            .show(|ui| {
                ui.label("The quick brown fox")
                    .bind_font_size(|this| SIZES[this.size.get()]);
                ui.row().gap(8.).align(Align::Center).show(|ui| {
                    ui.button("Show all commands").command(&self.show);
                    shortcut(ui, &self.show);
                });
            });
        ui.dialog(&self.palette, |_, palette, ui| {
            ui.view(palette);
        })
        .accessibility_label("Commands")
        .backdrop(theme::SCRIM);
    }
}

/// The key of a command, in the way of the system.
fn shortcut<V: 'static>(ui: &mut Ui<'_, V>, command: &Command) {
    if let Some(key) = command.shortcut() {
        ui.label(key.to_string()).color(theme::TEXT_MUTED);
    }
}

/// An input with the commands that match its text.
pub(crate) struct Palette {
    query: Value<String>,
    found: DerivedList<Command>,
    selected: Selection,
    list: ElementRef,
    run: Listener<Command>,
}

impl Palette {
    fn new(commands: impl IntoIterator<Item = Command>, run: Listener<Command>) -> Self {
        let query = Value::new(String::new());
        let found = ListValue::from_iter(commands).derive_list({
            let query = query.clone();
            move |rows| {
                let query = query.get();
                if query.is_empty() {
                    return;
                }
                let score = |row: &Row<Command>| {
                    let found = FuzzyMatcher.score(&query, row.name());
                    found.map(|found| found.score)
                };
                rows.retain(|row| score(row).is_some());
                rows.sort_by_key(|row| Reverse(score(row)));
            }
        });
        let selected = Selection::new();
        selected.set(found.get(0).as_ref().map(Row::id));
        Self {
            query,
            found,
            selected,
            list: ElementRef::new(),
            run,
        }
    }
    /// The arrow keys move the selection while the input keeps the focus.
    fn on_key(&mut self, e: &KeyEvent, cx: &mut Cx<'_, Self>) {
        let step = match e.key {
            Key::Down => 1,
            Key::Up => -1,
            _ => return,
        };
        cx.prevent_default();
        let at = self.selected.get().and_then(|row| self.found.position(row));
        let at = at.map_or(0, |at| at.saturating_add_signed(step));
        if let Some(row) = self.found.get(at) {
            self.selected.select(&row);
            cx.reveal_row(&self.list, Row::id(&row));
        }
    }
    fn choose(&mut self) {
        let row = self.selected.get().and_then(|row| self.found.find(row));
        if let Some(row) = row {
            self.run.call(Command::clone(&row));
        }
    }
}

impl View for Palette {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .raised()
            .width(480.)
            .padding(8.)
            .gap(8.)
            .show(|ui| {
                ui.text_input(&self.query)
                    .placeholder("Search")
                    .on_key(Self::on_key)
                    .on_propose(|this, text, _| {
                        this.query.set(text);
                        let first = this.found.get(0);
                        this.selected.set(first.as_ref().map(Row::id));
                    })
                    .on_submit(|this, _| this.choose());
                ui.list(&self.found, theme::ROW_HEIGHT, |ui| {
                    let row = ui.row().fill_height().align(Align::Center);
                    row.padding_x(theme::ROW_PADDING)
                        .on_click(|this, _, _| this.choose())
                        .show(|ui| {
                            ui.text(|this, command, out| {
                                let name = command.name();
                                let query = this.query.get();
                                let found = FuzzyMatcher.score(&query, name).unwrap_or_default();
                                let mut at = 0;
                                for range in found.ranges {
                                    out.push(&name[at..range.start])?;
                                    out.bold().push(&name[range.clone()])?;
                                    at = range.end;
                                }
                                out.push(&name[at..])
                            })
                            .fill_width();
                            ui.part(|_, command, ui| {
                                shortcut(ui, command);
                            });
                        });
                })
                .reference(&self.list)
                .selection(&self.selected)
                .height(240.)
                .accessibility_label("Commands");
            });
    }
}

fn main() -> Result<(), AppError> {
    rxui::App::new("org.example.palette").run(|cx| {
        let options = WindowOptions::new("Command palette").size([720., 480.]);
        cx.open_window(options, &Entity::new(App::new()));
    })
}

#[test]
fn a_few_letters_find_a_command() {
    let mut t = TestUi::new(App::new(), [720., 480.]);
    t.key(Key::Char('p').with_command().with_shift());
    t.write("dark");
    t.key(Key::Enter);
    assert!(!t.has(Role::Dialog));
    assert!(t.window().theme().is_dark());
}

#[test]
fn the_arrow_keys_choose() {
    let mut t = TestUi::new(App::new(), [720., 480.]);
    t.click("Show all commands");
    t.key(Key::Down);
    t.key(Key::Down);
    t.key(Key::Enter);
    assert_eq!(t.read(|this| this.size.get()), 3);
    assert_eq!(t.warnings(), []);
}
