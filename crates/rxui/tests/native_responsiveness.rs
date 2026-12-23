//! Desktop integration test: background work must not hold back frames.
//! Opens a window for about three seconds; run with `RXUI_TEST_NATIVE_WINDOW=1`.
use rxui::prelude::*;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

const FLOOD: Duration = Duration::from_secs(1);
const TASKS: u32 = 10_000;

struct Model {
    wakes: u32,
    results: u32,
}
impl View for Model {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        label(format!("{} {}", self.wakes, self.results))
    }
}
#[derive(Default)]
struct Log {
    model: Option<Entity<Model>>,
    frames: Vec<Instant>,
    /// Start of the wake flood, its last callback, and the last task result.
    marks: Vec<Instant>,
}
fn work() {
    let start = Instant::now();
    while start.elapsed() < Duration::from_micros(100) {
        std::hint::spin_loop();
    }
}

fn main() -> Result<(), ApplicationError> {
    // Winit requires the process main thread on macOS, so this test owns main.
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(30));
        eprintln!("timed out waiting for the background work to finish");
        std::process::exit(1);
    });
    let log = Rc::new(RefCell::new(Log::default()));
    let (submitted, woken) = (log.clone(), log.clone());
    Application::new()
        .frame_submitted(move |_, _, cx| {
            let mut log = submitted.borrow_mut();
            log.frames.push(Instant::now());
            if !log.marks.is_empty() {
                return;
            }
            let start = Instant::now();
            log.marks.push(start);
            let wake = cx.wake_handle().unwrap();
            std::thread::spawn(move || {
                while start.elapsed() < FLOOD {
                    wake.wake().unwrap();
                }
                // Everything sent so far is delivered before this one.
                std::thread::sleep(Duration::from_millis(100));
                wake.wake().unwrap();
            });
        })
        .woken(move |cx| {
            let mut log = woken.borrow_mut();
            let model = log.model.clone().unwrap();
            work();
            model.update(cx, |model, _| model.wakes += 1);
            if log.marks.len() != 1 || log.marks[0].elapsed() < FLOOD + Duration::from_millis(50) {
                return;
            }
            log.marks.push(Instant::now());
            let done = woken.clone();
            for _ in 0..TASKS {
                let (model, done) = (model.clone(), done.clone());
                cx.spawn(async {}, move |_, cx| {
                    work();
                    let results = model.update(cx, |model, _| {
                        model.results += 1;
                        model.results
                    });
                    if results == TASKS {
                        done.borrow_mut().marks.push(Instant::now());
                        cx.exit().unwrap();
                    }
                })
                .detach();
            }
        })
        .run(|cx| {
            let model = cx.new(|_| Model {
                wakes: 0,
                results: 0,
            });
            log.borrow_mut().model = Some(model.clone());
            cx.open_window(WindowOptions::new(), model)?;
            Ok(())
        })?;

    let log = log.borrow();
    for (name, period) in ["wake flood", "task flood"]
        .iter()
        .zip(log.marks.windows(2))
    {
        let mut times = vec![period[0]];
        times.extend(
            log.frames
                .iter()
                .filter(|t| **t > period[0] && **t < period[1]),
        );
        times.push(period[1]);
        let gap = times.windows(2).map(|w| w[1] - w[0]).max().unwrap();
        println!(
            "{name}: {} frames in {:?}, longest gap {gap:?}",
            times.len() - 2,
            period[1] - period[0]
        );
        assert!(times.len() > 12, "{name} held back frames");
    }
    Ok(())
}
