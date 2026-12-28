//! A window works only when something changes, also with an input method.
//!
//! This opens a window and needs the main thread, so it only runs with
//! `RXUI_TEST_NATIVE_WINDOW=1`. On Linux, `tests/in_kwin.sh` starts a Wayland session with
//! input methods and without a screen.
#[cfg(not(all(
    any(target_os = "linux", target_os = "macos", windows),
    feature = "native"
)))]
fn main() {}

#[cfg(all(
    any(target_os = "linux", target_os = "macos", windows),
    feature = "native"
))]
fn main() {
    if std::env::var("RXUI_TEST_NATIVE_WINDOW").as_deref() != Ok("1") {
        println!("skipped, set RXUI_TEST_NATIVE_WINDOW=1 to run");
        return;
    }
    window::a_window_wakes_only_for_changes();
    println!("ok");
}

#[cfg(all(
    any(target_os = "linux", target_os = "macos", windows),
    feature = "native"
))]
mod window {
    use rxui::{App, Cx, ElementRef, Entity, Task, Ui, Value, View, WindowOptions, embed::Report};
    use std::{cell::RefCell, rc::Rc, time::Duration};

    /// How often the label changes per second.
    const RATE: u32 = 20;
    const SECONDS: u32 = 2;
    /// Wakes per change. On macOS the display goes on calling for eight refreshes after a
    /// change, and each call takes about two turns of the event loop.
    const WAKES: u32 = if cfg!(target_os = "macos") { 24 } else { 10 };

    #[derive(Clone, Copy, Debug, Default)]
    struct Used {
        wakes: u32,
        frames: u32,
        /// Of the main thread on Linux and of the process on macOS and Windows, in milliseconds.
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
    #[cfg(target_os = "macos")]
    fn cpu() -> u64 {
        let id = std::process::id().to_string();
        let ps = std::process::Command::new("ps")
            .args(["-o", "cputime=", "-p", &id])
            .output();
        let text = String::from_utf8(ps.unwrap().stdout).unwrap();
        // Minutes and seconds, as in `0:01.25`.
        let (minutes, seconds) = text.trim().rsplit_once(':').unwrap();
        let seconds = seconds.parse::<f64>().unwrap();
        minutes.parse::<u64>().unwrap() * 60_000 + (seconds * 1e3) as u64
    }
    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn cpu() -> u64 {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetCurrentProcess, GetProcessTimes},
        };
        let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
        // SAFETY: the pseudo-handle is valid for this process and all four outputs are distinct.
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        (ticks(kernel) + ticks(user)) / 10_000
    }
    #[cfg(target_os = "linux")]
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
            // Behind another window it would draw nothing.
            let options = WindowOptions::new("Wakes").size([300., 200.]);
            let options = options.position([40., 560.]).always_on_top(true);
            cx.open_window(options, &Entity::new(page));
        })
        .unwrap();
        let marks = marks.borrow();
        let [before, changes, after] = [0, 1, 2].map(|i| marks[i + 1].since(marks[i]));
        println!("before {before:?}, with changes {changes:?}, after {after:?}");
        let count = RATE * SECONDS;
        // A hidden window draws nothing, and would prove nothing.
        assert!(changes.frames >= count / 2, "the window was not visible");
        assert!(
            changes.wakes <= count * WAKES,
            "each change wakes too often"
        );
        assert!(changes.cpu <= 250 * u64::from(SECONDS), "a loop is busy");
        // The caret blinks, and nothing else happens.
        for quiet in [before, after] {
            assert!(quiet.wakes <= 30 * SECONDS, "a quiet window wakes");
            assert!(quiet.cpu <= 50 * u64::from(SECONDS), "a quiet window works");
        }
    }
}
