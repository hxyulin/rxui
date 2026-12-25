//! A HUD over generated video with 60 pictures per second from another thread.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example hud_window -- --seconds 30
//! ```
//!
//! With `--seconds`, it stops the video after this time, waits five seconds to measure the idle
//! window, and prints the results. `--still` leaves out the video and its values. `--every` changes
//! a value for each frame, or N times a second with `--rate N`. `--input` moves the pointer about ten times a second with events that
//! only this application gets. Nothing is drawn while the screen is off or locked. `--offscreen`
//! measures the frames without a window. `--backend cpu` draws without the GPU, and the video is
//! then a layer of its own, except on X11. `--fullscreen` covers the screen.
//!
//! On Linux, `--decoder "PROGRAM FILE"` shows the pictures of a hardware decoder without a copy,
//! see `shared/decoder.c`. If the compositor would show other colors, it asks the decoder to change
//! them, unless `--any-colors` accepts that.
//!
//! To compare versions, `--samples FILE` writes all times to a file in place of the results, and
//! `--table DIRECTORY` prints a table from such files with names as `video.metal.1`.
use rxui_slice::{Align, Entity, Ui, Value, View, Writer, scene::Paint};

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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::{has, value};
    use meter::{Load, Mover, meter, process};
    use rxui_slice::host::{Host, Report, WindowOptions};
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    meter::start();
    let seconds = value("--seconds").map(|s| s.parse::<f64>()).transpose()?;

    if has("--offscreen") {
        return offscreen(backend::graphics()?);
    }
    if let Some(directory) = value("--table") {
        print!("{}", samples::table(directory.as_ref())?);
        return Ok(());
    }
    let mut host = Host::new(usage::engine(), backend::graphics()?)?;
    let hud = Hud::new();
    let writers: Vec<_> = hud.health.iter().map(Value::writer).collect();
    let (stream, video) = host.video();
    let has_video = !has("--still");
    host.open(
        WindowOptions {
            title: "HUD over video".into(),
            size: [1280., 720.],
            is_fullscreen: has("--fullscreen"),
            video: has_video.then_some(stream),
            ..WindowOptions::default()
        },
        &Entity::new(hud),
    );

    let meter = meter();
    let active = Arc::new(AtomicBool::new(true));
    let mover = has("--input").then(|| Mover::new(active.clone(), host.tester()));
    let wakes = meter.borrow().wakes.clone();
    let frames = meter.borrow().frames_drawn.clone();
    let file = value("--samples");
    let is_table = file.is_some();
    let refresh = std::rc::Rc::new(std::cell::Cell::new(f64::NAN));
    if seconds.is_some() || mover.is_some() || has("--every") {
        let (meter, active, refresh) = (meter.clone(), active.clone(), refresh.clone());
        let every = has("--every").then(|| writers[0].clone());
        let mut opened = None;
        let mut pace = meter::Pace::new(&host);
        host.on_report(move |report| {
            if let Some(value) = every.as_ref().filter(|_| active.load(Ordering::Relaxed)) {
                pace.report(&report, |report| {
                    if let Report::Frame { frame, .. } = report {
                        value.set(format!("HP {}", 100 + frame % 300));
                    }
                });
            }
            if let Some(seconds) = mover.as_ref().and_then(Mover::find_window) {
                refresh.set(seconds * 1e3);
            }
            let mut meter = meter.borrow_mut();
            meter.report(report);
            // The window opens with an animation of the system.
            if is_table && opened != Some(f64::INFINITY) && meter.is_open() {
                let now = rxui_slice::host::now();
                if now - *opened.get_or_insert(now) > 0.4 {
                    opened = Some(f64::INFINITY);
                    meter.restart();
                }
            }
        });
    }
    let stopper = host.stopper();
    let source = std::thread::spawn(move || {
        let mut pictures = 0;
        let load = Load::measure(&frames, || {
            if has_video {
                pictures = play(&video, &writers, seconds);
            } else {
                std::thread::sleep(seconds.map_or(Duration::MAX, Duration::from_secs_f64));
            }
        });
        active.store(false, Ordering::Relaxed);
        if seconds.is_none() {
            return (0, None);
        }
        // The last frames, and the refreshes until the display stops calling.
        let (settle, idle) = if is_table { (0.25, 0.25) } else { (1., 5.) };
        std::thread::sleep(Duration::from_secs_f64(settle));
        let (before, woken) = (process(), wakes.load(Ordering::Relaxed));
        std::thread::sleep(Duration::from_secs_f64(idle));
        let after = process();
        let woken = wakes.load(Ordering::Relaxed) - woken;
        if !is_table {
            println!(
                "{pictures} pictures, then idle for {idle} s: {:.3}% CPU, {woken} wakes of the UI \
                 thread, {} of the process",
                (after.cpu - before.cpu) / idle * 100.,
                after.wakes - before.wakes
            );
        }
        stopper.stop();
        (woken, load)
    });
    host.run()?;
    if seconds.is_some() {
        let (woken, load) = source.join().expect("the thread of the video panicked");
        meter.borrow_mut().load = load;
        match file {
            Some(file) => {
                let mut all = meter.borrow_mut().samples();
                all.insert("refresh", vec![refresh.get()]);
                all.insert("idle-wakes", vec![f64::from(woken)]);
                samples::write(file.as_ref(), &all)?;
            }
            None => meter.borrow_mut().print(),
        }
    }
    Ok(())
}

