//! Long lists: a million lines, a tree with 100,000 nodes, and rows of different heights.
use rxui::{controls::*, *};

/// Lines that a list asks for when it shows them, such as those of a large file.
struct Lines {
    count: usize,
}

impl RowSource for Lines {
    type Item = String;
    fn len(&self) -> usize {
        self.count
    }
    fn key(&self, at: usize) -> u64 {
        at as u64
    }
    fn row(&self, at: usize) -> String {
        format!(
            "{at:>9}  request {} took {} ms",
            at * 7919 % 10_000,
            at * 31 % 90
        )
    }
    fn position(&self, key: u64, _: usize) -> Option<usize> {
        let at = key as usize;
        (at < self.count).then_some(at)
    }
}

struct Node {
    id: u32,
    parent: Option<u32>,
    name: String,
}

/// 100 folders with 1000 files each. The numbers of the files start after those of the folders.
fn nodes() -> impl Iterator<Item = Node> {
    let folders = (0..100).map(|id| Node {
        id,
        parent: None,
        name: format!("folder {id}"),
    });
    let files = (0..100_000).map(|i| Node {
        id: 100 + i,
        parent: Some(i / 1000),
        name: format!("file {i}"),
    });
    folders.chain(files)
}

enum Person {
    Heading(char),
    Name(&'static str),
}

const NAMES: [&str; 12] = [
    "Ada",
    "Alan",
    "Annie",
    "Barbara",
    "Dennis",
    "Donald",
    "Edsger",
    "Frances",
    "Grace",
    "Joan",
    "John",
    "Katherine",
];

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Log,
    Tree,
    People,
}

struct Lists {
    page: Value<Page>,
    lines: LazyList<Lines>,
    log: ScrollHandle,
    tree: TreeState<Node, u32>,
    nodes: MultiSelection,
    people: ListValue<Person>,
    chosen: MultiSelection,
}

impl Lists {
    fn new() -> Self {
        let people = ListValue::new();
        let mut last = None;
        for name in NAMES {
            let first = name.chars().next();
            if first != last {
                people.extend(first.map(Person::Heading));
                last = first;
            }
            people.push(Person::Name(name));
        }
        let nodes = ListValue::from_iter(nodes());
        Self {
            page: Value::new(Page::Log),
            lines: LazyList::new(Lines { count: 1_000_000 }),
            log: ScrollHandle::new(),
            tree: TreeState::new(&nodes, |node| node.id, |node| node.parent),
            nodes: MultiSelection::new(),
            people,
            chosen: MultiSelection::new(),
        }
    }
    fn log(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .padding(8.)
            .gap(8.)
            .align(Align::Center)
            .show(|ui| {
                ui.button("Add 1000 lines")
                    .on_click(|this, _| this.lines.update(|lines| lines.count += 1000));
                ui.button("Newest line")
                    .bind_disabled(|this| this.log.is_at_end())
                    .on_click(|this, _| this.log.scroll_to_end());
                ui.spacer();
                ui.text(|this, out| write!(out, "{} lines", this.lines.with(|lines| lines.count)))
                    .color(theme::TEXT_MUTED)
                    .tabular();
            });
        ui.list(&self.lines, 18., |ui| {
            ui.text(|_, line, out| out.push(line)).monospace();
        })
        .scroll_handle(&self.log)
        .stay_at_end(true)
        .fill_height()
        .padding_x(8.)
        .accessibility_label("Log");
    }
    fn tree(&self, ui: &mut Ui<'_, Self>) {
        let nodes = tree(&self.tree, |ui| {
            ui.text(|_, node: &Row<Node>, out| out.push(&node.name))
                .fill_width();
        });
        ui.text(|this, out| write!(out, "{} selected", this.nodes.len()))
            .margin(12.)
            .color(theme::TEXT_MUTED);
        ui.add(
            nodes
                .selection(&self.nodes)
                .search_by(|node| node.name.clone()),
        )
        .fill_width()
        .fill_height()
        .accessibility_label("Files");
    }
    fn people(&self, ui: &mut Ui<'_, Self>) {
        let height = RowHeight::by(|person: &Person| match person {
            Person::Heading(_) => Size::new(40.),
            Person::Name(_) => theme::ROW_HEIGHT,
        });
        ui.list(&self.people, height, |ui| {
            ui.selectable_by(|person| matches!(person, Person::Name(_)));
            ui.text(|_, person, out| match &**person {
                Person::Heading(letter) => {
                    let mut out = out.bold();
                    write!(out, "{letter}")
                }
                Person::Name(name) => out.push(name),
            })
            .bind_height(|_, person| match &**person {
                Person::Heading(_) => Size::new(40.),
                Person::Name(_) => theme::ROW_HEIGHT,
            })
            .padding_x(theme::ROW_PADDING);
        })
        .selection(&self.chosen)
        .fill_height()
        .accessibility_label("People");
    }
}

impl View for Lists {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().show(|ui| {
            let pages = tabs(&self.page)
                .tab(Page::Log, "Log")
                .tab(Page::Tree, "Tree")
                .tab(Page::People, "People");
            ui.add(pages).fill_width().accessibility_label("Lists");
            ui.switch(&self.page, |this, page, ui| match page {
                Page::Log => this.log(ui),
                Page::Tree => this.tree(ui),
                Page::People => this.people(ui),
            })
            .fill_height();
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.lists").run(|cx| {
        let options = WindowOptions::new("Lists").size([560., 640.]);
        cx.open_window(options, &Entity::new(Lists::new()));
    })
}

#[test]
fn the_log_stays_at_its_end() {
    let mut t = TestUi::new(Lists::new(), [560., 640.]);
    t.find(Find::containing("  999999  "));
    t.click("Add 1000 lines");
    t.find(Find::containing(" 1000999  "));
    t.scroll(Role::List, [0., -400.]);
    t.click("Add 1000 lines");
    assert!(!t.has(Find::containing(" 1001999  ")));
    t.click("Newest line");
    t.find(Find::containing(" 1001999  "));
}

#[test]
fn an_open_folder_shows_its_files() {
    let mut t = TestUi::new(Lists::new(), [560., 640.]);
    t.click("Tree");
    t.click("folder 1");
    t.key(Key::Right);
    t.click("file 1000");
    t.key(Key::Down.with_shift());
    t.find("2 selected");
}

#[test]
fn headings_are_not_selected() {
    let mut t = TestUi::new(Lists::new(), [560., 640.]);
    t.click("People");
    t.click("Annie");
    t.key(Key::Down);
    assert!(t.find((Role::Option, "Barbara")).selected == Some(true));
    assert_eq!(t.warnings(), []);
}
