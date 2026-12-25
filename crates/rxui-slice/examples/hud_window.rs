//! A HUD over generated video with 60 pictures per second from another thread.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example hud_window -- --seconds 30
//! ```
//!
//! With `--seconds`, it stops the video after this time, waits five seconds to measure the idle
//! window, and prints the results. `--still` leaves out the video. `--input` moves the pointer
//! about eight times a second with events that only this application gets. Nothing is drawn while
//! the screen is off or locked. `--offscreen` measures the frames without a window.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]
use rxui_slice::{Align, Entity, Ui, Value, View, Writer, engine::Engine, scene::Paint};

#[cfg(target_os = "macos")]
#[path = "shared/meter.rs"]
mod meter;

/// Eight panels with a shadow, a bar of 13 cells and six numbers.
struct Hud {
    health: Vec<Value<String>>,
    pointer: Value<String>,
    clicks: Value<i32>,
}
impl Hud {
    fn new() -> Self {
        Self {
            health: (0..8).map(|i| Value::new(format!("HP {i}"))).collect(),
            pointer: Value::default(),
            clicks: Value::new(0),
        }
    }
}
impl View for Hud {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // One entry in the scene scales the whole HUD to the window.
        ui.fit([1920., 1080.])
            .on_pointer_move(|this, event, _| {
                let [x, y] = event.position;
                this.pointer.set(format!("{x:.0}, {y:.0}"));
            })
            .show(|ui| {
                ui.column().padding(30.).gap(750.).show(|ui| {
                    for panels in self.health.chunks(4) {
                        ui.row().gap(60.).show(|ui| {
                            for health in panels {
                                panel(ui, health);
                            }
                        });
                    }
                });
                ui.row()
                    .align_self(Align::Start, Align::Start)
                    .offset([850., 500.])
                    .gap(12.)
                    .show(|ui| {
                        ui.button("Reset")
                            .padding(8.)
                            .radius(6.)
                            .background(Paint::rgba(34, 46, 60, 230))
                            .hover_background(Paint::rgba(70, 90, 120, 255))
                            .on_click(|this, _| this.clicks.update(|n| *n += 1));
                        ui.label(&self.clicks).width(40.);
                        ui.label(&self.pointer).width(120.).tabular();
                    });
            });
    }
}
fn panel(ui: &mut Ui<'_, Hud>, health: &Value<String>) {
    ui.column()
        .width(400.)
        .height(120.)
        .padding(10.)
        .gap(8.)
        .radius(8.)
        .border(0.75)
        .border_color(Paint::rgba(128, 153, 182, 90))
        .background(Paint::rgba(14, 22, 34, 231))
        .shadow(4., Paint::rgba(0, 0, 0, 120))
        .show(|ui| {
            let label = ui.label(health).font_size(22.).weight(600).tabular();
            label.width(200.).height(28.);
            ui.row().gap(3.).show(|ui| {
                for i in 0..13 {
                    let alpha = if i < 8 { 255 } else { 60 };
                    ui.block()
                        .width(26.)
                        .height(12.)
                        .radius(1.)
                        .background(Paint::rgba(91, 160, 255, alpha));
                }
            });
            ui.row().gap(6.).show(|ui| {
                for i in 0..5 {
                    ui.stack()
                        .width(66.)
                        .height(30.)
                        .radius(4.)
                        .background(Paint::rgba(34, 46, 60, 255))
                        .show(|ui| {
                            ui.label(format!("{}", 400 + i)).font_size(19.);
                        });
                }
            });
        });
}

fn engine() -> Engine {
    let mut engine = Engine::new();
    let font = std::fs::read("/System/Library/Fonts/SFNS.ttf").expect("macOS has its font");
    engine.load_font(font).expect("the font is valid");
    engine.set_family("System Font");
    engine
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use meter::{meter, post_move, process};
    use rxui_slice::host::{Host, Report, WindowOptions};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let seconds = (args.iter().position(|a| a == "--seconds"))
        .and_then(|at| args.get(at + 1))
        .map(|s| s.parse::<f64>())
        .transpose()?;

    if has("--offscreen") {
        return offscreen();
    }
    let mut host = Host::new(engine())?;
    let hud = Hud::new();
    let writers: Vec<_> = hud.health.iter().map(Value::writer).collect();
    let (stream, video) = host.video();
    let has_video = !has("--still");
    host.open(
        WindowOptions {
            title: "HUD over video".into(),
            size: [1280., 720.],
            video: has_video.then_some(stream),
            ..WindowOptions::default()
        },
        &Entity::new(hud),
    );

    let meter = meter();
    let (active, moves) = (Arc::new(AtomicBool::new(true)), has("--input"));
    let wakes = meter.borrow().wakes.clone();
    if seconds.is_some() || moves {
        let (meter, active) = (meter.clone(), active.clone());
        let (mut last, mut step) = (0., 0u32);
        host.on_report(move |report| {
            let sleeps = matches!(report, Report::Sleep);
            meter.borrow_mut().report(report);
            let now = rxui_slice::host::now();
            // The interval drifts through the refreshes of the display.
            if moves && sleeps && active.load(Ordering::Relaxed) && now - last > 0.1237 {
                (last, step) = (now, step + 1);
                post_move(200. + f64::from(step % 50) * 7., 300.);
            }
        });
    }
    let stopper = host.stopper();
    let source = std::thread::spawn(move || {
        // Wakes the UI thread also without video, so that it can post the input.
        let pictures = play(&video, &writers, has_video, seconds);
        active.store(false, Ordering::Relaxed);
        if seconds.is_some() {
            let second = std::time::Duration::from_secs(1);
            std::thread::sleep(second);
            let (before, woken) = (process(), wakes.load(Ordering::Relaxed));
            std::thread::sleep(second * 5);
            let after = process();
            println!(
                "{pictures} pictures, then idle for 5 s: {:.3}% CPU, {} wakes of the UI thread, \
                 {} of the process",
                (after.cpu - before.cpu) / 5. * 100.,
                wakes.load(Ordering::Relaxed) - woken,
                after.wakes - before.wakes
            );
            stopper.stop();
        }
    });
    host.run()?;
    if seconds.is_some() {
        source.join().expect("the thread of the video panicked");
        meter.borrow_mut().print();
    }
    Ok(())
}

