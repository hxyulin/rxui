use crate::{
    Align, ElementRef, Find, Key, KeyEvent, ListValue, Role, TestUi, Ui, Value, View, derive,
    scene::Color,
};

/// A page with a menu that opens a dialog, which opens another one and has a popup.
#[derive(Default)]
struct Page {
    menu: Value<bool>,
    /// The name that the dialog edits.
    dialog: Value<Option<String>>,
    second: Value<Option<u32>>,
    choices: Value<bool>,
    text: Value<String>,
    refuses: Value<bool>,
    has_opener: Value<bool>,
    log: Value<Vec<String>>,
    behind: ElementRef,
}
impl Page {
    fn note(&self, what: &str) {
        self.log.update(|l| l.push(what.into()));
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .gap(4.)
            .fill()
            .background(Color::theme(1))
            .on_key(|this, e, _| this.note(&format!("{:?}", e.key)))
            .on_wheel(|this, _, _| this.note("wheel"))
            .on_click(|this, _| this.note("click"))
            .show(|ui| {
                ui.when(
                    |this| this.has_opener.get(),
                    |_, ui| {
                        ui.button("edit")
                            .on_click(|this, _| this.dialog.set(Some("one".into())));
                    },
                );
                ui.text_input(&self.text)
                    .placeholder("behind")
                    .reference(&self.behind);
                ui.button("menu").on_click(|this, _| this.menu.set(true));
                ui.popup(&self.menu, |_, ui| {
                    let first = focus_first(ui);
                    ui.button("open").reference(&first).on_click(|this, _| {
                        this.menu.set(false);
                        this.dialog.set(Some("one".into()));
                    });
                });
                ui.dialog(&self.dialog, |this, name, ui| {
                    ui.column()
                        .width(200.)
                        .padding(8.)
                        .background(Color::theme(2))
                        .show(|ui| {
                            ui.label(format!("Edit {name}"));
                            ui.button("choose")
                                .on_click(|this, _| this.choices.set(true));
                            ui.popup(&this.choices, |_, ui| {
                                let first = focus_first(ui);
                                ui.button("choice")
                                    .reference(&first)
                                    .on_click(|this, _| this.choices.set(false));
                            });
                            ui.text_input(&this.text).placeholder("inside");
                            ui.button("next")
                                .on_click(|this, _| this.second.set(Some(1)));
                            ui.button("save")
                                .default_button()
                                .bind_disabled(|this| this.text.with(|t| t == "bad"))
                                .on_click(|this, _| {
                                    this.note("save");
                                    this.dialog.set(None);
                                });
                        });
                })
                .on_close_request(|this, cx| {
                    this.note("close?");
                    if this.refuses.get() {
                        cx.prevent_default();
                    }
                });
                ui.dialog(&self.second, |_, n, ui| {
                    ui.label(format!("Second {n}"));
                    ui.button("fine")
                        .default_button()
                        .on_click(|this, _| this.second.set(None));
                });
            });
    }
}
/// Gives the focus to the element with the reference, as a menu does.
fn focus_first(ui: &mut Ui<'_, Page>) -> ElementRef {
    let first = ui.keep("first", ElementRef::new);
    let element = first.clone();
    ui.on_mount(move |_, cx| cx.focus(&element));
    first
}
fn page() -> TestUi<Page> {
    let page = Page {
        has_opener: Value::new(true),
        ..Page::default()
    };
    TestUi::new(page, [400., 300.])
}
fn log(t: &TestUi<Page>) -> String {
    t.read(|p| p.log.update(std::mem::take).join(" "))
}
/// The text or placeholder of the focused element.
fn focus<V: View>(t: &TestUi<V>) -> String {
    t.focused().map_or("-".into(), |e| match e.text.is_empty() {
        true if e.placeholder.is_empty() => format!("{:?}", e.role),
        true => e.placeholder,
        false => e.text,
    })
}

