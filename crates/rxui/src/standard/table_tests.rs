use crate::testing::{FixedMeasure, TestUi};
use crate::*;
use std::rc::Rc;

const ROW: f32 = 24.;

struct Data {
    /// Values of the rows by identity.
    values: Vec<i64>,
    /// Identities in display order.
    order: Rc<[usize]>,
    columns: Vec<TableColumn>,
    sort: Option<TableSort>,
    selection: Option<ListSelection>,
    opened: Vec<Key>,
    resized: Vec<TableResizeEvent>,
    scroll: ScrollHandle,
    style: ScrollbarStyle,
    /// Accept proposals.
    accept: bool,
    height: Option<f32>,
    evaluated: Rc<std::cell::Cell<usize>>,
}
impl Data {
    fn new(count: usize) -> Self {
        Self {
            values: (0..count as i64).map(|i| i * 7 % 10).collect(),
            order: (0..count).collect(),
            columns: vec![
                TableColumn::new("id", "Id")
                    .width(100.)
                    .resizable()
                    .sortable(),
                TableColumn::new("value", "Value")
                    .width(80.)
                    .align(TextAlign::End)
                    .resizable()
                    .sortable(),
                TableColumn::new("note", "Note").fill(),
            ],
            sort: None,
            selection: Some(ListSelection::new(SelectionMode::Multiple)),
            opened: Vec::new(),
            resized: Vec::new(),
            scroll: ScrollHandle::new(),
            style: ScrollbarStyle::Classic,
            accept: true,
            height: None,
            evaluated: Rc::default(),
        }
    }
    fn sort(&mut self, sort: &TableSort) {
        let mut order: Vec<_> = (0..self.values.len()).collect();
        if sort.column == Key::from("value") {
            order.sort_by_key(|i| self.values[*i]);
        }
        if sort.direction == SortDirection::Descending {
            order.reverse();
        }
        self.order = order.into();
        self.sort = Some(sort.clone());
    }
}
impl View for Data {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let order = self.order.clone();
        let named = self.order.clone();
        let mut table = table(cx)
            .key("table")
            .accessibility_label("Values")
            .scroll_handle(&self.scroll, cx)
            .scrollbar_style(self.style)
            .columns(self.columns.clone())
            .rows(self.order.len(), |i| {
                self.evaluated.set(self.evaluated.get() + 1);
                let id = self.order[i];
                [
                    label(format!("row {id}")).key(format!("id {id}")),
                    label(self.values[id].to_string()).key(format!("value {id}")),
                    button("Run")
                        .key(format!("run {id}"))
                        .on_click(cx.listener(|_, _, _| ())),
                ]
            })
            .row_keys(move |i| order[i])
            .type_ahead(move |i| format!("row {}", named[i]))
            .sort(self.sort.as_ref())
            .on_sort(cx.listener(|s, e: &TableSort, _| {
                if s.accept {
                    s.sort(e);
                }
            }))
            .on_resize(cx.listener(|s, e: &TableResizeEvent, _| {
                s.resized.push(e.clone());
                if s.accept {
                    for column in &mut s.columns {
                        if *column.key() == e.column {
                            *column = column.clone().width(e.width);
                        }
                    }
                }
            }))
            .on_open(cx.listener(|s, e: &OpenEvent, _| s.opened.push(e.key.clone())));
        if let Some(selection) = &self.selection {
            table = table.selection(selection).on_change(cx.listener(
                |s, e: &ListSelectionEvent, _| {
                    if s.accept {
                        s.selection = Some(e.selection.clone());
                    }
                },
            ));
        }
        if let Some(height) = self.height {
            table = table.height(height);
        }
        column()
            .fill_width()
            .fill_height()
            .child(button("Before").key("before").height(30.))
            .child(table)
            .child(button("After").key("after").height(30.))
    }
}

