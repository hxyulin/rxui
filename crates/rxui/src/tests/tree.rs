//! A tree with pointer and keys.
use crate::controls::{RowSelection, TreeState, tree};
use crate::{
    ElementRef, Key, ListValue, MultiSelection, Role, RowUi, Selection, TestUi, Ui, Value, View,
};
use std::time::Duration;

struct File {
    id: u32,
    parent: Option<u32>,
    name: String,
    is_folder: bool,
}
fn file(id: u32, parent: Option<u32>, name: &str) -> File {
    File {
        id,
        parent,
        name: name.into(),
        is_folder: name.starts_with('E'),
    }
}
struct Page {
    files: ListValue<File>,
    state: TreeState<File, u32>,
    chosen: RowSelection,
    log: Value<String>,
    opens: bool,
    refuses: bool,
    list: ElementRef,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let mut files = tree(&self.state, |ui| {
            ui.text(|_: &Self, file: &crate::Row<File>, out| out.push(&file.name));
        })
        .selection(self.chosen.clone())
        .search_by(|file| file.name.clone());
        if self.opens {
            files = files.on_open(ui.listener(|this, row, _| {
                let file = this.files.find(row).expect("it is there");
                this.log.update(|log| log.push_str(&file.name));
            }));
        }
        if self.refuses {
            files = files.on_propose(ui.listener(|this, (id, is_open), _| {
                this.log
                    .update(|log| log.push_str(&format!("{id} {is_open}")));
            }));
        }
        ui.add(files)
            .accessibility_label("Files")
            .reference(&self.list);
    }
}
/// Alpha (Apple, Berry (Blueberry)), Beta, Empty.
fn page(chosen: RowSelection, opens: bool, refuses: bool) -> TestUi<Page> {
    let files = ListValue::from([
        file(0, None, "Alpha"),
        file(4, None, "Beta"),
        // The order of the list does not have to be that of the tree.
        file(3, Some(2), "Blueberry"),
        file(1, Some(0), "Apple"),
        file(2, Some(0), "Berry"),
        file(5, None, "Empty"),
    ]);
    let state = TreeState::with_branches(&files, |f| f.id, |f| f.parent, |f| f.is_folder);
    let page = Page {
        files,
        state,
        chosen,
        log: Value::default(),
        opens,
        refuses,
        list: ElementRef::new(),
    };
    TestUi::new(page, [300., 200.])
}
fn one(opens: bool) -> (Selection, TestUi<Page>) {
    let chosen = Selection::new();
    let page = page((&chosen).into(), opens, false);
    (chosen, page)
}
fn names(t: &TestUi<Page>) -> String {
    let rows = t.read(|p| {
        p.state
            .rows()
            .with(|r| r.iter().map(|f| f.name.clone()).collect::<Vec<_>>())
    });
    assert!(rows.iter().all(|name| t.has(name.as_str())));
    rows.join(" ")
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.update(std::mem::take))
}
fn active(t: &TestUi<Page>) -> String {
    let row = t.read(|p| p.chosen.active());
    let file = row.and_then(|row| t.read(|p| p.files.find(row)));
    file.map_or(String::new(), |file| file.name.clone())
}
fn press(t: &mut TestUi<Page>, key: Key) -> String {
    t.key(key);
    active(t)
}

