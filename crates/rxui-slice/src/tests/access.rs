//! Assistive technology reads the tree as the adapters of the platforms do. The tree that comes
//! from updates has to be the one that a new start gives.
use super::{Test, controls, dashboard, lists::signal, logged};
use crate::{
    ElementRef, Item, Items, Key, ListValue, Live, Place, Role, Row, Selection, Ui, Value, View,
    Window, scene::Paint, tree::Kind,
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
            write!(out, "{:?}", node.role()).unwrap();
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
fn id(node: NodeRef<'_>) -> NodeId {
    node.locate().0
}
impl<V: View> Test<V> {
    fn reader(&self) -> &Reader {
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
        let tree = self.window.access.take().expect("accessibility is on");
        let queue = self.window.tree.access.queue.take();
        let read = std::mem::take(&mut self.window.tree.access.signatures);
        let kept = self.window.kept_row;
        let first = self.window.start_accessibility("test");
        let new = self.window.access.take().expect("it was just made");
        self.window.kept_row = kept;
        (
            self.window.tree.access.queue,
            self.window.tree.access.signatures,
        ) = (queue, read);
        let (old, new) = (tree.all(), new.all());
        self.window.access = Some(tree);
        for (id, node) in &new {
            assert_eq!(old.get(id), Some(node), "{what}: {id:?}");
        }
        assert_eq!(old.len(), new.len(), "{what}: nothing is left over");
        assert_eq!(new.len(), first.nodes.len(), "{what}");
        let focus = id(self.reader().tree.state().focus_in_tree());
        assert_eq!(focus, first.focus, "{what}: focus");
        // The bounds and all relations of each node have to be usable.
        let mut nodes = vec![self.reader().tree.state().root()];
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
                self.window.tree.is_live(e, birth) && self.window.is_kept(e)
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
    const ROWS: usize = 10_000;
    let mut t = Test::new(controls::Filtered::new(ROWS));
    t.start();
    let list = t.reader().role(Native::ListBox);
    let first = list.filtered_children(common_filter).next();
    let mut row = id(first.expect("the list has rows"));
    let element = t.kind(Kind::List);
    let mut most = 0;
    for back in [false, true] {
        for step in 0..ROWS {
            let at = if back { ROWS - 1 - step } else { step };
            assert!(t.act(row, Action::ScrollIntoView, None));
            let reader = t.reader();
            let node = reader.tree.state().node_by_tree_local_id(row, TreeId::ROOT);
            let node = node.expect("the row stays while it is used");
            assert_eq!(node.label(), Some(format!("channel {at:05}")));
            assert_eq!(node.position_in_set(), Some(at));
            assert_eq!(node.size_of_set_from_container(&common_filter), Some(ROWS));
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
                None => assert_eq!(step, ROWS - 1, "back: {back}"),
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
                    .on_click(|this, _| this.on.update(|on| *on = !*on))
                    .show(|ui| {
                        ui.block().width(8.).height(8.).background(Paint::theme(0));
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
                ui.button("Menu")
                    .on_click(|this, _| this.open.update(|open| *open = !*open));
                ui.popup(&self.open, Place::default(), |_, ui| {
                    ui.button("Close all");
                });
                ui.button("Delete…")
                    .on_click(|this, _| this.dialog.set(true));
                ui.popup(&self.dialog, Place::default(), |_, ui| {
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
        let choose = ui.handler(|this: &mut Self, city: String, _| this.1.set(city));
        controls::combobox(ui, "city", &self.0, &self.1, choose);
    }
}
#[test]
fn a_combobox_reads_the_lit_row() {
    let cities = ["Bern", "Berlin", "Oslo"].map(str::to_owned);
    let mut t = Test::new(Search(ListValue::new(cities), Value::default()));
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
        assert_eq!(lit.is_selected(), Some(true));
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
            .accessibility_items(|this, items: &mut Items| {
                for (i, value) in this.0.get().iter().enumerate() {
                    let item: &mut Item =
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
    let row = view.peek(|v| v.services.get(2).unwrap());
    row.load.set(0.123);
    t.frame();
    assert_eq!(t.reader().last.len(), 1, "one text of a row");
    view.peek(|v| v.selection.select(Some(Row::id(&row))));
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
}
impl View for Many {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().disabled(&self.off).show(|ui| {
            ui.when(&self.decorated, |_, ui| {
                ui.label("Before");
                ui.row().show(|ui| {
                    ui.block().height(3.).background(Paint::theme(1));
                });
            });
            ui.text_input(&self.text)
                .width(90.)
                .accessibility_controls(&self.list);
            ui.popup(&self.open, Place::default(), |this, ui| {
                ui.label(&this.text);
                ui.button("More").on_click(|this, _| this.dialog.set(true));
                ui.popup(&this.dialog, Place::default(), |this, ui| {
                    ui.column().accessibility_modal(true).show(|ui| {
                        ui.text_input(&this.text);
                    });
                });
            });
            ui.fit([200., 40.]).height(30.).show(|ui| {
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
                    .on_click(|this, s, _| this.selection.select(Some(Row::id(s))))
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
        let mut t = Test::new(Many {
            rows: ListValue::new(rows),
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
                let what = r.below(15);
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
                        t.window.tree.scroll_by(list, [0., by]);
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
                            8 if n > 0 => drop(v.rows.remove(at)),
                            9 if n > 0 => v.rows.move_row(at, r.below(n) as usize),
                            10 if n > 0 => {
                                let row = v.rows.get(at).unwrap();
                                row.voltage.set(r.below(900).into());
                                v.selection.select(Some(Row::id(&row)));
                            }
                            11 => v.open.update(|o| *o = !*o),
                            12 => v.dialog.update(|o| *o = !*o),
                            13 => v.decorated.update(|o| *o = !*o),
                            14 => match r.below(3) {
                                0 => v.off.update(|o| *o = !*o),
                                1 => v.hidden.update(|o| *o = !*o),
                                _ if n > 0 => v.rows.set(at, new(r)),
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
