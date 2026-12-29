use super::{Test, layout::Random, logged};
use crate::{
    ElementRef, Entity, Key, KeyCode, KeyEvent, ListValue, Modifiers, PointerButton, RawKeyEvent,
    Row, Ui, Value, View, scene::Color,
};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;
fn take(log: &Log) -> String {
    log.take().join(" ")
}
pub(super) fn shift(key: Key) -> KeyEvent {
    KeyEvent {
        modifiers: Modifiers {
            shift: true,
            ..Modifiers::default()
        },
        ..key.into()
    }
}
/// The text of the element that has the focus.
pub(super) fn focused<V>(t: &Test<V>) -> Option<&str> {
    let e = t.window.focused()?;
    Some(t.window.tree.texts[e as usize].as_str())
}

struct Form {
    log: Log,
    more: Value<usize>,
    second: ElementRef,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_key_capture(|this, e, cx| {
                this.log.borrow_mut().push(format!("first {:?}", e.key));
                if e.key == Key::End {
                    cx.stop_propagation();
                }
            })
            .on_key(|this, e, _| this.log.borrow_mut().push(format!("last {:?}", e.key)))
            .on_focus(|this, inside, _| this.log.borrow_mut().push(format!("focus {inside}")))
            .show(|ui| {
                ui.button("a")
                    .on_click(|this, _| this.log.borrow_mut().push("click a".into()))
                    .on_key(|_, e, cx| {
                        if e.key == Key::Tab && e.modifiers.alt {
                            cx.prevent_default();
                        }
                    });
                ui.button("no").focusable(false);
                ui.part(|this, ui| {
                    for i in 0..this.more.get() {
                        ui.button(format!("more{i}")).key(i);
                    }
                });
                ui.row().show(|ui| {
                    ui.button("b")
                        .key("b")
                        .reference(&self.second)
                        .on_focus(|this, inside, _| {
                            this.log.borrow_mut().push(format!("b {inside}"));
                        });
                    ui.block().width(9.).height(9.).focusable(true);
                });
            });
        ui.button("focus b")
            .focusable(false)
            .on_pointer_down(|_, _, cx| cx.prevent_default())
            .on_click(|this, cx| cx.focus(&this.second));
    }
}
fn form() -> (Test<Form>, Log) {
    let log = Log::default();
    let t = Test::new(Form {
        log: log.clone(),
        more: Value::new(0),
        second: ElementRef::new(),
    });
    (t, log)
}

