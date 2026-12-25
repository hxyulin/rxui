//! Lists whose rows are not in memory.
use super::{Test, layout::Random, logged};
use crate::{
    Derived, Key, LazyList, MultiSelection, Role, RowHeight, RowId, RowSource, ScrollHandle,
    Selection, TestUi, Ui, View, tree::Kind,
};
use std::{cell::RefCell, rc::Rc};

/// The key and the text of a line. One without a text still loads.
type Line = (u64, Option<u32>);

struct Lines {
    all: Vec<Line>,
    /// The places that a list asked for.
    asked: Rc<RefCell<Vec<usize>>>,
}
impl RowSource for Lines {
    type Item = Option<String>;
    fn len(&self) -> usize {
        self.all.len()
    }
    fn key(&self, at: usize) -> u64 {
        self.all[at].0
    }
    fn row(&self, at: usize) -> Option<String> {
        self.asked.borrow_mut().push(at);
        self.all[at].1.map(|n| format!("line{n}"))
    }
}
struct Log {
    lines: LazyList<Lines>,
    scroll: ScrollHandle,
    one: Selection,
    many: MultiSelection,
    count: Derived<usize>,
    how: How,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    One,
    Measured,
}
/// Keys that differ only in the upper half too.
fn key(n: u32) -> u64 {
    u64::from(n % 7) << 40 | u64::from(n / 7)
}
fn log(count: u32, how: How) -> (Log, Rc<RefCell<Vec<usize>>>) {
    let asked = Rc::default();
    let lines = LazyList::new(Lines {
        all: (0..count).map(|n| (key(n), Some(n))).collect(),
        asked: Rc::clone(&asked),
    });
    let log = Log {
        count: crate::derive({
            let lines = lines.clone();
            move || lines.with(|l| l.len())
        }),
        lines,
        scroll: ScrollHandle::new(),
        one: Selection::new(),
        many: MultiSelection::new(),
        how,
    };
    (log, asked)
}
impl View for Log {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let height = match self.how {
            How::One => RowHeight::from(20.),
            How::Measured => RowHeight::measured(12.),
        };
        let list = ui.list(&self.lines, height, |ui| {
            ui.variant(
                |line: &Option<String>| line.is_none(),
                |ui| {
                    ui.row().height(20.).show(|ui| {
                        ui.text(|_, _, out| out.push("loads"));
                    });
                },
            );
            ui.row().height(20.).show(|ui| {
                ui.text(|_, line, out| out.push(line.as_deref().unwrap_or_default()));
            });
        });
        let list = list.height(100.).scroll_handle(&self.scroll);
        match self.how {
            How::One => list.selection(&self.one),
            How::Measured => list.selection(&self.many),
        };
        ui.label(self.count.derive(|n| format!("{n} lines")));
    }
}

