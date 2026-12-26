//! Behavior of RXUI 0.2 that stays and that no other test covers.
use crate::{
    Cursor, ElementRef, Find, Key, KeyEvent, ListValue, PointerButton, Role, ScrollHandle,
    Selection, TestUi, Ui, Value, View, theme,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Build = Box<dyn Fn(&mut Ui<'_, Page>)>;
struct Page {
    log: Rc<RefCell<Vec<String>>>,
    /// Something that a test changes.
    state: Value<u32>,
    build: Build,
}
impl Page {
    fn say(&self, what: impl Into<String>) {
        self.log.borrow_mut().push(what.into());
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| (self.build)(ui));
    }
}
fn page(build: impl Fn(&mut Ui<'_, Page>) + 'static) -> TestUi<Page> {
    let page = Page {
        log: Rc::default(),
        state: Value::new(0),
        build: Box::new(build),
    };
    TestUi::new(page, [400., 300.])
}
fn take(t: &TestUi<Page>) -> String {
    t.read(|page| page.log.take().join(", "))
}
fn set(t: &mut TestUi<Page>, state: u32) {
    t.update(|page, _| page.state.set(state));
    t.settle();
}
fn press(t: &mut TestUi<Page>, button: PointerButton) {
    t.window().pointer_pressed(button);
    t.settle();
}
fn release(t: &mut TestUi<Page>, button: PointerButton) {
    t.window().pointer_released(button);
    t.settle();
}

#[test]
fn only_the_first_button_clicks_and_moves_the_focus() {
    let mut t = page(|ui| {
        ui.row()
            .on_pointer_down(|this, e, _| this.say(format!("{:?}", e.button.unwrap())))
            .show(|ui| {
                ui.button("one").on_click(|this, _| this.say("click"));
            });
    });
    t.hover("one");
    use PointerButton::{Back, Forward, Middle, Primary, Secondary};
    for button in [Secondary, Middle, Back, Forward] {
        press(&mut t, button);
        release(&mut t, button);
    }
    assert_eq!(take(&t), "Secondary, Middle, Back, Forward");
    assert!(t.focused().is_none());
    press(&mut t, Primary);
    release(&mut t, Primary);
    assert_eq!(take(&t), "Primary, click");
}

#[test]
fn a_double_click_needs_one_place_and_a_short_time() {
    let mut t = page(|ui| {
        ui.block()
            .height(100.)
            .key("area")
            .on_click(|this, _| this.say("click"))
            .on_double_click(|this, _| this.say("double"));
    });
    // Time before the click, and its place.
    let mut click = |after: u64, x: f32| {
        t.advance(Duration::from_millis(after));
        t.window().pointer_moved([x, 50.]);
        press(&mut t, PointerButton::Primary);
        release(&mut t, PointerButton::Primary);
        take(&t)
    };
    assert_eq!(click(1000, 10.), "click");
    assert_eq!(click(600, 10.), "click");
    assert_eq!(click(100, 50.), "click");
    assert_eq!(click(100, 52.), "click, double");
    // The third one is no second double click, and the fourth neither.
    assert_eq!(click(100, 52.), "click");
    assert_eq!(click(100, 52.), "click");
}

#[test]
fn a_double_click_opens_the_row_under_both_clicks() {
    let rows = ListValue::from_iter(0..20);
    let mut t = page(move |ui| {
        let chosen = ui.keep("chosen", Selection::new);
        ui.list(&rows, 20., |ui| {
            ui.row()
                .on_double_click(|this, row, _| this.say(format!("open {}", **row)))
                .show(|ui| {
                    ui.text(|_, row, out| write!(out, "row {}", **row));
                });
        })
        .selection(&chosen)
        .height(90.);
    });
    // Next to each other, at both sides of an edge.
    t.click_at([10., 19.]);
    t.advance(Duration::from_millis(100));
    t.window().pointer_moved([10., 21.]);
    press(&mut t, PointerButton::Primary);
    release(&mut t, PointerButton::Primary);
    assert_eq!(take(&t), "");
    // The lower half of row 4 is cut off. The first click must not move it away from the second.
    t.click_at([10., 85.]);
    t.advance(Duration::from_millis(100));
    press(&mut t, PointerButton::Primary);
    release(&mut t, PointerButton::Primary);
    assert_eq!(take(&t), "open 4");
}

#[test]
fn a_listener_can_keep_an_area_still() {
    let area = ScrollHandle::new();
    let mut t = page({
        let area = area.clone();
        move |ui| {
            ui.scroll().scroll_handle(&area).height(50.).show(|ui| {
                ui.block()
                    .height(30.)
                    .key("map")
                    .on_wheel(|_, _, cx| cx.prevent_default());
                ui.block()
                    .height(500.)
                    .key("rest")
                    .background(theme::SURFACE);
            });
        }
    });
    t.scroll(Find::key("map"), [0., 20.]);
    assert_eq!(area.offset(), [0., 0.]);
    t.scroll(Find::key("rest"), [0., 20.]);
    assert_eq!(area.offset(), [0., 20.]);
}

#[test]
fn an_area_moves_back_when_its_content_gets_smaller() {
    let area = ScrollHandle::new();
    let mut t = page({
        let area = area.clone();
        move |ui| {
            ui.scroll().scroll_handle(&area).height(50.).show(|ui| {
                ui.block()
                    .key("content")
                    .background(theme::SURFACE)
                    .bind_height(|this| if this.state.get() == 0 { 500. } else { 70. });
            });
        }
    });
    t.scroll(Find::key("content"), [0., 300.]);
    set(&mut t, 1);
    assert_eq!(area.offset(), [0., 20.]);
    // Nonsense of a device moves nothing.
    t.window().pointer_moved([5., 5.]);
    t.window().wheel([f32::NAN, f32::NAN]);
    t.settle();
    assert_eq!(area.offset(), [0., 20.]);
}

#[test]
fn the_focus_is_told_from_the_old_element_to_the_new_one() {
    let mut t = page(|ui| {
        let say = |name: &'static str| {
            move |this: &mut Page, on: bool, _: &mut crate::Cx<'_, Page>| {
                this.say(format!("{name} {on}"));
            }
        };
        ui.when(
            |this| this.state.get() == 0,
            move |_, ui| {
                ui.row().on_focus(say("group")).show(|ui| {
                    ui.button("a").on_focus(say("a"));
                    ui.button("b").on_focus(say("b"));
                });
            },
        );
        ui.button("c").on_focus(say("c"));
    });
    t.key(Key::Tab);
    assert_eq!(take(&t), "a true, group true");
    t.key(Key::Tab);
    assert_eq!(take(&t), "a false, b true");
    t.key(Key::Tab);
    assert_eq!(take(&t), "b false, group false, c true");
    // An element that has the focus and goes is no longer told, as its function is gone.
    t.key(Key::Tab.with_shift());
    take(&t);
    set(&mut t, 1);
    assert!(t.focused().is_none());
}

