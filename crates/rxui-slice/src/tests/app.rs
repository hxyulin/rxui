//! Windows that open and close while an application runs, and quitting.
use crate::{
    Clipboard, Windows, clipboard,
    Cx, Entity, Key, KeyEvent, Movable, TestUi, Ui, Value, View, WindowEvent, WindowHandle,
    WindowOptions,
};
use std::{cell::RefCell, rc::Rc, time::Duration};

type Log = Rc<RefCell<Vec<String>>>;

/// A window with a text that can have changes.
struct Page {
    name: &'static str,
    is_changed: Value<bool>,
    /// The user does not want the changes any more. They stay until the window ends, because
    /// another window can refuse to quit. An edit would clear this.
    is_given_up: Value<bool>,
    /// Set by a request that it refused.
    is_asked: Value<Option<bool>>,
    log: Log,
}
impl Page {
    fn new(name: &'static str, log: &Log) -> Self {
        Self {
            name,
            is_changed: Value::new(false),
            is_given_up: Value::new(false),
            is_asked: Value::new(None),
            log: log.clone(),
        }
    }
    fn note(&self, what: &str) {
        self.log.borrow_mut().push(format!("{} {what}", self.name));
    }
    fn discard(&mut self, cx: &mut Cx<'_, Self>) {
        self.is_given_up.set(true);
        match self.is_asked.update(Option::take) {
            Some(true) => cx.request_quit(),
            _ => cx.window().unwrap().request_close(),
        }
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_unmount(|this, _| this.note("ended"));
        ui.column()
            .on_window(|this, event, cx| {
                if let WindowEvent::CloseRequest { is_quit } = event {
                    this.note(if *is_quit { "quit?" } else { "close?" });
                    if this.is_changed.get() && !this.is_given_up.get() {
                        cx.prevent_default();
                        this.is_asked.set(Some(*is_quit));
                    }
                }
            })
            .show(|ui| {
                ui.button("New").on_click(|this, cx| {
                    let title = this.is_changed.derive(|is| format!("Changed: {is}"));
                    let page = Page::new("second", &this.log);
                    page.is_changed.set(true);
                    let options = WindowOptions::new(title).size([300., 200.]);
                    cx.open_window(options, &Entity::new(page));
                });
                ui.button("Quit").on_click(|_, cx| cx.quit());
                ui.when(
                    |this| this.is_asked.get().is_some(),
                    |_, ui| {
                        ui.button("Discard").on_click(Self::discard);
                    },
                );
            });
    }
}
fn take(log: &Log) -> String {
    log.take().join(", ")
}
fn page() -> (TestUi<Page>, Log) {
    let log = Log::default();
    (TestUi::new(Page::new("first", &log), [300., 200.]), log)
}

