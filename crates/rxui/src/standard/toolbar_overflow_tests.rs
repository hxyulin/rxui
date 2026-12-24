use crate::*;

/// 8 units per character. Text buttons are easy to size: `width(60.)`.
struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.chars().count() as f32 * 8., 16.])
    }
}
struct Tools {
    wrap: bool,
    vertical: bool,
    overflow: bool,
    last: &'static str,
    log: Vec<&'static str>,
}
impl View for Tools {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let log = |name: &'static str| {
            cx.listener(move |s: &mut Self, _: &ClickEvent, _| s.log.push(name))
        };
        let mut tools = toolbar()
            .key("tools")
            .accessibility_label("Tools")
            .child(button("New").key("new").width(60.).on_click(log("new")))
            .child(separator())
            .child(tooltip(
                cx,
                icon_button(Icon::SEARCH)
                    .key("find")
                    .accessibility_label("Find")
                    .on_click(log("find")),
                "Find in files",
            ))
            .child(row().key("space").flex_grow(1.))
            .child(
                segmented()
                    .key("mode")
                    .width(80.)
                    .selected("a")
                    .accessibility_label("Mode")
                    .option(choice("a", "A"))
                    .option(choice("b", "B")),
            )
            .child(
                toggle_button(self.wrap, Icon::TEXT_WRAP)
                    .key("wrap")
                    .accessibility_label("Wrap")
                    .on_change(cx.listener(|s, e: &ToggleEvent, _| s.wrap = e.checked)),
            )
            .child(separator())
            .child(
                button("Delete")
                    .key("delete")
                    .width(60.)
                    .leading_icon(Icon::TRASH)
                    .disabled(true),
            )
            .child(button(self.last).key("last").on_click(log("last")));
        if self.vertical {
            tools = tools.vertical();
        }
        column()
            .fill_width()
            .fill_height()
            .child(button("Before").key("before"))
            .child(
                column()
                    .fill_width()
                    .flex_grow(1.)
                    .flex_basis(0.)
                    .min_height(0.)
                    .child(if self.overflow {
                        tools.overflow_menu(cx)
                    } else {
                        tools.into_element()
                    }),
            )
            .child(button("After").key("after"))
    }
}
fn test(size: [u32; 2]) -> TestUi<Tools, Measure> {
    let root = Tools {
        wrap: true,
        vertical: false,
        overflow: true,
        last: "Run",
        log: Vec::new(),
    };
    let mut test = TestUi::with_measure(size, root, Measure).unwrap();
    test.settle().unwrap();
    test
}
/// Names of the buttons in the toolbar that are shown, without the modes.
fn shown(test: &mut TestUi<Tools, Measure>) -> Vec<String> {
    test.settle().unwrap();
    let ui = test.ui();
    ui.semantics()
        .filter(|n| n.role == SemanticRole::Button)
        .filter_map(|n| n.label.map(String::from))
        .filter(|l| l != "Before" && l != "After")
        .collect()
}
/// Label, checked and disabled state of the open menu's items.
fn items(test: &mut TestUi<Tools, Measure>) -> Vec<(String, Option<Checked>, bool)> {
    test.settle().unwrap();
    let ui = test.ui();
    ui.semantics()
        .filter(|n| {
            matches!(
                n.role,
                SemanticRole::MenuItem | SemanticRole::MenuItemCheckBox
            )
        })
        .map(|n| (n.label.unwrap().into(), n.checked, n.disabled))
        .collect()
}
fn press(test: &mut TestUi<Tools, Measure>, key: KeyboardKey) {
    test.settle().unwrap();
    test.key(KeyEvent {
        physical_key: Default::default(),
        key,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    })
    .unwrap();
    test.settle().unwrap();
}
fn focused(test: &mut TestUi<Tools, Measure>) -> Option<String> {
    test.settle().unwrap();
    let ui = test.ui();
    let id = ui.focused_element()?;
    ui.semantics()
        .find(|n| n.id == id)
        .and_then(|n| n.label.map(String::from))
}
fn state<R>(test: &mut TestUi<Tools, Measure>, f: impl FnOnce(&mut Tools) -> R) -> R {
    let root = test.entity().clone();
    test.runtime().update(|cx| root.update(cx, |s, _| f(s)))
}