/// The work of the UI thread per frame, without a window and its events.
#[cfg(target_os = "macos")]
fn offscreen(graphics: rxui_slice::host::Graphics) -> Result<(), Box<dyn std::error::Error>> {
    use meter::{percentile, thread_usage};
    use rxui_slice::{
        Window,
        cpu::{CpuTarget, Format},
        host::{Canvas, Graphics, Picture, Renderer, VideoStream, now},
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
        // A layer shows the video of the CPU backend, so it draws nothing for a new picture.
        if graphics == Graphics::Cpu && has_picture {
            continue;
        }
        let mut renderer = Renderer::new(usage::engine(), graphics)?;
        let hud = Hud::new();
        let health = hud.health.clone();
        let (stream, writer) = VideoStream::new(VideoId(1), || ());
        let window = Window::new(&Entity::new(hud), [1280., 720.], 2.);
        let (mut canvas, texture) = match renderer.metal() {
            Some(metal) => (
                Canvas::new(window, Some(std::rc::Rc::new(stream))),
                Some(OffscreenTexture::new(metal, [2560, 1440])?),
            ),
            None => (Canvas::above(window), None),
        };
        // A window uses two surfaces in turn.
        let bytes = if texture.is_some() {
            0
        } else {
            2560 * 1440 * 4
        };
        let mut surfaces = [vec![0u8; bytes], vec![0u8; bytes]];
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
            let drawn = match &texture {
                Some(texture) => renderer.draw(&mut canvas, [2560, 1440], 2., texture.target()),
                None => {
                    let [pixels, newest] = &mut surfaces;
                    let target = CpuTarget {
                        pixels,
                        stride: 2560 * 4,
                        format: Format::Bgra,
                        age: if index < 2 { 0 } else { 2 },
                        newest: (index > 0).then_some(newest),
                        is_layer: true,
                    };
                    renderer.draw(&mut canvas, [2560, 1440], 2., target)
                }
            }?;
            surfaces.swap(0, 1);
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

#[cfg(target_os = "linux")]
fn offscreen(_: rxui_slice::host::Graphics) -> Result<(), Box<dyn std::error::Error>> {
    Err("the example whole_frame measures this on Linux".into())
}

/// Sends 60 moving pictures a second, and changes a value for every sixth.
fn play(
    video: &rxui_slice::host::VideoWriter,
    values: &[Writer<String>],
    seconds: Option<f64>,
) -> u32 {
    use rxui_slice::host::Picture;
    use std::time::{Duration, Instant};
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    let wave: Vec<u8> = (0..WIDTH * 2)
        .map(|x| (90. + 50. * (x as f32 * std::f32::consts::TAU / 480.).sin()) as u8)
        .collect();
    // Blue changes from left to right, and red from top to bottom, so that a wrong conversion
    // is visible.
    let chroma = |y: usize| {
        (0..WIDTH / 2).flat_map(move |x| {
            [
                (78 + x * 100 / (WIDTH / 2)) as u8,
                (78 + y * 100 / (HEIGHT / 2)) as u8,
            ]
        })
    };
    let new = || Picture {
        size: [WIDTH as u32, HEIGHT as u32],
        luma: vec![0; WIDTH * HEIGHT],
        chroma: (0..HEIGHT / 2).flat_map(chroma).collect(),
    };
    let start = Instant::now();
    let set_value = |count: u32| {
        if count.is_multiple_of(6) {
            let value = &values[count as usize / 6 % values.len()];
            value.set(format!("HP {}", 100 + count % 300));
        }
    };
    #[cfg(target_os = "linux")]
    if let Some(command) = backend::value("--decoder") {
        let goes_on = |count| {
            set_value(count);
            seconds.is_none_or(|s| start.elapsed().as_secs_f64() < s)
        };
        let any_colors = backend::has("--any-colors");
        return decoder::play(video, &command, any_colors, goes_on).expect("the decoder works");
    }
    let mut spare = None;
    let mut count = 0u32;
    while seconds.is_none_or(|s| start.elapsed().as_secs_f64() < s) {
        let mut picture: Picture = spare.take().unwrap_or_else(new);
        let rows = picture.luma.as_chunks_mut::<WIDTH>().0;
        for (y, row) in rows.iter_mut().enumerate() {
            let from = (count as usize * 8 + y) % 480;
            row.copy_from_slice(&wave[from..from + WIDTH]);
        }
        spare = video.send(picture);
        set_value(count);
        count += 1;
        let next = start + Duration::from_secs_f64(f64::from(count) / 60.);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    count
}