type Test = TestUi<Data, FixedMeasure>;
fn open(size: [u32; 2], data: Data) -> Test {
    let mut test = TestUi::with_measure(size, data, FixedMeasure).unwrap();
    test.settle().unwrap();
    test
}
fn update(test: &mut Test, edit: impl FnOnce(&mut Data)) {
    let entity = test.entity().clone();
    test.runtime()
        .update(|cx| entity.update(cx, |s, _| edit(s)));
    test.settle().unwrap();
}
fn bounds(test: &mut Test, key: &str) -> Bounds {
    test.element(key)
        .unwrap()
        .unwrap_or_else(|| panic!("no visible element {key:?}"))
        .bounds
}
fn press(test: &mut Test, key: KeyboardKey, modifiers: Modifiers) -> bool {
    let event = KeyEvent {
        physical_key: Default::default(),
        key,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let result = test.key(event).unwrap();
    test.settle().unwrap();
    result.default_prevented
}
fn key(test: &mut Test, key: KeyboardKey) -> bool {
    press(test, key, Modifiers::default())
}
fn focus_rows(test: &mut Test) {
    let id = test.element("table").unwrap().unwrap().id;
    test.parts().1.focus(id);
    test.settle().unwrap();
}
fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}
fn primary() -> Modifiers {
    Modifiers {
        control: !cfg!(target_os = "macos"),
        meta: cfg!(target_os = "macos"),
        ..Modifiers::default()
    }
}
/// Presses and releases at the left of the row that shows `key`.
fn click(test: &mut Test, key: &str, modifiers: Modifiers, count: u8) {
    let b = bounds(test, key);
    press_at(test, [b.x + 2., b.y + b.height / 2.], modifiers, count);
}
fn press_at(test: &mut Test, position: [f32; 2], modifiers: Modifiers, count: u8) {
    let button = PointerButton::Primary;
    let (runtime, ui, measure) = test.parts();
    for (event, count) in [
        (
            PointerEvent::Down {
                position,
                button,
                modifiers,
            },
            count,
        ),
        (
            PointerEvent::Up {
                position,
                button,
                modifiers,
            },
            1,
        ),
    ] {
        ui.pointer_with_text_clicks(runtime, event, measure, false, count)
            .unwrap();
    }
    test.settle().unwrap();
}
fn selected(test: &mut Test) -> Vec<Key> {
    test.read(|s| {
        let selection = s.selection.as_ref().unwrap();
        let mut keys: Vec<_> = selection.selected().iter().cloned().collect();
        keys.sort_by_key(|k| match k {
            Key::Integer(i) => *i,
            Key::String(_) => 0,
        });
        keys
    })
}
fn keys(ids: impl IntoIterator<Item = usize>) -> Vec<Key> {
    ids.into_iter().map(Key::from).collect()
}
fn active(test: &mut Test) -> Option<Key> {
    test.read(|s| s.selection.as_ref().unwrap().active().cloned())
}
fn offset(test: &mut Test) -> f32 {
    let handle = test.read(|s| s.scroll.clone());
    let tree = test.ui().tree;
    handle.state_in(tree).unwrap().offset[1]
}
/// The nodes with `role`, as (row, column, label, x, width).
#[allow(clippy::type_complexity)]
fn nodes(
    test: &mut Test,
    role: SemanticRole,
) -> Vec<(Option<usize>, Option<usize>, Option<String>, f32, f32)> {
    test.prepare().unwrap();
    let nodes = test.ui().semantics().filter(|n| n.role == role);
    nodes
        .map(|n| {
            let name = n.label.map(str::to_owned);
            (
                n.row_index,
                n.column_index,
                name,
                n.bounds.x,
                n.bounds.width,
            )
        })
        .collect()
}
/// Drags from the right edge of the header `key`, or its left edge, by `x`.
fn drag(test: &mut Test, column: &str, leading: bool, steps: &[f32]) {
    let b = bounds(test, column);
    let start = [if leading { b.x } else { b.x + b.width }, b.y + 5.];
    let (button, modifiers) = (PointerButton::Primary, Modifiers::default());
    test.pointer(PointerEvent::Down {
        position: start,
        button,
        modifiers,
    })
    .unwrap();
    for x in steps {
        let position = [start[0] + x, start[1]];
        test.pointer(PointerEvent::Moved(position)).unwrap();
        test.prepare().unwrap();
        // The edge is under the pointer in the frame of the motion.
        let b = bounds(test, column);
        let edge = if leading { b.x } else { b.x + b.width };
        assert_eq!(edge, position[0], "{column} at {x}");
    }
    let position = [start[0] + steps.last().unwrap_or(&0.), start[1]];
    test.pointer(PointerEvent::Up {
        position,
        button,
        modifiers,
    })
    .unwrap();
    test.settle().unwrap();
}

