//! Controls in a real window: inputs, a combobox, a long list with a filter, and a dashboard.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example controls_window
//! ```
//!
//! `--backend cpu` draws without the GPU. `--seconds` stops after this time and prints the
//! results, or writes them to the file of `--samples`. In this time, one number of the dashboard
//! changes with each frame, and its chart moves ten times a second. With `--list`, there is only
//! one window with the list, which scrolls by 8 pixels with each frame. `--fullscreen` lets it
//! cover the screen.
use rxui_slice::Entity;

#[path = "shared/backend.rs"]
mod backend;
#[path = "shared/controls.rs"]
mod controls;
#[path = "shared/dashboard.rs"]
mod dashboard;
#[path = "shared/meter.rs"]
mod meter;
#[path = "shared/controls_page.rs"]
mod page;
#[path = "shared/samples.rs"]
mod samples;
#[path = "shared/usage.rs"]
mod usage;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    use backend::{has, value};
    use rxui_slice::{
        WindowOptions,
        embed::{Report, TestInput, now},
    };

    meter::start();
    let seconds = value("--seconds").map(|s| s.parse()).transpose()?;
    let mut host = backend::app("org.example.controls")?.host()?;
    let options = |title: &str, size| {
        WindowOptions::new(title)
            .size(size)
            .background(rxui_slice::Color::rgb(23, 26, 33))
            .fullscreen(has("--fullscreen"))
    };
    if has("--list") {
        let list = Entity::new(controls::Filtered::new(10_000));
        let tester = host.tester();
        let run = seconds.map(|seconds| {
            tester.send(0, TestInput::Move([200., 200.]));
            meter::Run::new(&mut host, seconds, move |report| {
                if let Report::Frame { .. } = report {
                    tester.send(0, TestInput::Wheel([0., 8.]));
                }
            })
        });
        host.run(move |cx| {
            cx.open_window(options("List", [1100., 520.]), &list);
        })?;
        return Ok(run.map_or(Ok(()), |run| run.finish(value("--samples")))?);
    }
    let dashboard = dashboard::Dashboard::new(40);
    let number = dashboard.cards[0].number.clone();
    let line = dashboard.line.clone();
    let run = seconds.map(|seconds| {
        let mut chart = 0;
        meter::Run::new(&mut host, seconds, move |report| {
            if let Report::Frame {
                window: 1, frame, ..
            } = report
            {
                number.set(*frame as f64);
                let next = (now() * 10.) as usize;
                if std::mem::replace(&mut chart, next) != next {
                    let count = line.with(Vec::len);
                    line.set(dashboard::wave(count, next % 1000));
                }
            }
        })
    });
    host.run(move |cx| {
        let controls = Entity::new(page::Controls::new());
        cx.open_window(options("Controls", [680., 460.]), &controls);
        cx.open_window(options("Dashboard", [1280., 800.]), &Entity::new(dashboard));
    })?;
    Ok(run.map_or(Ok(()), |run| run.finish(value("--samples")))?)
}
