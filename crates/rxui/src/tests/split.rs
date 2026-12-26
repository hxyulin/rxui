//! What `src/tests/library.rs` of `rxui-core` does not test.
use super::testing::Log;
use crate::controls::{SplitPosition, split_column};
use crate::{Key, Role, TestUi, Ui, Value, View};

struct Panes(Value<SplitPosition>, Log);
impl View for Panes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let [above, below] = ["above", "below"].map(|text| {
            ui.content(move |_, ui| {
                ui.label(text);
            })
        });
        let commit = ui.listener(|this, _, _| this.1.add("done"));
        ui.add(
            split_column(&self.0, above, below)
                .min(50., 100.)
                .label("Panes")
                .on_commit(commit),
        );
    }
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