#[test]
fn a_table_is_as_tall_as_its_rows_and_gives_way_before_its_siblings() {
    let mut test = open([400, 400], Data::new(3));
    assert_eq!(bounds(&mut test, "table").height, 4. * ROW);
    assert_eq!(bounds(&mut test, "after").y, 30. + 4. * ROW);
    // Neither bar shows.
    assert!(!test.is_visible("vertical").unwrap());
    assert!(!test.is_visible("horizontal").unwrap());

    let mut test = open([400, 400], Data::new(100_000));
    assert_eq!(bounds(&mut test, "table").height, 340.);
    assert_eq!(bounds(&mut test, "before").height, 30.);
    assert_eq!(bounds(&mut test, "after").height, 30.);
    assert!(test.is_visible("vertical").unwrap());
    assert!(!test.is_visible("horizontal").unwrap());
    let mounted = nodes(&mut test, SemanticRole::TableRow).len();
    assert!(mounted < 20, "{mounted}");
}

#[test]
fn header_and_cells_line_up_and_scroll_sideways_together() {
    for style in [ScrollbarStyle::Classic, ScrollbarStyle::Overlay] {
        let mut data = Data::new(50);
        data.style = style;
        data.columns[2] = TableColumn::new("note", "Note").width(400.);
        let mut test = open([300, 300], data);
        assert!(test.is_visible("horizontal").unwrap());
        let evaluated = test.read(|s| s.evaluated.get());
        for scroll in [0., 130., 1000.] {
            test.wheel([50., 100.], [scroll, 0.]).unwrap();
            test.prepare().unwrap();
            let inset = test.ui().theme().sizes().row_padding_x;
            let headers = nodes(&mut test, SemanticRole::ColumnHeader);
            let cells = nodes(&mut test, SemanticRole::TableCell);
            assert_eq!(headers.len(), 3);
            for cell in &cells {
                let header = &headers[cell.1.unwrap()];
                // A label leaves the space around it, other cells are boxes in it.
                assert_eq!(cell.3 - inset, header.3);
                assert_eq!(cell.4 + 2. * inset, header.4);
            }
            let gutter = if style == ScrollbarStyle::Classic {
                12.
            } else {
                0.
            };
            let end = 580. - (300. - gutter);
            assert_eq!(headers[0].3, -scroll.min(end));
        }
        // Moving sideways describes no rows.
        assert_eq!(test.read(|s| s.evaluated.get()), evaluated);
    }
}

#[test]
fn a_filling_column_takes_the_rest_down_to_its_minimum() {
    let mut data = Data::new(2);
    data.columns[2] = TableColumn::new("note", "Note").fill().min_width(90.);
    let mut test = open([400, 300], data);
    assert_eq!(bounds(&mut test, "note").width, 220.);
    test.resize([260, 300]);
    assert_eq!(bounds(&mut test, "note").width, 90.);
    test.settle().unwrap();
    assert!(test.is_visible("horizontal").unwrap());
}

