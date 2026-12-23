//! CPU cost of preparing containers while idle and while their window is resized,
//! against the same tree without them. Text is measured by a stub; no GPU work.
use rxui::{Element, ElementId, TextMeasure, TextRequest, UiError, prelude::*};
use std::{hint::black_box, time::Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    /// The same rows without containers, for the cost of the layout itself.
    Plain,
    /// No containers: the page chooses between the variants from the window width.
    Window,
    /// Rows that choose between two variants.
    Breakpoint,
    /// Rows built for every width.
    Raw,
    /// As `Breakpoint`, with every row in an entity of its own.
    Entity,
}
struct Row;
impl View for Row {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        cx.container_width(|width| width < 600., |_, compact, _| line(*compact, 40.))
    }
}
struct Page {
    mode: Mode,
    rows: Vec<Entity<Row>>,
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
        let compact = self.mode == Mode::Window && cx.window_size()[0] < 600.;
        let rows = self.rows.iter().enumerate();
        column().fill_width().children(rows.map(|(i, row)| {
            match self.mode {
                Mode::Plain | Mode::Window => line(compact, 40.),
                Mode::Entity => row.clone().into_element(),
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
struct Placed {
    mode: Mode,
    runtime: Runtime,
    root: Entity<Page>,
    ui: Ui<Page>,
}
impl Placed {
    fn new(mode: Mode, count: usize) -> Self {
        let mut runtime = Runtime::new();
        let root = runtime.update(|cx| {
            let rows = (0..count).map(|_| cx.new(|_| Row)).collect();
            cx.new(|_| Page { mode, rows })
        });
        let ui = Ui::new(&mut runtime, root.clone()).unwrap();
        let mut placed = Self {
            mode,
            runtime,
            root,
            ui,
        };
        placed.prepare(800.);
        placed
    }
    fn prepare(&mut self, width: f32) {
        self.ui
            .prepare(&mut self.runtime, [width, 900.], &mut Measure)
            .unwrap();
        black_box(self.ui.stats());
    }
}
/// Times `f` in batches that alternate between the modes, so that a change of the
/// machine's load affects all of them.
fn time(
    case: &str,
    count: usize,
    iterations: usize,
    modes: &[Mode],
    mut f: impl FnMut(&mut Placed, usize),
) {
    let mut placed: Vec<_> = modes.iter().map(|mode| Placed::new(*mode, count)).collect();
    // The first batch warms up.
    for batch in 0..=40 {
        for placed in &mut placed {
            let start = Instant::now();
            for i in 0..iterations {
                f(placed, i);
            }
            let us = start.elapsed().as_secs_f64() * 1_000_000. / iterations as f64;
            if batch > 0 {
                let mode = format!("{:?}", placed.mode).to_lowercase();
                println!("{case},{mode},{count},{batch},{us:.6}");
            }
        }
    }
}
fn main() {
    use Mode::*;
    println!("case,mode,count,batch,us_per_op");
    for count in [1, 20, 200] {
        let scale = 200 / count;
        time("first_frame", count, scale, &[Plain, Breakpoint], |p, _| {
            black_box(Placed::new(p.mode, count));
        });
        time(
            "idle",
            count,
            20 * scale,
            &[Plain, Breakpoint, Raw],
            |p, _| {
                let before = p.ui.stats();
                p.prepare(800.);
                assert_eq!(p.ui.stats(), before);
            },
        );
        // A drag between breakpoints: every frame has a new width.
        time(
            "resize",
            count,
            5 * scale,
            &[Plain, Breakpoint, Raw],
            |p, i| {
                let before = p.ui.stats().component_evaluations;
                p.prepare(801. + (i % 97) as f32);
                assert!(p.mode == Raw || p.ui.stats().component_evaluations == before);
            },
        );
        // Every frame changes the variant of every row.
        time("cross", count, 4 * scale, &[Window, Breakpoint], |p, i| {
            p.prepare(if i % 2 == 0 { 500. } else { 800. })
        });
        // The state of the page changes, but nothing that the rows show.
        time(
            "owner_update",
            count,
            5 * scale,
            &[Plain, Breakpoint, Entity],
            |p, _| {
                p.runtime.update(|cx| p.root.update(cx, |_, _| ()));
                p.prepare(800.);
            },
        );
    }
}