#[test]
fn a_listener_opens_a_window_with_a_title_that_follows() {
    let (mut t, _) = page();
    t.click("New");
    let [first, second] = t.windows()[..] else {
        panic!("one more window")
    };
    assert_eq!(t.current(), first);
    t.select(second);
    assert_eq!(t.wishes().title, "Changed: false");
    assert_eq!(t.window().size.get(), [300., 200.]);
    t.update(|page, _| page.is_changed.set(true));
    assert_eq!(t.wishes().title, "Changed: true");
}
#[test]
fn a_view_refuses_to_close_and_closes_after_a_question() {
    let (mut t, log) = page();
    t.update(|page, _| page.is_changed.set(true));
    assert!(!t.request_close());
    assert_eq!(take(&log), "first close?");
    // The key is the same request.
    t.key(Key::Char('w').with_command());
    assert_eq!(take(&log), "first close?");
    t.click("Discard");
    assert_eq!(take(&log), "first close?, first ended");
    assert!(t.has_quit());
}
#[test]
fn quitting_asks_one_window_after_the_other_and_closes_all_or_none() {
    let (mut t, log) = page();
    let [first, second] = {
        t.click("New");
        t.windows()[..].try_into().unwrap()
    };
    t.update(|page, _| page.is_changed.set(true));
    // The window with the focus comes first, and its refusal is the only question.
    t.window_changed(WindowEvent::Focus(false));
    t.select(second);
    t.window_changed(WindowEvent::Focus(true));
    assert!(!t.request_quit());
    assert_eq!(take(&log), "second quit?");
    assert!(t.wishes().focus);
    t.window_changed(WindowEvent::Focus(true));
    assert!(!t.wishes().focus);
    // Its answer goes on with the other window.
    t.click("Discard");
    assert_eq!(take(&log), "second quit?, first quit?");
    assert_eq!(t.windows(), [first, second]);
    let changed = "Changed: true";
    assert_eq!(t.wishes().title, changed);
    t.select(first);
    assert!(t.wishes().focus);
    t.click("Discard");
    assert_eq!(
        take(&log),
        "second quit?, first quit?, first ended, second ended"
    );
    assert!(t.has_quit() && t.windows().is_empty());
}
#[test]
fn quit_and_close_ask_nobody() {
    let (mut t, log) = page();
    t.update(|page, _| page.is_changed.set(true));
    t.click("New");
    t.close(t.windows()[1]);
    assert_eq!(take(&log), "second ended");
    assert!(!t.has_quit());
    t.click("New");
    t.click("Quit");
    assert_eq!(take(&log), "first ended, second ended");
    assert!(t.has_quit());
}
#[test]
fn an_application_can_use_the_keys_itself() {
    struct Pilot;
    impl View for Pilot {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().on_key(|_, event: &KeyEvent, cx| {
                if event.key == Key::Char('w') {
                    cx.prevent_default();
                }
            });
        }
    }
    let mut t = TestUi::new(Pilot, [100., 100.]);
    assert!(t.key(Key::Char('w').with_command()));
    assert!(!t.has_quit());
    t.window().set_shortcuts(false);
    assert!(!t.key(Key::Char('q').with_command()));
    t.window().set_shortcuts(true);
    assert!(!t.key(Key::Char('q')));
    t.key(Key::Char('q').with_command());
    assert!(t.has_quit());
}