#[test]
fn dragging_an_edge_follows_the_pointer_and_stops_at_the_minimum() {
    let mut test = open([400, 300], Data::new(5));
    drag(&mut test, "id", false, &[10., 35.5, -20.]);
    let widths = |test: &mut Test| {
        let resized = test.read(|s| s.resized.clone());
        resized
            .iter()
            .map(|e| (e.width, e.phase))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        widths(&mut test),
        [
            (100., ResizePhase::Begin),
            (110., ResizePhase::Drag),
            (135.5, ResizePhase::Drag),
            (80., ResizePhase::Drag),
            (80., ResizePhase::End),
        ]
    );
    // The press moves focus to the header, whose keys resize too.
    assert_eq!(test.focused_key().unwrap(), Some(&Key::from("id")));
    let b = bounds(&mut test, "id");
    let (button, modifiers) = (PointerButton::Primary, Modifiers::default());
    let start = [b.x + b.width + 2., b.y + 3.];
    test.pointer(PointerEvent::Down {
        position: start,
        button,
        modifiers,
    })
    .unwrap();
    test.pointer(PointerEvent::Moved([-500., 40.])).unwrap();
    assert_eq!(bounds(&mut test, "id").width, 40.);
    // Escape restores the width at the press.
    key(&mut test, KeyboardKey::Escape);
    assert_eq!(bounds(&mut test, "id").width, 80.);
    assert_eq!(widths(&mut test).last(), Some(&(80., ResizePhase::Cancel)));

    // Shift with an arrow takes a splitter's step.
    press(&mut test, KeyboardKey::ArrowRight, shift());
    assert_eq!(bounds(&mut test, "id").width, 88.);
    press(&mut test, KeyboardKey::ArrowLeft, shift());
    press(&mut test, KeyboardKey::ArrowLeft, shift());
    assert_eq!(
        widths(&mut test).last(),
        Some(&(72., ResizePhase::Keyboard))
    );

    // The application decides.
    update(&mut test, |s| s.accept = false);
    press(&mut test, KeyboardKey::ArrowRight, shift());
    assert_eq!(bounds(&mut test, "id").width, 72.);
}

#[test]
fn a_column_after_a_filling_one_resizes_at_its_leading_edge() {
    let mut data = Data::new(5);
    data.columns.rotate_right(1);
    let mut test = open([400, 300], data);
    let right = |b: Bounds| b.x + b.width;
    drag(&mut test, "value", true, &[-10., -30., 25.]);
    let value = bounds(&mut test, "value");
    assert_eq!((value.width, right(value)), (55., 400.));
    drag(&mut test, "id", true, &[-10., 30.]);
    assert_eq!(bounds(&mut test, "id").width, 70.);
    assert_eq!(right(bounds(&mut test, "value")), 400.);
    // Assistive technology gets the width, not the place of the edge.
    let find = |test: &mut Test| {
        test.prepare().unwrap();
        let mut nodes = test.ui().semantics();
        let node = nodes.find(|n| n.label == Some("Id width")).unwrap();
        (node.id, node.role, node.numeric_value.unwrap().value)
    };
    let (target, role, value) = find(&mut test);
    assert_eq!((role, value), (SemanticRole::Splitter, 70.));
    test.semantic_action(SemanticAction::SetNumericValue { target, value: 90. })
        .unwrap();
    assert_eq!(find(&mut test).2, 90.);
}

#[test]
fn headers_propose_an_order_and_show_it() {
    let mut test = open([400, 300], Data::new(20));
    let sorts = |test: &mut Test| {
        test.prepare().unwrap();
        let headers = test.ui().semantics();
        let headers = headers.filter(|n| n.role == SemanticRole::ColumnHeader);
        headers
            .map(|n| (n.activatable, n.sort_direction))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sorts(&mut test),
        [(true, None), (true, None), (false, None)]
    );
    test.click("value").unwrap();
    let (up, down) = (SortDirection::Ascending, SortDirection::Descending);
    assert_eq!(sorts(&mut test)[1], (true, Some(up)));
    for (activate, direction) in [
        (KeyboardKey::Enter, down),
        (KeyboardKey::Space, up),
        (KeyboardKey::Enter, down),
    ] {
        assert_eq!(test.focused_key().unwrap(), Some(&Key::from("value")));
        // The host activates the focused button unless a listener prevents it.
        assert!(!key(&mut test, activate));
        let (runtime, ui, _) = test.parts();
        ui.activate_focused(runtime).unwrap();
        assert_eq!(sorts(&mut test)[1], (true, Some(direction)));
    }
    assert_eq!(test.read(|s| s.values[s.order[0]]), 9);
    assert_eq!(test.read(|s| s.opened.len()), 0);
    test.click("id").unwrap();
    assert_eq!(sorts(&mut test)[..2], [(true, Some(up)), (true, None)]);
}

