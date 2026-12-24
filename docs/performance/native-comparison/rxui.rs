use rxui::prelude::*;
use std::{
    cell::{Cell as Counted, RefCell},
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const N: usize = 400;

/// The text of label `i` after change `t`. No label takes over the recent text of another one,
/// because then a cache of shaped text would do most of the work. With `resize`, each text is
/// longer or shorter than the last one of its label.
fn value(t: usize, i: usize, resize: bool) -> String {
    let n = (t * 401 + i * 7919) % 100_000;
    let more = if resize { (t + t / N + i) % 4 } else { 0 };
    format!("{}.{:02}{}", n / 100, n % 100, &"..."[..more])
}

struct Counter(i32);
impl View for Counter {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .padding(24.)
            .gap(12.)
            .child(label(format!("Count: {}", self.0)))
            .child(button("Increase").on_click(cx.listener(|s, _, _| s.0 += 1)))
    }
}

struct Cell {
    text: String,
    resize: bool,
}
impl View for Cell {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let label = label(self.text.clone());
        if self.resize {
            label
        } else {
            label.size(52., 20.)
        }
    }
}

struct Grid(Vec<Entity<Cell>>);
impl View for Grid {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let rows = self.0.chunks(20);
        column()
            .padding(10.)
            .gap(5.)
            .children(rows.map(|r| row().gap(2.).children(r.iter().cloned())))
    }
}

fn main() -> Result<(), ApplicationError> {
    let mode = std::env::var("MODE").unwrap_or("idle".into());
    let (one, resize) = (
        mode.starts_with("one"),
        mode.ends_with("resize") || mode.ends_with("resizes"),
    );
    let cells: Rc<RefCell<Vec<Entity<Cell>>>> = Rc::default();
    let changed = cells.clone();
    let (ready, tick) = (Counted::new(false), Counted::new(0usize));
    Application::new()
        .frame_submitted(move |_, _, _| {
            if !ready.replace(true) {
                let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
                println!("READY {}", now.as_secs_f64());
            }
        })
        .woken(move |cx| {
            let t = tick.get() + 1;
            tick.set(t);
            let cells = changed.borrow();
            if one {
                cells[t % N].update(cx, |c, _| c.text = value(t, t % N, resize));
            } else {
                for (i, c) in cells.iter().enumerate() {
                    c.update(cx, |c, _| c.text = value(t, i, resize));
                }
            }
        })
        .run(move |cx| {
            let options = WindowOptions::new().title("RXUI").size(1100., 520.);
            if mode == "idle" {
                let counter = cx.new(|_| Counter(0));
                cx.open_window(options, counter)?;
                return Ok(());
            }
            let all: Vec<_> = (0..N)
                .map(|i| {
                    cx.new(|_| Cell {
                        text: format!("{i}.00"),
                        resize,
                    })
                })
                .collect();
            cells.borrow_mut().clone_from(&all);
            let grid = cx.new(|_| Grid(all));
            cx.open_window(options, grid)?;
            let wake = cx.wake_handle()?;
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                let mut due = Instant::now();
                while wake.wake().is_ok() {
                    due += Duration::from_secs(1) / 120;
                    std::thread::sleep(due.saturating_duration_since(Instant::now()));
                }
            });
            Ok(())
        })
}