#[test]
fn tab_goes_through_the_elements_in_order() {
    let (mut t, _) = form();
    let mut order = Vec::new();
    for key in [Key::Tab.into(); 4].into_iter().chain([shift(Key::Tab); 3]) {
        assert!(t.window.key_pressed(key));
        order.push(focused(&t).unwrap().to_owned());
    }
    assert_eq!(order, ["a", "b", "", "a", "", "b", "a"]);
    t.frame();
    // The focus shows as a border, without layout.
    t.window.key_pressed(Key::Tab);
    let frame = t.frame();
    assert_eq!((frame.laid_out, frame.texts), (0, 2));
    // Only the application stops Tab here.
    let mut held = KeyEvent::from(Key::Tab);
    held.modifiers.alt = true;
    t.window.key_pressed(shift(Key::Tab));
    assert!(t.window.key_pressed(held));
    assert_eq!(focused(&t), Some("a"));
}
#[test]
fn tab_leaves_out_what_is_no_stop() {
    struct Tools(ElementRef);
    impl View for Tools {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("a");
            // The order of the calls does not matter.
            ui.button("b")
                .tab_stop(false)
                .focusable(true)
                .reference(&self.0);
            ui.button("c").tab_stop(false).tab_stop(true);
            ui.button("d").cursor(crate::Cursor::Hand).tab_stop(false);
            ui.button("to b")
                .focusable(false)
                .on_pointer_down(|_, _, cx| cx.prevent_default())
                .on_click(|this, cx| cx.focus(&this.0));
        }
    }
    let mut t = Test::new(Tools(ElementRef::new()));
    let mut order = Vec::new();
    for key in [Key::Tab.into(); 3].into_iter().chain([shift(Key::Tab); 2]) {
        t.window.key_pressed(key);
        order.push(focused(&t).unwrap().to_owned());
    }
    assert_eq!(order, ["a", "c", "a", "c", "a"]);
    t.click("to b");
    t.frame();
    assert_eq!(focused(&t), Some("b"));
    t.window.key_pressed(Key::Tab);
    assert_eq!(focused(&t), Some("c"));
    // A click gives the focus, and Tab goes on from there.
    t.click("d");
    assert_eq!(focused(&t), Some("d"));
    t.window.key_pressed(shift(Key::Tab));
    assert_eq!(focused(&t), Some("c"));
}
#[test]
fn keys_go_from_the_focus_outwards() {
    let (mut t, log) = form();
    // Without a focus, the outermost element gets them.
    assert!(!t.window.key_pressed(Key::Up));
    assert_eq!(take(&log), "first Up last Up");
    t.click("a");
    assert_eq!(take(&log), "focus true click a");
    assert!(!t.window.key_pressed(Key::Up));
    assert_eq!(take(&log), "first Up last Up");
    assert!(t.window.key_pressed(Key::Char(' ')));
    // The focused button uses it, so nothing around the button gets it.
    assert_eq!(take(&log), "first Char(' ') click a");
    t.window.key_pressed(Key::End);
    assert_eq!(take(&log), "first End");
    // The listener of the outer element only runs when the focus leaves all of it.
    t.click("focus b");
    assert_eq!(take(&log), "b true");
    assert_eq!(focused(&t), Some("b"));
    t.window.pointer_moved([390., 290.]);
    t.window.pointer_pressed(PointerButton::Primary);
    assert_eq!(take(&log), "b false focus false");
    assert_eq!(focused(&t), None);
}
#[test]
fn the_focus_stays_when_the_view_is_built_again() {
    let (mut t, log) = form();
    t.click("focus b");
    let more = t.view.peek(|v| v.more.clone());
    for count in [3, 1, 2] {
        more.set(count);
        t.frame();
        t.window.rebuild();
        t.frame();
        assert_eq!(focused(&t), Some("b"));
    }
    assert_eq!(take(&log), "b true focus true");
    // An element that is gone loses the focus, and those around it hear of it.
    t.window.key_pressed(shift(Key::Tab));
    assert_eq!(focused(&t), Some("more1"));
    take(&log);
    more.set(0);
    t.frame();
    assert_eq!((focused(&t), take(&log).as_str()), (None, "focus false"));
}
#[test]
fn each_window_has_its_own_focus() {
    let (mut t, _) = form();
    let mut other = Test::of(&t.view, [200., 200.]);
    // After each update, the check of debug builds asks all windows for a frame.
    #[cfg(debug_assertions)]
    for t in [&mut t, &mut other] {
        t.window.set_checks(false);
    }
    other.click("focus b");
    assert_eq!((focused(&t), focused(&other)), (None, Some("b")));
    t.click("a");
    assert_eq!((focused(&t), focused(&other)), (Some("a"), Some("b")));
    other.frame();
    // Without an event, a reference means the first place.
    let view = t.view.clone();
    view.update(|this, cx| cx.focus(&this.second));
    assert!(t.window.needs_frame() && !other.window.needs_frame());
    t.frame();
    assert_eq!(focused(&t), Some("b"));
    drop(t);
    view.update(|this, cx| cx.focus(&this.second));
    assert!(other.window.needs_frame());
}
#[test]
fn the_focus_scrolls_to_its_element() {
    struct Areas(ListValue<u32>, ElementRef);
    impl View for Areas {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.scroll().height(100.).show(|ui| {
                ui.block().height(500.);
                ui.scroll().height(60.).show(|ui| {
                    ui.block().height(200.);
                    ui.button("deep");
                });
                ui.block().height(500.);
            });
            ui.list(&self.0, 20., |ui| {
                ui.text(|_, n, out| out.push(&n.to_string()));
            })
            .height(60.)
            .reference(&self.1);
            ui.on_mount(|this, cx| cx.reveal_row(&this.1, Row::id(&this.0.get_at(700).unwrap())));
        }
    }
    let mut t = Test::new(Areas(ListValue::from_iter(0..1000), ElementRef::new()));
    let shown = t.screen.text();
    assert_eq!(shown, "698 699 700");
    t.window.key_pressed(Key::Tab);
    t.frame();
    assert!(t.screen.text().starts_with("deep"), "{}", t.screen.text());
    t.view
        .update(|this, cx| cx.reveal_row(&this.1, Row::id(&this.0.get_at(2).unwrap())));
    assert_eq!(t.text(), "deep 2 3 4");
}
#[test]
fn a_row_with_the_focus_stays_while_its_list_scrolls() {
    struct Fields(ListValue<Value<String>>, ElementRef);
    impl View for Fields {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.list(&self.0, 30., |ui| {
                ui.row().show(|ui| {
                    ui.text(|_, text, out| out.push(&text.get()));
                    ui.button("edit");
                });
            })
            .height(90.)
            .reference(&self.1);
        }
    }
    let rows = ListValue::from_iter((0..1000).map(|i| Value::new(i.to_string())));
    let mut t = Test::new(Fields(rows.clone(), ElementRef::new()));
    t.window.key_pressed(Key::Tab);
    t.frame();
    let focused = t.window.focus[0];
    t.view
        .update(|this, cx| cx.reveal_row(&this.1, Row::id(&this.0.get_at(700).unwrap())));
    assert_eq!(t.text(), "698 edit 699 edit 700 edit");
    assert_eq!(t.window.focus.first(), Some(&focused));
    // It is still the first row, also after others come before it.
    rows.insert(0, Value::new("new".into()));
    rows.get_at(1).unwrap().set("changed".into());
    t.view
        .update(|this, cx| cx.reveal_row(&this.1, Row::id(&this.0.get_at(0).unwrap())));
    assert_eq!(t.text(), "new edit changed edit 1 edit");
    assert_eq!(t.window.focused(), Some(focused.0));
    rows.remove_at(1);
    t.frame();
    assert_eq!(t.window.focused(), None);
}
#[test]
fn moving_the_focus_never_ends_outside_of_the_tree() {
    struct Many(Value<u64>);
    impl View for Many {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let r = &mut Random(this.0.get());
                for i in 0..r.below(6) {
                    ui.row().key(i).show(|ui| {
                        for k in 0..r.below(4) {
                            ui.block()
                                .key(k)
                                .width(5.)
                                .height(5.)
                                .background(Color::theme(1))
                                .focusable(k % 2 == 0);
                        }
                    });
                }
            });
        }
    }
    let seed = Value::new(0);
    let mut t = Test::of(&Entity::new(Many(seed.clone())), [100., 100.]);
    for i in 0..500 {
        seed.set(i / 3);
        t.frame();
        let r = &mut Random(i);
        for _ in 0..r.below(5) {
            let key = Key::Tab;
            t.window.key_pressed(if r.below(2) == 0 {
                key.into()
            } else {
                shift(key)
            });
        }
        let any = t.elements().iter().any(|e| t.window.tree.is_focusable(*e));
        t.window.key_pressed(Key::Tab);
        assert_eq!(t.window.focused().is_some(), any);
    }
}
#[test]
fn a_listener_can_focus_what_it_opens() {
    struct Search(Value<bool>, ElementRef, Value<String>, Value<bool>);
    impl View for Search {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("open").on_click(|this, cx| {
                this.0.set(this.3.get());
                cx.focus(&this.1);
            });
            ui.when(
                |this| this.0.get(),
                |this, ui| {
                    ui.text_input(&this.2).reference(&this.1);
                },
            );
        }
    }
    logged();
    let allowed = Value::new(false);
    let search = Search(
        Value::new(false),
        ElementRef::new(),
        Value::new("query".into()),
        allowed.clone(),
    );
    let mut t = Test::new(search);
    // Nothing appears, so the request ends with the frame.
    t.click("open");
    t.frame();
    assert_eq!(logged().len(), 1);
    t.view.peek(|v| v.0.set(true));
    t.frame();
    assert_eq!(focused(&t), Some("open"));
    t.view.peek(|v| v.0.set(false));
    allowed.set(true);
    t.frame();
    t.click("open");
    t.frame();
    assert_eq!(focused(&t), Some("query"));
    assert_eq!(logged(), Vec::<String>::new());
}

