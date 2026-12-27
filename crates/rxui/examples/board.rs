//! A board with nested keyed collections. A task keeps its ID when it moves.
use rxui::*;

#[derive(Clone, PartialEq)]
struct Card {
    id: u32,
    title: String,
    done: bool,
}

#[derive(Clone, PartialEq)]
struct Project {
    title: String,
    cards: Value<Vec<Card>>,
}

struct Board {
    projects: Value<Vec<Project>>,
    draft: Value<String>,
    next: u32,
}

impl Board {
    fn new() -> Self {
        Self {
            projects: Value::new(vec![
                Project {
                    title: "Personal".into(),
                    cards: Value::new(Vec::new()),
                },
                Project {
                    title: "Work".into(),
                    cards: Value::new(Vec::new()),
                },
            ]),
            draft: Value::new(String::new()),
            next: 0,
        }
    }

    fn add(&mut self) {
        let draft = self.draft.get();
        let title = draft.trim();
        if title.is_empty() {
            return;
        }
        let id = self.next;
        self.next += 1;
        self.projects.with(|projects| {
            projects[0].cards.update(|cards| {
                cards.push(Card {
                    id,
                    title: title.to_owned(),
                    done: false,
                });
            });
        });
        self.draft.set(String::new());
    }

    fn toggle(&self, id: u32) {
        self.projects.with(|projects| {
            for project in projects {
                project.cards.update(|cards| {
                    for card in cards {
                        if card.id == id {
                            card.done = !card.done;
                        }
                    }
                });
            }
        });
    }

    fn take(&self, id: u32, move_to_other: bool) {
        self.projects.with(|projects| {
            for index in 0..projects.len() {
                let removed = projects[index].cards.update(|cards| {
                    let at = cards.iter().position(|card| card.id == id)?;
                    Some(cards.remove(at))
                });
                if let Some(card) = removed {
                    if move_to_other {
                        projects[(index + 1) % projects.len()]
                            .cards
                            .update(|cards| cards.push(card));
                    }
                    break;
                }
            }
        });
    }

    fn card(ui: &mut Ui<'_, Self>, card: &Card) {
        let id = card.id;
        ui.row().gap(8.).align(Align::Center).show(|ui| {
            ui.label(card.title.clone()).fill_width();
            let action = if card.done { "Reopen" } else { "Finish" };
            ui.button(action)
                .accessibility_label(format!("{} {}", action, card.title))
                .on_click(move |this, _| this.toggle(id));
            ui.button("Move")
                .accessibility_label(format!("Move {}", card.title))
                .on_click(move |this, _| this.take(id, true));
            ui.button("Remove")
                .accessibility_label(format!("Remove {}", card.title))
                .on_click(move |this, _| this.take(id, false));
        });
    }
}

impl View for Board {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(16.).gap(12.).show(|ui| {
            ui.label("Tasks").text_role(TextRole::Title);
            ui.row().gap(8.).show(|ui| {
                ui.text_input(&self.draft)
                    .placeholder("New task")
                    .accessibility_label("Task")
                    .fill_width()
                    .on_submit(|this, _| this.add());
                ui.button("Add task")
                    .primary()
                    .on_click(|this, _| this.add());
            });
            ui.each_by(
                &self.projects,
                |project| project.title.clone(),
                |rows| {
                    rows.part(|_, project, ui| {
                        ui.column().gap(6.).show(|ui| {
                            ui.label(project.title.clone()).text_role(TextRole::Heading);
                            let cards = project.cards.clone();
                            ui.when(
                                move |_| cards.with(|items| items.is_empty()),
                                |_, ui| {
                                    ui.label("No tasks").text_role(TextRole::Caption);
                                },
                            );
                            ui.each_by(
                                &project.cards,
                                |card| card.id,
                                |rows| {
                                    rows.part(|_, card, ui| Board::card(ui, card));
                                },
                            );
                        });
                    });
                },
            );
            ui.button("Swap projects").on_click(|this, _| {
                this.projects.update(|projects| projects.rotate_left(1));
            });
            ui.when(
                |this| {
                    this.projects.with(|projects| {
                        projects
                            .iter()
                            .any(|p| p.cards.with(|cards| !cards.is_empty()))
                    })
                },
                |_, ui| {
                    ui.button("Clear all").on_click(|this, _| {
                        this.projects.with(|projects| {
                            for project in projects {
                                project.cards.update(|cards| cards.clear());
                            }
                        });
                    });
                },
            );
        });
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    rxui::dom::WebDom::new("app").spawn(Entity::new(Board::new()));
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    let window = WindowOptions::new("Tasks").size([520., 600.]);
    App::new("org.example.tasks").run_window(window, Board::new())
}

#[cfg(not(any(
    all(target_arch = "wasm32", feature = "dom"),
    all(not(target_arch = "wasm32"), feature = "native")
)))]
fn main() {
    let _ = Board::new();
}

#[test]
fn move_then_swap() {
    let mut t = TestUi::new(Board::new(), [520., 600.]);
    t.click((Role::TextInput, "Task"));
    t.write("Read");
    t.key(Key::Enter);
    t.click((Role::Button, "Finish Read"));
    t.click((Role::Button, "Move Read"));
    t.click("Swap projects");
    t.click((Role::Button, "Reopen Read"));
    t.find((Role::Button, "Finish Read"));
    t.find("Read");
    t.click((Role::Button, "Remove Read"));
    assert!(!t.has("Clear all"));
    assert_eq!(t.warnings(), []);
}
