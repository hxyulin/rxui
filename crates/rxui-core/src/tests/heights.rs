//! Lists with rows of different heights.
use super::{Test, layout::Random};
use crate::{
    Density, ListValue, Row, RowHeight, ScrollHandle, Ui, View,
    heights::Heights,
    theme,
    tree::{Kind, NONE},
};

#[test]
fn blocks_are_like_one_vector() {
    let r = &mut Random(5);
    let start: Vec<_> = (0..1000).map(|i| (1. + (i % 7) as f32, Some(i))).collect();
    let mut plain = start.clone();
    let mut heights = Heights::new(start);
    for step in 0..6000u32 {
        let len = plain.len() as u32;
        // It grows, and then shrinks to nothing.
        let grows = step < 2000 && r.below(4) != 0;
        if grows || len == 0 {
            let (at, new) = (
                r.below(len + 1) as usize,
                (r.below(90) as f32 + 0.5, Some(step + 1000)),
            );
            heights.insert(at, new.0, new.1);
            plain.insert(at, new);
        } else if r.below(5) == 0 {
            let (at, new) = (r.below(len) as usize, r.below(90) as f32 + 0.5);
            heights.set(at, new);
            plain[at].0 = new;
        } else {
            let at = r.below(len) as usize;
            assert_eq!(heights.remove(at), plain.remove(at));
        }
        assert_eq!(heights.len(), plain.len());
        if step % 16 == 0 {
            let at = r.below(plain.len() as u32 + 1) as usize;
            let top: f64 = plain[..at].iter().map(|p| f64::from(p.0)).sum();
            assert_eq!(heights.top(at), top);
            assert_eq!(heights.row_at(top), at);
            if at > 0 {
                assert_eq!(heights.height(at - 1), plain[at - 1].0);
                assert_eq!(heights.row_at(top - 0.25), at - 1);
            }
            let slots = heights.by_slot();
            assert!(plain.iter().all(|p| slots[&p.1.unwrap()] == p.0));
        }
    }
}

#[test]
fn a_changed_run_of_slots_keeps_the_other_heights() {
    let r = &mut Random(9);
    let mut slots: Vec<u32> = (0..2000).collect();
    let mut heights = Heights::new(slots.iter().map(|s| (1. + *s as f32, Some(*s))));
    for step in 0..200u32 {
        let at = r.below(slots.len() as u32 + 1) as usize;
        let end = (at + r.below(20) as usize).min(slots.len());
        let new = (0..r.below(20)).map(|i| 10_000 + step * 20 + i);
        slots.splice(at..end, new);
        assert!(heights.splice(&slots, 7.));
        assert_eq!(heights.len(), slots.len());
        for (at, slot) in slots.iter().enumerate() {
            let height = if *slot < 10_000 {
                1. + *slot as f32
            } else {
                7.
            };
            assert_eq!(heights.height(at), height, "step {step} row {at}");
        }
    }
    let others: Vec<_> = (90_000..92_000).collect();
    assert!(!heights.splice(&others, 7.));
}

const VIEW: f32 = 100.;
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    One,
    By,
    Measured,
}
/// A row: its number and its height.
#[derive(Clone, Debug, PartialEq)]
struct Item(u32, f32);
struct Rows {
    list: ListValue<Item>,
    scroll: ScrollHandle,
    how: How,
    stays: bool,
}
impl View for Rows {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let height = match self.how {
            How::One => 20f32.into(),
            How::By => RowHeight::by(|item: &Item| item.1),
            How::Measured => RowHeight::measured(24.),
        };
        let is_measured = self.how == How::Measured;
        ui.list(&self.list, height, |ui| {
            ui.row().fill_width().show(|ui| {
                ui.text(|_, item, out| out.push(&item.0.to_string()));
                if is_measured {
                    ui.block().bind_height(|_, item| item.1).width(1.);
                }
            });
        })
        .height(VIEW)
        .stay_at_end(self.stays)
        .scroll_handle(&self.scroll);
    }
}
fn rows(how: How, count: u32, stays: bool, height: impl Fn(u32) -> f32) -> Test<Rows> {
    Test::new(Rows {
        list: ListValue::from_iter((0..count).map(|n| Item(n, height(n)))),
        scroll: ScrollHandle::new(),
        how,
        stays,
    })
}
fn parts(t: &Test<Rows>) -> (ListValue<Item>, ScrollHandle) {
    t.view.peek(|v| (v.list.clone(), v.scroll.clone()))
}
/// The rows that the window shows: each number with its top in the list.
fn shown(t: &Test<Rows>) -> Vec<(u32, f64)> {
    let tree = &t.window.tree;
    let list = t.kind(Kind::List);
    let mut all = Vec::new();
    let mut row = tree.first_child(list);
    while row != NONE {
        let g = tree.geometry[row as usize];
        let scroll = tree.extra(list).unwrap().scroll[1];
        let (top, end) = (g.place[1] - scroll, g.place[1] + g.size[1] - scroll);
        if top < VIEW && end > 0. {
            let text = tree.texts[tree.first_child(row) as usize].as_str();
            all.push((text.parse().unwrap(), top.into()));
        }
        row = tree.next_child(row, list);
    }
    all
}
/// The same from a list of all rows. `offset` is the one of the list that shows `shown`.
fn expected(items: &[Item], offset: f64) -> Vec<(u32, f64)> {
    let mut top = -offset;
    let mut all = Vec::new();
    for item in items {
        if top < f64::from(VIEW) && top + f64::from(item.1) > 0. {
            all.push((item.0, top));
        }
        top += f64::from(item.1);
    }
    all
}