#[test]
fn an_element_that_goes_during_a_press_leaves_nothing_behind() {
    let mut t = page(|ui| {
        ui.part(|this, ui| {
            ui.button("press")
                .key(this.state.get())
                .on_pointer_down(|_, _, cx| cx.capture_pointer())
                .on_pointer_move(|this, _, _| this.say("move"))
                .on_pointer_up(|this, _, _| this.say("up"))
                .on_click(|this, _| this.say("click"));
        });
        ui.button("below").on_click(|this, _| this.say("below"));
    });
    t.hover("press");
    press(&mut t, PointerButton::Primary);
    // Another button at the same place did not get the press.
    set(&mut t, 1);
    take(&t);
    release(&mut t, PointerButton::Primary);
    let told = take(&t);
    assert!(!told.contains("click"), "{told}");
    t.click("below");
    assert_eq!(take(&t), "below");
}

#[test]
fn a_disabled_element_loses_the_pointer_and_the_cursor() {
    let mut t = page(|ui| {
        ui.block()
            .height(40.)
            .key("knob")
            .cursor(Cursor::ColumnResize)
            .bind_disabled(|this| this.state.get() == 1)
            .on_pointer_down(|_, _, cx| cx.capture_pointer())
            .on_pointer_move(|this, _, _| this.say("move"));
        ui.button("next").on_click(|this, _| this.say("next"));
    });
    t.hover(Find::key("knob"));
    press(&mut t, PointerButton::Primary);
    take(&t);
    set(&mut t, 1);
    t.window().pointer_moved([20., 20.]);
    t.settle();
    assert_eq!(take(&t), "");
    release(&mut t, PointerButton::Primary);
    t.click("next");
    assert_eq!(take(&t), "next");
}

