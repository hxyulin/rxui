//! What `src/tests/library.rs` of `rxui-core` does not test.
use super::testing::Log;
use crate::controls::{SplitPosition, split_column};
use crate::{Key, PointerButton, Role, TestUi, Ui, Value, View};

struct Panes(Value<SplitPosition>, Log);
impl View for Panes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let [above, below] = ["above", "below"].map(|text| {
            ui.content(move |_, ui| {
                ui.label(text);
            })
        });
        ui.add(
            split_column(&self.0, above, below)
                .min(50., 100.)
                .label("Panes")
                .on_commit(ui, |this, _, _| this.1.add("done")),
        );
    }
}

#[test]
fn cancelling_a_split_restores_its_position_without_committing() {
    let (at, log) = (Value::new(SplitPosition::Pixels(80.)), Log::default());
    let mut t = TestUi::new(Panes(at.clone(), log.clone()), [200., 308.]);
    let [x, y] = t.find((Role::Splitter, "Panes")).center();
    t.window().pointer_moved([x, y]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.window().pointer_moved([x, y + 40.]);
    t.settle();
    assert_eq!(at.get(), SplitPosition::Pixels(120.));
    t.window().pointer_cancelled(PointerButton::Primary);
    t.settle();
    assert_eq!(at.get(), SplitPosition::Pixels(80.));
    assert_eq!(log.take(), "");
}

#[test]
fn panes_below_each_other() {
    let (at, log) = (Value::new(SplitPosition::Pixels(80.)), Log::default());
    let mut t = TestUi::new(Panes(at.clone(), log.clone()), [200., 308.]);
    assert_eq!(t.find("below").rect[1], 88.);
    t.drag((Role::Splitter, "Panes"), [30., 40.]);
    assert_eq!(at.get(), SplitPosition::Pixels(120.));
    assert_eq!(log.take(), "done");
    t.drag((Role::Splitter, "Panes"), [0., 500.]);
    assert_eq!(at.get(), SplitPosition::Pixels(200.));
    assert!(!t.key(Key::Left));
    assert!(t.key(Key::Up));
    assert_eq!(at.get(), SplitPosition::Pixels(184.));
}