struct Game {
    log: Log,
    playing: Value<bool>,
}
impl View for Game {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_raw_key(|this, e, cx| {
                let log = format!("{:?} {}", e.code, e.is_pressed);
                this.log.borrow_mut().push(log);
                if this.playing.get() {
                    cx.prevent_default();
                }
            })
            .on_key(|this, e, _| this.log.borrow_mut().push(format!("key {:?}", e.key)))
            .show(|ui| {
                ui.button("a");
            });
    }
}
#[test]
fn focus_loss_without_pointer_lock_ends_keys_and_capture() {
    struct Tool(Log);
    impl View for Tool {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("Draw")
                .on_raw_key(|this, e, _| this.0.borrow_mut().push(format!("key {}", e.is_pressed)))
                .on_pointer_down(|_, _, cx| cx.capture_pointer())
                .on_pointer_up(|this, e, _| {
                    this.0.borrow_mut().push(format!("up {}", e.is_cancelled))
                });
        }
    }
    let log = Log::default();
    let mut t = crate::TestUi::new(Tool(log.clone()), [200.; 2]);
    let [x, y, w, h] = t.find("Draw").rect;
    t.window().pointer_moved([x + w / 2., y + h / 2.]);
    t.window().pointer_pressed(PointerButton::Primary);
    t.raw_key(RawKeyEvent {
        code: KeyCode::Tab,
        is_pressed: true,
        is_repeat: false,
    });
    t.window_event(crate::WindowEvent::Focus(false));
    t.window_event(crate::WindowEvent::Focus(false));
    assert_eq!(take(&log), "key true key false up true");
}

