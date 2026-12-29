//! Windows that open and close while an application runs, and quitting.
use crate::{
    CloseRequest, Command, Cx, Entity, FileDialog, Key, KeyEvent, Menu, MenuBar, MenuItem,
    MenuRole, Movable, TestUi, Ui, Value, View, WindowEvent, WindowHandle, WindowOptions, Windows,
    clipboard, edit::Clipboard,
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
    is_asked: Value<Option<CloseRequest>>,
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
    fn asked(name: &'static str, log: &Log) -> Entity<Self> {
        Entity::new_with(|cx| {
            cx.on_close_request(|this: &mut Self, request, cx| {
                this.note(if request.is_quit() { "quit?" } else { "close?" });
                if this.is_changed.get() && !this.is_given_up.get() {
                    cx.prevent_default();
                    this.is_asked.set(Some(request.clone()));
                }
            });
            Self::new(name, log)
        })
    }
    fn discard(&mut self, _: &mut Cx<'_, Self>) {
        self.is_given_up.set(true);
        self.is_asked.update(Option::take).unwrap().repeat();
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_unmount(|this, _| this.note("ended"));
        ui.column().show(|ui| {
            ui.button("New").on_click(|this, cx| {
                let title = this.is_changed.derive(|is| format!("Changed: {is}"));
                let page = Page::asked("second", &this.log);
                page.read(|page| page.is_changed.set(true));
                let options = WindowOptions::new(title).size([300., 200.]);
                cx.open_window(options, &page);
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
    (TestUi::of(&Page::asked("first", &log), [300., 200.]), log)
}

#[test]
fn a_window_reply_reports_refusal_and_acceptance_after_the_listener() {
    use std::io::ErrorKind;
    let (mut t, log) = page();
    let child = Page::asked("second", &log);
    t.fail_next_window(ErrorKind::PermissionDenied.into());
    let refused = t.update(|_, cx| {
        let handle = cx.try_open_window(WindowOptions::new("Second"), &child, |page, result, _| {
            assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
            page.note("refused");
        });
        assert!(handle.is_open());
        assert!(log.borrow().is_empty());
        handle
    });
    assert_eq!(take(&log), "first refused");
    assert!(!refused.is_open());
    assert_eq!(t.windows().len(), 1);
    let opened = t.update(|_, cx| {
        cx.try_open_window(WindowOptions::new("Second"), &child, |page, result, _| {
            let window = result.unwrap();
            assert!(window.is_open());
            page.note("opened");
            window.close();
        })
    });
    assert_eq!(take(&log), "first opened, second ended");
    assert!(!opened.is_open());
    assert_eq!(t.windows().len(), 1);
}

#[test]
fn a_host_with_one_window_rejects_another_and_releases_its_view() {
    let (t, log) = page();
    let child = Page::asked("second", &log);
    let weak = child.downgrade();
    let handle = t.view().update(|_, cx| {
        cx.try_open_window(WindowOptions::new("Second"), &child, |page, result, _| {
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
            page.note("unsupported");
        })
    });
    drop(child);
    crate::app::refuse_requests("a page");
    assert_eq!(take(&log), "first unsupported");
    assert!(!handle.is_open());
    assert!(weak.upgrade().is_none());
    assert_eq!(t.windows().len(), 1);
}

#[test]
fn window_replies_end_with_the_requester_or_the_application() {
    let (mut t, log) = page();
    let child = Page::asked("second", &log);
    let requester = Entity::new(());
    requester.update(|_, cx| {
        cx.try_open_window(WindowOptions::new("Second"), &child, |_, _, _| {
            panic!("gone")
        });
    });
    drop(requester);
    t.settle();
    assert_eq!(t.windows().len(), 2);
    let handle = t.update(|_, cx| {
        cx.quit();
        cx.try_open_window(WindowOptions::new("Late"), &child, |_, _, _| {
            panic!("too late")
        })
    });
    assert!(!handle.is_open());
    assert!(t.has_quit());
}

#[test]
fn desktop_roles_end_with_the_host_and_respect_window_options() {
    assert!(!MenuRole::Zoom.is_available());
    let (mut t, log) = page();
    assert!(MenuRole::Minimize.is_available());
    for options in [
        WindowOptions::new("Fixed").resizable(false),
        WindowOptions::new("Fullscreen").fullscreen(true),
    ] {
        let handle = t.update(|_, cx| cx.open_window(options, &Page::asked("child", &log)));
        handle.toggle_maximized();
        t.settle();
        assert!(!handle.is_maximized());
    }
    drop(t);
    assert!(!MenuRole::Minimize.is_available());
}

#[test]
fn callbacks_read_the_same_clock_that_schedules_them() {
    let (mut t, _) = page();
    let elapsed = Value::new(Duration::ZERO);
    t.update(|_, cx| {
        let start = cx.now();
        let elapsed = elapsed.clone();
        cx.after(Duration::from_millis(25), move |_, cx| {
            elapsed.set(cx.now() - start)
        })
        .detach();
    });
    t.advance(Duration::from_millis(80));
    assert_eq!(elapsed.get(), Duration::from_millis(25));
}

#[test]
fn a_renderer_request_answers_after_the_listener_and_keeps_the_window() {
    use crate::{Rendering, RenderingError};
    let (mut t, log) = page();
    let before = t.windows().to_vec();
    t.update(|this, cx| {
        cx.try_set_rendering(Rendering::Gpu, |this, result, cx| {
            assert!(matches!(result, Err(RenderingError::Unavailable(_))));
            assert_eq!(cx.rendering(), Rendering::Cpu);
            this.note("fallback");
        });
        cx.try_set_rendering(Rendering::Auto, |this, result, cx| {
            assert_eq!(result, Ok(cx.rendering()));
            this.note("cpu");
        });
        this.note("requested");
    });
    t.settle();
    assert_eq!(take(&log), "first requested, first fallback, first cpu");
    assert_eq!(t.windows(), before);
}

#[test]
fn a_listener_opens_a_window_with_a_title_that_follows() {
    let (mut t, _) = page();
    t.click("New");
    let [first, second] = t.windows()[..] else {
        panic!("one more window")
    };
    assert_eq!(t.current(), first);
    t.switch_to(second);
    assert_eq!(t.requested().title, "Changed: false");
    assert_eq!(t.window().around.size.get(), [300., 200.]);
    t.update(|page, _| page.is_changed.set(true));
    assert_eq!(t.requested().title, "Changed: true");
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
    t.window_event(WindowEvent::Focus(false));
    t.switch_to(second);
    t.window_event(WindowEvent::Focus(true));
    assert!(!t.request_quit());
    assert_eq!(take(&log), "second quit?");
    assert!(t.requested().wants_focus);
    t.window_event(WindowEvent::Focus(true));
    assert!(!t.requested().wants_focus);
    // Its answer goes on with the other window.
    t.click("Discard");
    assert_eq!(take(&log), "second quit?, first quit?");
    assert_eq!(t.windows(), [first, second]);
    let changed = "Changed: true";
    assert_eq!(t.requested().title, changed);
    t.switch_to(first);
    assert!(t.requested().wants_focus);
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
            this.other = Some(cx.open_window(WindowOptions::new("Panel"), &Entity::new(desk)));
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
    t.switch_to(second);
    t.click("half ");
    t.key(Key::End);
    t.write("done");
    assert!(t.has("half done"));
    // The handle means the new window, also after it closed.
    let handle = t.read(|desk| desk.other.clone().unwrap());
    assert!(handle.is_open());
    assert_eq!(t.requested().title, "Panel");
    handle.focus();
    t.settle();
    assert!(t.requested().wants_focus);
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
            ui.on_mount(|_, cx| {
                cx.on_close_request(|_, request, cx| {
                    cx.prevent_default();
                    request.repeat();
                });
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
    let (mut t, log) = page();
    let copy = |t: &mut TestUi<Page>| {
        t.update(|_, cx| {
            cx.try_write_clipboard("text", |view, result, _| {
                view.note(if result.is_ok() { "copied" } else { "refused" });
            })
            .detach();
        });
        take(&log)
    };
    let view = Entity::new(());
    clipboard::set_clipboard(Locked);
    assert_eq!(copy(&mut t), "first refused");
    assert!(!view.update(|(), cx| cx.write_clipboard("text")));
    clipboard::use_own();
    assert_eq!(copy(&mut t), "first copied");
    assert!(view.update(|(), cx| cx.write_clipboard("text")));
}
#[test]
fn opening_reports_invalid_addresses_and_host_acceptance_after_the_listener() {
    let (mut t, log) = page();
    t.update(|_, cx| {
        cx.try_open_url("no scheme", |page, result, _| {
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::InvalidInput);
            page.note("invalid");
        })
        .detach();
        cx.try_open_url("https://example.org", |page, result, _| {
            result.unwrap();
            page.note("url");
        })
        .detach();
        cx.try_reveal_file("draft", |page, result, _| {
            result.unwrap();
            page.note("reveal");
        })
        .detach();
        drop(cx.try_open_file("notes", |_, _, _| panic!("cancelled callback")));
        assert!(log.borrow().is_empty());
    });
    let mut messages = log.take();
    messages.sort();
    assert_eq!(messages, ["first invalid", "first reveal", "first url"]);
    assert_eq!(
        t.opened(),
        [
            crate::Opened::Url("https://example.org".into()),
            crate::Opened::Reveal("draft".into()),
            crate::Opened::File("notes".into()),
        ]
    );
}

#[test]
fn a_host_without_file_services_reports_unsupported() {
    let (mut t, log) = page();
    t.update(|_, cx| {
        cx.try_open_file("draft", |page, result, _| {
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
            page.note("unsupported");
        })
        .detach();
        cx.try_pick_folder(FileDialog::new(), |page, result, _| {
            assert_eq!(result.unwrap_err().kind(), std::io::ErrorKind::Unsupported);
            page.note("unsupported");
        })
        .detach();
        crate::app::refuse_requests("an embedded view");
    });
    assert_eq!(take(&log), "first unsupported, first unsupported");
    assert!(t.opened().is_empty());
    assert!(t.file_dialog().is_none());
}

#[test]
fn a_closed_window_never_means_a_later_one() {
    let mut windows = Windows::new();
    let log = Log::default();
    let page = |name| Page::asked(name, &log);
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
    let mut t = TestUi::of(&Page::asked("first", &log), [300., 200.]);
    let old = t.window().handle();
    t.click("New");
    old.close();
    t.settle();
    assert_eq!(take(&log), "first ended");
    let second = t.windows()[0];
    t.switch_to(second);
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

/// A dock with two tabs, which shows one panel.
struct Tabs {
    panels: [Movable; 2],
    front: Value<usize>,
}
impl View for Tabs {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.switch(&self.front, |this, front, ui| {
            ui.movable(&this.panels[*front]);
        });
    }
}
#[test]
fn a_hidden_tab_is_asked_too() {
    let log = Log::default();
    let pages = ["shown", "hidden"].map(|name| Page::asked(name, &log));
    let tabs = Tabs {
        panels: pages.each_ref().map(Movable::new),
        front: Value::new(1),
    };
    let mut t = TestUi::new(tabs, [300., 200.]);
    pages[1].read(|page| page.is_changed.set(true));
    t.update(|tabs, _| tabs.front.set(0));
    take(&log);

    assert!(!t.request_close());
    assert_eq!(take(&log), "shown close?, hidden close?");
    assert!(!t.request_quit());
    assert_eq!(take(&log), "shown quit?, hidden quit?");
    assert!(t.requested().wants_focus, "the window that showed it last");
    // It can also be a tab of this window.
    let other = t.open(&Page::asked("other", &log), [300., 200.]);
    t.switch_to(other);
    assert!(!t.request_close());
    assert_eq!(take(&log), "other close?, hidden close?");
    // The user looks at it, and decides.
    t.switch_to(t.windows()[0]);
    t.update(|tabs, _| tabs.front.set(1));
    take(&log);
    t.click("Discard");
    // That was the question about the other window, which closes now.
    assert_eq!(take(&log), "other close?, shown close?, other ended");
}
#[test]
fn a_view_in_two_windows_is_asked_once_and_only_by_the_last_one() {
    let log = Log::default();
    let page = Page::asked("page", &log);
    let mut t = TestUi::of(&page, [300., 200.]);
    let second = t.open(&page, [300., 200.]);
    assert!(t.request_close());
    assert_eq!(take(&log), "page ended");
    t.switch_to(second);
    page.read(|page| page.is_changed.set(true));
    assert!(!t.request_close());
    assert_eq!(take(&log), "page close?");
    let _third = t.open(&page, [300., 200.]);
    assert!(!t.request_quit());
    assert_eq!(take(&log), "page quit?");
}
#[test]
fn quit_asks_a_shared_view_in_the_window_that_will_get_focus() {
    let asked = Rc::new(RefCell::new(None));
    let shared = Entity::new_with(|cx| {
        let asked = asked.clone();
        cx.on_close_request(move |_: &mut Page, _, cx| {
            asked.replace(cx.window());
            cx.prevent_default();
        });
        Page::new("shared", &Log::default())
    });
    let mut t = TestUi::of(&shared, [300., 200.]);
    let second = t.open(&shared, [300., 200.]);
    t.window_event(WindowEvent::Focus(false));
    t.switch_to(second);
    t.window_event(WindowEvent::Focus(true));
    assert!(!t.request_quit());
    assert!(t.requested().wants_focus);
    assert!(asked.take().unwrap().is_same_window(&t.window().handle()));
}

#[test]
fn a_close_handler_installed_after_mount_knows_about_both_windows() {
    struct Shared;
    impl View for Shared {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("Protect").on_click(|_, cx| {
                cx.on_close_request(|_, _, cx| cx.prevent_default());
            });
        }
    }

    let shared = Entity::new(Shared);
    let mut t = TestUi::of(&shared, [300., 200.]);
    let first = t.windows()[0];
    let second = t.open(&shared, [300., 200.]);
    t.switch_to(second);
    t.click("Protect");
    assert!(t.request_close());
    t.switch_to(first);
    assert!(!t.request_close());
}
#[test]
fn a_control_only_protects_its_own_window() {
    struct Form;
    impl View for Form {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.control((), |_, ui| {
                ui.button("Protect").on_click(|_, cx| {
                    cx.on_close_request(|_, _, cx| cx.prevent_default());
                });
            });
        }
    }
    let mut t = TestUi::new(Form, [300., 200.]);
    let first = t.windows()[0];
    t.click("Protect");
    let other = t.open(&Entity::new(Form), [300., 200.]);
    t.switch_to(other);
    assert!(t.request_close());
    t.switch_to(first);
    assert!(!t.request_close());
}
#[test]
fn a_view_without_a_window_is_asked_until_it_ends() {
    let (mut t, log) = page();
    let draft = Page::asked("draft", &log);
    draft.read(|page| page.is_changed.set(true));
    assert!(!t.request_close());
    assert_eq!(take(&log), "first close?, draft close?");
    drop(draft);
    assert!(t.request_close());
    assert_eq!(take(&log), "first close?, first ended");
}

struct Picker(Value<Vec<std::path::PathBuf>>);
impl View for Picker {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("Many").on_click(|_, cx| {
            cx.pick_files(FileDialog::new().title("All"), |this, paths, _| {
                this.0.set(paths);
            });
        });
        ui.button("Save").on_click(|_, cx| {
            let dialog = FileDialog::new().file_name("new.txt");
            cx.save_file(dialog, |this, path, cx| {
                this.0.set(path.into_iter().collect());
                cx.quit();
            });
        });
        ui.button("Close and pick").on_click(|_, cx| {
            cx.pick_file(FileDialog::new(), |_, _, _| panic!("nobody waits for it"));
            cx.window().unwrap().close();
        });
    }
}
#[test]
fn file_dialog_replies_distinguish_no_selection_errors_and_cancelled_tasks() {
    use std::io::ErrorKind;
    let mut t = TestUi::new(Picker(Value::default()), [400., 300.]);
    let replies = Rc::new(RefCell::new(Vec::new()));
    let ask = |t: &mut TestUi<Picker>| {
        let replies = replies.clone();
        t.update(|_, cx| {
            cx.try_pick_file(FileDialog::new(), move |_, result, _| {
                replies
                    .borrow_mut()
                    .push(result.map_err(|error| error.kind()));
            })
        })
    };
    ask(&mut t).detach();
    t.choose_files([""; 0]);
    ask(&mut t).detach();
    t.fail_file_dialog(ErrorKind::PermissionDenied.into());
    drop(ask(&mut t));
    t.choose_files(["ignored.txt"]);
    ask(&mut t).detach();
    t.choose_files(["picked.txt"]);
    assert_eq!(
        *replies.borrow(),
        [
            Ok(None),
            Err(ErrorKind::PermissionDenied),
            Ok(Some("picked.txt".into()))
        ]
    );
    t.click("Many");
    t.fail_file_dialog(ErrorKind::Unsupported.into());
    assert!(t.view().read(|picker| picker.0.get().is_empty()));
}

#[test]
fn a_dialog_for_files_always_has_one_answer() {
    let chosen = Value::new(vec!["old".into()]);
    let mut t = TestUi::new(Picker(chosen.clone()), [400., 300.]);
    t.click("Many");
    assert_eq!(t.file_dialog(), Some(&FileDialog::new().title("All")));
    t.choose_files([""; 0]);
    assert!(chosen.get().is_empty());
    assert_eq!(t.file_dialog(), None);
    t.click("Many");
    t.click("Save");
    t.choose_files(["a", "b"]);
    assert_eq!(chosen.get().len(), 2);
    // The answer can quit too.
    t.choose_files(["c"]);
    assert!(t.has_quit());
}
#[test]
fn a_dialog_cancels_when_its_window_closes_but_the_view_lives_on() {
    let chosen = Value::new(vec!["waiting".into()]);
    let picker = Entity::new(Picker(chosen.clone()));
    let mut t = TestUi::of(&picker, [400., 300.]);
    let second = t.open(&picker, [400., 300.]);
    t.click("Many");
    assert!(t.request_close());
    t.switch_to(second);
    t.choose_files(["late.txt"]);
    assert!(chosen.get().is_empty());
}
#[test]
fn a_dialog_for_files_ends_with_the_view_that_wanted_it() {
    let chosen = Value::new(Vec::new());
    let mut t = TestUi::new(Picker(Value::default()), [400., 300.]);
    let second = t.open(&Entity::new(Picker(chosen.clone())), [400., 300.]);
    t.switch_to(second);
    t.click("Many");
    t.click("Close and pick");
    assert_eq!(t.windows().len(), 1);
    t.choose_files(["late"]);
    t.choose_files(["late"]);
    assert!(chosen.get().is_empty());
}

#[test]
fn nothing_opens_a_window_after_the_end() {
    let (mut t, log) = page();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    // The test keeps the entity, so the task goes on after the end.
    let kept = t.view().clone();
    let open = {
        let log = log.clone();
        move |cx: &mut Cx<'_, Page>| {
            cx.open_window(WindowOptions::new("Late"), &Page::asked("late", &log))
        }
    };
    let late = open.clone();
    t.update(|_, cx| {
        cx.spawn_blocking(move || wait.recv(), move |_, _, cx| drop(late(cx)))
            .detach();
        cx.quit();
    });
    // Quitting did not wait for the task.
    assert!(t.has_quit());
    go.send(()).unwrap();
    t.settle();
    let handle = kept.update(|_, cx| open(cx));
    t.settle();
    assert!(t.windows().is_empty() && !handle.is_open());
}

/// Two places that can do the same, and a list of what happened.
struct Tools {
    save: Command,
    open: Command,
    is_changed: Value<bool>,
    text: Value<String>,
    log: Log,
}
impl View for Tools {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, cx| {
            let file = Menu::new("File")
                .item(MenuItem::command(&this.open).on_click(cx, |this, _| {
                    this.log.borrow_mut().push("open".into());
                }))
                .item(MenuItem::command(&this.save));
            cx.set_menus(MenuBar::standard().menu(file));
        });
        ui.column()
            .on_command_when(
                &self.save,
                |this| this.is_changed.get(),
                |this, _| this.log.borrow_mut().push("save".into()),
            )
            .show(|ui| {
                ui.text_input(&self.text).placeholder("Text");
                ui.column()
                    .on_command(&self.open, |this, _| {
                        this.log.borrow_mut().push("open inside".into());
                    })
                    .show(|ui| {
                        ui.button("Inside");
                    });
                ui.label("Read me").selectable();
            });
    }
}
fn desk() -> (TestUi<Tools>, Log) {
    let log = Log::default();
    let command = |name, key| Command::new(name).with_shortcut(Key::Char(key).with_command());
    let desk = Tools {
        save: command("Save", 's'),
        open: command("Open", 'o'),
        is_changed: Value::new(false),
        text: Value::new("Some".into()),
        log: log.clone(),
    };
    (TestUi::new(desk, [400., 300.]), log)
}
#[test]
fn an_item_and_the_key_of_a_command_do_the_same() {
    let (mut t, log) = desk();
    let (open, save) = (Key::Char('o').with_command(), Key::Char('s').with_command());
    // Nothing around the focus handles it.
    t.choose_menu("Open");
    t.key(open);
    assert_eq!(take(&log), "open, open");
    t.click("Inside");
    t.choose_menu("Open");
    t.key(open);
    assert_eq!(take(&log), "open inside, open inside");
    t.key(save);
    assert_eq!(take(&log), "");
    t.update(|desk, _| desk.is_changed.set(true));
    t.choose_menu("Save");
    t.key(save);
    assert_eq!(take(&log), "save, save");
    // Another key counts at once, also for an item with an own function.
    t.click("Some");
    t.update(|desk, _| desk.open.set_shortcut(Some(Key::Char('p').with_command())));
    t.key(open);
    t.key(Key::Char('p').with_command());
    assert_eq!(take(&log), "open");
}
#[test]
#[should_panic(expected = "disabled")]
fn an_item_of_a_disabled_command_does_nothing() {
    let (mut t, _) = desk();
    t.choose_menu("Save");
}
#[test]
fn the_roles_of_edit_mean_the_input_or_the_selected_labels() {
    let (mut t, _) = desk();
    t.click("Some");
    for role in [
        MenuRole::SelectAll,
        MenuRole::Copy,
        MenuRole::Paste,
        MenuRole::Paste,
    ] {
        t.window().choose_role(role);
        t.settle();
    }
    let text = |t: &TestUi<Tools>| t.read(|desk| desk.text.get());
    assert_eq!(text(&t), "SomeSome");
    t.window().choose_role(MenuRole::Undo);
    assert_eq!(text(&t), "Some");
    t.window().choose_role(MenuRole::Redo);
    assert_eq!(text(&t), "SomeSome");
    t.click("Read me");
    for role in [MenuRole::SelectAll, MenuRole::Copy] {
        t.window().choose_role(role);
        t.settle();
    }
    assert_eq!(t.clipboard().as_deref(), Some("Read me"));
}

#[test]
fn a_window_tells_where_it_is() {
    struct Main(Option<WindowHandle>);
    impl View for Main {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("Open").on_click(|this, cx| {
                let options = WindowOptions::new("Second")
                    .position([30., 40.])
                    .maximized(true);
                this.0 = Some(cx.open_window(options, &Entity::new(Main(None))));
            });
        }
    }
    let mut t = TestUi::new(Main(None), [200., 100.]);
    t.click("Open");
    let window = t.read(|main| main.0.clone()).expect("it is open");
    assert_eq!(window.position(), Some([30., 40.]));
    assert!(window.is_maximized());
    window.close();
    t.settle();
    assert_eq!(window.position(), None);
    assert!(!window.is_maximized());
}
#[test]
fn a_control_reads_what_it_stores() {
    let name = Value::new(3);
    let (text, prop) = (crate::Text::from(&name), crate::Prop::from(&name));
    let both = crate::derive(move || (text.get(), prop.get()));
    assert_eq!(both.get(), ("3".into(), 3));
    name.set(4);
    assert_eq!(both.get(), ("4".into(), 4));
    assert_eq!(crate::Text::from("fixed").get(), "fixed");
}
