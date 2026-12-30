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

#[test]
fn double_click_and_enter_reset_a_split_once() {
    let at = Value::new(SplitPosition::Pixels(80.));
    let log = Log::default();
    let mut t = super::testing::page({
        let (at, log) = (at.clone(), log.clone());
        move |ui| {
            let empty = ui.content(|_, _| ());
            let log = log.clone();
            ui.add(
                split_column(&at, empty.clone(), empty)
                    .reset_to(SplitPosition::Fraction(0.5))
                    .on_commit(ui, move |_, _, _| log.add("reset")),
            );
        }
    });
    t.double_click(Role::Splitter);
    assert_eq!(at.get(), SplitPosition::Fraction(0.5));
    assert_eq!(log.take(), "reset");
    at.set(SplitPosition::Pixels(120.));
    t.settle();
    assert!(t.key(Key::Enter));
    assert_eq!(at.get(), SplitPosition::Fraction(0.5));
    assert_eq!(log.take(), "reset");
}

#[test]
fn keyed_splitters_keep_their_gestures_across_layout_changes() {
    use crate::{
        Find, KeyCode, RawKeyEvent,
        controls::{SplitAxis, SplitEvent, splitter},
    };
    struct Stack([f32; 3], Option<[f32; 3]>, Log);
    impl View for Stack {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().fill().show(|ui| {
                ui.column().fill_width().show(|ui| {
                    ui.part(|s, ui| {
                        for (i, height) in s.0.into_iter().enumerate() {
                            ui.block().height(height);
                            if i == 2 {
                                break;
                            }
                            ui.add_keyed(
                                i,
                                splitter(SplitAxis::Rows, move |s: &mut Self, step, cx| {
                                    s.2.add(format!("{i}:{step:?}"));
                                    match step {
                                        SplitEvent::Begin => s.1 = Some(s.0),
                                        SplitEvent::Drag(d) => {
                                            let start = s.1.unwrap();
                                            s.0[i] = start[i] + d;
                                            s.0[i + 1] = start[i + 1] - d;
                                        }
                                        SplitEvent::Nudge(d) => {
                                            s.1.get_or_insert(s.0);
                                            s.0[i] += d;
                                            s.0[i + 1] -= d;
                                        }
                                        SplitEvent::Cancel => s.0 = s.1.take().unwrap(),
                                        SplitEvent::End => s.1 = None,
                                        SplitEvent::Reset => s.0 = [100.; 3],
                                    }
                                    cx.notify();
                                }),
                            )
                            .accessibility_label(format!("Row {i}"));
                        }
                    });
                });
            });
        }
    }
    let log = Log::default();
    let mut t = TestUi::new(Stack([100.; 3], None, log.clone()), [300., 260.]);
    let [x, y] = t.find((Role::Splitter, "Row 0")).center();
    t.window().pointer_moved([x, y]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    for d in [10., 20.] {
        t.window().pointer_moved([x + 9., y + d]);
        t.settle();
        assert_eq!(t.read(|s| s.0), [100. + d, 100. - d, 100.]);
        assert_eq!(t.find(Find::key(0usize)).center()[1], y + d);
    }
    assert!(t.key(Key::Escape));
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    assert_eq!(t.read(|s| s.0), [100.; 3]);
    assert_eq!(log.take(), "0:Begin 0:Drag(10.0) 0:Drag(20.0) 0:Cancel");
    t.click(Find::key(1usize));
    log.take();
    t.raw_key(RawKeyEvent::press(KeyCode::Down));
    assert!(t.key(Key::Down));
    assert!(t.key(Key::Down));
    t.raw_key(RawKeyEvent::release(KeyCode::Down));
    assert_eq!(t.read(|s| s.0), [100., 132., 68.]);
    assert_eq!(log.take(), "1:Nudge(16.0) 1:Nudge(16.0) 1:End");
    assert!(t.key(Key::Enter));
    assert_eq!(t.read(|s| s.0), [100.; 3]);
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
