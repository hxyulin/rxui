use rxui::*;
use std::{
    thread,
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

fn ready() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    println!("READY {}", now.as_secs_f64());
}

struct Counter(Value<i32>);
impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|_, _| ready());
        ui.column().padding(24.).gap(12.).show(|ui| {
            ui.text(|this, out| write!(out, "Count: {}", this.0.get()));
            ui.button("Increase")
                .on_click(|this, _| this.0.update(|n| *n += 1));
        });
    }
}

struct Grid {
    cells: Vec<Value<String>>,
    one: bool,
    resize: bool,
}
impl Grid {
    fn new(cx: &mut Setup<Self>, mode: &str) -> Self {
        let sender = cx.sender(Self::change);
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(1));
            let mut due = Instant::now();
            for t in 1.. {
                if sender.send(t).is_err() {
                    return;
                }
                due += Duration::from_secs(1) / 120;
                thread::sleep(due.saturating_duration_since(Instant::now()));
            }
        });
        Self {
            cells: (0..N).map(|i| Value::new(format!("{i}.00"))).collect(),
            one: mode.starts_with("one"),
            resize: mode.ends_with("resize") || mode.ends_with("resizes"),
        }
    }
    fn change(&mut self, t: usize, _: &mut Cx<'_, Self>) {
        if self.one {
            self.cells[t % N].set(value(t, t % N, self.resize));
        } else {
            for (i, cell) in self.cells.iter().enumerate() {
                cell.set(value(t, i, self.resize));
            }
        }
    }
}
impl View for Grid {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|_, _| ready());
        ui.column().padding(10.).gap(5.).show(|ui| {
            for line in self.cells.chunks(20) {
                ui.row().gap(2.).show(|ui| {
                    for cell in line {
                        let label = ui.label(cell);
                        if !self.resize {
                            label.width(52.).height(20.);
                        }
                    }
                });
            }
        });
    }
}

fn main() -> Result<(), AppError> {
    let mode = std::env::var("MODE").unwrap_or("idle".into());
    // The program is built twice. `rxui-gpu` has the feature `gpu`.
    let rendering = if cfg!(feature = "gpu") {
        Rendering::Gpu
    } else {
        Rendering::Auto
    };
    App::new("org.example.labels")
        .rendering(rendering)
        .theme_mode(ThemeMode::Light)
        .run(move |cx| {
            let options = WindowOptions::new("RXUI").size([1100., 520.]);
            if mode == "idle" {
                cx.open_window(options, &Entity::new(Counter(Value::new(0))));
            } else {
                let grid = Entity::new_with(|cx| Grid::new(cx, &mode));
                cx.open_window(options, &grid);
            }
        })
}
