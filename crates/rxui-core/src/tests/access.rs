//! Assistive technology reads the tree as the adapters of the platforms do. The tree that comes
//! from updates has to be the one that a new start gives.
use super::{Test, controls, dashboard, lists::signal, logged};
use crate::{
    Checked, ElementRef, Entity, Find, Key, ListValue, Live, Movable, Role, Selection, Sources,
    TestUi, Ui, Value, View, Window, WindowId, Windows,
    scene::{Color, VideoId},
    tree::Kind,
};
use accesskit::{
    Action, ActionData, ActionRequest, NodeId, Point, Role as Native, TextPosition, TextSelection,
    Toggled, TreeId, TreeUpdate,
};
use accesskit_consumer::{FilterResult, NodeRef, Tree, TreeChangeHandler, common_filter};
use std::fmt::Write;

/// The names of what an update announced.
#[derive(Default)]
struct Announced(Vec<String>);
impl TreeChangeHandler for Announced {
    fn node_added(&mut self, _: &NodeRef) {}
    fn node_updated(&mut self, old: &NodeRef, new: &NodeRef) {
        // The adapters announce the name.
        let name = |node: &NodeRef| match node.label_comes_from_value() {
            true => node.value(),
            false => node.label(),
        };
        if new.live() != accesskit::Live::Off && name(old) != name(new) {
            self.0.extend(name(new));
        }
    }
    fn focus_moved(&mut self, _: Option<&NodeRef>, _: Option<&NodeRef>) {}
    fn node_removed(&mut self, _: &NodeRef) {}
}
/// Has what an adapter has.
pub(crate) struct Reader {
    pub tree: Tree,
    /// The nodes of the last update.
    pub last: Vec<NodeId>,
    announced: Vec<String>,
}
impl Reader {
    pub fn new(window: &mut Window) -> Self {
        Self {
            tree: Tree::new(window.start_accessibility("test"), true),
            last: Vec::new(),
            announced: Vec::new(),
        }
    }
    pub fn update(&mut self, update: Option<TreeUpdate>) {
        self.last.clear();
        if let Some(update) = update {
            self.last.extend(update.nodes.iter().map(|n| n.0));
            let mut announced = Announced::default();
            self.tree.update_and_process_changes(update, &mut announced);
            self.announced = announced.0;
        }
    }
    fn all(&self) -> Vec<NodeRef<'_>> {
        fn collect<'a>(node: NodeRef<'a>, all: &mut Vec<NodeRef<'a>>) {
            all.push(node);
            for child in node.filtered_children(common_filter) {
                collect(child, all);
            }
        }
        let mut all = Vec::new();
        collect(self.tree.state().root(), &mut all);
        all
    }
    /// The first node with a name that a screen reader can reach.
    fn named(&self, name: &str) -> NodeRef<'_> {
        let name_of = |node: &NodeRef| match node.label_comes_from_value() {
            true => node.value(),
            false => node.label(),
        };
        let mut all = self.all().into_iter();
        let found = all.find(|n| name_of(n).as_deref() == Some(name));
        found.unwrap_or_else(|| panic!("nothing has the name {name:?}:\n{}", self.outline()))
    }
    fn role(&self, role: Native) -> NodeRef<'_> {
        let found = self.all().into_iter().find(|n| n.role() == role);
        found.unwrap_or_else(|| panic!("there is no {role:?}:\n{}", self.outline()))
    }
    /// Each node with its role and name.
    fn outline(&self) -> String {
        let mut out = String::new();
        for node in self.all() {
            match node.role() {
                // On macOS, see `describe.rs`.
                Native::DocSubtitle => out.push_str("Heading"),
                role => write!(out, "{role:?}").unwrap(),
            }
            let name = node.label().or_else(|| node.value());
            if let Some(name) = name {
                write!(out, " {name:?}").unwrap();
            }
            out.push('\n');
        }
        out
    }
    /// The focused node, or the active one inside of it.
    fn focus(&self) -> NodeRef<'_> {
        self.tree.state().focus().expect("the window has the focus")
    }
}
pub(crate) fn id(node: NodeRef<'_>) -> NodeId {
    node.locate().0
}
impl<V: View> Test<V> {
    pub(crate) fn reader(&self) -> &Reader {
        self.reader.as_ref().expect("accessibility is on")
    }
    pub(crate) fn start(&mut self) {
        self.reader = Some(Reader::new(&mut self.window));
    }
    fn act(&mut self, node: NodeId, action: Action, data: Option<ActionData>) -> bool {
        let done = self.window.accessibility_action(&ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: node,
            data,
        });
        self.frame();
        done
    }
    fn press(&mut self, name: &str) {
        let node = id(self.reader().named(name));
        assert!(
            self.act(node, Action::Click, None),
            "{name:?} can be pressed"
        );
    }
    /// Compares the tree from all updates with a new one.
    pub(crate) fn compare_access(&mut self, what: &str) {
        let reader = self.reader.as_ref().expect("accessibility is on");
        reader.compare(&mut self.window, what);
    }
}
impl Reader {
    /// Compares the tree from all updates of a window with a new one.
    pub(crate) fn compare(&self, window: &mut Window, what: &str) {
        let tree = window.access.take().expect("accessibility is on");
        let queue = window.tree.access.queue.take();
        // The functions of other windows go on with theirs.
        let read = window.tree.access.signatures.clone();
        let (kept, resized) = (window.kept_row, window.tree.resized.clone());
        let first = window.start_accessibility("test");
        let new = window.access.take().expect("it was just made");
        (window.kept_row, window.tree.resized) = (kept, resized);
        window.tree.access.queue = queue;
        assert_eq!(
            read, window.tree.access.signatures,
            "{what}: nothing new is read"
        );
        let (old, new) = (tree.all(), new.all());
        window.access = Some(tree);
        for (id, node) in &new {
            assert_eq!(old.get(id), Some(node), "{what}: {id:?}");
        }
        assert_eq!(old.len(), new.len(), "{what}: nothing is left over");
        assert_eq!(new.len(), first.nodes.len(), "{what}");
        let focus = id(self.tree.state().focus_in_tree());
        assert_eq!(focus, first.focus, "{what}: focus");
        // The bounds and all relations of each node have to be usable.
        let mut nodes = vec![self.tree.state().root()];
        while let Some(node) = nodes.pop() {
            nodes.extend(node.children());
            let _ = (node.bounding_box(), node.label(), node.value());
            let _ = (node.controls().count(), node.active_descendant());
            let is_clipped = |n: &NodeRef| {
                let area = n.filtered_parent(&|n: &NodeRef| match n.role() {
                    Native::GenericContainer => FilterResult::ExcludeNode,
                    _ => FilterResult::Include,
                });
                area.is_some_and(|area| area.clips_children())
            };
            let is_kept = || {
                let (_, birth, e) = crate::access::tree::parts(id(node));
                window.tree.is_live(e, birth) && window.is_kept(e)
            };
            let is_silent = matches!(node.role(), Native::GenericContainer | Native::TextRun);
            if is_clipped(&node) && !is_silent && !node.is_hidden() && !is_kept() {
                let can = node.data().supports_action(Action::ScrollIntoView);
                let area = node.parent().unwrap();
                if common_filter(&area) != FilterResult::ExcludeSubtree {
                    let is_shown = common_filter(&node) == FilterResult::Include;
                    assert_eq!(
                        can,
                        is_shown,
                        "{what}: {:?}\n{:?}",
                        node.data(),
                        node.bounding_box()
                    );
                }
            }
        }
    }
}

struct Labels(Vec<Value<String>>);
impl View for Labels {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            for row in self.0.chunks(20) {
                ui.row().show(|ui| {
                    for label in row {
                        ui.label(label).width(50.);
                    }
                });
            }
        });
    }
}
#[test]
fn one_changed_label_sends_one_node() {
    let labels: Vec<_> = (0..400).map(|i| Value::new(format!("{i}"))).collect();
    let mut t = Test::new(Labels(labels.clone()));
    // Nothing is noted before somebody asks.
    assert!(t.window.tree.access.queue.is_none());
    assert!(t.window.accessibility_update().is_none());
    t.start();
    assert_eq!(t.reader().outline().matches("Label").count(), 400);
    labels[7].set("new".into());
    t.frame();
    assert_eq!(t.reader().last.len(), 1);
    assert_eq!(id(t.reader().named("new")), t.reader().last[0]);
    t.frame();
    assert_eq!(t.reader().last.len(), 0);
    t.compare_access("one label");
    t.window.stop_accessibility();
    t.reader = None;
    labels[7].set("later".into());
    t.frame();
    assert!(t.window.tree.access.queue.is_none());
    t.start();
    t.reader().named("later");
}