#[test]
fn a_dialog_is_in_the_middle_and_above_everything() {
    let mut t = page();
    t.click("edit");
    let dialog = t.find(Role::Dialog);
    assert_eq!(dialog.rect, [0., 0., 400., 300.]);
    let title = t.find("Edit one");
    assert_eq!(title.rect[0], 108.);
    let bottom = t.find("save").rect;
    let below = 300. - (bottom[1] + bottom[3]);
    assert!((title.rect[1] - below).abs() <= 1., "{title:?} {bottom:?}");
    log(&t);
    // A press beside it does nothing, and neither does anything behind it.
    t.click_at([20., 20.]);
    assert!(t.has("Edit one") && t.has("behind"));
    assert!(!t.scroll(Role::Dialog, [0., 50.]));
    assert_eq!(log(&t), "");
    assert_eq!(focus(&t), "inside");
    // It follows the size of the window.
    t.resize([600., 300.]);
    assert_eq!(t.find("Edit one").rect[0], 208.);
}
#[test]
fn the_focus_stays_in_a_dialog_and_returns() {
    let mut t = page();
    t.key(Key::Tab);
    assert_eq!(focus(&t), "edit");
    t.key(Key::Enter);
    log(&t);
    let mut order = vec![focus(&t)];
    for _ in 0..4 {
        t.key(Key::Tab);
        order.push(focus(&t));
    }
    assert_eq!(order, ["inside", "next", "save", "choose", "inside"]);
    t.key(Key::Tab.with_shift());
    assert_eq!(focus(&t), "choose");
    // Keys in it do not reach the elements around the place where it is written.
    t.key(Key::Down);
    assert_eq!(log(&t), "");
    assert!(t.key(Key::Escape));
    assert_eq!(log(&t), "close?");
    assert!(!t.has(Role::Dialog));
    assert_eq!(focus(&t), "edit");
}
#[test]
fn a_dialog_can_refuse_to_close() {
    let mut t = page();
    t.click("edit");
    t.read(|p| p.refuses.set(true));
    log(&t);
    assert!(t.key(Key::Escape));
    assert!(t.has("Edit one"));
    t.read(|p| p.refuses.set(false));
    t.key(Key::Escape);
    assert!(!t.has("Edit one"));
    assert_eq!(log(&t), "close? close?");
}
#[test]
fn a_dialog_above_a_dialog_gives_the_focus_back_to_it() {
    let mut t = page();
    t.click("edit");
    t.click("next");
    assert_eq!(focus(&t), "Dialog");
    t.key(Key::Tab);
    assert_eq!(focus(&t), "fine");
    t.key(Key::Tab);
    assert_eq!(focus(&t), "fine");
    // Escape only means the one in front.
    t.key(Key::Escape);
    assert!(t.has("Edit one") && !t.has("Second 1"));
    assert_eq!(focus(&t), "next");
    // If both close together, the focus goes back to where the first one was opened.
    t.click("next");
    t.read(|p| {
        p.dialog.set(None);
        p.second.set(None);
    });
    t.settle();
    assert_eq!(focus(&t), "edit");
}
#[test]
fn a_popup_in_a_dialog_closes_first() {
    let mut t = page();
    t.click("edit");
    t.click("choose");
    assert_eq!(focus(&t), "choice");
    log(&t);
    t.key(Key::Escape);
    assert!(!t.has("choice") && t.has("Edit one"));
    assert_eq!((log(&t).as_str(), &*focus(&t)), ("", "choose"));
    // A press beside it closes the popup, but not the dialog.
    t.click("choose");
    t.click_at([5., 295.]);
    assert!(!t.has("choice") && t.has("Edit one"));
}
#[test]
fn a_popup_below_a_dialog_stays_below() {
    let mut t = page();
    t.read(|p| p.second.set(Some(1)));
    t.settle();
    t.read(|p| p.menu.set(true));
    t.settle();
    let texts = t.texts();
    let at = |s: &str| texts.iter().position(|t| t == s).unwrap();
    assert!(at("open") < at("Second 1"), "{texts:?}");
    // Escape belongs to the dialog.
    t.key(Key::Escape);
    assert!(t.has("open") && !t.has("Second 1"));
}
#[test]
fn the_focus_returns_from_a_dialog_that_a_menu_opened() {
    let mut t = page();
    t.key(Key::Tab);
    t.key(Key::Tab);
    t.key(Key::Tab);
    assert_eq!(focus(&t), "menu");
    t.key(Key::Enter);
    assert_eq!(focus(&t), "open");
    t.key(Key::Enter);
    assert!(t.has("Edit one") && !t.has("open"));
    assert_eq!(focus(&t), "inside");
    t.key(Key::Escape);
    assert_eq!(focus(&t), "menu");
}
#[test]
fn elements_with_the_focus_can_go_away() {
    let mut t = page();
    t.click("edit");
    // The one that opened the dialog.
    t.read(|p| p.has_opener.set(false));
    t.settle();
    t.key(Key::Escape);
    assert_eq!(focus(&t), "-");
    // The one in the dialog, because the dialog now shows another item.
    t.read(|p| p.dialog.set(Some("one".into())));
    t.settle();
    t.click("next");
    t.key(Key::Escape);
    assert_eq!(focus(&t), "next");
    t.read(|p| p.dialog.set(Some("two".into())));
    t.settle();
    assert!(t.has("Edit two"));
    assert_eq!(focus(&t), "inside");
}
#[test]
fn the_focus_for_something_behind_a_dialog_waits() {
    let mut t = page();
    t.click("edit");
    let behind = t.read(|p| p.behind.clone());
    t.update(|_, cx| cx.focus(&behind));
    assert_eq!(focus(&t), "inside");
    t.key(Key::Escape);
    assert_eq!(focus(&t), "behind");
}
#[test]
fn enter_presses_the_default_button() {
    let mut t = page();
    t.click("edit");
    log(&t);
    t.write("bad");
    assert_eq!(focus(&t), "bad");
    assert!(!t.key(Key::Enter), "the button is disabled");
    t.key(Key::Backspace);
    // A held key does not press it.
    t.key(KeyEvent {
        is_repeat: true,
        ..Key::Enter.into()
    });
    assert_eq!(log(&t), "");
    t.key(Key::Enter);
    assert_eq!(log(&t), "save");
    assert!(!t.has(Role::Dialog));
    // Another focused button gets Enter itself.
    t.click("edit");
    t.click("choose");
    t.key(Key::Escape);
    log(&t);
    t.key(Key::Enter);
    assert!(t.has("choice"));
    assert_eq!(log(&t), "");
}