#[test]
fn a_composition_goes_on_in_a_text_from_elsewhere() {
    let text = Value::new("abc".to_owned());
    let mut t = page({
        let text = text.clone();
        move |ui| {
            ui.text_input(&text)
                .placeholder("Name")
                .bind_disabled(|this| this.state.get() == 1);
        }
    });
    t.click(Role::TextInput);
    t.key(Key::End);
    t.window().composition_changed("ni", 2);
    t.settle();
    text.set("boats".to_owned());
    t.settle();
    // The keys belong to the input method until it is done.
    t.key(Key::Backspace);
    assert_eq!(text.get(), "boats");
    t.window().text_committed("你");
    assert_eq!(text.get(), "boats你");
    t.key(Key::Backspace);
    t.key(Key::Backspace);
    assert_eq!(text.get(), "boat");
    // A place outside of the text, and one inside of a character.
    t.window().composition_changed("你好", 100);
    t.window().composition_changed("你好", 1);
    t.settle();
    t.window().text_committed("你好");
    assert_eq!(text.get(), "boat你好");
    // A disabled input takes nothing, and its unfinished text is gone.
    t.window().composition_changed("ma", 2);
    set(&mut t, 1);
    assert!(!t.window().text_committed("妈"));
    set(&mut t, 0);
    assert_eq!(text.get(), "boat你好");
    assert_eq!(t.find(Role::TextInput).text, "boat你好");
}

#[test]
fn characters_of_several_parts_are_deleted_as_one() {
    let text = Value::new("e\u{301}👩‍👩‍👧‍👦!".to_owned());
    let mut t = page({
        let text = text.clone();
        move |ui| {
            ui.text_input(&text);
        }
    });
    t.click(Role::TextInput);
    t.key(Key::End);
    t.key(Key::Backspace);
    t.key(Key::Backspace);
    assert_eq!(text.get(), "e\u{301}");
    t.key(Key::Backspace);
    assert_eq!(text.get(), "");
}

#[test]
fn a_placeholder_is_gone_while_a_text_is_composed() {
    let mut t = page(|ui| {
        let text = ui.keep("text", || Value::new(String::new()));
        ui.text_input(&text).placeholder("W");
    });
    t.click(Role::TextInput);
    let glyphs = |t: &mut TestUi<Page>| t.picture(1.);
    let before = glyphs(&mut t);
    t.window().composition_changed(" ", 1);
    t.settle();
    let composing = glyphs(&mut t);
    assert_ne!(before, composing);
    t.window().composition_changed("", 0);
    t.settle();
    assert_eq!(glyphs(&mut t), before);
}

#[test]
fn a_shortcut_runs_once_for_a_held_key_and_not_for_other_modifiers() {
    let save = Key::Char('s').with_command();
    let mut t = page(move |ui| {
        ui.column()
            .on_shortcut(save, |this, _| this.say("save"))
            .show(|ui| {
                ui.button("one");
            });
    });
    t.click("one");
    t.key(save);
    t.key(KeyEvent {
        is_repeat: true,
        ..save
    });
    t.key(save.with_shift());
    t.key(Key::Char('s'));
    assert_eq!(take(&t), "save");
}

#[test]
fn a_ring_shows_only_after_a_key() {
    let mut t = page(|ui| {
        ui.button("one");
        ui.button("two");
    });
    t.window().pointer_left();
    let plain = t.picture(1.);
    t.click("one");
    t.window().pointer_left();
    t.settle();
    assert_eq!(t.picture(1.), plain, "a click shows no ring");
    t.key(Key::Tab);
    assert_ne!(t.picture(1.), plain);
}

#[test]
fn a_popup_is_not_cut_by_the_area_around_its_anchor() {
    let mut t = page(|ui| {
        ui.scroll().height(40.).show(|ui| {
            let open = ui.keep("open", || Value::new(true));
            ui.button("menu");
            ui.popup(&open, |_, ui| {
                ui.block().width(80.).height(120.).key("content");
            });
            ui.block().height(500.);
        });
    });
    t.settle();
    let content = t.find(Find::key("content"));
    assert_eq!(content.rect, content.visible);
    assert!(content.rect[1] + content.rect[3] > 40.);
}

#[test]
fn a_window_that_is_resized_runs_no_view() {
    let mut t = page(|ui| {
        ui.part(|_, ui| {
            ui.label("a text that is long enough for two lines").wrap();
        });
    });
    let high = t.find(Role::Label).rect[3];
    t.window().resize([120., 300.], 1.);
    let frame = t.frame();
    assert_eq!((frame.parts, frame.bindings), (0, 0));
    assert!(t.find(Role::Label).rect[3] > high);
}

#[test]
fn a_pasted_text_fits_the_kind_of_its_input() {
    let (line, area) = (Value::new(String::new()), Value::new(String::new()));
    let mut t = page({
        let (line, area) = (line.clone(), area.clone());
        move |ui| {
            ui.text_input(&line);
            ui.text_area(&area);
        }
    });
    t.copy("a\r\nb\tc\u{7}\r\n");
    for role in [Role::TextInput, Role::TextArea] {
        t.click(role);
        t.key(Key::Char('v').with_command());
    }
    assert_eq!(line.get(), "a b c");
    assert_eq!(area.get(), "a\nb\tc\n");
}