#[test]
fn the_rows_and_the_header_are_one_tab_stop_each() {
    let mut test = open([400, 300], Data::new(3));
    let mut stops = Vec::new();
    for _ in 0..6 {
        test.parts().1.focus_next(false);
        test.settle().unwrap();
        stops.push(test.focused_key().unwrap().cloned());
    }
    let run = |id| Some(Key::from(format!("run {id}")));
    let named = |key: &str| Some(Key::from(key));
    assert_eq!(
        stops,
        [
            named("before"),
            named("table"),
            named("id"),
            run(0),
            run(1),
            run(2)
        ]
    );
    test.click("id").unwrap();
    key(&mut test, KeyboardKey::ArrowRight);
    assert_eq!(test.focused_key().unwrap().cloned(), named("value"));
}

#[test]
fn keys_and_clicks_select_as_in_a_list() {
    let mut test = open([400, 300], Data::new(100));
    focus_rows(&mut test);
    key(&mut test, KeyboardKey::ArrowDown);
    assert_eq!(selected(&mut test), keys([1]));
    press(&mut test, KeyboardKey::ArrowDown, shift());
    press(&mut test, KeyboardKey::ArrowDown, shift());
    assert_eq!(selected(&mut test), keys([1, 2, 3]));
    press(&mut test, KeyboardKey::ArrowDown, primary());
    assert_eq!(selected(&mut test), keys([1, 2, 3]));
    assert_eq!(active(&mut test), Some(4.into()));
    press(&mut test, KeyboardKey::Space, primary());
    assert_eq!(selected(&mut test), keys([1, 2, 3, 4]));
    click(&mut test, "id 6", shift(), 1);
    assert_eq!(selected(&mut test), keys([4, 5, 6]));
    click(&mut test, "id 1", primary(), 1);
    assert_eq!(selected(&mut test), keys([1, 4, 5, 6]));
    key(&mut test, KeyboardKey::End);
    assert_eq!(selected(&mut test), keys([99]));
    assert_eq!(offset(&mut test), 100. * ROW - (240. - ROW));
    key(&mut test, KeyboardKey::Home);
    let page = ((240. - ROW) / ROW) as usize;
    key(&mut test, KeyboardKey::PageDown);
    assert_eq!(selected(&mut test), keys([page]));
    for letter in ["r", "o", "w", " ", "4"] {
        key(&mut test, KeyboardKey::Character(letter.into()));
    }
    assert_eq!(selected(&mut test), keys([40]));
    press(&mut test, KeyboardKey::Character("a".into()), primary());
    assert_eq!(selected(&mut test).len(), 100);

    // One row in single mode.
    update(&mut test, |s| {
        s.selection = Some(ListSelection::new(SelectionMode::Single))
    });
    key(&mut test, KeyboardKey::ArrowDown);
    press(&mut test, KeyboardKey::ArrowDown, shift());
    assert_eq!(selected(&mut test), keys([2]));
    // A rejected proposal changes nothing.
    update(&mut test, |s| s.accept = false);
    key(&mut test, KeyboardKey::ArrowDown);
    assert_eq!(selected(&mut test), keys([2]));
}

#[test]
fn the_selection_follows_its_rows_through_sorting() {
    let mut test = open([400, 300], Data::new(30));
    click(&mut test, "id 3", Modifiers::default(), 1);
    click(&mut test, "id 4", primary(), 1);
    let before = selected(&mut test);
    test.click("value").unwrap();
    test.settle().unwrap();
    assert_eq!(selected(&mut test), before);
    focus_rows(&mut test);
    // Row 4 has the value 8. The next in this order is row 14.
    let order = test.read(|s| s.order.clone());
    let at = order.iter().position(|id| *id == 4).unwrap();
    key(&mut test, KeyboardKey::ArrowDown);
    assert_eq!(selected(&mut test), keys([order[at + 1]]));
    // The range runs over the visible order.
    press(&mut test, KeyboardKey::ArrowDown, shift());
    let mut range = order[at + 1..=at + 2].to_vec();
    range.sort();
    assert_eq!(selected(&mut test), keys(range));
    let shown: Vec<_> = test
        .ui()
        .semantics()
        .filter(|n| n.role == SemanticRole::TableRow && n.selected == Some(true))
        .map(|n| n.row_index.unwrap())
        .collect();
    assert_eq!(shown, [at + 1, at + 2]);
}

