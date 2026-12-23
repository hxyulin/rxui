//! CPU cost of one frame with the inspector closed and open: `Ui::prepare`,
//! `UiPainter::prepare` and encoding, on a headless device. Without the `devtools`
//! feature it measures the same frames as `off`. An argument such as `closed` limits it
//! to one state.
#[cfg(feature = "devtools")]
use rxui::standard_commands::ToggleInspector;
use rxui::{
    PointerEvent, UiPainter,
    drawing::{FramebufferOptions, GraphicsContext, wgpu},
    prelude::*,
};
use std::time::Instant;

struct Row(usize);
impl View for Row {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        row()
            .fill_width()
            .gap(8.)
            .child(label("motor.velocity").width(120.))
            .child(label(format!("{}", self.0)).width(60.))
            .child(button("Reset"))
    }
}
struct Page(Vec<Entity<Row>>);
impl View for Page {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column()
            .fill_width()
            .fill_height()
            .scroll_y()
            .children(self.0.iter().map(|row| row.clone().into_element()))
    }
}

fn main() {
    let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
    let states: &[&str] = if cfg!(feature = "devtools") {
        &["closed", "open"]
    } else {
        &["off"]
    };
    let only = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    println!("state,case,rows,median_us,p95_us");
    for count in [100, 1000] {
        for state in states {
            if only.as_ref().is_some_and(|only| only != state) {
                continue;
            }
            let mut painter = UiPainter::with_graphics(&graphics);
            let font = include_bytes!("../tests/fonts/SourceSans3-Regular.otf");
            painter.register_font(*font).unwrap();
            let mut target = graphics
                .create_framebuffer(
                    FramebufferOptions::new(1200, 800)
                        .format(wgpu::TextureFormat::Rgba8Unorm)
                        .usage(wgpu::TextureUsages::RENDER_ATTACHMENT),
                )
                .unwrap();
            let mut runtime = Runtime::new();
            let rows: Vec<_> =
                runtime.update(|cx| (0..count).map(|i| cx.new(|_| Row(i))).collect());
            let page = runtime.update(|cx| cx.new(|_| Page(rows.clone())));
            let mut ui = Ui::new(&mut runtime, page).unwrap();
            let format = target.render_format();
            let mut frame = |ui: &mut Ui<Page>, runtime: &mut Runtime| {
                let start = Instant::now();
                ui.prepare(runtime, [1200., 800.], &mut painter).unwrap();
                painter.prepare(ui, &format, 1.).unwrap();
                let mut encoder = target.begin_frame().unwrap();
                painter
                    .compose(ui, &mut encoder, 1., |frame, ui| {
                        let mut pass = frame
                            .render_pass()
                            .clear_color(wgpu::Color::BLACK)
                            .begin()?;
                        ui.paint(&mut pass)
                    })
                    .unwrap();
                let time = start.elapsed();
                encoder.finish().unwrap();
                time
            };
            frame(&mut ui, &mut runtime);
            #[cfg(feature = "devtools")]
            {
                ui.enable_inspector();
                if *state == "open" {
                    ui.dispatch_command::<ToggleInspector>(&mut runtime)
                        .unwrap();
                }
            }
            for case in ["idle", "update", "pointer"] {
                let mut times = Vec::new();
                for i in 0..1200 {
                    let start = Instant::now();
                    match case {
                        "update" => runtime.update(|cx| {
                            rows[i % 20].update(cx, |row, _| row.0 = i);
                        }),
                        "pointer" => {
                            let position = [100., (i * 7 % 800) as f32];
                            ui.pointer(&mut runtime, PointerEvent::Moved(position))
                                .unwrap();
                        }
                        _ => {}
                    }
                    let input = start.elapsed();
                    let time = input + frame(&mut ui, &mut runtime);
                    // Fills caches and the frame history first.
                    if i >= 200 {
                        times.push(time.as_secs_f64() * 1e6);
                    }
                }
                times.sort_by(f64::total_cmp);
                let (median, p95) = (times[times.len() / 2], times[times.len() * 95 / 100]);
                println!("{state},{case},{count},{median:.1},{p95:.1}");
            }
        }
    }
}