#[test]
fn enter_belongs_to_an_input_method_before_it_submits() {
    let mut t = page(|ui| {
        let text = ui.keep("text", || Value::new(String::new()));
        ui.text_input(&text).on_submit(|this, _| this.say("submit"));
    });
    t.click(Role::TextInput);
    t.window().composition_changed("ni", 2);
    t.key(Key::Enter);
    assert_eq!(take(&t), "");
    t.window().text_committed("你");
    t.key(Key::Enter);
    assert_eq!(take(&t), "submit");
}

#[test]
fn a_disabled_button_with_the_focus_ignores_keys() {
    let mut t = page(|ui| {
        ui.button("save")
            .bind_disabled(|this| this.state.get() == 1)
            .on_click(|this, _| this.say("click"));
        ui.button("next");
    });
    t.key(Key::Tab);
    t.key(Key::Char(' '));
    // A held key is one click.
    t.key(KeyEvent {
        is_repeat: true,
        ..Key::Enter.into()
    });
    assert_eq!(take(&t), "click");
    set(&mut t, 1);
    t.key(Key::Char(' '));
    t.key(Key::Enter);
    assert_eq!(take(&t), "");
    // Tab goes on from its place, and does not come back to it.
    t.key(Key::Tab);
    assert_eq!(t.focused().unwrap().text, "next");
    t.key(Key::Tab.with_shift());
    assert_eq!(t.focused().unwrap().text, "next");
}

#[test]
fn a_dialog_keeps_keys_clicks_and_the_wheel_from_the_page() {
    let area = ScrollHandle::new();
    let open = Value::new(None::<u32>);
    let mut t = page({
        let (area, open) = (area.clone(), open.clone());
        move |ui| {
            ui.scroll()
                .scroll_handle(&area)
                .height(300.)
                .on_shortcut(Key::F(5), |this, _| this.say("reload"))
                .show(|ui| {
                    ui.button("behind").on_click(|this, _| this.say("behind"));
                    ui.block().height(900.).background(theme::SURFACE);
                });
            ui.dialog(&open, |_, _, ui| {
                ui.button("inside");
            });
        }
    });
    t.click("behind");
    t.key(Key::F(5));
    assert_eq!(take(&t), "behind, reload");
    open.set(Some(1));
    t.settle();
    t.key(Key::F(5));
    let behind = t.find("behind").center();
    t.window().pointer_moved(behind);
    t.window().wheel([0., 50.]);
    t.click_at(behind);
    assert_eq!((take(&t).as_str(), area.offset()), ("", [0., 0.]));
}

#[test]
fn all_listeners_of_one_element_run_in_order() {
    let mut t = page(|ui| {
        ui.column()
            .on_pointer_down(|this, _, _| this.say("around"))
            .show(|ui| {
                ui.button("target")
                    .on_pointer_down(|this, _, cx| {
                        this.say("down 1");
                        cx.stop_propagation();
                    })
                    .on_pointer_down(|this, _, _| this.say("down 2"))
                    .on_click(|this, _| this.say("click 1"))
                    .on_click(|this, _| this.say("click 2"));
            });
    });
    t.click("target");
    assert_eq!(take(&t), "down 1, down 2, click 1, click 2");
}

#[test]
fn a_card_in_a_popup_belongs_to_it() {
    let open = Value::new(true);
    let mut t = page({
        let open = open.clone();
        move |ui| {
            ui.button("menu");
            ui.popup(&open, |_, ui| {
                ui.label("target");
                ui.hover_card(|_, ui| {
                    ui.button("inside").on_click(|this, _| this.say("inside"));
                });
            });
        }
    });
    t.hover("target");
    t.advance(Duration::from_secs(1));
    t.click("inside");
    assert_eq!((take(&t).as_str(), open.get()), ("inside", true));
    t.click_at([390., 290.]);
    assert!(!open.get());
}

#[test]
fn an_element_is_revealed_in_all_areas_around_it() {
    let target = ElementRef::new();
    let mut t = page({
        let target = target.clone();
        move |ui| {
            ui.scroll().height(100.).show(|ui| {
                ui.block().height(300.);
                ui.scroll().height(80.).show(|ui| {
                    ui.block().height(200.);
                    ui.button("far").reference(&target);
                });
                ui.block().height(300.);
            });
        }
    });
    assert!(!t.has("far"));
    t.update(|_, cx| cx.reveal(&target));
    t.settle();
    let far = t.find("far");
    assert_eq!(far.rect, far.visible);
}