#[test]
fn one_width_has_one_result_and_no_button_when_every_item_fits() {
    let widths: Vec<u32> = (60..=520).rev().step_by(7).collect();
    let mut test_down = test([520, 200]);
    assert_eq!(
        shown(&mut test_down),
        ["New", "Find", "Wrap", "Delete", "Run"]
    );
    let mut results = Vec::new();
    for width in widths.clone() {
        test_down.resize([width, 200]);
        let names = shown(&mut test_down);
        // A new toolbar at this width, without history, shows the same.
        assert_eq!(names, shown(&mut test([width, 200])), "{width}");
        // Nothing moves on a second frame.
        let passes = test_down.ui().stats().layout_passes;
        test_down.settle().unwrap();
        assert_eq!(test_down.ui().stats().layout_passes, passes);
        // Everything shown is inside, once what stays fits.
        if width >= 160 {
            let ui = test_down.ui();
            for n in ui.semantics().filter(|n| n.role == SemanticRole::Button) {
                let b = ui.element(n.id).unwrap().bounds;
                assert!(
                    b.x + b.width <= width as f32 + 0.01,
                    "{width} {:?}",
                    n.label
                );
            }
        }
        results.push(names);
    }
    assert!(results.last().unwrap() == &["More"]);
    for (width, expected) in widths.into_iter().zip(results).rev() {
        test_down.resize([width, 200]);
        assert_eq!(shown(&mut test_down), expected, "growing to {width}");
    }
}
#[test]
fn the_menu_has_the_items_that_do_not_fit_with_their_state() {
    let mut t = test([230, 300]);
    assert_eq!(shown(&mut t), ["New", "Find", "More"]);
    t.click("more").unwrap();
    assert_eq!(
        items(&mut t),
        [
            ("Wrap".into(), Some(Checked::True), false),
            ("Delete".into(), None, true),
            ("Run".into(), None, false),
        ]
    );
    // The separator before Delete came along.
    let separators = |t: &mut TestUi<Tools, Measure>| {
        t.settle().unwrap();
        let roles = t.ui().semantics().map(|n| n.role);
        roles.filter(|r| *r == SemanticRole::Separator).count()
    };
    assert_eq!(separators(&mut t), 2);
    // Keyboard: the toggle runs its own listener.
    press(&mut t, KeyboardKey::ArrowDown);
    press(&mut t, KeyboardKey::Enter);
    assert!(!state(&mut t, |s| s.wrap));
    assert_eq!(items(&mut t), []);
    assert_eq!(focused(&mut t).as_deref(), Some("More"));
    // An open menu follows the state of the items and the size of the toolbar.
    press(&mut t, KeyboardKey::Enter);
    assert_eq!(items(&mut t)[0].1, Some(Checked::False));
    t.resize([100, 300]);
    let names: Vec<_> = items(&mut t).into_iter().map(|i| i.0).collect();
    assert_eq!(names, ["New", "Find", "Wrap", "Delete", "Run"]);
    press(&mut t, KeyboardKey::End);
    press(&mut t, KeyboardKey::Enter);
    assert_eq!(state(&mut t, |s| std::mem::take(&mut s.log)), ["last"]);
    // Escape closes it without running anything.
    press(&mut t, KeyboardKey::Enter);
    press(&mut t, KeyboardKey::Escape);
    assert_eq!(items(&mut t), []);
    assert!(state(&mut t, |s| s.log.is_empty()));
    assert_eq!(focused(&mut t).as_deref(), Some("More"));
}
#[test]
fn the_menu_button_is_part_of_the_one_tab_stop() {
    let mut t = test([230, 300]);
    let tab = |t: &mut TestUi<Tools, Measure>| {
        t.parts().1.focus_next(false);
        focused(t).unwrap()
    };
    assert_eq!(tab(&mut t), "Before");
    assert_eq!(tab(&mut t), "New");
    press(&mut t, KeyboardKey::End);
    assert_eq!(focused(&mut t).as_deref(), Some("More"));
    press(&mut t, KeyboardKey::ArrowRight);
    assert_eq!(focused(&mut t).as_deref(), Some("New"));
    press(&mut t, KeyboardKey::ArrowLeft);
    assert_eq!(tab(&mut t), "After");
    // Assistive technology opens it, and sees no hidden item.
    let more = |t: &mut TestUi<Tools, Measure>| {
        let ui = t.ui();
        let node = ui.semantics().find(|n| n.label == Some("More")).unwrap();
        (node.id, node.expanded)
    };
    let (id, expanded) = more(&mut t);
    assert_eq!(expanded, Some(false));
    t.semantic_action(SemanticAction::Activate(id)).unwrap();
    assert_eq!(items(&mut t).len(), 3);
    assert_eq!(more(&mut t).1, Some(true));
}
#[test]
fn focus_stays_in_the_toolbar_when_items_move() {
    let mut t = test([520, 300]);
    t.parts().1.focus_next(false);
    t.parts().1.focus_next(false);
    press(&mut t, KeyboardKey::End);
    assert_eq!(focused(&mut t).as_deref(), Some("Run"));
    t.resize([230, 300]);
    assert_eq!(focused(&mut t).as_deref(), Some("More"));
    t.resize([520, 300]);
    assert_eq!(focused(&mut t).as_deref(), Some("Run"));
    // With the menu open.
    t.resize([230, 300]);
    press(&mut t, KeyboardKey::Enter);
    assert_eq!(items(&mut t).len(), 3);
    t.resize([520, 300]);
    assert_eq!(items(&mut t), []);
    assert_eq!(focused(&mut t).as_deref(), Some("Run"));
}
#[test]
fn changed_items_and_turning_overflow_off_lay_out_again() {
    let mut t = test([360, 300]);
    assert_eq!(shown(&mut t), ["New", "Find", "Wrap", "Delete", "Run"]);
    state(&mut t, |s| s.last = "Run all the tests of the workspace");
    assert_eq!(shown(&mut t), ["New", "Find", "Wrap", "Delete", "More"]);
    // Hidden now, so its new size is not in the row.
    state(&mut t, |s| s.last = "Run");
    assert_eq!(shown(&mut t), ["New", "Find", "Wrap", "Delete", "Run"]);
    t.resize([230, 300]);
    assert_eq!(shown(&mut t), ["New", "Find", "More"]);
    state(&mut t, |s| s.overflow = false);
    assert_eq!(shown(&mut t), ["New", "Find", "Wrap", "Delete", "Run"]);
}
#[test]
fn a_vertical_toolbar_overflows_too() {
    let mut t = test([300, 600]);
    state(&mut t, |s| s.vertical = true);
    assert_eq!(shown(&mut t), ["New", "Find", "Wrap", "Delete", "Run"]);
    t.resize([300, 230]);
    let names = shown(&mut t);
    assert_eq!(names.last().map(String::as_str), Some("More"), "{names:?}");
    let [more, after] = ["more", "after"].map(|k| t.element(k).unwrap().unwrap().bounds);
    assert!(more.y + more.height <= after.y);
}

