//! A window works only when something changes, also with an input method.
//!
//! This needs a Wayland session with input methods and the main thread, so it only runs with
//! `RXUI_TEST_NATIVE_WINDOW=1`. `tests/in_kwin.sh` starts such a session without a screen.
#[cfg(not(all(target_os = "linux", feature = "native")))]
fn main() {}

#[cfg(all(target_os = "linux", feature = "native"))]
fn main() {
    if std::env::var("RXUI_TEST_NATIVE_WINDOW").as_deref() != Ok("1") {
        println!("skipped, set RXUI_TEST_NATIVE_WINDOW=1 to run");
        return;
    }
    linux::a_window_wakes_only_for_changes();
    println!("ok");
}

#[cfg(all(target_os = "linux", feature = "native"))]
mod linux {
    use rxui::{App, Cx, ElementRef, Entity, Task, Ui, Value, View, WindowOptions, embed::Report};
    use std::{cell::RefCell, rc::Rc, time::Duration};

    /// How often the label changes per second.
    const RATE: u32 = 20;
    const SECONDS: u32 = 2;

    #[derive(Clone, Copy, Debug, Default)]
    struct Used {
        wakes: u32,
        frames: u32,
        /// Of the main thread, in milliseconds.
        cpu: u64,
    }
    impl Used {
        fn since(self, old: Self) -> Self {
            Self {
                wakes: self.wakes - old.wakes,
                frames: self.frames - old.frames,
                cpu: self.cpu - old.cpu,
            }
        }
    }
    fn cpu() -> u64 {
        let id = std::process::id();
        let text = std::fs::read_to_string(format!("/proc/self/task/{id}/schedstat")).unwrap();
        let time = text.split(' ').next().unwrap();
        time.parse::<u64>().unwrap() / 1_000_000
    }

    struct Page {
        count: Value<u32>,
        name: Value<String>,
        input: ElementRef,
        used: Rc<RefCell<Used>>,
        /// What was used at the start, at the first change, at the last one, and at the end.
        marks: Rc<RefCell<Vec<Used>>>,
        next: Option<Task>,
    }
    impl Page {
        fn wait(
            &mut self,
            time: Duration,
            f: fn(&mut Self, &mut Cx<'_, Self>),
            cx: &mut Cx<'_, Self>,
        ) {
            self.next = Some(cx.after(time, f));
        }
        fn mark(&mut self, _: &mut Cx<'_, Self>) {
            let used = Used {
                cpu: cpu(),
                ..*self.used.borrow()
            };
            self.marks.borrow_mut().push(used);
        }
        fn start(&mut self, cx: &mut Cx<'_, Self>) {
            self.mark(cx);
            self.wait(Duration::from_secs(SECONDS.into()), Self::first, cx);
        }
        fn first(&mut self, cx: &mut Cx<'_, Self>) {
            self.mark(cx);
            self.change(cx);
        }
        fn change(&mut self, cx: &mut Cx<'_, Self>) {
            self.count.update(|count| *count += 1);
            if self.count.get() < RATE * SECONDS {
                self.wait(Duration::from_secs(1) / RATE, Self::change, cx);
            } else {
                self.wait(Duration::from_millis(200), Self::last, cx);
            }
        }
        fn last(&mut self, cx: &mut Cx<'_, Self>) {
            self.mark(cx);
            self.wait(Duration::from_secs(SECONDS.into()), Self::end, cx);
        }
        fn end(&mut self, cx: &mut Cx<'_, Self>) {
            self.mark(cx);
            cx.quit();
        }
    }
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.on_mount(|this, cx| {
                cx.focus(&this.input);
                // The first frames and the fonts are not a part of this.
                this.wait(Duration::from_secs(1), Self::start, cx);
            });
            ui.column().show(|ui| {
                ui.text(|this, out| write!(out, "{}", this.count.get()));
                ui.text_input(&self.name).reference(&self.input);
            });
        }
    }

    pub fn a_window_wakes_only_for_changes() {
        let used = Rc::new(RefCell::new(Used::default()));
        let marks = Rc::new(RefCell::new(Vec::new()));
        let mut host = App::new("org.example.test").host().unwrap();
        host.on_report({
            let used = used.clone();
            move |report| match report {
                Report::Wake => used.borrow_mut().wakes += 1,
                Report::Frame { .. } => used.borrow_mut().frames += 1,
                _ => {}
            }
        });
        let page = Page {
            count: Value::new(0),
            name: Value::new(String::new()),
            input: ElementRef::new(),
            used,
            marks: marks.clone(),
            next: None,
        };
        host.run(move |cx| {
            let options = WindowOptions::new("Wakes").size([300., 200.]);
            cx.open_window(options, &Entity::new(page));
        })
        .unwrap();
        let marks = marks.borrow();
        let [before, changes, after] = [0, 1, 2].map(|i| marks[i + 1].since(marks[i]));
        println!("before {before:?}, with changes {changes:?}, after {after:?}");
        let count = RATE * SECONDS;
        // A hidden window draws nothing, and would prove nothing.
        assert!(changes.frames >= count / 2, "the window was not visible");
        assert!(changes.wakes <= count * 10, "each change wakes too often");
        assert!(changes.cpu <= 250 * u64::from(SECONDS), "a loop is busy");
        // The caret blinks, and nothing else happens.
        for quiet in [before, after] {
            assert!(quiet.wakes <= 30 * SECONDS, "a quiet window wakes");
            assert!(quiet.cpu <= 50 * u64::from(SECONDS), "a quiet window works");
        }
    }
}