fn follow(node: NodeRef<'_>, back: bool) -> Option<NodeId> {
    let next = match back {
        true => node.preceding_filtered_siblings(common_filter).next(),
        false => node.following_filtered_siblings(common_filter).next(),
    };
    next.map(id)
}
#[test]
fn a_walk_reaches_all_rows_of_a_long_list_and_comes_back() {
    let list = controls::Filtered::new(10_000);
    walk(list, 10_000, |at| format!("channel {at:05}"));
}
#[test]
fn a_walk_reaches_rows_that_are_not_in_memory() {
    for height in [crate::RowHeight::from(20.), crate::RowHeight::measured(35.)] {
        let squares = crate::LazyList::new(Squares);
        let list = Computed(squares, std::cell::Cell::new(Some(height)));
        walk(list, 3000, |at| format!("{}", at * at));
    }
}
struct Squares;
impl crate::RowSource for Squares {
    type Item = usize;
    fn len(&self) -> usize {
        3000
    }
    fn key(&self, at: usize) -> u64 {
        at as u64
    }
    fn row(&self, at: usize) -> usize {
        at * at
    }
}
struct Computed(
    crate::LazyList<Squares>,
    std::cell::Cell<Option<crate::RowHeight<usize>>>,
);
impl View for Computed {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let height = self.1.take().expect("it is built once");
        ui.list(&self.0, height, |ui| {
            ui.row().height(20.).show(|ui| {
                ui.text(|_, n, out| write!(out, "{}", **n));
            });
        })
        .selection(&Selection::new())
        .height(100.);
    }
}
/// Goes to each row and back, like a screen reader.
fn walk<V: View>(view: V, rows: usize, name: impl Fn(usize) -> String) {
    let mut t = Test::new(view);
    t.start();
    let list = t.reader().role(Native::ListBox);
    let first = list.filtered_children(common_filter).next();
    let mut row = id(first.expect("the list has rows"));
    let element = t.kind(Kind::List);
    let mut most = 0;
    for back in [false, true] {
        for step in 0..rows {
            let at = if back { rows - 1 - step } else { step };
            assert!(t.act(row, Action::ScrollIntoView, None));
            let reader = t.reader();
            let node = reader.tree.state().node_by_tree_local_id(row, TreeId::ROOT);
            let node = node.expect("the row stays while it is used");
            assert_eq!(node.label(), Some(name(at)));
            assert_eq!(node.position_in_set(), Some(at));
            assert_eq!(node.size_of_set_from_container(&common_filter), Some(rows));
            assert_eq!(common_filter(&node), FilterResult::Include);
            let bounds = node.bounding_box().expect("a row has a place");
            let list = node.filtered_parent(&common_filter).unwrap();
            let area = list.bounding_box().unwrap();
            assert!(
                area.y0 <= bounds.y0 && bounds.y1 <= area.y1,
                "{at} is visible"
            );
            most = most.max(t.window.tree.each(element).unwrap().order.len());
            match follow(node, back) {
                Some(next) => row = next,
                None => assert_eq!(step, rows - 1, "back: {back}"),
            }
        }
    }
    assert!(most < 60, "{most} rows existed");
    t.compare_access("after the walk");
}
#[test]
fn a_row_in_use_survives_scrolling() {
    let mut t = Test::new(controls::Filtered::new(1000));
    t.start();
    let row = id(t.reader().named("channel 00003"));
    let list = id(t.reader().role(Native::ListBox));
    assert!(t.act(row, Action::ScrollIntoView, None));
    let to = ActionData::SetScrollOffset(Point::new(0., 10_000.));
    assert!(t.act(list, Action::SetScrollOffset, Some(to)));
    t.compare_access("scrolled");
    let children = t.window.tree.each(t.kind(Kind::List)).unwrap().places();
    assert_eq!(children.take(2).collect::<Vec<_>>()[0], 3);
    // A click still reaches the row, and the list is where it was.
    assert!(t.act(row, Action::Click, None));
    let selected = t.view.peek(|v| v.selection.get()).unwrap();
    let place = t.view.peek(|v| v.rows.position(selected));
    assert_eq!(place, Some(3));
    let state = t.reader().tree.state();
    let node = state.node_by_tree_local_id(row, TreeId::ROOT).unwrap();
    assert_eq!(node.is_selected(), Some(true));
    // Another row in use lets go of it.
    let other = id(t.reader().named("channel 00505"));
    assert!(t.act(other, Action::ScrollIntoView, None));
    let more = ActionData::SetScrollOffset(Point::new(0., 15_000.));
    t.act(list, Action::SetScrollOffset, Some(more));
    assert!(!t.act(row, Action::Click, None), "the row is gone");
    t.compare_access("another row");
    // The row in use can also leave the list.
    t.view.peek(|v| v.filter.set("0".into()));
    t.frame();
    t.compare_access("filtered");
    t.view.peek(|v| v.filter.set("99".into()));
    t.frame();
    t.compare_access("the row in use is filtered out");
}