/// A dock with a toolbar in each pane, in boxes that take the size of their content.
struct Shrinking(ScrollbarStyle);
impl View for Shrinking {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut tree = DockTree::from_panels(["a"]).unwrap();
        let group = tree.group_for(&"a".into()).unwrap();
        let half = SplitPosition::Fraction(0.5);
        tree.split(group, DockSide::Right, "b", half).unwrap();
        let tools = |name: &str| {
            let items = (0..6).map(|i| button(format!("Item {i}")));
            let tools = toolbar().key(name).children(items).overflow_menu(cx);
            row()
                .child(
                    column().child(
                        row()
                            .layout(|s| s.flex_wrap = taffy::style::FlexWrap::Wrap)
                            .child(tools),
                    ),
                )
                .child(label("Beside"))
        };
        let (a, b) = (tools("a"), tools("b"));
        let mut content = [Some(a), Some(b)].into_iter();
        dock(&tree, |_| {
            dock_panel("Panel", content.next().unwrap().unwrap())
        })
        .scrollbar_style(self.0)
    }
}
#[test]
fn toolbars_that_size_their_own_parent_still_finish_layout() {
    for style in [ScrollbarStyle::Classic, ScrollbarStyle::Overlay] {
        let mut test = TestUi::with_measure([600, 200], Shrinking(style), Measure).unwrap();
        for size in (90..600).step_by(3) {
            test.resize([size, 90 + size % 40]);
            test.settle().unwrap();
        }
    }
}
