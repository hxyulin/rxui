//! Measures the time from the start of `main` until the first frame of a window went to the system.
//!
//! ```sh
//! cargo run --release -p rxui-slice --features window --example first_window -- --backend cpu
//! ```
//!
//! `--text` replaces the text of the last label, for example by one that needs another font.
//! `--font` is the path of the only font. Without it, text uses the installed ones.
use rxui_slice::{
    App, AppError, Entity, Ui, View, WindowOptions,
    embed::{Report, now},
};

#[path = "shared/backend.rs"]
mod backend;
#[path = "shared/usage.rs"]
mod usage;

struct Labels(String);
impl View for Labels {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(12.).gap(6.).show(|ui| {
            ui.label("First window").font_size(20.).font_weight(600);
            for n in 0..12 {
                ui.label(format!("Line {n} of the text"));
            }
            ui.label("let mono = 1;").monospace();
            ui.label(&self.0);
        });
    }
}
fn main() -> Result<(), AppError> {
    let begin = now();
    let rendering = backend::rendering().expect("a known backend");
    let mut app = App::new("org.example.first").rendering(rendering);
    if let Some(font) = backend::value("--font") {
        app = app.font_file(font);
    }
    let mut host = app.host()?;
    let ready = now();
    let stopper = host.stopper();
    let mut is_first = true;
    host.on_report(move |report| {
        if let Report::Frame { start, commit, .. } = report
            && std::mem::take(&mut is_first)
        {
            let ms = |time: f64| (time - begin) * 1e3;
            println!(
                "host {:.1} ms, start of the frame {:.1} ms, end {:.1} ms",
                ms(ready),
                ms(start),
                ms(commit)
            );
            stopper.stop();
        }
    });
    let text = backend::value("--text").unwrap_or_else(|| "The last line".into());
    host.run(move |cx| {
        cx.open_window(
            WindowOptions::new("First window"),
            &Entity::new(Labels(text)),
        );
    })
}