struct Form {
    name: Value<String>,
    on: Value<bool>,
    speed: Value<f32>,
    open: Value<bool>,
    dialog: Value<bool>,
    message: Value<String>,
    title: ElementRef,
}
impl Form {
    fn new() -> Self {
        Self {
            name: Value::new("Añ👩‍👩‍👧b".into()),
            on: Value::new(false),
            speed: Value::new(5.),
            open: Value::new(false),
            dialog: Value::new(false),
            message: Value::new("ready".into()),
            title: ElementRef::new(),
        }
    }
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .accessibility_role(Role::Form)
            .accessibility_labelled_by(&self.title)
            .show(|ui| {
                ui.label("Settings")
                    .reference(&self.title)
                    .accessibility_role(Role::Heading);
                ui.row().show(|ui| {
                    ui.label("Name");
                    ui.text_input(&self.name).width(200.).placeholder("none");
                });
                ui.row()
                    .focusable(true)
                    .accessibility_role(Role::Switch)
                    .accessibility_checked(&self.on)
                    .on_click(|this, _| this.on.toggle())
                    .show(|ui| {
                        ui.block().width(8.).height(8.).background(Color::theme(0));
                        ui.label("Logging");
                    });
                ui.block()
                    .width(100.)
                    .height(10.)
                    .focusable(true)
                    .accessibility_role(Role::Slider)
                    .accessibility_label("Speed")
                    .accessibility_number(&self.speed, [0., 10.], 2.)
                    .on_accessibility_change(|this, new, _| this.speed.set(new));
                ui.button("Menu").on_click(|this, _| this.open.toggle());
                ui.popup(&self.open, |_, ui| {
                    ui.button("Close all");
                });
                ui.button("Delete…")
                    .on_click(|this, _| this.dialog.set(true));
                ui.popup(&self.dialog, |_, ui| {
                    ui.column()
                        .accessibility_role(Role::Dialog)
                        .accessibility_label("Delete everything?")
                        .accessibility_modal(true)
                        .show(|ui| {
                            ui.button("Yes").on_click(|this, _| {
                                this.dialog.set(false);
                                this.message.set("deleted".into());
                            });
                        });
                });
                ui.label(&self.message)
                    .accessibility_role(Role::Status)
                    .accessibility_live(Live::Polite);
            });
    }
}
#[test]
fn a_form_has_names_states_and_actions() {
    let mut t = Test::new(Form::new());
    t.start();
    assert_eq!(
        t.reader().outline(),
        "Window \"test\"\nForm \"Settings\"\nHeading \"Settings\"\nLabel \"Name\"\n\
         TextInput \"Name\"\nSwitch \"Logging\"\nLabel \"Logging\"\nSlider \"Speed\"\n\
         Button \"Menu\"\nButton \"Delete…\"\nStatus \"ready\"\n"
    );
    let switch = t.reader().role(Native::Switch);
    assert_eq!(switch.toggled(), Some(Toggled::False));
    t.press("Logging");
    let switch = t.reader().role(Native::Switch);
    assert_eq!(switch.toggled(), Some(Toggled::True));
    // The state does not send the label inside again.
    assert_eq!(t.reader().last.len(), 1);

    let slider = id(t.reader().role(Native::Slider));
    assert!(t.act(slider, Action::Increment, None));
    assert_eq!(t.reader().role(Native::Slider).numeric_value(), Some(7.));
    let far = Some(ActionData::NumericValue(99.));
    assert!(t.act(slider, Action::SetValue, far));
    assert_eq!(t.view.peek(|v| v.speed.get()), 10.);
    t.compare_access("switch and slider");

    assert!(t.act(slider, Action::Focus, None));
    assert_eq!(id(t.reader().focus()), slider);
    let menu = t.reader().named("Menu");
    assert_eq!(menu.data().is_expanded(), Some(false));
    let menu = id(menu);
    assert!(!t.act(menu, Action::Collapse, None));
    assert!(t.act(menu, Action::Expand, None));
    assert_eq!(t.reader().named("Menu").data().is_expanded(), Some(true));
    let inside = t.reader().named("Close all");
    let popup = inside.filtered_parent(&common_filter).unwrap();
    assert_eq!(popup.label().as_deref(), Some("Menu"));
    let controlled = t.reader().named("Menu").controls().next().unwrap();
    assert_eq!(id(controlled), id(popup));
    t.compare_access("a menu");
    assert!(t.act(menu, Action::Collapse, None));
    assert!(!t.reader().outline().contains("Close all"));

    t.press("Delete…");
    assert_eq!(
        t.reader().outline(),
        "Window \"test\"\nGroup \"Delete…\"\nDialog \"Delete everything?\"\nButton \"Yes\"\n"
    );
    t.compare_access("a dialog");
    t.press("Yes");
    assert_eq!(t.reader().announced, ["deleted"]);
    assert!(t.reader().outline().contains("Heading"));
    t.compare_access("the dialog closed");
}
#[test]
fn a_text_input_gives_characters_and_takes_a_selection() {
    let mut t = Test::new(Form::new());
    t.start();
    let input = id(t.reader().role(Native::TextInput));
    assert!(t.act(input, Action::Focus, None));
    assert_eq!(id(t.reader().focus()), input);
    let node = t.reader().role(Native::TextInput);
    assert_eq!(node.value().as_deref(), Some("Añ👩‍👩‍👧b"));
    assert!(node.supports_text_ranges());
    let run = node.data().children()[0];
    let state = t.reader().tree.state();
    let text = state.node_by_tree_local_id(run, TreeId::ROOT).unwrap();
    assert_eq!(text.data().character_lengths(), [1, 2, 18, 1]);
    let select = |node, [a, b]: [usize; 2]| {
        let [anchor, focus] = [a, b].map(|character_index| TextPosition {
            node,
            character_index,
        });
        Some(ActionData::SetTextSelection(TextSelection {
            anchor,
            focus,
        }))
    };
    assert!(t.act(input, Action::SetTextSelection, select(run, [1, 3])));
    assert_eq!(t.window.selection(), Some((1, 21)));
    // The caret moved, so the text itself stays.
    assert_eq!(t.reader().last, [input]);
    t.window.text_committed("x");
    t.frame();
    assert_eq!(t.view.peek(|v| v.name.get()), "Axb");
    let node = t.reader().role(Native::TextInput);
    assert_eq!(node.value().as_deref(), Some("Axb"));
    t.compare_access("typed");
    // This selection is for the text before.
    assert!(!t.act(input, Action::SetTextSelection, select(run, [0, 1])));
    let text = Some(ActionData::Value("all\nnew".into()));
    assert!(t.act(input, Action::SetValue, text));
    assert_eq!(t.view.peek(|v| v.name.get()), "all new");
    let run = t.reader().role(Native::TextInput).data().children()[0];
    assert!(!t.act(input, Action::SetTextSelection, select(run, [0, 99])));
    // A blinking caret is not news.
    for ms in [600, 1200, 1800] {
        t.window.set_time(std::time::Duration::from_millis(ms));
        t.frame();
        assert_eq!(t.reader().last.len(), 0);
    }
    t.window.composition_changed("ñ", 2);
    t.frame();
    let node = t.reader().role(Native::TextInput);
    assert_eq!(node.value().as_deref(), Some("all newñ"));
    t.compare_access("composing");
}

struct Search(ListValue<String>, Value<String>);
impl View for Search {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("City");
        let choose = ui.listener(|this, city: String, _| this.1.set(city));
        controls::combobox(ui, "city", &self.0, &self.1, choose);
    }
}
#[test]
fn a_text_area_has_a_run_for_each_paragraph() {
    struct Fields(Value<String>, Value<String>);
    impl View for Fields {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text_area(&self.0).width(200.);
            ui.text_input(&self.1).password();
        }
    }
    let text = Value::new("one\n\ntwo ü\n".to_owned());
    let secret = Value::new("ab🚀".to_owned());
    let mut t = Test::new(Fields(text.clone(), secret));
    t.start();
    let area = id(t.reader().role(Native::MultilineTextInput));
    let runs = |t: &mut Test<Fields>, role| {
        let runs = t.reader().role(role).data().children().to_vec();
        let state = t.reader().tree.state();
        let all = runs.iter().map(|&run| {
            let run = state.node_by_tree_local_id(run, TreeId::ROOT).unwrap();
            run.data().value().unwrap().to_owned()
        });
        (all.collect::<Vec<_>>(), runs)
    };
    let (texts, ids) = runs(&mut t, Native::MultilineTextInput);
    assert_eq!(texts, ["one\n", "\n", "two ü\n", ""]);
    let node = t.reader().role(Native::MultilineTextInput);
    assert_eq!(node.document_range().text(), "one\n\ntwo ü\n");
    let at = |line: usize, character_index| TextPosition {
        node: ids[line],
        character_index,
    };
    let selection = ActionData::SetTextSelection(TextSelection {
        anchor: at(0, 1),
        focus: at(2, 5),
    });
    assert!(t.act(area, Action::Focus, None));
    assert!(t.act(area, Action::SetTextSelection, Some(selection)));
    assert_eq!(t.window.selection(), Some((1, 11)));
    t.window.text_committed("x");
    t.frame();
    assert_eq!(text.get(), "ox\n");
    // Paragraphs that stay keep their runs.
    let (texts, _) = runs(&mut t, Native::MultilineTextInput);
    assert_eq!(texts, ["ox\n", ""]);
    let (texts, _) = runs(&mut t, Native::PasswordInput);
    assert_eq!(texts, ["•••"]);
    t.compare_access("after an edit");
}
#[test]
fn a_combobox_reads_the_lit_row() {
    let cities = ["Bern", "Berlin", "Oslo"].map(str::to_owned);
    let mut t = Test::new(Search(ListValue::from_iter(cities), Value::default()));
    t.start();
    let input = t.reader().named("City");
    assert_eq!(input.role(), Native::Label);
    let input = t.reader().role(Native::EditableComboBox);
    assert_eq!(input.label().as_deref(), Some("City"));
    let input = id(input);
    t.act(input, Action::Focus, None);
    t.window.text_committed("ber");
    t.frame();
    for city in ["Bern", "Berlin"] {
        let node = t.reader().role(Native::EditableComboBox);
        assert_eq!(node.data().is_expanded(), Some(true));
        let lit = t.reader().focus();
        assert_eq!(
            (lit.role(), lit.label().as_deref()),
            (Native::ListBoxOption, Some(city))
        );
        t.compare_access(city);
        t.window.key_pressed(Key::Down);
        t.frame();
    }
    t.press("Berlin");
    assert_eq!(t.view.peek(|v| v.1.get()), "Berlin");
    let input = t.reader().role(Native::EditableComboBox);
    assert_eq!(input.active_descendant().map(id), None);
    assert_eq!(input.controls().count(), 0);
    t.compare_access("chosen");
}

