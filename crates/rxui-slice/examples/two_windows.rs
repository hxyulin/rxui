//! One entity in two windows, and a panel that goes from one window to the other.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example two_windows
//! ```
//!
//! What to look at: write into the note and press "Move". The panel is in the other window at once,
//! with its text and a video that runs on. The dialog of "Ask" is there too if it was open. After
//! "Lock", the hidden pointer belongs to the panel, so the lock ends with a move. A window that
//! closes gives the panel to the other one.
//!
//! `--seconds 5` stops after this time and prints how many frames each window drew. Nothing is
//! drawn while the screen is off or locked. `--backend cpu` draws without the GPU. `--every`
//! changes the value with each frame. `--samples FILE` writes the results to a file. `--plain`
//! leaves out the panel. `--moves N` moves the panel N times a second, with and without its dialog,
//! and fails if anything stayed behind. On Linux, `--decoder "PROGRAM FILE"` shows the pictures of
//! a hardware decoder without a copy, see `shared/decoder.c`.
use rxui_slice::{
    ElementRef, Entity, Movable, Task, Ui, Value, View, WindowEvent, host::VideoStream,
    scene::Paint,
};
use std::{cell::Cell, fmt::Write, rc::Rc, time::Duration};

#[path = "shared/backend.rs"]
mod backend;
#[cfg(target_os = "linux")]
#[path = "shared/decoder.rs"]
mod decoder;
#[path = "shared/meter.rs"]
mod meter;
#[path = "shared/samples.rs"]
mod samples;
#[path = "shared/usage.rs"]
mod usage;

const BLUE: Paint = Paint::rgba(50, 90, 170, 255);

/// What moves.
struct Panel {
    video: Rc<VideoStream>,
    note: Value<String>,
    input: ElementRef,
    has_focus: Cell<bool>,
    is_asked: Value<bool>,
    /// What the window told.
    state: Value<String>,
    /// The number of the window that shows it.
    place: Value<usize>,
    /// The time between moves without a person.
    pause: Option<Duration>,
    /// How many there were, and before how many the note had lost the focus.
    moves: Rc<Cell<(u32, u32)>>,
    task: Option<Task>,
}
impl Panel {
    fn go(&self) {
        self.place.update(|place| *place = 1 - *place);
    }
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, cx| {
            let Some(pause) = this.pause else { return };
            cx.focus(&this.input);
            this.task = Some(cx.after(pause, Self::next));
        });
        ui.column()
            .padding(12.)
            .gap(10.)
            .width(320.)
            .height(300.)
            .radius(8.)
            .background(Paint::rgba(34, 38, 48, 255))
            .on_window(|this, change, cx| {
                let Some(window) = cx.window() else { return };
                this.state.set(format!(
                    "focus {}, pointer {:?}",
                    window.has_focus(),
                    window.pointer_lock()
                ));
                if let WindowEvent::Lock(lock) = change {
                    window.set_cursor_hidden(lock.is_active());
                }
            })
            .show(|ui| {
                ui.stack().height(150.).show(|ui| {
                    ui.video(&self.video);
                    ui.column().padding(8.).show(|ui| {
                        ui.label("Above the video")
                            .color(Paint::rgba(255, 255, 255, 255));
                    });
                });
                ui.text_input(&self.note)
                    .placeholder("Note")
                    .reference(&self.input)
                    .on_focus(|this, has_focus, _| this.has_focus.set(*has_focus));
                ui.row().gap(8.).show(|ui| {
                    button(ui, "Move").on_click(|this, _| this.go());
                    button(ui, "Ask").on_click(|this, _| this.is_asked.set(true));
                    button(ui, "Lock").on_click(|_, cx| {
                        if let Some(window) = cx.window() {
                            window.lock_pointer();
                        }
                    });
                });
                ui.label(&self.state);
                let is_asked = self.is_asked.derive(|on| on.then_some(()));
                ui.dialog(&is_asked, |_, (), ui| {
                    ui.column()
                        .padding(20.)
                        .gap(12.)
                        .radius(8.)
                        .background(Paint::rgba(60, 66, 80, 255))
                        .show(|ui| {
                            ui.label("This dialog moves along.");
                            ui.row().gap(8.).show(|ui| {
                                button(ui, "Move").on_click(|this, _| this.go());
                                button(ui, "Close").on_click(|this, _| this.is_asked.set(false));
                            });
                        });
                })
                .on_close_request(|this, _| this.is_asked.set(false));
            });
    }
}
impl Panel {
    /// One step of `--moves`.
    fn next(&mut self, cx: &mut rxui_slice::Cx<'_, Self>) {
        let (count, lost) = self.moves.get();
        // A dialog has the focus while it is open, and gives it back.
        let is_lost = !self.is_asked.get() && !self.has_focus.get();
        self.moves.set((count + 1, lost + u32::from(is_lost)));
        self.note.set(format!("{} moves", count + 1));
        self.is_asked.set(count % 4 >= 2);
        self.go();
        self.task = self.pause.map(|pause| cx.after(pause, Self::next));
    }
}
fn button<'u, 'a, V: 'static>(
    ui: &'u mut Ui<'a, V>,
    text: &'static str,
) -> rxui_slice::Element<'u, Ui<'a, V>, rxui_slice::kinds::Button> {
    ui.button(text)
        .padding(8.)
        .radius(6.)
        .background(BLUE)
        .hover_background(Paint::rgba(70, 115, 205, 255))
}