/// The work of the UI thread per frame, without a window and its events.
#[cfg(target_os = "macos")]
fn offscreen() -> Result<(), Box<dyn std::error::Error>> {
    use meter::{percentile, thread_usage};
    use rxui_slice::{
        Window,
        host::{Canvas, Picture, Renderer, VideoStream, now},
        metal::OffscreenTexture,
        scene::VideoId,
    };
    const FRAMES: usize = 240;
    println!(
        "{:26} {:>20} {:>12} {:>12}",
        "", "million instructions", "microseconds", "95%"
    );
    for (name, has_picture, has_value) in [
        ("new picture of 1920x1080", true, false),
        ("one label changes", false, true),
        ("both", true, true),
    ] {
        let mut renderer = Renderer::new(engine())?;
        let hud = Hud::new();
        let health = hud.health.clone();
        let (stream, writer) = VideoStream::new(VideoId(1), || ());
        let window = Window::new(&Entity::new(hud), [1280., 720.], 2.);
        let mut canvas = Canvas::new(window, Some(std::rc::Rc::new(stream)));
        let texture = OffscreenTexture::new(renderer.metal(), [2560, 1440])?;
        let mut picture = Some(Picture {
            size: [1920, 1080],
            luma: vec![120; 1920 * 1080],
            chroma: vec![128; 1920 * 540],
        });
        let (mut instructions, mut time) = (Vec::new(), Vec::new());
        for index in 0..FRAMES + 30 {
            if has_picture || index == 0 {
                let new = picture.take().expect("the stream gave one back");
                let old = writer.send(new.clone());
                picture = Some(old.unwrap_or(new));
            }
            if has_value {
                health[index % 8].set(format!("HP {}", 100 + index % 300));
            }
            // The clock of the CPU is then as slow as it is for a real video.
            std::thread::sleep(std::time::Duration::from_millis(12));
            let (before, start) = (thread_usage().0, now());
            let drawn = renderer.draw(&mut canvas, [2560, 1440], 2., texture.target())?;
            let (after, end) = (thread_usage().0, now());
            assert!(drawn.is_some(), "each frame has a change");
            if index >= 30 {
                instructions.push((after - before) as f64 / 1e6);
                time.push((end - start) * 1e6);
            }
        }
        println!(
            "{name:26} {:20.3} {:12.1} {:12.1}",
            percentile(&mut instructions, 0.5),
            percentile(&mut time, 0.5),
            percentile(&mut time, 0.95)
        );
    }
    Ok(())
}

/// Sends 60 moving pictures a second, and changes a value for every sixth.
#[cfg(target_os = "macos")]
fn play(
    video: &rxui_slice::host::VideoWriter,
    values: &[Writer<String>],
    has_video: bool,
    seconds: Option<f64>,
) -> u32 {
    use rxui_slice::host::Picture;
    use std::time::{Duration, Instant};
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    let wave: Vec<u8> = (0..WIDTH * 2)
        .map(|x| (90. + 50. * (x as f32 * std::f32::consts::TAU / 480.).sin()) as u8)
        .collect();
    let new = || Picture {
        size: [WIDTH as u32, HEIGHT as u32],
        luma: vec![0; WIDTH * HEIGHT],
        chroma: vec![128; WIDTH * HEIGHT / 2],
    };
    let start = Instant::now();
    let mut spare = None;
    let mut count = 0u32;
    while seconds.is_none_or(|s| start.elapsed().as_secs_f64() < s) {
        if has_video {
            let mut picture: Picture = spare.take().unwrap_or_else(new);
            for (y, row) in picture
                .luma
                .as_chunks_mut::<WIDTH>()
                .0
                .iter_mut()
                .enumerate()
            {
                let from = (count as usize * 8 + y) % 480;
                row.copy_from_slice(&wave[from..from + WIDTH]);
            }
            spare = video.send(picture);
        }
        if count.is_multiple_of(6) {
            let value = &values[count as usize / 6 % values.len()];
            value.set(format!("HP {}", 100 + count % 300));
        }
        count += 1;
        let next = start + Duration::from_secs_f64(f64::from(count) / 60.);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    count
}

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("this example needs macOS");
}