struct Plot(Value<Vec<f32>>, Value<Option<u32>>);
impl View for Plot {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.block()
            .width(100.)
            .height(50.)
            .focusable(true)
            .accessibility_role(Role::Group)
            .accessibility_label("Load")
            .accessibility_items(|this, items: &mut crate::AccessibilityItems| {
                for (i, value) in this.0.get().iter().enumerate() {
                    let item: &mut crate::AccessibilityItem =
                        items.add(i as u32, Role::Button, [i as f32 * 10., 0., 10., *value]);
                    item.label(format!("day {i}")).value(value.to_string());
                    item.selected(this.1.get() == Some(i as u32)).pressable();
                }
                if let Some(active) = this.1.get() {
                    items.active(active);
                }
            })
            .on_accessibility_press(|this, key, _| this.1.set(Some(key)));
    }
}
#[test]
fn a_drawn_element_has_items() {
    let values = Value::new(vec![1., 2., 3.]);
    let mut t = Test::new(Plot(values.clone(), Value::new(None)));
    t.start();
    let day = id(t.reader().named("day 1"));
    values.update(|v| v[1] = 5.);
    t.frame();
    assert_eq!(t.reader().last, [day]);
    assert_eq!(t.reader().named("day 1").value().as_deref(), Some("5"));
    t.press("day 2");
    assert_eq!(t.view.peek(|v| v.1.get()), Some(2));
    let plot = id(t.reader().named("Load"));
    t.act(plot, Action::Focus, None);
    assert_eq!(t.reader().focus().label().as_deref(), Some("day 2"));
    values.set(vec![1.]);
    t.frame();
    t.compare_access("fewer items");
    assert!(!t.act(day, Action::Click, None), "the item is gone");
}

#[test]
fn the_dashboard_has_no_decoration_and_small_updates() {
    let view = crate::Entity::new(dashboard::Dashboard::new(1000));
    let mut t = Test::of(&view, [1200., 800.]);
    t.start();
    let outline = t.reader().outline();
    assert!(!outline.contains("Unknown"), "{outline}");
    let charts = outline.lines().filter(|l| *l == "Group").count();
    assert_eq!(charts, 0, "all groups have a name: {outline}");
    let list = t.reader().role(Native::ListBox);
    assert_eq!(list.data().size_of_set(), Some(1000));
    t.compare_access("start");
    let row = view.peek(|v| v.services.get_at(2).unwrap());
    row.load.set(0.123);
    t.frame();
    assert_eq!(t.reader().last.len(), 1, "one text of a row");
    view.peek(|v| v.selection.select(&row));
    t.frame();
    assert!(t.reader().last.len() <= 2, "{:?}", t.reader().last);
    for tab in 0..3 {
        view.peek(|v| v.tab.set(tab));
        t.frame();
        t.compare_access("tab");
    }
}

struct Many {
    rows: ListValue<super::lists::Signal>,
    selection: Selection,
    open: Value<bool>,
    dialog: Value<bool>,
    off: Value<bool>,
    hidden: Value<bool>,
    decorated: Value<bool>,
    text: Value<String>,
    list: ElementRef,
    side: Movable,
    /// 0 for nowhere.
    place: Value<u32>,
}
/// A panel that moves.
struct Side {
    rows: ListValue<super::lists::Signal>,
    text: Value<String>,
    menu: Value<bool>,
    ask: Value<Option<u32>>,
    lit: Value<u32>,
}
impl View for Side {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.label("Panel");
            ui.text_input(&self.text).width(50.);
            ui.when(
                |this| this.lit.get() == 3,
                |_, ui| {
                    ui.label("between");
                },
            );
            ui.popup(&self.menu, |_, ui| {
                for i in 0..3 {
                    ui.row()
                        .bind_accessibility_active(move |this| this.lit.get() == i)
                        .on_click(move |this, _| this.lit.set(i))
                        .show(|ui| {
                            ui.label(format!("entry {i}"));
                        });
                }
            });
            ui.canvas(|_, _| {})
                .width(40.)
                .height(10.)
                .accessibility_label(self.text.derive(|t| format!("chart of {t}")))
                .accessibility_items(|this, items| {
                    let [width, height] = items.size();
                    items.add(this.lit.get(), Role::Image, [0., 0., width, height]);
                });
            ui.list(&self.rows, 20., |ui| {
                ui.variant(
                    |s| s.name.len() % 2 == 1,
                    |ui| {
                        ui.text(|_, s, out| out.push(&s.name))
                            .bind_accessibility_description(|_, s, out| {
                                write!(out, "{}", s.voltage.get())
                            });
                    },
                );
                ui.row()
                    .bind_accessibility_active(|this, s| {
                        s.voltage.get() == f64::from(this.lit.get())
                    })
                    .show(|ui| {
                        ui.text(|_, s, out| out.push(&s.name));
                        ui.button("in")
                            .bind_accessibility_label(|_, s, out| out.push(&s.name));
                    });
            })
            .focusable(true)
            .height(70.);
            ui.dialog(&self.ask, |this, _, ui| {
                ui.label("Really?");
                ui.text_input(&this.text);
            });
        });
    }
}
impl View for Many {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.place.get() == 1,
            |this, ui| {
                ui.movable(&this.side);
            },
        );
        ui.column().disabled(&self.off).show(|ui| {
            ui.row().show(|ui| {
                ui.when(
                    |this| this.place.get() == 2,
                    |this, ui| {
                        ui.movable(&this.side);
                    },
                );
            });
            ui.when(
                |this| this.decorated.get(),
                |_, ui| {
                    ui.label("Before");
                    ui.row().show(|ui| {
                        ui.block().height(3.).background(Color::theme(1));
                    });
                },
            );
            ui.text_input(&self.text)
                .width(90.)
                .accessibility_controls(&self.list);
            ui.popup(&self.open, |this, ui| {
                ui.label(&this.text);
                ui.button("More").on_click(|this, _| this.dialog.set(true));
                ui.popup(&this.dialog, |this, ui| {
                    ui.column().accessibility_modal(true).show(|ui| {
                        ui.text_input(&this.text);
                    });
                });
            });
            ui.scaled([200., 40.]).height(30.).show(|ui| {
                ui.button("scaled").accessibility_hidden(&self.hidden);
            });
            ui.scroll().height(60.).show(|ui| {
                ui.each(&self.rows, |ui| {
                    ui.row().show(|ui| {
                        ui.text(|_, s, out| out.push(&s.name));
                        ui.when(
                            |_, s| s.voltage.get() > 500.,
                            |_, _, ui| {
                                ui.label("!");
                            },
                        );
                    });
                });
            });
            ui.list(&self.rows, 20., |ui| {
                ui.row()
                    .bind_accessibility_selected(|this, s| this.selection.is_selected(s))
                    .on_click(|this, s, _| this.selection.select(s))
                    .show(|ui| {
                        ui.text(|_, s, out| out.push(&s.name));
                        ui.block()
                            .width(5.)
                            .bind_accessibility_label(|_, s, out| {
                                write!(out, "{}", s.voltage.get())
                            })
                            .bind_accessibility_checked(|_, s| s.voltage.get() > 500.);
                        ui.button("go");
                    });
            })
            .reference(&self.list);
        });
    }
}
#[test]
fn updates_give_the_same_tree_as_a_new_start() {
    for seed in 0..40 {
        let r = &mut super::layout::Random(seed * 53 + 3);
        let new = |r: &mut super::layout::Random| {
            signal(&format!("s{}", r.below(99)), r.below(900).into())
        };
        let rows: Vec<_> = (0..60).map(|_| new(r)).collect();
        let rows = ListValue::from_iter(rows);
        let side = Entity::new(Side {
            rows: rows.clone(),
            text: Value::default(),
            menu: Value::new(false),
            ask: Value::new(None),
            lit: Value::new(0),
        });
        let mut t = Test::new(Many {
            side: Movable::new(&side),
            place: Value::new(r.below(3)),
            rows,
            selection: Selection::new(),
            open: Value::new(false),
            dialog: Value::new(false),
            off: Value::new(false),
            hidden: Value::new(false),
            decorated: Value::new(false),
            text: Value::default(),
            list: ElementRef::new(),
        });
        logged();
        t.start();
        for step in 0..60 {
            let mut done = String::new();
            let nodes = t.window.access.as_ref().unwrap().all();
            let mut nodes: Vec<_> = nodes.into_keys().collect();
            nodes.sort_unstable();
            for _ in 0..=r.below(3) {
                let what = r.below(20);
                write!(done, " {what}").unwrap();
                let node = nodes[r.below(nodes.len() as u32) as usize];
                let mut ask = |action, data| {
                    t.window.accessibility_action(&ActionRequest {
                        action,
                        target_tree: TreeId::ROOT,
                        target_node: node,
                        data,
                    });
                };
                match what {
                    0 => ask(Action::ScrollIntoView, None),
                    1 => ask(Action::Click, None),
                    2 => ask(Action::Focus, None),
                    3 => {
                        let list = t.kind(Kind::List);
                        let by = r.below(900) as f32 - 400.;
                        t.window.tree.scroll_by(list, [0., f64::from(by)]);
                    }
                    4 => t.window.rebuild(),
                    5 => {
                        let keys = [Key::Tab, Key::Escape, Key::Backspace, Key::Left];
                        t.window.key_pressed(keys[r.below(4) as usize]);
                        t.window.text_committed("ab");
                    }
                    6 => {
                        let size = [100. + r.below(400) as f32, 100. + r.below(400) as f32];
                        t.window.resize(size, 1. + r.below(2) as f32);
                    }
                    _ => t.view.peek(|v| {
                        let n = v.rows.len() as u32;
                        let at = r.below(n.max(1)) as usize;
                        match what {
                            7 => drop(v.rows.insert(at.min(n as usize), new(r))),
                            8 if n > 0 => drop(v.rows.remove_at(at)),
                            9 if n > 0 => v.rows.move_row(at, r.below(n) as usize),
                            10 if n > 0 => {
                                let row = v.rows.get_at(at).unwrap();
                                row.voltage.set(r.below(900).into());
                                v.selection.select(&row);
                            }
                            15 | 16 => v.place.set(r.below(3)),
                            17 => side.peek(|s| s.menu.toggle()),
                            18 => side.peek(|s| s.lit.set(r.below(5))),
                            19 => side.peek(|s| s.ask.update(|a| *a = a.is_none().then_some(1))),
                            11 => v.open.toggle(),
                            12 => v.dialog.toggle(),
                            13 => v.decorated.toggle(),
                            14 => match r.below(3) {
                                0 => v.off.toggle(),
                                1 => v.hidden.toggle(),
                                _ if n > 0 => v.rows.set_at(at, new(r)),
                                _ => {}
                            },
                            _ => {}
                        }
                    }),
                }
            }
            t.frame();
            t.compare_access(&format!("seed {seed}, step {step}, changes{done}"));
        }
        assert_eq!(logged(), [""; 0], "seed {seed}");
    }
}