/// The content of one window.
struct Desk {
    number: usize,
    counter: Entity<Counter>,
    panel: Movable,
    /// The window with the panel.
    place: Value<usize>,
}
impl View for Desk {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let number = self.number;
        ui.on_unmount(|this, _| {
            // The other window gets the panel of one that closes.
            if this.place.get() == this.number {
                this.place.set(1 - this.number);
            }
        });
        ui.row().gap(12.).show(|ui| {
            ui.view(&self.counter);
            ui.when(
                move |this| this.place.get() == number,
                |this, ui| {
                    ui.movable(&this.panel);
                },
            );
        });
    }
}

struct Counter {
    count: Value<i32>,
    seconds: Value<u32>,
}
impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(20.).gap(12.).width(300.).show(|ui| {
            ui.label("Both windows show the same state.");
            ui.text(|this, out| write!(out, "Seconds from another thread: {}", this.seconds.get()));
            ui.row().gap(12.).show(|ui| {
                ui.button("Increase")
                    .padding(8.)
                    .radius(6.)
                    .background(Paint::rgba(50, 90, 170, 255))
                    .hover_background(Paint::rgba(70, 115, 205, 255))
                    .on_click(|this, _| this.count.update(|n| *n += 1));
                ui.label(&self.count).font_size(24.).width(80.);
            });
            ui.scroll().height(150.).width(300.).show(|ui| {
                for i in 0..40 {
                    ui.label(format!("Each window scrolls alone, row {i}"));
                }
            });
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::{has, value};
    use rxui_slice::{
        WindowOptions,
        host::{Report, video},
    };
    use std::cell::RefCell;

    meter::start();
    let seconds = value("--seconds").map(|s| s.parse()).transpose()?;
    let mut host = backend::app("org.example.windows")?.host()?;
    let counter = Counter {
        count: Value::new(0),
        seconds: Value::new(0),
    };
    let writer = counter.seconds.writer();
    let every = has("--every").then(|| counter.seconds.clone());
    let counter = Entity::new(counter);
    let (video, pictures) = video();
    let moves = Rc::new(Cell::new((0, 0)));
    let rate = value("--moves").map(|n| n.parse::<f64>()).transpose()?;
    let place = Value::new(0);
    let panel = Movable::new(&Entity::new(Panel {
        video,
        note: Value::default(),
        input: ElementRef::new(),
        has_focus: Cell::new(false),
        is_asked: Value::new(false),
        state: Value::default(),
        place: place.clone(),
        pause: rate.map(|rate| Duration::from_secs_f64(1. / rate)),
        moves: moves.clone(),
        task: None,
    }));
    let has_panel = !has("--plain");
    if has_panel {
        std::thread::spawn(move || play(&pictures));
    }
    // All frames of a window, and those with a new picture.
    let frames = Rc::new(RefCell::new([[0; 2]; 2]));
    let is_slow = every.is_none();
    let run = seconds.map(|seconds| {
        let frames = frames.clone();
        meter::Run::new(&mut host, seconds, move |report| {
            if let Report::Frame {
                window, picture, ..
            } = report
            {
                let count = &mut frames.borrow_mut()[*window];
                count[0] += 1;
                count[1] += u32::from(picture.is_some());
                if let (0, Some(value)) = (window, &every) {
                    value.update(|n| *n += 1);
                }
            }
        })
    });
    std::thread::spawn(move || {
        for second in (1..).take_while(|_| is_slow) {
            std::thread::sleep(Duration::from_secs(1));
            writer.set(second);
        }
    });
    host.run(move |cx| {
        for (number, title) in ["First", "Second"].into_iter().enumerate() {
            let size = if has_panel {
                [680., 340.]
            } else {
                [420., 340.]
            };
            let options = WindowOptions::new(title)
                .size(size)
                .background([0.09, 0.1, 0.13, 1.]);
            if !has_panel {
                cx.open_window(options, &counter);
                continue;
            }
            let desk = Desk {
                number,
                counter: counter.clone(),
                panel: panel.clone(),
                place: place.clone(),
            };
            cx.open_window(options, &Entity::new(desk));
        }
    })?;
    if let Some(run) = run {
        run.finish(value("--samples"))?;
        let [first, second] = *frames.borrow();
        println!("frames of the two windows: {}, {}", first[0], second[0]);
        if rate.is_some() {
            let (count, lost) = moves.get();
            println!(
                "{count} moves, {lost} without the focus, frames with a new picture: {}, {}",
                first[1], second[1]
            );
            if count < 2 || lost > 0 || first[1] == 0 || second[1] == 0 {
                return Err("something stayed behind".into());
            }
        }
    }
    Ok(())
}
/// Sends 60 pictures a second with a moving wave.
fn play(video: &rxui_slice::host::VideoWriter) {
    use rxui_slice::host::Picture;
    #[cfg(target_os = "linux")]
    if let Some(command) = backend::value("--decoder") {
        if let Err(error) = decoder::play(video, &command, true, |_| true) {
            eprintln!("the decoder failed: {error}");
        }
        return;
    }
    const SIZE: [usize; 2] = [640, 360];
    let new = || Picture {
        size: SIZE.map(|v| v as u32),
        luma: vec![0; SIZE[0] * SIZE[1]],
        chroma: (0..SIZE[0] * SIZE[1] / 2)
            .map(|i| (88 + i % SIZE[0] * 80 / SIZE[0]) as u8)
            .collect(),
    };
    let mut spare = None;
    let mut count = 0usize;
    loop {
        let mut picture: Picture = spare.take().unwrap_or_else(new);
        for (y, row) in picture
            .luma
            .as_chunks_mut::<{ SIZE[0] }>()
            .0
            .iter_mut()
            .enumerate()
        {
            for (x, luma) in row.iter_mut().enumerate() {
                *luma = 40 + ((x + y + count * 4) % 160) as u8;
            }
        }
        spare = video.send(picture);
        count += 1;
        std::thread::sleep(Duration::from_secs(1) / 60);
    }
}
