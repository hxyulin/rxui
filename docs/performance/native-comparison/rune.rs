use rune::{AppSpec, Color, Cx, El, LiveText, TextStyle, Tx, Waker, col, el, row, text};
use std::{
    sync::Once,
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
const BLACK: Color = Color {
    r: 0.,
    g: 0.,
    b: 0.,
    a: 1.,
};
const WHITE: Color = Color {
    r: 1.,
    g: 1.,
    b: 1.,
    a: 1.,
};
const GRAY: Color = Color {
    r: 0.9,
    g: 0.9,
    b: 0.9,
    a: 1.,
};

struct State {
    mode: String,
    count: i32,
    cells: Vec<LiveText>,
}

impl State {
    fn resize(&self) -> bool {
        self.mode.ends_with("resize") || self.mode.ends_with("resizes")
    }
}

fn init() -> State {
    State {
        mode: std::env::var("MODE").unwrap_or("idle".into()),
        count: 0,
        cells: (0..N).map(|i| LiveText::new(format!("{i}.00"))).collect(),
    }
}

fn label(value: impl Into<String>) -> El {
    text(value.into())
        .font(TextStyle::new(13., 400.))
        .color(BLACK)
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    if s.mode == "idle" {
        return col()
            .w_full()
            .h_full()
            .fill(WHITE)
            .padding(24.)
            .gap(12.)
            .child(label(format!("Count: {}", s.count)))
            .child(
                el().key("increase")
                    .role("button")
                    .label("Increase")
                    .focusable(true)
                    .size(80., 24.)
                    .radius(6.)
                    .fill(GRAY)
                    .on_press(|s: &mut State| s.count += 1)
                    .child(label("Increase")),
            );
    }
    let mut grid = col().w_full().h_full().fill(WHITE).padding(10.).gap(5.);
    for (y, cells) in s.cells.chunks(20).enumerate() {
        let mut line = row().gap(2.);
        for (x, cell) in cells.iter().enumerate() {
            let i = y * 20 + x;
            let label = label(format!("{i}.00")).key(format!("cell-{i}"));
            line = line.child(if s.resize() {
                label.instant_changes().live_text_reflow(cell)
            } else {
                label.size(52., 20.).live_text(cell)
            });
        }
        grid = grid.child(line);
    }
    grid
}

fn poll(_: &mut State, _: f64, _: &mut Tx) -> bool {
    static READY: Once = Once::new();
    READY.call_once(|| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        println!("READY {}", now.as_secs_f64());
    });
    false
}

fn setup(s: &mut State, _: Waker) {
    if s.mode == "idle" {
        return;
    }
    let (one, resize, cells) = (s.mode.starts_with("one"), s.resize(), s.cells.clone());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        let mut due = Instant::now();
        for t in 1usize.. {
            if one {
                cells[t % N].set(value(t, t % N, resize));
            } else {
                for (i, cell) in cells.iter().enumerate() {
                    cell.set(value(t, i, resize));
                }
            }
            due += Duration::from_secs(1) / 120;
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
        }
    });
}

fn main() {
    rune::run(AppSpec::<State> {
        setup: Some(setup),
        poll: Some(poll),
        ..AppSpec::new("Rune", (1100., 520.), init, view)
    });
}