/// Shows a panel, or not.
struct Holder(Movable, Value<bool>);
impl View for Holder {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("window");
        ui.column().show(|ui| {
            ui.when(
                |this| this.1.get(),
                |this, ui| {
                    ui.movable(&this.0);
                },
            );
        });
    }
}
/// Two windows that share a panel, both with assistive technology.
struct Pair {
    windows: Windows,
    ids: [WindowId; 2],
    shows: [Value<bool>; 2],
    side: Entity<Side>,
    readers: [Reader; 2],
    engine: super::FakeText,
}
impl Pair {
    fn new() -> Self {
        let side = Entity::new(Side {
            rows: ListValue::from_iter((0..20).map(|i| signal(&format!("s{i}"), i.into()))),
            text: Value::new("load".into()),
            menu: Value::new(false),
            ask: Value::new(None),
            lit: Value::new(0),
        });
        let panel = Movable::new(&side);
        let shows = [true, false].map(Value::new);
        let (mut windows, mut engine) = (Windows::new(), super::FakeText::default());
        let ids = shows.each_ref().map(|shows| {
            let holder = Entity::new(Holder(panel.clone(), shows.clone()));
            windows.open(&holder, [300., 200.], 1.)
        });
        let readers = ids.map(|id| {
            let window = windows.get(id).unwrap();
            window.frame(&mut engine);
            Reader::new(window)
        });
        let mut pair = Self {
            windows,
            ids,
            shows,
            side,
            readers,
            engine,
        };
        pair.draw(&[0, 1]);
        pair
    }
    fn draw(&mut self, order: &[usize]) {
        for &at in order {
            let window = self.windows.get(self.ids[at]).unwrap();
            window.frame(&mut self.engine);
            self.readers[at].update(window.accessibility_update());
        }
        for (id, reader) in self.ids.iter().zip(&self.readers) {
            reader.compare(self.windows.get(*id).unwrap(), "a pair");
        }
    }
    fn has(&self, at: usize, name: &str) -> bool {
        self.readers[at].outline().contains(name)
    }
}
#[test]
fn a_panel_leaves_one_tree_and_enters_the_other() {
    for order in [[0, 1], [1, 0]] {
        for asks in [false, true] {
            let mut t = Pair::new();
            if asks {
                t.side.peek(|s| s.ask.set(Some(1)));
                t.draw(&[0]);
            }
            let name = if asks { "Dialog \"Really?\"" } else { "Panel" };
            assert!(t.has(0, name) && !t.has(1, name));
            assert_eq!(t.has(0, "window"), !asks, "the dialog hides it");
            let node = id(t.readers[0].named(if asks { "Really?" } else { "Panel" }));
            t.shows[0].set(false);
            t.shows[1].set(true);
            // Between the two frames, only one of them knows about it.
            t.draw(&order);
            assert!(!t.has(0, name) && t.has(1, name), "{order:?} {asks}");
            assert_eq!([0, 1].map(|at| t.has(at, "window")), [true, !asks]);
            // The element has the same ID in both, and only the new window does something.
            let show = |t: &mut Pair, at: usize| {
                let window = t.windows.get(t.ids[at]).unwrap();
                window.accessibility_action(&ActionRequest {
                    action: Action::ScrollIntoView,
                    target_tree: TreeId::ROOT,
                    target_node: node,
                    data: None,
                })
            };
            assert_eq!([0, 1].map(|at| show(&mut t, at)), [false, true]);
            // It follows its values there, and the old window hears nothing.
            t.side.peek(|s| s.text.set("new".into()));
            t.draw(&[0, 1]);
            assert_eq!(t.readers[0].last.len(), 0);
            assert!(!t.readers[1].last.is_empty());
        }
    }
}
#[test]
fn a_request_between_two_frames_reaches_only_what_is_there() {
    let mut t = Pair::new();
    let node = id(t.readers[0].named("Panel"));
    t.shows[0].set(false);
    t.shows[1].set(true);
    t.windows.get(t.ids[1]).unwrap().frame(&mut t.engine);
    // The old window has not made its update yet.
    let old = t.windows.get(t.ids[0]).unwrap();
    assert!(!old.accessibility_action(&ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    }));
}
#[test]
fn a_hidden_panel_has_no_nodes_and_sends_nothing() {
    let mut t = Pair::new();
    t.side.peek(|s| s.menu.set(true));
    t.draw(&[0]);
    assert!(t.has(0, "entry 1"));
    t.shows[0].set(false);
    t.draw(&[0]);
    assert!(!t.has(0, "Panel") && !t.has(0, "entry"));
    let change = |t: &Pair, text: &str| {
        t.side.peek(|s| {
            s.text.set(text.into());
            s.lit.set(2);
            s.rows.remove_at(0);
        });
    };
    change(&t, "unseen");
    t.draw(&[0, 1]);
    assert_eq!(t.readers.each_ref().map(|r| r.last.len()), [0, 0]);
    t.shows[1].set(true);
    t.draw(&[1]);
    assert!(t.has(1, "chart of unseen") && t.has(1, "entry 1") && !t.has(1, "\"s0\""));
}
#[test]
fn only_the_window_with_assistive_technology_runs_functions() {
    let mut t = Pair::new();
    t.windows.get(t.ids[1]).unwrap().stop_accessibility();
    t.shows[0].set(false);
    t.shows[1].set(true);
    for at in [0, 1] {
        let window = t.windows.get(t.ids[at]).unwrap();
        window.frame(&mut t.engine);
        window.accessibility_update();
    }
    let known = |t: &mut Pair| {
        let window = t.windows.get(t.ids[1]).unwrap();
        window.tree.access.signatures.len()
    };
    let before = known(&mut t);
    t.side.peek(|s| s.text.set("new".into()));
    t.windows.get(t.ids[1]).unwrap().frame(&mut t.engine);
    // The function runs no more, and forgets what it followed.
    assert_eq!(known(&mut t), before - 1);
}
#[test]
fn a_dialog_is_modal_and_has_the_name_of_its_title() {
    let mut t = Pair::new();
    t.side.peek(|s| s.ask.set(Some(1)));
    t.draw(&[0]);
    let dialog = t.readers[0].role(Native::Dialog);
    assert!(dialog.is_modal());
    assert_eq!(dialog.label().as_deref(), Some("Really?"));
    assert!(!t.has(0, "Panel"));
    t.side.peek(|s| s.ask.set(None));
    t.draw(&[0]);
    assert!(t.has(0, "Panel") && !t.has(0, "Dialog"));
}