#[test]
fn enter_and_a_double_click_open_a_row_and_controls_in_cells_stay_apart() {
    let mut test = open([400, 300], Data::new(5));
    click(&mut test, "id 2", Modifiers::default(), 1);
    assert_eq!(test.read(|s| s.opened.clone()), []);
    click(&mut test, "id 2", Modifiers::default(), 2);
    assert_eq!(test.read(|s| s.opened.clone()), keys([2]));
    key(&mut test, KeyboardKey::Enter);
    assert_eq!(test.read(|s| s.opened.clone()), keys([2, 2]));
    // The button neither selects nor opens its row.
    click(&mut test, "run 4", Modifiers::default(), 1);
    click(&mut test, "run 4", Modifiers::default(), 2);
    key(&mut test, KeyboardKey::ArrowDown);
    assert_eq!(test.focused_key().unwrap(), Some(&Key::from("run 4")));
    assert_eq!(selected(&mut test), keys([2]));
    assert_eq!(test.read(|s| s.opened.len()), 2);
    // Without a selection a double click still opens, and the rows take no focus.
    update(&mut test, |s| s.selection = None);
    click(&mut test, "id 3", Modifiers::default(), 1);
    click(&mut test, "id 3", Modifiers::default(), 2);
    assert_eq!(test.read(|s| s.opened.last().cloned()), Some(3.into()));
    assert!(!test.element("table").unwrap().unwrap().focused);
}

#[test]
fn a_double_click_opens_a_row_that_the_edge_cuts_off() {
    let mut data = Data::new(20);
    data.height = Some(4.5 * ROW);
    let mut test = open([400, 300], data);
    // The edge cuts row 3 in half.
    let b = bounds(&mut test, "id 3");
    let row = b.y + b.height / 2. - ROW / 2.;
    let at = [b.x + 2., row + 4.];
    assert_eq!(offset(&mut test), 0.);
    press_at(&mut test, at, Modifiers::default(), 1);
    assert_eq!((selected(&mut test), offset(&mut test)), (keys([3]), 0.));
    press_at(&mut test, at, Modifiers::default(), 2);
    assert_eq!(test.read(|s| s.opened.clone()), keys([3]));
    // The keyboard still scrolls to the active row.
    key(&mut test, KeyboardKey::ArrowDown);
    assert_eq!(offset(&mut test), 1.5 * ROW);
}

#[test]
fn moving_through_wide_rows_keeps_the_columns_in_place() {
    let mut data = Data::new(100);
    data.columns[2] = TableColumn::new("note", "Note").width(600.);
    let mut test = open([300, 300], data);
    focus_rows(&mut test);
    let left = |test: &mut Test| nodes(test, SemanticRole::ColumnHeader)[0].3;
    // Without Tab stops for the scrollbars, the arrows scroll sideways.
    key(&mut test, KeyboardKey::ArrowRight);
    key(&mut test, KeyboardKey::ArrowRight);
    assert_eq!(left(&mut test), -80.);
    for step in [KeyboardKey::ArrowDown, KeyboardKey::End, KeyboardKey::Home] {
        key(&mut test, step);
        assert_eq!(left(&mut test), -80.);
    }
    key(&mut test, KeyboardKey::ArrowLeft);
    assert_eq!(left(&mut test), -40.);
}

#[test]
fn semantics_describe_the_whole_table() {
    let mut test = open([400, 300], Data::new(100_000));
    focus_rows(&mut test);
    key(&mut test, KeyboardKey::End);
    let table = test.semantics("table").unwrap().unwrap();
    assert_eq!(table.role, SemanticRole::Table);
    assert_eq!(
        (table.row_count, table.column_count),
        (Some(100_000), Some(3))
    );
    assert!(table.multiselectable && table.focusable);
    let active = table.active_descendant.unwrap();
    let row = test.ui().semantic_node(active).unwrap();
    assert_eq!(
        (row.role, row.row_index),
        (SemanticRole::TableRow, Some(99_999))
    );
    assert_eq!(
        (row.label, row.selected),
        (Some("row 99999, 3"), Some(true))
    );
    let headers = nodes(&mut test, SemanticRole::ColumnHeader);
    let names: Vec<_> = headers.iter().map(|h| (h.1, h.2.as_deref())).collect();
    assert_eq!(
        names,
        [
            (Some(0), Some("Id")),
            (Some(1), Some("Value")),
            (Some(2), Some("Note"))
        ]
    );
    let cells = nodes(&mut test, SemanticRole::TableCell);
    assert_eq!(cells.len() % 3, 0);
    let last = cells.last().unwrap();
    assert_eq!((last.0, last.1), (Some(99_999), Some(2)));
    // The scrollbars are operable by the pointer and assistive technology only.
    assert_eq!(nodes(&mut test, SemanticRole::Scrollbar).len(), 1);

    let rows = nodes(&mut test, SemanticRole::TableRow);
    assert_eq!(rows[0].0, None, "the header has no data row index");
}