struct ReadOnly {
    item: Value<Option<u32>>,
    is_closable: bool,
}
impl View for ReadOnly {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let item = self.item.clone();
        let dialog = ui.dialog(&derive(move || item.get()), |_, n, ui| {
            ui.label(format!("item {n}"));
        });
        if self.is_closable {
            dialog.on_close_request(|this, _| this.item.set(None));
        }
    }
}
#[test]
fn a_dialog_for_a_derived_value_closes_by_its_listener() {
    for is_closable in [false, true] {
        let item = Value::new(Some(1));
        let mut t = TestUi::new(ReadOnly { item, is_closable }, [200., 100.]);
        assert!(t.has("item 1"));
        assert_eq!(t.key(Key::Escape), is_closable);
        assert_eq!(t.has("item 1"), !is_closable);
    }
}

struct Submit {
    text: Value<String>,
    sent: Value<Vec<String>>,
}
impl View for Submit {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_key(|this, e, _| {
                if e.key == Key::Enter {
                    this.sent.update(|s| s.push("around".into()));
                }
            })
            .show(|ui| {
                ui.text_input(&self.text).on_submit(|this, _| {
                    let text = this.text.update(std::mem::take);
                    this.sent.update(|s| s.push(text));
                });
                ui.text_input(&self.text).key("plain").placeholder("plain");
            });
    }
}
#[test]
fn enter_submits_an_input() {
    let (text, sent) = (Value::default(), Value::new(Vec::new()));
    let mut t = TestUi::new(Submit { text, sent }, [200., 100.]);
    t.click(Find::role(Role::TextInput).nth(0));
    t.write("Hello");
    assert!(t.key(Key::Enter));
    // While an input method composes, Enter is not meant for the application.
    t.window().composition_changed("x", 1);
    t.key(Key::Enter);
    t.window().composition_changed("", 0);
    t.settle();
    assert_eq!(t.read(|v| v.sent.update(std::mem::take)), ["Hello"]);
    t.click(Find::key("plain"));
    t.key(Key::Enter);
    assert_eq!(t.read(|v| v.sent.get()), ["around"]);
}

struct Kept(Value<Option<u32>>, Value<Vec<String>>);
impl View for Kept {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let log = self.1.clone();
        let source = self.0.clone();
        ui.switch(&derive(move || source.get()), move |_, item, ui| {
            let count = ui.keep("count", || Value::new(0));
            let (name, log) = (format!("{item:?}"), log.clone());
            let (left, left_log) = (name.clone(), log.clone());
            ui.on_mount(move |_, _| log.update(|l| l.push(format!("+{name}"))));
            ui.on_unmount(move |_, _| left_log.update(|l| l.push(format!("-{left}"))));
            ui.label(count.derive(|n| format!("count {n}")));
            ui.button("add")
                .on_click(move |_, _| count.update(|n| *n += 1));
        });
    }
}
#[test]
fn another_item_has_its_own_state_and_hooks() {
    let mut t = TestUi::new(Kept(Value::new(Some(1)), Value::default()), [200., 100.]);
    t.click("add");
    assert!(t.has("count 1"));
    t.read(|v| v.0.set(Some(2)));
    t.settle();
    assert!(t.has("count 0"));
    let log = t.read(|v| v.1.get()).join(" ");
    assert_eq!(log, "+Some(1) -Some(1) +Some(2)");
}

