//! A tour through what only a person can check: a touchpad, drags between windows, input methods, the
//! menu, the settings of the system, movement and VoiceOver.
//!
//! ```sh
//! cargo run --release -p rxui --features native --example hands -- --results answers.txt
//! ```
//!
//! Each step has a few things to try. A mark appears at those that the program sees by itself. The
//! answers go into the file line by line, so nothing is lost if the program ends early. With the
//! same file, it goes on at the first step without an answer.
//!
//! `--backend gpu` draws with the GPU. `--steps scroll,dock,motion` shows only these steps, and `--short` only what
//! depends on the way to draw.
#[cfg(any(
    test,
    all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    )
))]
mod tour;

#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use rxui::{App, Rendering, WindowOptions, embed::Report};
    use std::rc::Rc;
    use tour::{Record, Step, Tour};

    /// Shows what RXUI logs. The script writes it into a file.
    struct Log;
    impl log::Log for Log {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }
        fn log(&self, record: &log::Record<'_>) {
            if record.level() <= log::Level::Warn {
                eprintln!("{}: {}", record.level(), record.args());
            }
        }
        fn flush(&self) {}
    }
    log::set_logger(&Log).expect("nothing else logs");
    log::set_max_level(log::LevelFilter::Warn);

    let option = |name: &str| std::env::args().skip_while(|a| a != name).nth(1);
    let (rendering, title) = match option("--backend").as_deref() {
        None | Some("cpu") => (Rendering::Cpu, "RXUI check"),
        Some("gpu") => (Rendering::Gpu, "RXUI check with the GPU"),
        Some(other) => return Err(format!("--backend needs cpu or gpu, not {other}").into()),
    };
    let steps = match option("--steps") {
        Some(names) => names
            .split(',')
            .map(|name| Step::named(name).ok_or_else(|| format!("no step has the name {name}")))
            .collect::<Result<Vec<_>, _>>()?,
        None => Step::ALL.to_vec(),
    };
    let is_short = std::env::args().any(|a| a == "--short");
    let record = Rc::new(Record::open(option("--results").map(Into::into))?);
    let mut host = App::new("org.example.rxui-hands")
        .rendering(rendering)
        .host()?;
    host.on_report({
        let record = record.clone();
        move |report| {
            if let Report::Frame {
                window: 0, start, ..
            } = report
            {
                record.frame(start);
            }
        }
    });
    host.run(move |cx| {
        let options = WindowOptions::new(title)
            .size([980., 680.])
            .min_size([860., 620.]);
        cx.open_window(
            options.saved_as("main"),
            &Tour::start(steps, is_short, record),
        );
    })?;
    Ok(())
}
#[cfg(not(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
)))]
fn main() {
    println!("this example needs macOS or Linux and the feature `window`");
}
