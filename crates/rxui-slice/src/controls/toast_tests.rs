//! Messages in the corner: their time, their buttons and what is behind them.
use super::{Toast, Tone, toasts};
use crate::{Key, ListValue, Role, Row, RowId, TestUi, Ui, Value, View};
use std::time::Duration;

struct Page {
    messages: ListValue<Toast>,
    log: Value<String>,
    refuses: bool,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.stack().fill_width().fill_height().show(|ui| {
            ui.column().fill_width().fill_height().show(|ui| {
                ui.button("Save").on_click(|this, cx| {
                    let undo = cx.listener(|this: &mut Self, (), _| this.log.set("undo".into()));
                    this.messages.push(Toast::new("Saved").action("Undo", undo));
                });
                ui.spacer();
                ui.button("Behind")
                    .fill_width()
                    .on_click(|this, _| this.log.set("behind".into()));
            });
            let mut shown = toasts(&self.messages);
            if self.refuses {
                shown = shown.on_propose(ui.listener(|this, _: RowId, _| {
                    this.log.set("asked".into());
                }));
            }
            ui.add(shown);
        });
    }
}
fn page(refuses: bool) -> TestUi<Page> {
    let page = Page {
        messages: ListValue::new(),
        log: Value::default(),
        refuses,
    };
    TestUi::new(page, [600., 300.])
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.update(std::mem::take))
}
const SECOND: Duration = Duration::from_secs(1);

#[test]
fn a_message_goes_after_its_time_unless_somebody_looks_at_it() {
    let mut t = page(false);
    t.click("Save");
    t.advance(4 * SECOND);
    assert!(t.has("Saved"));
    t.advance(2 * SECOND);
    assert!(!t.has("Saved") && t.read(|p| p.messages.is_empty()));
    t.click("Save");
    t.hover("Saved");
    t.advance(20 * SECOND);
    assert!(t.has("Saved"));
    t.hover("Save");
    t.advance(4 * SECOND);
    assert!(t.has("Saved"));
    // The focus keeps it too, and Tab reaches it after the page.
    for _ in 0..2 {
        t.key(Key::Tab);
    }
    assert_eq!(t.focused().map(|e| e.name).as_deref(), Some("Undo"));
    t.advance(20 * SECOND);
    assert!(t.has("Saved"));
    t.key(Key::Enter);
    assert_eq!((log(&t).as_str(), t.has("Saved")), ("undo", false));
    t.update(|p, _| {
        let failed = Toast::new("Failed").tone(Tone::Danger);
        p.messages
            .push(failed.description("The disk is full").timeout(None));
    });
    t.settle();
    t.advance(100 * SECOND);
    assert!(t.has("The disk is full"));
    t.click((Role::Button, "Dismiss"));
    assert!(!t.has("Failed"));
}
#[test]
fn the_last_message_is_in_the_corner_and_the_page_stays_usable() {
    let mut t = page(false);
    t.read(|p| p.messages.extend(["First", "Second"].map(Toast::new)));
    t.settle();
    let [first, second] = ["First", "Second"].map(|name| t.find((Role::Group, name)).rect);
    assert_eq!([second[0] + second[2], second[1] + second[3]], [584., 284.]);
    assert_eq!((second[2], second[1] - first[1] - first[3]), (360., 8.));
    // Between and beside the messages, the page gets the pointer.
    t.click_at([100., 290.]);
    assert_eq!(log(&t), "behind");
    t.click_at([500., 294.]);
    assert_eq!(log(&t), "behind");
    t.resize([200., 300.]);
    let narrow = t.find((Role::Group, "Second")).rect;
    assert_eq!([narrow[0], narrow[2]], [16., 168.]);
}
#[test]
fn a_screen_reader_gets_each_new_message_once() {
    let mut t = page(false);
    let said = |t: &TestUi<Page>| t.find(Role::Status).name;
    t.click("Save");
    assert_eq!(said(&t), "Saved");
    t.click("Save");
    assert_eq!(said(&t), "Saved ");
    t.read(|p| {
        p.messages
            .push(Toast::new("Sent").description("To three people"));
        let first = p.messages.with(|all| Row::id(&all[0]));
        p.messages.take(first);
    });
    t.settle();
    assert_eq!(said(&t), "Sent To three people");
    t.click(crate::Find::from((Role::Button, "Dismiss")).nth(0));
    assert_eq!(said(&t), "Sent To three people");
}
#[test]
fn the_application_can_keep_a_message() {
    let mut t = page(true);
    t.click("Save");
    t.advance(6 * SECOND);
    assert_eq!((log(&t).as_str(), t.has("Saved")), ("asked", true));
    t.click((Role::Button, "Dismiss"));
    assert_eq!((log(&t).as_str(), t.has("Saved")), ("asked", true));
}
#[test]
fn a_long_text_wraps() {
    let mut t = page(false);
    let long = "words ".repeat(40);
    t.read(|p| {
        p.messages
            .push(Toast::new("Failed").description(long.trim()))
    });
    t.settle();
    let text = t.find(long.trim()).rect;
    assert!(text[2] < 340. && text[3] > 60., "{text:?}");
}