#[test]
fn only_rows_near_the_view_are_made_and_only_once() {
    let (log, asked) = log(1_000_000, How::One);
    let mut t = TestUi::new(log, [400., 300.]);
    assert!(t.has("line0") && t.has("1000000 lines"));
    assert!(asked.take().iter().all(|at| *at < 20));
    // Scrolling asks only for new rows.
    t.scroll("line0", [0., 20.]);
    asked.take();
    for _ in 0..20 {
        t.scroll(Role::ListBox, [0., 20.]);
    }
    let mut new = asked.take();
    let count = new.len();
    new.sort_unstable();
    new.dedup();
    assert_eq!(new.len(), count);
    assert!(count < 40, "{count}");
    t.read(|v| v.scroll.scroll_to_end());
    t.settle();
    assert!(t.has("line999999"));
    assert!(asked.take().len() < 20);
}
#[test]
fn an_update_runs_only_rows_that_differ() {
    let (log, asked) = log(1000, How::One);
    let mut t = Test::new(log);
    asked.take();
    let runs = |t: &mut Test<Log>| t.frame().bindings;
    t.view.peek(|v| v.lines.update(|l| l.all[2].1 = Some(5000)));
    assert!(runs(&mut t) <= 2, "one text and the number of lines");
    assert!(asked.take().len() < 20);
    // One that is far away.
    t.view
        .peek(|v| v.lines.update(|l| l.all[900].1 = Some(5000)));
    assert_eq!(runs(&mut t), 0);
}
#[test]
fn a_row_can_load_later() {
    let (log, _) = log(3, How::One);
    log.lines.update(|l| l.all[1].1 = None);
    let mut t = TestUi::new(log, [400., 300.]);
    assert_eq!(t.texts(), ["line0", "loads", "line2", "3 lines"]);
    t.click("loads");
    let id = RowId::from_key(key(1));
    assert_eq!(id.key(), key(1));
    assert_eq!(t.read(|v| v.one.get()), Some(id));
    t.update(|v, _| v.lines.update(|l| l.all[1].1 = Some(1)));
    assert_eq!(t.texts(), ["line0", "line1", "line2", "3 lines"]);
    assert_eq!(t.find_all(Role::Option)[1].selected, Some(true));
    // The row goes away, and the next one is chosen.
    t.update(|v, _| _ = v.lines.update(|l| l.all.remove(1)));
    assert_eq!(t.read(|v| v.one.get()), Some(RowId::from_key(key(2))));
}
#[test]
fn a_source_has_no_heights_from_a_function() {
    struct Wrong(LazyList<Lines>);
    impl View for Wrong {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let height = RowHeight::by(|_: &Option<String>| 20.);
            ui.list(&self.0, height, |ui| {
                ui.text(|_, _, out| out.push(""));
            });
        }
    }
    let (log, _) = log(3, How::One);
    logged();
    let _ = TestUi::new(Wrong(log.lines), [400., 300.]);
    assert!(logged().iter().any(|line| line.contains("panicked")));
}
/// Each row has to be where its number says, and assistive technology has to hear all of it.
#[test]
fn random_steps_show_the_right_rows() {
    for seed in 0..30 {
        let r = &mut Random(seed);
        let how = [How::One, How::Measured][seed as usize % 2];
        let (log, _) = log(50, how);
        let mut t = Test::new(log);
        #[cfg(feature = "accessibility")]
        t.start();
        let mut next = 1000;
        for step in 0..40 {
            let what = format!("seed {seed} step {step}");
            let count = t.view.peek(|v| v.lines.with(|l| l.len()) as u32);
            let (at, by) = (r.below(count + 1) as usize, r.below(3) as usize + 1);
            let edit = |f: &mut dyn FnMut(&mut Vec<Line>)| {
                t.view.peek(|v| v.lines.update(|l| f(&mut l.all)));
            };
            match r.below(9) {
                0 | 1 => edit(&mut |all| {
                    let new = (next..).take(by).map(|n| (key(n), Some(n)));
                    all.splice(at..at, new);
                }),
                2 | 3 => edit(&mut |all| {
                    let end = (at + by).min(all.len());
                    drop(all.splice(at..end, []));
                }),
                4 => edit(&mut |all| {
                    if let Some(row) = all.get_mut(at) {
                        row.1 = [None, Some(next)][r.below(2) as usize];
                    }
                }),
                5 => edit(&mut |all| all.reverse()),
                6 => {
                    let y = f64::from(r.below(1200));
                    t.view.peek(|v| v.scroll.set_offset([0., y]));
                }
                7 => t.view.peek(|v| v.scroll.scroll_to_end()),
                _ => {
                    t.window.set_focus(Some(t.kind(Kind::List)), false);
                    let key = [Key::Down, Key::PageUp, Key::End, Key::Home];
                    t.window.key_pressed(key[r.below(4) as usize]);
                }
            }
            next += 10;
            t.frame();
            #[cfg(feature = "accessibility")]
            t.compare_access(&what);
            check(&mut t, &what);
        }
    }
}
fn check(t: &mut Test<Log>, what: &str) {
    let list = t.kind(Kind::List);
    let all = t.view.peek(|v| v.lines.with(|l| l.all.clone()));
    let offset = t.window.tree.offset(list)[1];
    let each = t.window.tree.each(list).unwrap();
    let mut seen = 0.;
    for (at, record) in each.places().zip(&each.order) {
        let row = each.records[*record as usize];
        assert_eq!(row.id, RowId::from_key(all[at].0), "{what}");
        let text = t.window.tree.links[row.base as usize].first;
        let wanted = all[at].1.map_or("loads".into(), |n| format!("line{n}"));
        assert_eq!(
            t.window.tree.texts[text as usize].as_str(),
            wanted,
            "{what}"
        );
        let top = t.window.tree.row_place(list, at).unwrap()[0] - offset;
        seen += ((top + 20.).min(100.) - top.max(0.)).max(0.);
    }
    let wanted = (all.len() as f64 * 20.).min(100.);
    assert_eq!(seen, wanted, "{what}: the view is full");
}
