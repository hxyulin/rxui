//! Desktop integration test for the changes a `WindowHandle` makes to its window.
//! macOS refuses fullscreen while the screen is locked, so unlock it to run this.

use rxui::prelude::*;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

struct TestView;

impl View for TestView {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().fill_width().fill_height()
    }
}

/// A change, and what the window reports once the platform has applied it.
struct Step {
    name: &'static str,
    change: fn(&WindowHandle),
    applied: fn(&WindowHandle) -> bool,
}

const SIZE: [f64; 2] = [520., 340.];

fn native_size(window: &WindowHandle) -> [f64; 2] {
    let native = window.native_window().unwrap();
    let size = native.inner_size().to_logical::<f64>(native.scale_factor());
    [size.width, size.height]
}
fn visible(window: &WindowHandle) -> Option<bool> {
    window.native_window().unwrap().is_visible()
}
fn minimized(window: &WindowHandle) -> Option<bool> {
    window.native_window().unwrap().is_minimized()
}

const STEPS: &[Step] = &[
    Step {
        name: "stays hidden, with the changes made before creation",
        change: |_| {},
        applied: |w| visible(w) == Some(false) && native_size(w) == SIZE,
    },
    Step {
        name: "show",
        change: |w| w.set_visible(true),
        applied: |w| visible(w) == Some(true),
    },
    Step {
        name: "title",
        change: |w| w.set_title("Changed"),
        applied: |w| w.title() == "Changed" && w.native_window().unwrap().title() == "Changed",
    },
    Step {
        name: "maximize",
        change: |w| w.set_maximized(true),
        applied: |w| w.is_maximized() && w.geometry().is_some_and(|g| g.maximized),
    },
    Step {
        name: "restore to the normal size",
        change: |w| w.set_maximized(false),
        applied: |w| !w.is_maximized() && native_size(w) == SIZE,
    },
    Step {
        name: "size of a maximized window",
        change: |w| {
            w.set_maximized(true);
            w.set_size(600., 400.).unwrap();
            w.set_size(SIZE[0], SIZE[1]).unwrap();
        },
        applied: |w| !w.is_maximized() && native_size(w) == SIZE,
    },
    Step {
        name: "minimize",
        change: |w| w.set_minimized(true),
        applied: |w| minimized(w) == Some(true),
    },
    Step {
        name: "focus restores a minimized window",
        change: |w| w.focus(),
        applied: |w| minimized(w) == Some(false),
    },
    Step {
        name: "enter fullscreen",
        change: |w| w.set_fullscreen(true),
        applied: |w| w.is_fullscreen() && native_size(w) != SIZE,
    },
    Step {
        name: "leave fullscreen",
        change: |w| w.set_fullscreen(false),
        applied: |w| !w.is_fullscreen() && native_size(w) == SIZE,
    },
    Step {
        name: "enter fullscreen and leave at once",
        change: |w| {
            w.set_fullscreen(true);
            w.set_fullscreen(false);
        },
        applied: |w| !w.is_fullscreen() && native_size(w) == SIZE,
    },
    Step {
        name: "enter fullscreen again",
        change: |w| w.set_fullscreen(true),
        applied: |w| w.is_fullscreen() && native_size(w) != SIZE,
    },
    Step {
        name: "leave fullscreen and enter at once",
        change: |w| {
            w.set_fullscreen(false);
            w.set_fullscreen(true);
        },
        applied: |w| w.is_fullscreen() && native_size(w) != SIZE,
    },
    Step {
        name: "leave fullscreen again",
        change: |w| w.set_fullscreen(false),
        applied: |w| !w.is_fullscreen() && native_size(w) == SIZE,
    },
    Step {
        name: "hide",
        change: |w| w.set_visible(false),
        applied: |w| visible(w) == Some(false),
    },
    Step {
        name: "show again and focus",
        change: |w| {
            w.set_visible(true);
            w.focus();
            w.request_attention(Some(Attention::Informational));
            w.request_attention(None);
        },
        applied: |w| visible(w) == Some(true),
    },
];

fn main() -> Result<(), ApplicationError> {
    // Winit requires the process main thread on macOS, so this test owns main.
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(90));
        eprintln!("timed out waiting for the window actions");
        std::process::exit(1);
    });
    let window: Rc<RefCell<Option<WindowHandle>>> = Rc::default();
    let opened = window.clone();
    let failures = Rc::new(RefCell::new(Vec::new()));
    let failed = failures.clone();
    let mut next = 0;
    let mut started: Option<Instant> = None;
    let mut since: Option<Instant> = None;
    Application::new()
        .accessibility(false)
        .system_fonts(false)
        .app_id("com.example.WindowActions")
        .window_geometry_changed(|_, geometry, _| {
            // Maximized, minimized and fullscreen bounds are not normal bounds.
            assert!(
                [SIZE, [600., 400.]].contains(&geometry.inner_size),
                "{geometry:?}"
            );
        })
        .woken(move |cx| {
            let window = opened.borrow().clone().unwrap();
            if window.native_window().is_none() {
                return;
            }
            let Some(step) = STEPS.get(next) else {
                return;
            };
            let Some(start) = started else {
                (step.change)(&window);
                started = Some(Instant::now());
                return;
            };
            let applied = (step.applied)(&window);
            // Fullscreen animates, and a request can be lost on the way. The state has to last.
            let lasts = Duration::from_millis(if step.name.contains("fullscreen") { 1500 } else { 0 });
            since = applied.then(|| since.unwrap_or_else(Instant::now));
            let applied = since.is_some_and(|since| since.elapsed() >= lasts);
            if !applied && start.elapsed() < Duration::from_secs(8) {
                return;
            }
            eprintln!(
                "{}: {applied} after {:?}; {:?}, visible {:?}, minimized {:?}, maximized {}, fullscreen {}",
                step.name,
                start.elapsed(),
                native_size(&window),
                visible(&window),
                minimized(&window),
                window.is_maximized(),
                window.is_fullscreen(),
            );
            if !applied {
                failed.borrow_mut().push(step.name);
            }
            next += 1;
            (started, since) = (None, None);
            if next == STEPS.len() {
                cx.exit().unwrap();
            }
        })
        .run(|cx| {
            let root = cx.new(|_| TestView);
            let icon = rxui::Image::from_rgba8(16, 16, vec![255; 16 * 16 * 4])?;
            let handle = cx.open_window(
                WindowOptions::new().title("Window actions").icon(icon),
                root,
            )?;
            handle.set_visible(false);
            handle.set_size(SIZE[0], SIZE[1])?;
            *window.borrow_mut() = Some(handle);
            let wake = cx.wake_handle()?;
            std::thread::spawn(move || {
                while wake.wake().is_ok() {
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            Ok(())
        })?;
    assert_eq!(*failures.borrow(), [""; 0]);
    Ok(())
}