#[test]
fn right_and_left_open_close_and_move() {
    let (_, mut t) = one(false);
    assert_eq!(names(&t), "Alpha Beta Empty");
    t.key(Key::Tab);
    assert_eq!(press(&mut t, Key::Down), "Alpha");
    assert_eq!(press(&mut t, Key::Right), "Alpha");
    assert_eq!(names(&t), "Alpha Apple Berry Beta Empty");
    assert_eq!(press(&mut t, Key::Right), "Apple");
    assert_eq!(press(&mut t, Key::Right), "Apple");
    assert_eq!(press(&mut t, Key::Down), "Berry");
    press(&mut t, Key::Right);
    assert_eq!(press(&mut t, Key::Right), "Blueberry");
    let item = t.find((Role::TreeItem, "Blueberry"));
    assert_eq!((item.expanded, item.selected), (None, Some(true)));
    assert_eq!(press(&mut t, Key::Left), "Berry");
    assert_eq!(press(&mut t, Key::Left), "Berry");
    assert_eq!(names(&t), "Alpha Apple Berry Beta Empty");
    assert_eq!(press(&mut t, Key::Left), "Alpha");
    assert_eq!(t.find((Role::TreeItem, "Alpha")).expanded, Some(true));
    // Berry stays open while Alpha is closed.
    t.read(|p| p.state.set_open(2, true));
    press(&mut t, Key::Left);
    assert_eq!(names(&t), "Alpha Beta Empty");
    press(&mut t, Key::Enter);
    assert_eq!(names(&t), "Alpha Apple Berry Blueberry Beta Empty");
    // An empty folder opens, and nothing is in it.
    assert_eq!(press(&mut t, Key::End), "Empty");
    press(&mut t, Key::Right);
    assert_eq!(press(&mut t, Key::Right), "Empty");
    assert_eq!(t.find((Role::TreeItem, "Empty")).expanded, Some(true));
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
/// The place of the mark of a row.
fn mark(t: &TestUi<Page>, name: &str) -> [f32; 2] {
    let text = t.find(name).rect;
    [text[0] - 10., text[1] + text[3] / 2.]
}
#[test]
fn the_mark_opens_without_choosing() {
    let (chosen, mut t) = one(true);
    t.click("Beta");
    let at = mark(&t, "Alpha");
    t.click_at(at);
    t.click_at(at);
    assert_eq!(
        (names(&t).as_str(), active(&t).as_str()),
        ("Alpha Beta Empty", "Beta")
    );
    assert_eq!(log(&t), "");
    t.click_at(at);
    // Each level is further to the right.
    assert_eq!(t.find("Apple").rect[0] - t.find("Alpha").rect[0], 16.);
    // A row without a mark is chosen there.
    let at = mark(&t, "Apple");
    t.click_at(at);
    assert_eq!(active(&t), "Apple");
    // The chosen row goes, so the node around it is chosen.
    let at = mark(&t, "Alpha");
    t.click_at(at);
    assert_eq!(active(&t), "Alpha");
    chosen.clear();
    t.double_click("Alpha");
    assert_eq!(
        (log(&t).as_str(), names(&t).as_str()),
        ("Alpha", "Alpha Beta Empty")
    );
    t.key(Key::Enter);
    assert_eq!(log(&t), "Alpha");
}
#[test]
fn a_double_click_opens_a_node_without_a_listener() {
    let (_, mut t) = one(false);
    t.double_click("Alpha");
    assert_eq!(names(&t), "Alpha Apple Berry Beta Empty");
}
#[test]
fn typing_searches_what_shows() {
    let (_, mut t) = one(false);
    t.click("Alpha");
    assert_eq!(press(&mut t, Key::Char('b')), "Beta");
    t.advance(Duration::from_secs(2));
    t.key(Key::Home);
    t.key(Key::Right);
    assert_eq!(press(&mut t, Key::Char('b')), "Berry");
    assert_eq!(press(&mut t, Key::Char('b')), "Beta");
    t.advance(Duration::from_secs(2));
    press(&mut t, Key::Char('b'));
    assert_eq!(press(&mut t, Key::Char('e')), "Berry");
    assert_eq!(press(&mut t, Key::Char('t')), "Beta");
}
#[test]
fn the_application_can_refuse_and_uncover() {
    let mut t = page((&Selection::new()).into(), false, true);
    t.click("Alpha");
    t.key(Key::Right);
    assert_eq!(
        (log(&t).as_str(), names(&t).as_str()),
        ("0 true", "Alpha Beta Empty")
    );
    t.update(|p, cx| {
        let row = p.state.uncover(&3).expect("it exists");
        let RowSelection::One(chosen) = &p.chosen else {
            unreachable!()
        };
        chosen.set(Some(row));
        cx.reveal_row(&p.list, row);
    });
    t.settle();
    assert_eq!(active(&t), "Blueberry");
    let mut open = t.read(|p| p.state.open_nodes());
    open.sort_unstable();
    assert_eq!(open, [0, 2]);
    t.read(|p| p.state.replace_open([]));
    t.settle();
    assert_eq!(names(&t), "Alpha Beta Empty");
}
#[test]
fn nodes_can_come_move_and_go() {
    let many = MultiSelection::new();
    let mut t = page((&many).into(), false, false);
    t.read(|p| p.state.replace_open([0, 2]));
    t.settle();
    t.click("Apple");
    t.key(Key::Down.with_shift());
    t.window().set_modifiers(Default::default());
    assert_eq!(many.len(), 2);
    // Beta gets a node, so it has a mark now.
    t.read(|p| p.files.push(file(9, Some(4), "New")));
    t.settle();
    assert_eq!(t.find((Role::TreeItem, "Beta")).expanded, Some(false));
    let at = mark(&t, "Beta");
    t.click_at(at);
    assert_eq!(names(&t), "Alpha Apple Berry Blueberry Beta New Empty");
    let berry = t.read(|p| p.files.position(p.files.with(|f| crate::Row::id(&f[4]))));
    t.read(|p| p.files.remove(berry.expect("it is there")));
    t.settle();
    // What was in it is at the top now.
    assert_eq!(names(&t), "Alpha Apple Beta New Blueberry Empty");
    assert_eq!(many.len(), 1);
    // A circle does not show, and nothing hangs.
    t.read(|p| {
        p.files.push(file(20, Some(21), "Snake"));
        p.files.push(file(21, Some(20), "Tail"));
        assert!(p.state.uncover(&20).is_some());
    });
    t.settle();
    assert!(!t.has("Snake"));
}

/// A tree of a list that a filter made, in which nobody can choose the folders.
struct Filtered {
    state: TreeState<File, u32>,
    chosen: Selection,
}
impl View for Filtered {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let content = |ui: &mut RowUi<'_, Self, File>| {
            ui.text(|_, file, out| out.push(&file.name));
        };
        ui.add(
            tree(&self.state, content)
                .selection(&self.chosen)
                .selectable_by(|file| !file.is_folder)
                .search_by(|file| file.name.clone()),
        );
    }
}
#[test]
fn a_tree_can_show_a_derived_list_and_skip_nodes() {
    let folder = |id, parent, name: &str| File {
        is_folder: true,
        ..file(id, parent, name)
    };
    let files = ListValue::from([
        folder(0, None, "Alpha"),
        file(1, Some(0), "Apple"),
        folder(2, Some(0), "Berries"),
        file(3, Some(2), "Blueberry"),
        file(4, None, "Zebra"),
    ]);
    let hides = Value::new(false);
    let shown = {
        let hides = hides.clone();
        files.derive_list(move |rows| rows.retain(|file| !hides.get() || file.id != 1))
    };
    let state = TreeState::new(&shown, |f| f.id, |f| f.parent);
    state.replace_open([0, 2]);
    let chosen = Selection::new();
    let view = Filtered {
        state: state.clone(),
        chosen: chosen.clone(),
    };
    let mut t = TestUi::new(view, [300., 200.]);
    let now = move || {
        let file = chosen.get().and_then(|id| files.find(id));
        file.map(|file| file.name.clone()).unwrap_or_default()
    };
    t.click("Alpha");
    assert_eq!(now(), "");
    t.key(Key::Down);
    assert_eq!(now(), "Apple");
    t.key(Key::Down);
    assert_eq!(now(), "Blueberry");
    // Both nodes around it cannot be chosen.
    t.key(Key::Left);
    assert_eq!(now(), "Blueberry");
    // Typing goes past them too.
    t.key(Key::Char('a'));
    assert_eq!(now(), "Apple");
    hides.set(true);
    t.settle();
    assert!(!t.has("Apple"));
    assert_eq!(now(), "Blueberry");
    // The chosen row goes with its folder.
    state.set_open(0, false);
    t.settle();
    assert_eq!(now(), "Zebra");
}
