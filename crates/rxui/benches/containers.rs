//! CPU cost of preparing containers while idle and while their window is resized,
//! against the same tree without them. Text is measured by a stub; no GPU work.
use rxui::{Element, ElementId, TextMeasure, TextRequest, UiError, prelude::*};
use std::{hint::black_box, time::Instant};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// The same rows without containers, for the cost of the layout itself.
    Plain,
    /// Rows that choose between two variants.
    Breakpoint,
    /// Rows built for every width.
    Raw,
}
struct Page {
    rows: usize,
    mode: Mode,
}
fn line(compact: bool, wide: f32) -> Element {
    let row = row()
        .fill_width()
        .gap(8.)
        .child(label("motor.velocity"))
        .child(column().width(wide).height(12.))
        .child(label("12.5"));
    if compact {
        row
    } else {
        row.child(label("rad/s")).child(label("updated now"))
    }
}
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().fill_width().children((0..self.rows).map(|i| {
            match self.mode {
                Mode::Plain => line(false, 40.),
                Mode::Breakpoint => {
                    cx.container_width(|width| width < 600., |_, compact, _| line(*compact, 40.))
                }
                Mode::Raw => cx.container_width(
                    |width| width,
                    |_, width, _| line(*width < 600., width / 10.),
                ),
            }
            .key(i)
        }))
    }
}
struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([request.text.len() as f32 * 7., 16.])
    }
}
fn time(case: &str, count: usize, iterations: usize, mut f: impl FnMut(usize)) {
    for i in 0..20 {
        f(i);
    }
    for batch in 0..20 {
        let start = Instant::now();
        for i in 0..iterations {
            f(i);
        }
        let us = start.elapsed().as_secs_f64() * 1_000_000. / iterations as f64;
        println!("{case},{count},{batch},{us:.6}");
    }
}
fn main() {
    println!("case,count,batch,us_per_op");
    for count in [1, 20, 200] {
        for (name, mode) in [
            ("plain", Mode::Plain),
            ("breakpoint", Mode::Breakpoint),
            ("raw", Mode::Raw),
        ] {
            let mut runtime = Runtime::new();
            let root = runtime.update(|cx| cx.new(|_| Page { rows: count, mode }));
            let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
            let prepare = |ui: &mut Ui<Page>, runtime: &mut Runtime, width: f32| {
                ui.prepare(runtime, [width, 900.], &mut Measure).unwrap();
                black_box(ui.stats());
            };
            prepare(&mut ui, &mut runtime, 800.);
            let initial = ui.stats();
            time(&format!("{name}_idle"), count, 200, |_| {
                prepare(&mut ui, &mut runtime, 800.);
            });
            assert_eq!(ui.stats(), initial);
            // A drag between breakpoints: every frame has a new width.
            time(&format!("{name}_resize"), count, 50, |i| {
                prepare(&mut ui, &mut runtime, 801. + (i % 97) as f32);
            });
            if mode == Mode::Breakpoint {
                assert_eq!(
                    ui.stats().component_evaluations,
                    initial.component_evaluations
                );
                time("breakpoint_cross", count, 50, |i| {
                    prepare(&mut ui, &mut runtime, if i % 2 == 0 { 500. } else { 800. });
                });
            }
            time(&format!("{name}_owner_update"), count, 50, |_| {
                runtime.update(|cx| root.update(cx, |_, _| ()));
                prepare(&mut ui, &mut runtime, 800.);
            });
        }
        time("first_frame_breakpoint", count, 10, |_| {
            let mut runtime = Runtime::new();
            let mode = Mode::Breakpoint;
            let root = runtime.update(|cx| cx.new(|_| Page { rows: count, mode }));
            let mut ui = Ui::new(&mut runtime, root).unwrap();
            ui.prepare(&mut runtime, [800., 900.], &mut Measure)
                .unwrap();
        });
        time("first_frame_plain", count, 10, |_| {
            let mut runtime = Runtime::new();
            let mode = Mode::Plain;
            let root = runtime.update(|cx| cx.new(|_| Page { rows: count, mode }));
            let mut ui = Ui::new(&mut runtime, root).unwrap();
            ui.prepare(&mut runtime, [800., 900.], &mut Measure)
                .unwrap();
        });
    }
}