#[cfg(feature = "accessibility")]
#[test]
fn accesskit_gets_the_counts_and_the_order() {
    let mut test = open([400, 300], Data::new(1000));
    test.click("value").unwrap();
    test.settle().unwrap();
    let mut tree = AccessKitTree::new();
    let update = tree.update(test.ui(), "Table", 1.).unwrap().unwrap();
    let node = |role| {
        update
            .nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == role)
    };
    let table = node(accesskit::Role::Table).unwrap();
    assert_eq!(
        (table.row_count(), table.column_count()),
        (Some(1000), Some(3))
    );
    let sorted: Vec<_> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::ColumnHeader)
        .map(|(_, n)| n.sort_direction())
        .collect();
    assert_eq!(
        sorted,
        [None, Some(accesskit::SortDirection::Ascending), None]
    );
}

#[test]
fn the_far_end_of_a_long_table_is_exact() {
    let mut test = open([400, 300], Data::new(100_000));
    focus_rows(&mut test);
    key(&mut test, KeyboardKey::End);
    let table = bounds(&mut test, "table");
    let last = bounds(&mut test, "id 99999");
    let previous = bounds(&mut test, "id 99998");
    assert_eq!(last.y - previous.y, ROW);
    assert_eq!(last.y + last.height / 2., table.y + table.height - ROW / 2.);
    // Fewer rows while scrolled to the end leave no gap.
    update(&mut test, |s| {
        s.order = (0..20).collect();
        s.values.truncate(20);
    });
    let last = bounds(&mut test, "id 19");
    assert_eq!(last.y + last.height / 2., table.y + table.height - ROW / 2.);
    // The active row is gone, so the keyboard starts over.
    key(&mut test, KeyboardKey::ArrowDown);
    assert_eq!(selected(&mut test), keys([1]));
    update(&mut test, |s| s.order = Rc::new([]));
    assert_eq!(bounds(&mut test, "table").height, ROW);
    assert!(!key(&mut test, KeyboardKey::ArrowDown));
    assert_eq!(nodes(&mut test, SemanticRole::TableCell), []);
}

#[test]
fn degenerate_shapes_prepare() {
    let shapes: [fn(&mut Data); 5] = [
        |s| s.order = Rc::new([]),
        |s| s.columns.clear(),
        |s| s.columns.truncate(1),
        |s| s.height = Some(0.),
        |s| s.columns[0] = TableColumn::new("id", "Id").width(0.).min_width(0.),
    ];
    for style in [ScrollbarStyle::Classic, ScrollbarStyle::Overlay] {
        for shape in shapes {
            for width in [400, 30, 5] {
                let mut data = Data::new(100);
                data.style = style;
                shape(&mut data);
                let mut test = open([width, 300], data);
                focus_rows(&mut test);
                key(&mut test, KeyboardKey::End);
                let headers = nodes(&mut test, SemanticRole::ColumnHeader);
                assert_eq!(headers.len(), test.read(|s| s.columns.len()));
            }
        }
    }
}

#[test]
fn an_update_describes_the_visible_rows_only() {
    let mut test = open([400, 300], Data::new(100_000));
    focus_rows(&mut test);
    let before = test.read(|s| s.evaluated.get());
    update(&mut test, |s| s.values[3] = 42);
    let mounted = nodes(&mut test, SemanticRole::TableRow).len() - 1;
    assert_eq!(test.read(|s| s.evaluated.get()) - before, mounted);
    assert_eq!(mounted, 9 + 2);
}
