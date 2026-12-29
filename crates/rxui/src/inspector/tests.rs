use super::{Inspector, Page, Panel};
use crate::{
    Command, Entity, Find, Key, ListValue, MenuItem, Role, TestUi, Ui, Value, View, WindowId,
    controls::toolbar, devtools, devtools::Inspection,
};
use std::rc::Rc;

struct App {
    speed: Value<u32>,
    stop: Command,
    rows: ListValue<u32>,
}
impl View for App {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let column = ui.column().gap(4.);
        let column = column.on_command(&self.stop, |this, _| this.speed.set(0));
        column.show(|ui| {
            ui.add(toolbar(|bar| bar.item(MenuItem::command(&self.stop))));
            ui.text(|this, out| write!(out, "{} km/h", this.speed.get()))
                .key("speed");
            ui.button("Faster")
                .key("faster")
                .on_click(|this, _| this.speed.update(|speed| *speed += 1));
            ui.scroll().height(100.).show(|ui| {
                ui.each(&self.rows, |ui| {
                    ui.text(|_, row, out| write!(out, "Row {}", **row));
                });
            });
        });
    }
}
struct Test {
    t: TestUi<App>,
    panel: Entity<Panel>,
    app: WindowId,
    tool: WindowId,
}
impl Test {
    fn new(rows: u32) -> Self {
        Self::with_install(rows, devtools::install)
    }
    fn with_install(rows: u32, install: fn(Rc<dyn devtools::Tool>)) -> Self {
        let inspector = devtools::quietly(|| Rc::new(Inspector::new()));
        let panel = inspector.view.clone();
        install(inspector);
        let app = App {
            speed: Value::new(0),
            stop: Command::new("Stop"),
            rows: (0..rows).collect(),
        };
        let mut t = TestUi::new(app, [300., 200.]);
        let app = t.current();
        t.click("Faster");
        t.key(Key::Char('i').with_command().with_shift());
        let tool = t.windows().into_iter().find(|id| *id != app);
        let tool = tool.expect("the inspector is open");
        t.switch_to(tool);
        Self {
            t,
            panel,
            app,
            tool,
        }
    }
    fn chosen(&self) -> Option<String> {
        let shown = self.panel.read(|panel| panel.shown.get());
        shown.map(|shown| shown.label)
    }
    fn has_part(&self, text: &str) -> bool {
        self.t.has(Find::containing(text))
    }
    fn inspection(&self) -> Inspection {
        self.panel.read(|panel| panel.inspection.borrow().clone())
    }
}

#[test]
fn an_on_demand_inspector_knows_existing_elements_and_records_new_changes() {
    let mut test = Test::with_install(3, devtools::install_on_demand);
    test.t.click((Role::TreeItem, "label #speed"));
    assert!(test.has_part("from speed at"), "{:?}", test.t.texts());
    if std::env::var_os("RXUI_DEVTOOLS").is_none_or(|value| value != "1") {
        assert!(!test.has_part("speed.set at"));
    }
    test.t.switch_to(test.app);
    test.t.click("Faster");
    test.t.switch_to(test.tool);
    assert!(test.has_part("\"2 km/h\""));
    assert!(test.has_part("speed.set at"));
    test.t.switch_to(test.app);
    test.t.key(Key::Char('i').with_command().with_shift());
    assert_eq!(test.t.windows(), [test.app]);
    test.t.click("Faster");
    test.t.key(Key::Char('i').with_command().with_shift());
    let reopened = test
        .t
        .windows()
        .into_iter()
        .find(|id| *id != test.app)
        .unwrap();
    test.t.switch_to(reopened);
    test.t.click((Role::TreeItem, "label #speed"));
    assert!(test.has_part("\"3 km/h\""));
}

