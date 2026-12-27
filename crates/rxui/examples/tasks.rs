//! The program of the page `docs/design-0.3-api.md`.
use rxui::*;

#[derive(Clone, PartialEq)]
struct Todo {
    name: String,
    is_done: bool,
}

struct Draft {
    name: Value<String>,
}

pub(crate) struct Tasks {
    tasks: ListValue<Todo>,
    search: Value<String>,
    shown: DerivedList<Todo>, // the tasks that match the search
    open: Derived<usize>,     // how many are not done
    selection: Selection,
    draft: Value<Option<Entity<Draft>>>, // the dialog is open while this is `Some`
}

impl Tasks {
    pub(crate) fn new() -> Self {
        let tasks = ListValue::from(vec![
            Todo {
                name: "Water the plants".into(),
                is_done: false,
            },
            Todo {
                name: "Read".into(),
                is_done: true,
            },
        ]);
        let search = Value::new(String::new());
        let shown = tasks.derive_list({
            let search = search.clone();
            move |rows| search.with(|text| rows.retain(|task| task.name.contains(text)))
        });
        let open = tasks.derive(|rows| rows.iter().filter(|task| !task.is_done).count());
        Self {
            tasks,
            search,
            shown,
            open,
            selection: Selection::new(),
            draft: Value::new(None),
        }
    }

    fn add(&mut self) {
        if let Some(draft) = self.draft.take() {
            let name = draft.read(|draft| draft.name.get());
            self.tasks.push(Todo {
                name,
                is_done: false,
            });
        }
    }
}

impl View for Tasks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(16.).gap(8.).show(|ui| {
            ui.row().gap(8.).show(|ui| {
                ui.text_input(&self.search)
                    .placeholder("Search")
                    .fill_width();
                ui.button("Add…").on_click(|this, _| {
                    this.draft.set(Some(Entity::new(Draft {
                        name: Value::default(),
                    })));
                });
            });
            ui.list(&self.shown, 28., |ui| {
                ui.row().gap(8.).show(|ui| {
                    ui.text(|_, task, out| out.push(&task.name)).fill_width();
                    ui.button("")
                        .bind_text(|_, task, out| {
                            out.push(if task.is_done { "Reopen" } else { "Done" })
                        })
                        .on_click(|this, task, _| {
                            this.tasks
                                .update(Row::id(task), |task| task.is_done = !task.is_done);
                        });
                });
            })
            .selection(&self.selection)
            .fill_height();
            ui.text(|this, out| write!(out, "{} open", this.open.get()));
        });
        ui.dialog(&self.draft, |_, draft, ui| {
            ui.column()
                .raised()
                .width(320.)
                .padding(16.)
                .gap(8.)
                .show(|ui| {
                    draft.read(|draft| {
                        ui.text_input(&draft.name).placeholder("Name");
                    });
                    ui.row().gap(8.).show(|ui| {
                        ui.spacer();
                        ui.button("Cancel").on_click(|this, _| this.draft.set(None));
                        ui.button("Add")
                            .default_button()
                            .on_click(|this, _| this.add());
                    });
                });
        })
        .backdrop(theme::SCRIM);
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    rxui::dom::WebDom::new("app").spawn(Entity::new(Tasks::new()));
}

#[cfg(not(any(
    all(target_arch = "wasm32", feature = "dom"),
    all(not(target_arch = "wasm32"), feature = "native")
)))]
fn main() {
    let _ = Tasks::new();
    eprintln!("Enable native for desktop or dom for wasm32.");
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    App::new("org.example.tasks").run(|cx| {
        cx.open_window(
            WindowOptions::new("Tasks").size([480., 600.]),
            &Entity::new(Tasks::new()),
        );
    })
}

#[test]
fn a_task_can_be_added() {
    let mut t = TestUi::new(Tasks::new(), [480., 600.]);
    t.click("Add…");
    t.write("Buy milk");
    t.key(Key::Enter);
    t.find("2 open");
}