/// A select that keeps the focus while the keyboard moves through its popup.
struct Select {
    open: Value<bool>,
    lit: Value<usize>,
    chosen: Value<usize>,
}
impl View for Select {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.row()
                .focusable(true)
                .accessibility_role(Role::ComboBox)
                .accessibility_label("Unit")
                .bind_accessibility_value(|this, out| out.push(["V", "A", "W"][this.chosen.get()]))
                .on_click(|this, _| this.open.set(true))
                .on_key(|this, e, _| {
                    if e.key == Key::Down {
                        this.lit.update(|lit| *lit = (*lit + 1) % 3);
                    }
                })
                .show(|ui| {
                    ui.text(|this, out| out.push(["V", "A", "W"][this.chosen.get()]));
                });
            ui.popup(&self.open, |_, ui| {
                for (i, unit) in ["V", "A", "W"].into_iter().enumerate() {
                    ui.row()
                        .accessibility_role(Role::Option)
                        .bind_accessibility_active(move |this| this.lit.get() == i)
                        .bind_accessibility_selected(move |this| this.chosen.get() == i)
                        .on_click(move |this, _| {
                            this.chosen.set(i);
                            this.open.set(false);
                        })
                        .show(|ui| {
                            ui.label(unit);
                        });
                }
            })
            .accessibility_role(Role::ListBox);
        });
    }
}
fn select() -> Select {
    Select {
        open: Value::new(false),
        lit: Value::new(0),
        chosen: Value::new(0),
    }
}
#[test]
fn a_select_reads_the_lit_entry_while_it_keeps_the_focus() {
    let mut t = Test::new(select());
    t.start();
    let unit = id(t.reader().named("Unit"));
    t.act(unit, Action::Focus, None);
    assert_eq!(id(t.reader().focus()), unit);
    t.press("Unit");
    for name in ["V", "A", "W", "V"] {
        let lit = t.reader().focus();
        assert_eq!(
            (lit.role(), lit.label()),
            (Native::ListBoxOption, Some(name.into()))
        );
        assert_eq!(lit.is_selected(), Some(name == "V"));
        t.compare_access(name);
        t.window.key_pressed(Key::Down);
        t.frame();
        // Only the select says what is lit.
        assert_eq!(t.reader().last, [unit]);
    }
    t.press("W");
    assert_eq!(id(t.reader().focus()), unit);
    assert_eq!(t.reader().focus().value().as_deref(), Some("W"));
    t.compare_access("chosen");
}
#[test]
fn a_test_finds_controls_by_role_name_and_state() {
    let mut t = TestUi::new(select(), [300., 200.]);
    let unit = t.find((Role::ComboBox, "Unit"));
    assert_eq!(
        (&*unit.name, &*unit.value, unit.expanded),
        ("Unit", "V", Some(false))
    );
    t.click(Role::ComboBox);
    assert_eq!(t.find(Role::ComboBox).expanded, Some(true));
    t.key(Key::Down);
    let states = t.find_all(Role::Option);
    let states: Vec<_> = (states.iter())
        .map(|o| (&*o.name, o.is_active, o.selected))
        .collect();
    let expected = [("V", false, true), ("A", true, false), ("W", false, false)];
    assert_eq!(states, expected.map(|(n, a, s)| (n, a, Some(s))));
    t.click(Find::from((Role::Option, "W")).inside(Role::ListBox));
    assert_eq!(t.find(Role::ComboBox).value, "W");
    assert!(!t.has(Role::Option));

    let mut t = TestUi::new(Form::new(), [400., 300.]);
    assert_eq!(t.find((Role::Switch, "Logging")).checked, Some(Checked::No));
    t.click((Role::Switch, "Logging"));
    assert_eq!(t.find(Role::Switch).checked, Some(Checked::Yes));
    assert_eq!(t.find((Role::Slider, "Speed")).number, Some(5.));
    assert_eq!(t.find((Role::TextInput, "Name")).text, "Añ👩‍👩‍👧b");
    // Nothing went into a tree, and nothing follows a value.
    assert!(t.window().tree.access.signatures.is_empty());
}

struct Pictures(Value<bool>, Value<f32>);
impl View for Pictures {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.video(&VideoId(1)).width(50.).height(50.);
        ui.video(&VideoId(2))
            .width(50.)
            .height(50.)
            .accessibility_label("Front camera");
        ui.canvas(|_, _| {}).width(50.).height(50.);
        ui.canvas(|_, _| {})
            .width(&self.1)
            .height(50.)
            .accessibility_label("Load");
        ui.canvas(|_, _| {})
            .width(&self.1)
            .height(50.)
            .accessibility_label("Days")
            .accessibility_items(|this, items| {
                let [width, height] = items.size();
                let half = [width / 2., 0., width / 2., height];
                items.add(1, Role::Image, half).label("day 1");
                assert!(!this.0.get(), "a mistake of the application");
            });
    }
}
#[test]
fn pictures_have_a_role_and_a_name() {
    let (broken, width) = (Value::new(false), Value::new(100.));
    let mut t = Test::new(Pictures(broken.clone(), width.clone()));
    t.start();
    let outline = t.reader().outline();
    assert_eq!(
        outline,
        "Window \"test\"\nVideo \"Front camera\"\nImage \"Load\"\nCanvas \"Days\"\n\
         Image \"day 1\"\n"
    );
    // The items get the new size.
    width.set(60.);
    t.frame();
    let day = t.reader().named("day 1").bounding_box().unwrap();
    assert_eq!((day.x0, day.width()), (30., 30.));
    t.compare_access("smaller");
    // Items that panic are reported and gone. They come back.
    logged();
    broken.set(true);
    t.frame();
    assert_eq!(logged().len(), 1);
    assert!(!t.reader().outline().contains("day 1"));
    broken.set(false);
    t.frame();
    assert!(t.reader().outline().contains("day 1"));
}

struct Followers(
    Value<bool>,
    Value<u32>,
    Value<u32>,
    std::rc::Rc<std::cell::Cell<u32>>,
);
impl View for Followers {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.block().bind_accessibility_label(|this, out| {
            this.3.set(this.3.get() + 1);
            let value = if this.0.get() { &this.1 } else { &this.2 };
            write!(out, "{}", value.get())
        });
        let sum = (&self.1, &self.2).derive(|a, b| a + b);
        ui.block()
            .accessibility_role(Role::Status)
            .accessibility_label(sum);
    }
}
#[test]
fn functions_follow_only_what_they_read_last() {
    let runs = std::rc::Rc::default();
    let (first, a, b) = (Value::new(true), Value::new(1), Value::new(2));
    let view = Followers(
        first.clone(),
        a.clone(),
        b.clone(),
        std::rc::Rc::clone(&runs),
    );
    let mut t = Test::new(view);
    assert_eq!(runs.get(), 0);
    t.start();
    assert!(t.reader().outline().contains("Status \"3\""));
    first.set(false);
    t.frame();
    t.reader().named("2");
    let before = runs.get();
    a.set(5);
    t.frame();
    assert_eq!(runs.get(), before, "it reads this value no more");
    // The sum differs, and its element is the only node.
    assert_eq!(t.reader().last.len(), 1);
    // A derived value that stays the same runs nobody.
    a.set(4);
    b.set(3);
    t.frame();
    let status = id(t.reader().named("7"));
    a.set(5);
    b.set(2);
    t.frame();
    assert!(!t.reader().last.contains(&status));
}

