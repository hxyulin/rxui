//! Raw keys, a locked pointer, the focus and fullscreen, as a full-screen client uses them.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example capture_window
//! ```
//!
//! A click into the dark area locks the pointer, and Escape always ends the lock. F11 changes
//! fullscreen, and F10 asks for it and back at once. F9 locks without a click, and F8 makes a
//! listener panic.
//!
//! `--backend cpu` draws without the GPU, and `--fullscreen` starts so. `--log` prints each event
//! with its time. `--lose-link N` ends the lock N seconds after each start, as if a connection was
//! lost. `--load` changes 1,200 labels with each frame. `--seconds N` stops after this time, and
//! prints how long relative motion took from the mouse to the listener.
use rxui_slice::{
    Entity, KeyCode, PointerLock, Ui, Value, View, WindowChange, host::now, scene::Paint,
    unlock_pointer,
};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

#[path = "shared/backend.rs"]
mod backend;
#[path = "shared/usage.rs"]
mod usage;

/// Seconds from the mouse to the listener.
type Delays = Rc<RefCell<Vec<f64>>>;

struct Capture {
    keys: Value<BTreeSet<String>>,
    buttons: Value<u32>,
    /// Where the mouse would be, and its last step.
    aim: Value<[f64; 2]>,
    step: Value<[f64; 2]>,
    lock: Value<PointerLock>,
    /// Why there is no lock.
    refused: Value<bool>,
    has_focus: Value<bool>,
    is_fullscreen: Value<bool>,
    text: Value<String>,
    frames: Value<u32>,
    has_load: bool,
    has_log: bool,
    delays: Delays,
}
impl Capture {
    fn log(&self, text: impl FnOnce() -> String) {
        if self.has_log {
            println!("{:.6} {}", now(), text());
        }
    }
}
impl View for Capture {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let line = Paint::rgba(70, 76, 90, 255);
        let fact = |ui: &mut Ui<'_, Self>, name: &str| {
            ui.label(name.to_owned()).width(130.);
        };
        ui.column()
            .padding(20.)
            .gap(10.)
            .on_raw_key(|this, e, cx| {
                this.log(|| format!("key {:?} {} {}", e.code, e.pressed, e.repeat));
                let name = format!("{:?}", e.code);
                this.keys.update(|keys| match e.pressed {
                    true => keys.insert(name),
                    false => keys.remove(&name),
                });
                let Some(window) = cx.window() else { return };
                let is_locked = window.pointer_lock() != PointerLock::Off;
                if is_locked {
                    // Nothing else may use the keys, such as the input.
                    cx.prevent_default();
                }
                if !e.pressed || e.repeat {
                    return;
                }
                match e.code {
                    KeyCode::Escape => window.unlock_pointer(),
                    KeyCode::Function(8) => panic!("F8 was pressed"),
                    KeyCode::Function(9) => window.lock_pointer(),
                    KeyCode::Function(10) => {
                        window.set_fullscreen(!window.is_fullscreen());
                        window.set_fullscreen(window.is_fullscreen());
                    }
                    KeyCode::Function(11) => window.set_fullscreen(!window.is_fullscreen()),
                    _ => {}
                }
            })
            .on_motion(|this, e, _| {
                let delay = now() - e.time;
                this.delays.borrow_mut().push(delay);
                this.log(|| format!("motion {:?} {:.6}", e.delta, delay));
                this.aim.update(|aim| {
                    *aim = [aim[0] + e.delta[0], aim[1] + e.delta[1]];
                });
                this.step.set(e.delta);
            })
            .on_window(|this, change, _| {
                this.log(|| format!("window {change:?}"));
                match *change {
                    WindowChange::Focus(has_focus) => this.has_focus.set(has_focus),
                    WindowChange::Lock(lock) => {
                        this.lock.set(lock);
                        this.refused.set(false);
                    }
                    WindowChange::LockRefused => this.refused.set(true),
                    WindowChange::Fullscreen(is_on) => this.is_fullscreen.set(is_on),
                    _ => {}
                }
            })
            .show(|ui| {
                ui.row().show(|ui| {
                    fact(ui, "Focus");
                    ui.label(self.has_focus.derive(|on| if *on { "yes" } else { "no" }));
                });
                ui.row().show(|ui| {
                    fact(ui, "Pointer");
                    ui.label(self.lock.derive(|lock| format!("{lock:?}")));
                    ui.label(self.refused.derive(|r| if *r { "  refused" } else { "" }));
                });
                ui.row().show(|ui| {
                    fact(ui, "Fullscreen");
                    ui.label(
                        self.is_fullscreen
                            .derive(|on| if *on { "yes" } else { "no" }),
                    );
                });
                ui.row().show(|ui| {
                    fact(ui, "Held keys");
                    ui.label(self.keys.derive(|keys| {
                        keys.iter()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    }));
                });
                ui.row().show(|ui| {
                    fact(ui, "Held buttons");
                    ui.label(&self.buttons);
                });
                ui.row().show(|ui| {
                    fact(ui, "Motion");
                    let number = |[x, y]: &[f64; 2]| format!("{x:.1}, {y:.1}");
                    ui.label(self.aim.derive(number)).width(160.).tabular();
                    ui.label(self.step.derive(number)).tabular();
                });
                ui.text_input(&self.text)
                    .width(320.)
                    .padding(6.)
                    .border(1.)
                    .border_color(line)
                    .on_change(|this, e, _| {
                        this.log(|| format!("text {}", e.value));
                        this.text.set(e.value.clone());
                    });
                ui.stack()
                    .height(160.)
                    .radius(8.)
                    .background(Paint::rgba(14, 22, 34, 255))
                    .on_pointer_down(|this, e, cx| {
                        this.log(|| format!("button {:?} true", e.button));
                        this.buttons.update(|n| *n += 1);
                        // The release then comes here too.
                        cx.capture_pointer();
                        if let Some(window) = cx.window() {
                            window.lock_pointer();
                        }
                    })
                    .on_pointer_up(|this, e, _| {
                        this.log(|| format!("button {:?} false", e.button));
                        this.buttons.update(|n| *n = n.saturating_sub(1));
                    })
                    .show(|ui| {
                        ui.label("Click here to lock the pointer. Escape ends the lock.");
                    });
                if self.has_load {
                    for _ in 0..40 {
                        ui.row().gap(8.).show(|ui| {
                            for i in 0..30 {
                                ui.label(
                                    self.frames.derive(move |n| format!("{}", (n + i) % 1000)),
                                );
                            }
                        });
                    }
                }
            });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::{has, value};
    use rxui_slice::host::{Host, Report, WindowOptions};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    let number = |name| value(name).map(|s| s.parse::<f64>()).transpose();
    let seconds = number("--seconds")?;
    let lose_link = number("--lose-link")?;
    let mut host = Host::new(usage::engine(), backend::graphics()?)?;
    let delays = Delays::default();
    let capture = Capture {
        keys: Value::default(),
        buttons: Value::new(0),
        aim: Value::new([0.; 2]),
        step: Value::new([0.; 2]),
        lock: Value::new(PointerLock::Off),
        refused: Value::new(false),
        has_focus: Value::new(false),
        is_fullscreen: Value::new(false),
        text: Value::default(),
        frames: Value::new(0),
        has_load: has("--load"),
        has_log: has("--log"),
        delays: delays.clone(),
    };
    let link = capture.frames.writer();
    let (frames, has_load) = (capture.frames.clone(), capture.has_load);
    let options = WindowOptions {
        title: "Capture".into(),
        size: [1200., 860.],
        is_fullscreen: has("--fullscreen"),
        background: Some([0.09, 0.1, 0.13, 1.]),
        ..WindowOptions::default()
    };
    host.open(options, &Entity::new(capture));

    let is_lost = Arc::new(AtomicBool::new(false));
    let work = Rc::new(RefCell::new(Vec::new()));
    let (lost, frame_work) = (is_lost.clone(), work.clone());
    host.on_report(move |report| {
        // This is no listener of a window, like a message from a connection.
        if lost.swap(false, Ordering::Relaxed) {
            unlock_pointer();
        }
        if let Report::Frame { start, end, .. } = report {
            frame_work.borrow_mut().push(end - start);
            if has_load {
                frames.update(|n| *n += 1);
            }
        }
    });
    if let Some(after) = lose_link {
        std::thread::spawn(move || {
            for n in 0..u32::MAX {
                std::thread::sleep(Duration::from_secs_f64(after));
                is_lost.store(true, Ordering::Relaxed);
                // Wakes the UI thread.
                link.set(n);
            }
        });
    }
    if let Some(seconds) = seconds {
        let stopper = host.stopper();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs_f64(seconds));
            stopper.stop();
        });
    }
    host.run()?;
    if seconds.is_some() {
        for (name, times) in [("motion to listener", &delays), ("work of a frame", &work)] {
            let mut times = times.borrow_mut();
            times.sort_unstable_by(f64::total_cmp);
            let at = |part: f64| {
                let last = times.len().checked_sub(1)?;
                Some(times[(last as f64 * part) as usize] * 1e6)
            };
            let [half, most, all] = [0.5, 0.99, 1.].map(|part| at(part).unwrap_or(f64::NAN));
            println!(
                "{name}: {} times, median {half:.0} µs, 99% {most:.0} µs, longest {all:.0} µs",
                times.len()
            );
        }
    }
    Ok(())
}