#[test]
fn heights_come_from_the_data() {
    // Each tenth row is a header.
    let height = |n| if n % 10 == 0 { 50. } else { 20. };
    let mut t = rows(How::By, 100_000, false, height);
    let (list, scroll) = parts(&t);
    assert_eq!(scroll.content_size()[1], 10_000. * 230.);
    assert_eq!(shown(&t), [(0, 0.), (1, 50.), (2, 70.), (3, 90.)]);
    scroll.set_offset([0., 230. * 500. + 10.]);
    t.frame();
    assert_eq!(
        shown(&t),
        [(5000, -10.), (5001, 40.), (5002, 60.), (5003, 80.)]
    );
    // Another height above moves nothing on the screen.
    list.set_at(3, Item(3, 90.));
    list.insert(0, Item(7, 30.));
    let frame = t.frame();
    assert_eq!(scroll.offset(), [0., 230. * 500. + 110.]);
    assert_eq!(shown(&t)[0], (5000, -10.));
    assert!(frame.bindings < 5, "{frame:?}");
    scroll.scroll_to_end();
    t.frame();
    assert_eq!(shown(&t).last(), Some(&(99_999, 80.)));
}
#[test]
fn heights_come_from_the_content() {
    let height = |n| 20. + (n % 5) as f32 * 10.;
    let mut t = rows(How::Measured, 1000, false, height);
    let (list, scroll) = parts(&t);
    let items =
        |list: &ListValue<Item>| list.with(|l| l.iter().map(|r| (**r).clone()).collect::<Vec<_>>());
    assert_eq!(shown(&t), expected(&items(&list), 0.));
    // The first visible row and those after it are right after each jump.
    for at in [5000., 9000., 300., 12000.] {
        scroll.set_offset([0., at]);
        t.frame();
        let shown = shown(&t);
        let first = shown[0];
        let all = items(&list);
        let top: f32 = all[..first.0 as usize].iter().map(|i| i.1).sum();
        assert_eq!(shown, expected(&all, f64::from(top) - first.1), "at {at}");
    }
    scroll.scroll_to_end();
    t.frame();
    assert_eq!(shown(&t).last(), Some(&(999, 40.)));
    assert!(scroll.is_at_end());
    // A row that is revealed is completely visible, although those before it are guesses.
    let list_ref = t.kind(Kind::List);
    for row in [100, 700, 10, 990] {
        let id = Row::id(&list.get_at(row).unwrap());
        let birth = t.window.tree.heads[list_ref as usize].birth;
        t.window.reveals.push(((list_ref, birth), Some(id)));
        t.frame();
        let (_, top) = *shown(&t)
            .iter()
            .find(|r| r.0 == row as u32)
            .expect("it shows");
        assert!(top >= 0. && top + f64::from(height(row as u32)) <= f64::from(VIEW));
    }
}
/// The heights of rows follow the density, also where the user is not, and the first visible row stays.
#[test]
fn heights_follow_the_density() {
    struct Sized {
        list: ListValue<u32>,
        scroll: ScrollHandle,
        is_measured: bool,
    }
    impl View for Sized {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            let height = match self.is_measured {
                true => RowHeight::measured(theme::CONTROL_HEIGHT),
                false => RowHeight::by(|n: &u32| match n % 10 {
                    0 => theme::CONTROL_HEIGHT,
                    _ => theme::ROW_HEIGHT,
                }),
            };
            ui.list(&self.list, height, |ui| {
                ui.row().height(theme::CONTROL_HEIGHT).show(|ui| {
                    ui.text(|_, n, out| out.push(&format!("row{} ", **n)));
                });
            })
            .height(VIEW)
            .scroll_handle(&self.scroll);
        }
    }
    let size = |name| f64::from(theme::look().theme.size(name));
    for is_measured in [false, true] {
        let scroll = ScrollHandle::new();
        let mut t = Test::new(Sized {
            list: ListValue::from_iter(0..1000),
            scroll: scroll.clone(),
            is_measured,
        });
        // Rows that came later are no headers.
        let total = |more: f64| match is_measured {
            true => (1000. + more) * size(theme::CONTROL_HEIGHT),
            false => 100. * size(theme::CONTROL_HEIGHT) + (900. + more) * size(theme::ROW_HEIGHT),
        };
        let first = |t: &Test<Sized>| {
            let list = t.kind(Kind::List);
            let y = t.window.tree.offset(list)[1];
            t.window.tree.each(list).unwrap().row_at(1., y)
        };
        assert_eq!(scroll.content_size()[1], total(0.));
        scroll.set_offset([0., 9000.]);
        t.frame();
        let before = first(&t);
        assert!(before > 200);
        for (more, density) in [(1., Density::Compact), (2., Density::Balanced)] {
            t.view.update(|_, cx| cx.set_density(density));
            // A row that comes in the same frame counts once.
            t.view.peek(|v| v.list.push(1));
            t.frame();
            let now = scroll.content_size()[1];
            assert!((now - total(more)).abs() < 0.01, "{now} {density:?}");
            assert_eq!(first(&t), before, "{density:?}");
        }
        assert!((scroll.offset()[1] - 9000.).abs() < 30.);
    }
}
/// A text that wraps gives each row another height in another width.
#[test]
fn another_width_keeps_the_first_visible_row() {
    struct Texts(ListValue<u32>, ScrollHandle);
    impl View for Texts {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.list(&self.0, RowHeight::measured(20.), |ui| {
                ui.text(|_, n, out| {
                    out.push(&n.to_string())?;
                    out.push(&" word".repeat(**n as usize % 40))
                })
                .wrap();
            })
            .scroll_handle(&self.1);
        }
    }
    let scroll = ScrollHandle::new();
    let mut t = Test::new(Texts(ListValue::from_iter(0..10_000), scroll.clone()));
    scroll.set_offset([0., 100_000.]);
    t.frame();
    let first = |t: &Test<Texts>| {
        let text = t.screen.text();
        text.split(' ').find_map(|word| word.parse::<u32>().ok())
    };
    let before = first(&t);
    for width in [150., 700., 90., 400.] {
        t.window.resize([width, 300.], 1.);
        t.frame();
        let now = first(&t);
        assert!(
            now == before || now == before.map(|n| n + 1),
            "{before:?} {now:?}"
        );
    }
}
#[test]
fn a_random_list_is_like_one_with_all_rows() {
    for how in [How::One, How::By, How::Measured] {
        for seed in 0..30 {
            random_list(how, seed);
        }
    }
}
fn random_list(how: How, seed: u64) {
    let r = &mut Random(seed * 77 + 5);
    let height = |r: &mut Random| match how {
        How::One => 20.,
        How::By => 5. + r.below(12) as f32 * 7.,
        // At least a line of text.
        How::Measured => 25. + r.below(12) as f32 * 7.,
    };
    let stays = seed.is_multiple_of(3);
    let heights: Vec<_> = (0..1 + r.below(200)).map(|_| height(r)).collect();
    let mut t = rows(how, heights.len() as u32, stays, |n| heights[n as usize]);
    let (list, scroll) = parts(&t);
    let mut items: Vec<_> = (0..).zip(&heights).map(|(n, h)| Item(n, *h)).collect();
    let mut next = 1000;
    t.window.pointer_moved([5., 5.]);
    for step in 0..60 {
        let what = format!("{how:?}, seed {seed}, step {step}");
        let before = shown(&t);
        let was_at_end = scroll.is_at_end();
        let was_at_start = scroll.offset()[1] == 0.;
        let changes = r.below(4);
        for _ in 0..changes {
            let len = items.len() as u32;
            next += 1;
            let item = Item(next, height(r));
            match r.below(7) {
                0..3 => {
                    let at = r.below(len + 1) as usize;
                    list.insert(at, item.clone());
                    items.insert(at, item);
                }
                3 | 4 if len > 0 => {
                    let at = r.below(len) as usize;
                    list.remove_at(at);
                    items.remove(at);
                }
                5 if len > 0 => {
                    let (from, to) = (r.below(len) as usize, r.below(len) as usize);
                    list.move_row(from, to);
                    let item = items.remove(from);
                    items.insert(to, item);
                }
                6 if r.below(4) == 0 => {
                    // All rows are compared, and some have gone.
                    items.retain(|_| r.below(5) != 0);
                    list.replace(items.iter().cloned(), |item| item.0);
                }
                _ => {}
            }
        }
        let moves = r.below(3) == 0;
        let to_end = moves && r.below(4) == 0;
        if to_end {
            scroll.scroll_to_end();
        } else if moves && r.below(2) == 0 {
            scroll.set_offset([0., f64::from(r.below(4000))]);
        } else if moves {
            t.window.wheel([0., r.below(400) as f32 - 200.]);
        }
        t.frame();
        let now = shown(&t);
        // What shows is a part of the simple list, without a gap.
        let Some(&(first, top)) = now.first() else {
            assert!(items.is_empty(), "{what}");
            continue;
        };
        let at = items.iter().position(|i| i.0 == first).unwrap();
        let above: f64 = items[..at].iter().map(|i| f64::from(i.1)).sum();
        let all = expected(&items, above - top);
        assert_eq!(now, all, "{what}");
        let total: f64 = items.iter().map(|i| f64::from(i.1)).sum();
        if how != How::Measured {
            assert_eq!(scroll.offset()[1], above - top, "{what}");
            assert_eq!(scroll.content_size()[1], total.max(VIEW.into()), "{what}");
        }
        let last = items.last().unwrap();
        let shows_end = now.last().unwrap().0 == last.0;
        assert!(shows_end || !scroll.is_at_end(), "{what}");
        if to_end || stays && was_at_end && !moves {
            assert!(
                shows_end && scroll.is_at_end(),
                "{what}: the end is not visible"
            );
        } else if !moves && !was_at_start && !scroll.is_at_end() && scroll.offset()[1] > 0. {
            // The first visible row that is still there kept its place.
            let left = before.iter().find(|b| items.iter().any(|i| i.0 == b.0));
            if let Some(left) = left
                && left.1 < f64::from(VIEW)
            {
                assert!(now.contains(left), "{what}: {before:?} became {now:?}");
            }
        }
    }
}
#[test]
fn a_pixel_counts_in_a_list_of_ten_million_rows() {
    for (count, how) in [
        (1_000_000, How::One),
        (10_000_000, How::One),
        (100_000, How::By),
    ] {
        let height = |_| if how == How::By { 500. } else { 20. };
        let mut t = rows(how, count, false, height);
        let (_, scroll) = parts(&t);
        scroll.scroll_to_end();
        t.frame();
        assert_eq!(shown(&t).last().unwrap().0, count - 1);
        t.window.pointer_moved([5., 5.]);
        let start = scroll.offset()[1];
        for step in 1..50 {
            t.window.wheel([0., -1.]);
            let top = shown(&t)[0].1;
            t.frame();
            assert_eq!(scroll.offset()[1], start - f64::from(step));
            assert_eq!(top.fract(), 0.);
        }
        // Back over the place where the rows get another origin.
        for _ in 0..40 {
            t.window.wheel([0., -2222.5]);
            t.frame();
            let (now, y) = (shown(&t), scroll.offset()[1]);
            let height = f64::from(height(0));
            assert_eq!(f64::from(now[0].0), (y / height).floor());
            assert_eq!(now[0].1, f64::from(now[0].0) * height - y);
        }
        scroll.set_offset([0.; 2]);
        t.frame();
        assert_eq!(shown(&t)[0], (0, 0.));
    }
}