struct Kinds(ListValue<u32>, Selection);
impl View for Kinds {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            ui.variant(
                |n| *n % 2 == 1,
                |ui| {
                    ui.label("odd").accessibility_role(Role::Heading);
                },
            );
            ui.row()
                .bind_accessibility_selected(|this, row| this.1.is_selected(row))
                .on_click(|this, row, _| this.1.select(row))
                .show(|ui| {
                    ui.text(|_, n, out| write!(out, "{}", **n));
                });
        });
    }
}
#[test]
fn rows_of_several_kinds_have_their_own_properties() {
    let mut t = Test::new(Kinds(ListValue::from([1, 2, 3]), Selection::new()));
    t.start();
    assert_eq!(
        t.reader().outline(),
        "Window \"test\"\nListBox\nHeading \"odd\"\nListBoxOption \"2\"\nLabel \"2\"\n\
         Heading \"odd\"\n"
    );
    t.press("2");
    assert_eq!(
        t.reader().role(Native::ListBoxOption).is_selected(),
        Some(true)
    );
    t.view.peek(|v| v.0.set_at(0, 4));
    t.frame();
    t.compare_access("another kind");
    assert_eq!(t.reader().outline().matches("ListBoxOption").count(), 2);
}

/// A field without a label, a combobox, and controls that only show a sign.
struct Unnamed {
    texts: [Value<String>; 3],
    has_label: Value<bool>,
    open: Value<bool>,
    rows: ListValue<u32>,
}
impl View for Unnamed {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.part(|this, ui| {
                if this.has_label.get() {
                    ui.label("Search");
                }
            });
            ui.text_input(&self.texts[0]).placeholder("Filter");
        });
        ui.column().show(|ui| {
            ui.label("City");
            ui.text_input(&self.texts[1]).placeholder("None");
            ui.popup(&self.open, |this, ui| {
                ui.list(&this.rows, 20., |ui| {
                    ui.text(|_, n, out| write!(out, "{}", **n));
                });
            });
        });
        ui.block().width(5.).height(5.);
        ui.text_input(&self.texts[2]);
        ui.button("+").on_click(|_, _| {});
        ui.row().accessibility_hidden(true).show(|ui| {
            ui.button("-");
        });
    }
}
#[test]
fn a_field_and_a_popup_have_a_name_without_work_of_the_application() {
    let mut t = Test::new(Unnamed {
        texts: Default::default(),
        has_label: Value::new(false),
        open: Value::new(true),
        rows: ListValue::from([1]),
    });
    t.start();
    let field = |t: &Test<Unnamed>| {
        let all = t.reader().all();
        let field = all.iter().find(|n| n.role() == Native::TextInput).unwrap();
        (field.label(), field.placeholder().map(str::to_owned))
    };
    let texts = |a: &str, b: Option<&str>| (Some(a.to_owned()), b.map(str::to_owned));
    // A screen reader would say the same text twice.
    assert_eq!(field(&t), texts("Filter", None));
    // The adapters do not look for the name of the combobox, which is itself a label.
    let outline = t.reader().outline();
    for expected in ["EditableComboBox", "Group", "List"] {
        assert!(
            outline.contains(&format!("{expected} \"City\"")),
            "{outline}"
        );
    }
    t.view.peek(|v| v.has_label.set(true));
    t.frame();
    assert_eq!(field(&t), texts("Search", Some("Filter")));
    t.view.peek(|v| v.has_label.set(false));
    t.frame();
    assert_eq!(field(&t), texts("Filter", None));
}
#[test]
fn test_ui_finds_what_has_no_name() {
    let t = crate::TestUi::new(
        Unnamed {
            texts: Default::default(),
            has_label: Value::new(false),
            open: Value::new(true),
            rows: ListValue::from([1]),
        },
        [400., 300.],
    );
    let found: Vec<_> = (t.unnamed().iter())
        .map(|e| (e.role, e.name.clone()))
        .collect();
    let expected = [(Role::TextInput, ""), (Role::Button, "+")];
    assert_eq!(found, expected.map(|(role, name)| (role, name.to_owned())));
}

struct Linked {
    name: Value<String>,
    opened: Value<u32>,
}
impl View for Linked {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| {
            out.push("Read ")?;
            out.link(4).push(&this.name.get())?;
            out.push(" and ")?;
            out.link(9).push("the licence")
        })
        .on_link(|this, link, _| this.opened.set(link));
    }
}
#[test]
fn links_are_links_for_a_screen_reader() {
    let mut t = Test::new(Linked {
        name: Value::new("the manual".into()),
        opened: Value::new(0),
    });
    t.start();
    let link = t.reader().named("the manual");
    assert_eq!(link.role(), Native::Link);
    let bounds = link.bounding_box().unwrap();
    assert_eq!((bounds.x0, bounds.width()), (35., 70.));
    t.press("the licence");
    assert_eq!(t.view.peek(|v| v.opened.get()), 9);
    t.window.key_pressed(Key::Tab);
    t.frame();
    assert_eq!(t.reader().focus().label().unwrap(), "the manual");
    t.window.key_pressed(Key::Tab);
    t.frame();
    assert_eq!(t.reader().focus().label().unwrap(), "the licence");
    t.view.peek(|v| v.name.set("the guide".into()));
    t.frame();
    t.press("the guide");
    assert_eq!(t.view.peek(|v| v.opened.get()), 4);
}

struct Chooser<S>(ListValue<u32>, S);
impl<S: crate::AnySelection + 'static> View for Chooser<S> {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            ui.row().height(20.).show(|ui| {
                ui.text(|_, n, out| out.push(&format!("row {}", **n)));
            });
        })
        .selection(&self.1)
        .height(100.);
    }
}
#[test]
fn a_list_with_a_selection_tells_the_chosen_row() {
    let mut t = Test::new(Chooser(ListValue::from_iter(0..50), Selection::new()));
    t.start();
    let list = t.reader().role(Native::ListBox);
    assert!(!list.data().is_multiselectable());
    t.press("row 1");
    t.compare_access("a click");
    let selected = |t: &Test<Chooser<Selection>>, name: &str| {
        let row = t.reader().named(name);
        assert_eq!(row.role(), Native::ListBoxOption);
        row.is_selected()
    };
    assert_eq!(selected(&t, "row 1"), Some(true));
    assert_eq!(selected(&t, "row 0"), Some(false));
    let list = id(t.reader().role(Native::ListBox));
    t.act(list, Action::Focus, None);
    assert_eq!(t.reader().focus().label().as_deref(), Some("row 1"));
    t.window.key_pressed(Key::Down);
    t.frame();
    assert_eq!(t.reader().focus().label().as_deref(), Some("row 2"));
    assert!(t.reader().last.len() <= 3, "{:?}", t.reader().last);
    t.compare_access("a key");
    // A jump leaves the old row behind.
    t.window.key_pressed(Key::End);
    t.frame();
    t.compare_access("the end");
    assert_eq!(t.reader().focus().label().as_deref(), Some("row 49"));
    t.view.peek(|v| drop(v.0.remove_at(49)));
    t.frame();
    t.compare_access("a removed row");
    assert_eq!(t.reader().focus().label().as_deref(), Some("row 48"));
}
#[test]
fn a_list_with_many_chosen_rows_tells_the_active_one() {
    let mut t = Test::new(Chooser(
        ListValue::from_iter(0..50),
        crate::MultiSelection::new(),
    ));
    t.start();
    let list = t.reader().role(Native::ListBox);
    assert!(list.data().is_multiselectable());
    let list = id(list);
    t.press("row 0");
    t.act(list, Action::Focus, None);
    for _ in 0..2 {
        t.window.key_pressed(crate::KeyEvent {
            modifiers: crate::Modifiers {
                shift: true,
                ..Default::default()
            },
            ..Key::Down.into()
        });
        t.frame();
    }
    t.compare_access("a range");
    for name in ["row 0", "row 1", "row 2"] {
        assert_eq!(t.reader().named(name).is_selected(), Some(true));
    }
    assert_eq!(t.reader().focus().label().as_deref(), Some("row 2"));
}