#[test]
fn the_tree_shows_why_an_element_looks_as_it_does() {
    let mut test = Test::new(3);
    test.t.click((Role::TreeItem, "label #speed"));
    assert!(test.has_part("from speed at"), "{:?}", test.t.texts());
    assert!(test.has_part(concat!(file!(), ":")));
    assert!(test.has_part("speed.set at"));

    // A ready-made control is where the application adds it.
    test.t.click((Role::TreeItem, "toolbar"));
    assert!(test.has_part(concat!(file!(), ":")), "{:?}", test.t.texts());
    test.t.click((Role::TreeItem, "label #speed"));

    // The next change shows without a hand of the user.
    test.t.switch_to(test.app);
    test.t.click("Faster");
    test.t.switch_to(test.tool);
    assert!(test.has_part("\"2 km/h\""), "{:?}", test.t.texts());
}

#[test]
fn a_picked_element_is_chosen_and_the_application_gets_no_click() {
    let mut test = Test::new(3);
    test.t.click((Role::Button, "Pick element"));
    test.t.switch_to(test.app);
    test.t.click("Faster");
    assert_eq!(test.t.read(|app| app.speed.get()), 1);
    assert_eq!(test.chosen().as_deref(), Some("button #faster"));
    test.t.click("Faster");
    assert_eq!(test.t.read(|app| app.speed.get()), 2, "the pick is over");

    test.t.switch_to(test.tool);
    test.t.click((Role::Button, "Pick element"));
    test.t.switch_to(test.app);
    test.t.key(Key::Escape);
    test.t.switch_to(test.tool);
    assert!(test.t.has("Pick element"));
}

#[test]
fn a_problem_leads_to_its_element() {
    let mut test = Test::new(500);
    test.t.click((Role::Tab, "Problems (1)"));
    test.t.click(Find::containing("it has 500 rows"));
    let page = test.panel.read(|panel| panel.page.get());
    assert_eq!(page, Page::Elements);
    assert!(test.chosen().is_some());
    assert!(test.has_part("it has 500 rows"));
}

#[test]
fn values_and_updates_name_the_code() {
    let mut test = Test::new(3);
    test.t.click((Role::Tab, "Values"));
    assert!(test.t.has("speed") && test.t.has("Value<u32>"));
    assert!(!test.has_part("Panel"), "{:?}", test.t.texts());

    test.t.click((Role::Tab, "Updates"));
    assert!(test.has_part("speed.set at"));
    let frames = |test: &Test| test.panel.read(|panel| panel.frames.len());
    let before = frames(&test);
    test.t.click((Role::Button, "Stop the list"));
    test.t.switch_to(test.app);
    test.t.click("Faster");
    assert_eq!(frames(&test), before);
    test.t.switch_to(test.tool);
    test.t.click((Role::Button, "Stop the list"));
    assert!(
        frames(&test) > before,
        "the frames of the pause come after it"
    );
}

#[test]
fn closing_leaves_nothing_behind() {
    let mut test = Test::new(3);
    test.t.click((Role::TreeItem, "label #speed"));
    test.t.switch_to(test.app);
    let marked = test.t.window().scene().draws.len();
    // The same keys close it.
    test.t.key(Key::Char('i').with_command().with_shift());
    assert_eq!(test.t.windows(), [test.app]);
    assert_eq!(test.t.window().scene().draws.len(), marked - 1);
    assert!(test.inspection().elements.is_empty());
    test.t.click("Faster");
    assert!(test.inspection().elements.is_empty());

    test.t.key(Key::Char('i').with_command().with_shift());
    assert_eq!(test.t.windows().len(), 2);
    assert!(!test.inspection().elements.is_empty());
}

#[test]
fn the_commands_of_the_application_stay_enabled() {
    let mut test = Test::new(3);
    test.t.click((Role::TreeItem, "label #speed"));
    test.t.switch_to(test.app);
    assert!(!test.t.find((Role::Button, "Stop")).is_disabled);
}

#[test]
fn unused_f6_and_escape_return_to_the_other_window() {
    let mut test = Test::new(3);
    assert!(test.t.key(Key::Escape));
    test.t.switch_to(test.app);
    assert!(test.t.requested().wants_focus);
    assert!(test.t.key(Key::F(6)));
    test.t.switch_to(test.tool);
    assert!(test.t.requested().wants_focus);
    assert!(test.t.key(Key::F(6)));
}