struct Aligned(Align, Value<f32>);
impl View for Aligned {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("ab").width(70.).text_align(self.0);
        ui.label("abcdefghijkl")
            .width(70.)
            .wrap()
            .text_align(self.0);
        ui.button("ab").width(94.).text_align(self.0);
        ui.text_input(Value::new("ab".to_owned()))
            .width(82.)
            .text_align(self.0);
        ui.text_input(Value::new(String::new()))
            .width(82.)
            .placeholder("abcd")
            .text_align(self.0);
        ui.label("size")
            .font_size(&self.1)
            .line_height(self.1.derive(|s| s / 10.))
            .radius(&self.1)
            .border(&self.1)
            .border_color(Color::theme(1));
    }
}
#[test]
fn text_is_at_the_left_in_the_middle_or_at_the_right() {
    // Letters are 7 wide. The free room is 56, 0 and 56, 56, 56 and 42.
    let cases = [
        (Align::Start, [0., 0., 0., 12., 6., 6.]),
        (Align::Center, [28., 0., 28., 40., 34., 27.]),
        (Align::End, [56., 0., 56., 68., 62., 48.]),
    ];
    for (align, expected) in cases {
        let t = super::Test::new(Aligned(align, Value::new(10.)));
        let mut starts = Vec::new();
        let mut last = None;
        for s in t.screen.shown().iter().filter(|s| s.glyph != '□') {
            let line = s.rect[1];
            if last != Some(line) {
                starts.push(s.rect[0]);
            }
            last = Some(line);
        }
        assert_eq!(starts[..6], expected, "{align:?}");
    }
}
#[test]
fn sizes_of_text_and_borders_follow_values() {
    let mut t = super::Test::new(Aligned(Align::Start, Value::new(10.)));
    assert_eq!(t.rect(t.find("size"))[2..], [20., 10.]);
    t.view.read(|v| v.1.set(20.));
    t.frame();
    // The line height is a factor of the font size.
    assert_eq!(t.rect(t.find("size"))[2..], [40., 40.]);
    let e = t.find("size");
    let look = t.window.tree.style(e).look;
    assert_eq!((look.radii[0], look.borders[0]), (20., 20.));
    t.compare_with_new("another size");
}

/// A dialog with controls that Space changes.
struct Options {
    open: Value<Option<()>>,
    on: Value<bool>,
    rows: ListValue<u32>,
    saved: Value<u32>,
}
impl View for Options {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.dialog(&self.open, |this, (), ui| {
            for (name, role) in [
                ("check", Role::CheckBox),
                ("switch", Role::Switch),
                ("radio", Role::RadioButton),
                ("tool", Role::Button),
            ] {
                ui.row()
                    .pressable()
                    .on_click(|this, _| this.on.toggle())
                    .accessibility_role(role)
                    .show(|ui| {
                        ui.label(name);
                    });
            }
            ui.each(&this.rows, |row| {
                row.row()
                    .pressable()
                    .accessibility_role(Role::CheckBox)
                    .on_click(|this, _, _| this.on.toggle())
                    .show(|row| {
                        row.label("in a list");
                    });
            });
            ui.button("save")
                .default_button()
                .on_click(|this, _| this.saved.update(|n| *n += 1));
        });
    }
}
#[test]
fn enter_on_a_checkbox_presses_the_default_button() {
    let view = Options {
        open: Value::new(Some(())),
        on: Value::new(false),
        rows: ListValue::from([1]),
        saved: Value::new(0),
    };
    let mut t = TestUi::new(view, [300., 300.]);
    let state = |t: &TestUi<Options>| t.read(|o| (o.on.get(), o.saved.get()));
    for (n, name) in ["check", "switch", "radio", "in a list"].iter().enumerate() {
        let saved = n as u32;
        t.click(*name);
        assert_eq!(state(&t), (true, saved), "{name}");
        t.key(Key::Char(' '));
        assert_eq!(state(&t), (false, saved), "{name}");
        assert!(t.key(Key::Enter));
        assert_eq!(state(&t), (false, saved + 1), "{name}");
    }
    // Everything else keeps both keys.
    t.click("tool");
    t.key(Key::Tab);
    t.key(Key::Tab.with_shift());
    t.key(Key::Enter);
    assert_eq!(state(&t), (false, 4));
    t.key(Key::Char(' '));
    assert_eq!(state(&t), (true, 4));
}

#[test]
fn a_modal_keeps_the_close_shortcut_inside_the_window() {
    let close = Key::Char('w').with_command();
    let mut t = page();
    t.click("edit");
    assert!(t.key(close));
    assert!(t.has("Edit one"));
    t.click("next");
    assert!(t.key(close));
    assert!(t.has("Second 1"));
    t.key(Key::Escape);
    t.click("choose");
    assert!(t.key(close));
    assert!(t.has("choice"));
    t.key(Key::Escape);
    t.key(Key::Escape);
    assert!(t.key(close));
    assert!(t.has_quit());

    let mut t = page();
    t.click("edit");
    assert!(t.request_close());
    assert!(t.has_quit());
}