#[test]
fn raw_keys_come_first_and_can_replace_the_others() {
    let (log, playing) = (Log::default(), Value::new(false));
    let mut t = Test::new(Game {
        log: log.clone(),
        playing: playing.clone(),
    });
    // What a host does with a key.
    let mut tab = |pressed| {
        let raw = RawKeyEvent {
            code: KeyCode::Tab,
            is_pressed: pressed,
            is_repeat: false,
        };
        if !t.window.raw_key(raw) && pressed {
            t.window.key_pressed(Key::Tab);
        }
        (focused(&t).map(str::to_owned), take(&log))
    };
    playing.set(true);
    assert_eq!(tab(true), (None, "Tab true".into()));
    assert_eq!(tab(false), (None, "Tab false".into()));
    playing.set(false);
    assert_eq!(tab(true), (Some("a".into()), "Tab true key Tab".into()));
    // They also come from the element with the focus.
    assert_eq!(tab(false).1, "Tab false");
}

struct Moving {
    log: Log,
}
impl View for Moving {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().on_raw_key(raw("around")).show(|ui| {
            for name in ["a", "b"] {
                ui.button(name)
                    .on_raw_key(raw(name))
                    .on_window(move |this, e, _| {
                        this.log.borrow_mut().push(format!("{name} {e:?}"));
                    });
            }
        });
    }
}
fn raw(name: &'static str) -> impl Fn(&mut Moving, &RawKeyEvent, &mut crate::Cx<'_, Moving>) {
    move |this, e, _| {
        this.log
            .borrow_mut()
            .push(format!("{name} {}", e.is_pressed))
    }
}
#[test]
fn a_held_key_belongs_to_the_elements_that_got_its_press() {
    let log = Log::default();
    let mut t = Test::new(Moving { log: log.clone() });
    let key = |t: &mut Test<Moving>, pressed, repeat| {
        t.window.raw_key(RawKeyEvent {
            code: KeyCode::Char('W'),
            is_pressed: pressed,
            is_repeat: repeat,
        });
        take(&log)
    };
    t.window.key_pressed(Key::Tab);
    assert_eq!(key(&mut t, true, false), "a true around true");
    t.window.key_pressed(Key::Tab);
    assert_eq!(focused(&t), Some("b"));
    assert_eq!(key(&mut t, true, true), "a true around true");
    assert_eq!(key(&mut t, false, false), "a false around false");
    assert_eq!(key(&mut t, true, false), "b true around true");
}
#[test]
fn a_change_of_the_window_reaches_all_that_listen() {
    let log = Log::default();
    let mut t = Test::new(Moving { log: log.clone() });
    t.window.window_event(crate::WindowEvent::Focus(true));
    assert_eq!(take(&log), "a Focus(true) b Focus(true)");
}