struct Units(Value<u32>);
impl View for Units {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let unit = crate::controls::radio(&self.0);
        ui.add(unit.option(1, "Degrees").option(2, "Radians"))
            .accessibility_label("Unit");
    }
}
#[test]
fn a_group_of_options_tells_the_active_one() {
    let mut t = Test::new(Units(Value::new(1)));
    t.start();
    t.window.key_pressed(Key::Tab);
    t.frame();
    assert_eq!(t.reader().focus().label().as_deref(), Some("Degrees"));
    t.window.key_pressed(Key::Down);
    t.frame();
    let active = t.reader().focus();
    assert_eq!(active.label().as_deref(), Some("Radians"));
    assert_eq!(active.role(), Native::RadioButton);
    assert_eq!(active.toggled(), Some(Toggled::True));
    t.compare_access("the second option");
}

#[test]
fn a_new_title_reaches_the_root() {
    struct Plain;
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label("text");
        }
    }
    let title = Value::new("one".to_owned());
    let options = crate::WindowOptions::new(&title);
    let opening = crate::app::Opening::new(options, &Entity::new(Plain));
    let mut windows = Windows::default();
    let id = opening.open(&mut windows, [200., 100.], 1.);
    let mut engine = crate::test_ui::FixedText::default();
    windows.get(id).unwrap().frame(&mut engine);
    let mut reader = Tree::new(windows.get(id).unwrap().start_accessibility("one"), true);
    title.set("two".into());
    windows.get(id).unwrap().frame(&mut engine);
    windows.get(id).unwrap().accessibility_update();
    let window = windows.get(id).unwrap();
    assert_eq!(window.take_title().as_deref(), Some("two"));
    // No frame has to follow.
    let update = window.accessibility_update().expect("the name is new");
    reader.update_and_process_changes(update, &mut Announced::default());
    assert_eq!(reader.state().root().label().as_deref(), Some("two"));
    assert!(window.accessibility_update().is_none());
}

struct Folders {
    state: crate::controls::TreeState<u32, u32>,
    chosen: Selection,
}
impl View for Folders {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let rows = crate::controls::tree(&self.state, |ui| {
            ui.text(|_, n, out| write!(out, "node {}", **n));
        });
        ui.add(rows.selection(&self.chosen).selectable_by(|n| *n != 2));
    }
}
#[test]
fn assistive_technology_opens_and_closes_a_node() {
    let nodes = ListValue::from([0, 1, 2]);
    let state = crate::controls::TreeState::new(&nodes, |n| *n, |n| (*n == 1).then_some(0));
    let chosen = Selection::new();
    let view = Folders {
        state: state.clone(),
        chosen: chosen.clone(),
    };
    let mut t = Test::new(view);
    t.start();
    let node = |t: &Test<Folders>, name| {
        let node = t.reader().named(name);
        let can = |action| node.data().supports_action(action);
        (
            id(node),
            can(Action::Expand),
            can(Action::Collapse),
            can(Action::Click),
        )
    };
    let (parent, opens, closes, _) = node(&t, "node 0");
    assert_eq!((opens, closes), (true, false));
    assert!(!t.act(parent, Action::Collapse, None));
    assert!(t.act(parent, Action::Expand, None));
    assert!(state.is_open(&0));
    // It opens without being chosen.
    assert_eq!(chosen.get(), None);
    let (_, opens, closes, clicks) = node(&t, "node 1");
    assert_eq!((opens, closes, clicks), (false, false, true));
    // Nobody can choose this one, so there is nothing to press.
    assert!(!node(&t, "node 2").3);
    assert!(t.act(parent, Action::Collapse, None));
    assert!(!state.is_open(&0));
}

struct Tags(ListValue<&'static str>);
impl View for Tags {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.wrap().width(60.).show(|ui| {
                ui.label("plain");
            });
            ui.wrap().width(60.).accessibility_label("Tags").show(|ui| {
                ui.each(&self.0, |ui| {
                    ui.text(|_, tag, out| out.push(tag));
                });
            });
        });
    }
}
/// It is as a row: nothing without a name, and a group with one.
#[test]
fn a_wrap_container_is_a_group_only_with_a_name() {
    let tags = ListValue::from(vec!["one", "two", "three"]);
    let mut t = Test::new(Tags(tags.clone()));
    t.start();
    let outline = t.reader().outline();
    let end = "Label \"plain\"\nGroup \"Tags\"\nLabel \"one\"\nLabel \"two\"\nLabel \"three\"\n";
    assert!(outline.ends_with(end), "{outline}");
    assert_eq!(outline.matches("Group").count(), 1, "{outline}");
    tags.remove_at(1);
    t.frame();
    t.compare_access("one tag less");
}

struct Locked {
    text: Value<String>,
    clicks: Value<u32>,
    is_locked: Value<bool>,
}
impl View for Locked {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().disabled(&self.is_locked).show(|ui| {
            ui.text_input(&self.text).accessibility_label("Name");
            ui.button("Save")
                .on_click(|this, _| this.clicks.update(|n| *n += 1));
        });
    }
}
#[test]
fn a_disabled_element_takes_nothing_from_assistive_technology() {
    let mut t = Test::new(Locked {
        text: Value::new("Ada".into()),
        clicks: Value::new(0),
        is_locked: Value::new(false),
    });
    t.start();
    let input = id(t.reader().named("Name"));
    let button = id(t.reader().named("Save"));
    let text = |text: &str| Some(ActionData::Value(text.into()));
    assert!(t.act(input, Action::SetValue, text("Grace")));
    assert!(t.act(button, Action::Click, None));
    t.view.read(|v| v.is_locked.set(true));
    t.frame();
    assert!(!t.act(button, Action::Focus, None));
    assert!(!t.act(input, Action::SetValue, text("Alan")));
    assert!(!t.act(button, Action::Click, None));
    let state = t.view.read(|v| (v.text.get(), v.clicks.get()));
    assert_eq!(state, ("Grace".into(), 1));
    assert!(t.reader().named("Save").is_disabled());
}
#[test]
fn a_character_that_is_too_long_for_the_protocol_leaves_only_the_value() {
    let long = format!("a{}", "\u{301}".repeat(200));
    let mut t = Test::new(Locked {
        text: Value::new(long.clone()),
        clicks: Value::new(0),
        is_locked: Value::new(false),
    });
    t.start();
    let node = t.reader().named("Name");
    assert_eq!(node.value().as_deref(), Some(&*long));
    assert!(!node.supports_text_ranges());
    t.view.read(|v| v.text.set("short".into()));
    t.frame();
    assert!(t.reader().named("Name").supports_text_ranges());
    t.compare_access("a text with usual characters");
}

#[test]
fn test_ui_uses_advertised_actions_and_refreshes_the_target() {
    use crate::SemanticAction;
    struct Form(Value<String>, Value<bool>);
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.text_input(&self.0).accessibility_label("Name");
                ui.button("Save")
                    .disabled(&self.1)
                    .on_click(|form, _| form.1.set(true));
                ui.label("Static");
            });
        }
    }
    let mut t = TestUi::new(Form(Value::default(), Value::default()), [320., 240.]);
    assert!(!t.semantic_action("Static", SemanticAction::Activate));
    assert!(t.semantic_action((Role::TextInput, "Name"), SemanticAction::Focus));
    assert!(t.find(Role::TextInput).has_focus);
    assert!(t.semantic_action(Role::TextInput, SemanticAction::SetValue("Ada".into())));
    assert_eq!(t.read(|form| form.0.get()), "Ada");
    assert!(t.semantic_action("Save", SemanticAction::Activate));
    assert!(t.find("Save").is_disabled);
    assert!(!t.semantic_action("Save", SemanticAction::Activate));
    t.update(|form, _| form.1.set(false));
    assert!(t.semantic_action("Save", SemanticAction::Activate));
}
