//! What closes gives back its places, also after many rounds.
use super::Test;
use crate::{Entity, ListValue, Movable, Ui, Value, View, Window, scene::Color};

/// Everything that can close. All of it follows a value that stays.
struct Page {
    open: Value<bool>,
    round: Value<u32>,
    rows: ListValue<u32>,
    long: Value<u32>,
    movable: Value<Option<Movable>>,
}
struct Panel(Value<u32>, ListValue<u32>);
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll().show(|ui| {
            ui.label(&self.0).opacity(0.5);
            ui.each(&self.1, |ui| {
                ui.label("row of a movable");
                ui.block().height(2.);
            });
        });
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.open.get(),
            |this, ui| {
                ui.label(&this.long).opacity(0.5);
                ui.scroll().height(50.).show(|ui| {
                    ui.each(&this.rows, |ui| {
                        ui.row().show(|ui| {
                            ui.text(|this, row, out| {
                                out.number((**row + this.long.get()).into(), 0)
                            });
                            ui.block().clip().width(3.).height(3.);
                            ui.part(|_, row, ui| {
                                for _ in 0..**row % 3 {
                                    ui.label("inside");
                                }
                            });
                        });
                        ui.label("second");
                    });
                });
                ui.list(&this.rows, 10., |ui| {
                    ui.variant(
                        |row| row % 5 == 0,
                        |ui| {
                            ui.text(|this, _, out| out.number(this.long.get().into(), 0));
                        },
                    );
                    ui.row().show(|ui| {
                        ui.label("a");
                        ui.label("b");
                    });
                })
                .height(60.);
            },
        );
        ui.switch(&self.round.derive(|r| r % 3), |this, n, ui| {
            for _ in 0..*n * 5 {
                ui.label(&this.long);
            }
        });
        // The template has another length in each second round.
        ui.part(|this, ui| {
            let wide = this.round.get() % 2 == 0;
            ui.each(&this.rows, |ui| {
                ui.label("one");
                if wide {
                    ui.stack().show(|ui| {
                        ui.label("two").bind_width(|this, _| this.long.get() as f32);
                    });
                }
            });
        });
        ui.popup(&self.open, |this, ui| {
            ui.label(&this.long).background(Color::theme(1));
            ui.each(&this.rows, |ui| {
                ui.button("choice");
            });
        });
        ui.part(|this, ui| {
            if let Some(movable) = this.movable.get() {
                ui.movable(&movable);
            }
        });
    }
}
/// Sizes of everything that a window keeps for its elements.
pub(super) fn sizes(window: &Window, long: &Value<u32>) -> [(&'static str, usize); 7] {
    let tree = &window.tree;
    let live = (0..tree.heads.len() as u32).filter(|e| tree.heads[*e as usize].birth != 0);
    // A list that is shown keeps the places of rows that left.
    let templates = live
        .clone()
        .filter_map(|e| tree.each(e))
        .flat_map(|each| &each.templates);
    let kept: usize = templates.map(|t| t.free.len() * t.parts.len()).sum();
    assert_eq!(
        live.count() + kept + tree.free.len(),
        tree.heads.len(),
        "a place is lost"
    );
    [
        ("places", tree.heads.len()),
        ("extras", tree.extras.len()),
        ("styles", tree.styles.places()),
        ("spaces", tree.scene.table.places()),
        ("movables", tree.homes.list.len()),
        ("sizes", tree.fitted.len()),
        ("followers", long.followers()),
    ]
}

#[test]
fn what_closes_gives_its_places_back() {
    let mut t = Test::new(Page {
        open: Value::new(false),
        round: Value::new(0),
        rows: ListValue::from_iter(0..40),
        long: Value::new(0),
        movable: Value::new(None),
    });
    let handles = |p: &Page| {
        let values = (p.open.clone(), p.round.clone(), p.movable.clone());
        (values, p.rows.clone(), p.long.clone())
    };
    let ((open, round, movable), rows, long) = t.view.read(handles);
    // The largest sizes in each third of the rounds.
    let mut most = [[0; 7]; 3];
    for turn in 0..180 {
        // Each third does the same again.
        let n = turn % 60;
        let panel = Entity::new(Panel(long.clone(), rows.clone()));
        movable.set(Some(Movable::new(&panel)));
        open.set(true);
        round.set(n);
        t.frame();
        // Some rows leave before the others.
        let (left, new) = ((n * 7 % 40) as usize, (n * 11 % 40) as usize);
        rows.remove_at(left);
        t.frame();
        rows.insert(new, n);
        if n % 10 == 9 {
            t.window.rebuild();
        }
        t.frame();
        for (most, (_, size)) in most[turn as usize / 60]
            .iter_mut()
            .zip(sizes(&t.window, &long))
        {
            *most = size.max(*most);
        }
        rows.remove_at(new);
        rows.insert(left, left as u32);
        movable.set(None);
        open.set(false);
        t.frame();
        sizes(&t.window, &long);
    }
    t.compare_with_new("after all rounds");
    let names = sizes(&t.window, &long).map(|s| s.0);
    for (name, (first, second)) in names.iter().zip(most[1].iter().zip(&most[2])) {
        assert!(second <= first, "{name} grow from {first} to {second}");
    }
}