/// Two windows that show the same panel, one at a time, as a dock does.
struct Desk {
    panel: Movable,
    is_here: Value<bool>,
    other: Option<WindowHandle>,
}
impl View for Desk {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.when(
            |this| this.is_here.get(),
            |this, ui| {
                ui.movable(&this.panel);
            },
        );
        ui.button("Tear off").on_click(|this, cx| {
            this.is_here.set(false);
            let desk = Desk {
                panel: this.panel.clone(),
                is_here: Value::new(true),
                other: None,
            };
            this.other =
                Some(cx.open_window(WindowOptions::new("Panel"), &Entity::new(desk)));
        });
    }
}
struct Note(Value<String>);
impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_input(&self.0).placeholder("Note");
    }
}
#[test]
fn a_panel_goes_to_a_window_that_opens_later() {
    let desk = Desk {
        panel: Movable::new(&Entity::new(Note(Value::default()))),
        is_here: Value::new(true),
        other: None,
    };
    let mut t = TestUi::new(desk, [300., 200.]);
    t.click("Note");
    t.write("half ");
    t.click("Tear off");
    assert!(!t.has("half "));
    let (first, second) = (t.current(), t.windows()[1]);
    t.select(second);
    t.click("half ");
    t.key(Key::End);
    t.write("done");
    assert!(t.has("half done"));
    // The handle means the new window, also after it closed.
    let handle = t.read(|desk| desk.other.clone().unwrap());
    assert!(handle.is_open());
    assert_eq!(t.wishes().title, "Panel");
    handle.focus();
    t.settle();
    assert!(t.wishes().focus);
    handle.close();
    t.settle();
    assert!(!handle.is_open());
    assert_eq!(t.windows(), [first]);
    assert_eq!(t.current(), first);
    handle.close();
    handle.focus();
    t.settle();
    t.update(|desk, _| desk.is_here.set(true));
    assert!(t.has("half done"));
}
#[test]
fn a_handle_is_open_before_the_window_appears_and_calls_keep_their_order() {
    let (mut t, log) = page();
    let page = Entity::new(Page::new("second", &log));
    let handle = t.update(|_, cx| {
        let handle = cx.open_window(WindowOptions::new("Short"), &page);
        assert!(handle.is_open());
        handle.close();
        handle
    });
    assert!(!handle.is_open());
    assert_eq!(t.windows().len(), 1);
    // The task of another view can open one too.
    t.update(|_, cx| {
        let page = page.clone();
        cx.after(Duration::from_secs(1), move |_, cx| {
            cx.open_window(WindowOptions::new("Late"), &page);
        })
        .detach();
    });
    t.advance(Duration::from_secs(2));
    assert_eq!(t.windows().len(), 2);
}
#[test]
fn a_request_that_causes_itself_ends() {
    struct Again;
    impl View for Again {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().on_window(|_, event, cx| {
                if let WindowEvent::CloseRequest { .. } = event {
                    cx.prevent_default();
                    cx.window().unwrap().request_close();
                }
            });
        }
    }
    let mut t = TestUi::new(Again, [100., 100.]);
    assert!(!t.request_close());
    assert!(!t.has_quit());
}
#[test]
fn a_view_learns_that_the_clipboard_refused_a_text() {
    struct Locked;
    impl Clipboard for Locked {
        fn read(&mut self) -> Option<String> {
            None
        }
        fn write(&mut self, _: &str) -> bool {
            false
        }
    }
    let view = Entity::new(());
    clipboard::set_clipboard(Locked);
    assert!(!view.update(|(), cx| cx.write_clipboard("text")));
    clipboard::use_own();
    assert!(view.update(|(), cx| cx.write_clipboard("text")));
}
#[test]
fn a_closed_window_never_means_a_later_one() {
    let mut windows = Windows::new();
    let log = Log::default();
    let page = |name| Entity::new(Page::new(name, &log));
    let a = windows.open(&page("a"), [100.; 2], 1.);
    let handle = windows.get(a).unwrap().handle();
    let number = windows.get(a).unwrap().id;
    windows.close(a);
    let b = windows.open(&page("b"), [100.; 2], 1.);
    // The queue is the same, which is why the number of it is no name.
    assert_eq!(windows.get(b).unwrap().id, number);
    assert_ne!(a, b);
    assert!(windows.get(a).is_none() && !handle.is_open());
    windows.close(a);
    assert_eq!(take(&log), "a ended");
    assert!(windows.ids().eq([b]));
    // Late calls through the handle and an old request do nothing either.
    let mut t = TestUi::new(Page::new("first", &log), [300., 200.]);
    let old = t.window().handle();
    t.click("New");
    old.close();
    t.settle();
    assert_eq!(take(&log), "first ended");
    let second = t.windows()[0];
    t.select(second);
    t.click("New");
    old.close();
    old.request_close();
    old.focus();
    t.settle();
    assert_eq!((take(&log), t.windows().len()), (String::new(), 2));
}
#[test]
fn a_view_reads_and_writes_the_clipboard() {
    struct Import(Value<String>);
    impl View for Import {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("Copy")
                .on_click(|_, cx| assert!(cx.write_clipboard("copied")));
            ui.button("Import").on_click(|this, cx| {
                cx.read_clipboard(|this, text, _| this.0.set(text.unwrap()));
                assert_eq!(this.0.get(), "", "the text comes after the listener");
            });
            ui.text_input(&self.0).placeholder("Text");
        }
    }
    let mut t = TestUi::new(Import(Value::default()), [300., 200.]);
    t.copy("from outside");
    t.click("Import");
    assert_eq!(t.read(|this| this.0.get()), "from outside");
    t.click("Copy");
    assert_eq!(t.clipboard().as_deref(), Some("copied"));
    // Inputs have the same one.
    t.click("from outside");
    t.key(Key::Char('a').with_command());
    t.key(Key::Char('v').with_command());
    assert_eq!(t.read(|this| this.0.get()), "copied");
}
