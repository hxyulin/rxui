//! Exercise the HTML host with a canvas owned by the application and a large list.
#[cfg(target_arch = "wasm32")]
mod page {
    use rxui::{
        controls::{checkbox, slider, switch},
        dom::{DomApp, WebDom},
        *,
    };
    use wasm_bindgen::prelude::*;

    use std::cell::Cell;

    struct Samples {
        reads: Cell<u32>,
    }
    impl RowSource for Samples {
        type Item = usize;
        fn len(&self) -> usize {
            100_000
        }
        fn key(&self, at: usize) -> u64 {
            at as u64
        }
        fn row(&self, at: usize) -> usize {
            self.reads.set(self.reads.get() + 1);
            at + 1
        }
        fn position(&self, key: u64, _: usize) -> Option<usize> {
            (key < self.len() as u64).then_some(key as usize)
        }
    }
    struct Signals {
        lines: LazyList<Samples>,
        selection: Selection,
        surface: ElementRef,
        grid: Value<bool>,
        inverted: Value<bool>,
        gain: Value<i32>,
        commits: Value<usize>,
        builds: Cell<u32>,
    }
    impl View for Signals {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            self.builds.set(self.builds.get() + 1);
            ui.column().padding(16.).gap(12.).show(|ui| {
                ui.label("Signal monitor").text_role(TextRole::Heading);
                ui.row().gap(16.).show(|ui| {
                    ui.add(checkbox(&self.grid, "Grid"));
                    ui.add(switch(&self.inverted, "Invert"));
                });
                ui.row().gap(12.).show(|ui| {
                    ui.add(
                        slider(&self.gain)
                            .range(0, 100)
                            .step(1)
                            .on_commit(ui, |this, _, _| this.commits.update(|n| *n += 1)),
                    )
                    .accessibility_label("Gain")
                    .fill_width();
                    ui.text(|this, out| write!(out, "Gain {}%", this.gain.get()));
                });
                ui.block().height(80.).fill_width().reference(&self.surface);
                ui.when(
                    |this| this.gain.get() >= 50,
                    |_, ui| {
                        ui.label("High gain");
                    },
                );
                ui.list(&self.lines, 28., |ui| {
                    ui.text(|_, line, out| write!(out, "Sample {}", **line));
                })
                .selection(&self.selection)
                .fill_height();
            });
        }
    }

    #[wasm_bindgen]
    pub struct Example {
        _app: DomApp,
        view: Entity<Signals>,
    }
    #[wasm_bindgen]
    impl Example {
        pub fn reset(&self) {
            self.view.read(|v| v.gain.set(25));
        }
        pub fn later(&self) {
            self.view.update(|_, cx| {
                cx.after(std::time::Duration::from_millis(25), |this, _| {
                    this.gain.set(75)
                })
                .detach();
            });
        }
        pub fn reads(&self) -> u32 {
            self.view
                .read(|v| v.lines.with(|source| source.reads.get()))
        }
        pub fn builds(&self) -> u32 {
            self.view.read(|v| v.builds.get())
        }
        pub fn commits(&self) -> usize {
            self.view.read(|v| v.commits.get())
        }
    }

    #[wasm_bindgen]
    pub fn start(id: &str) -> Result<Example, JsValue> {
        let surface = ElementRef::new();
        let canvas = web_sys::window()
            .unwrap()
            .document()
            .unwrap()
            .create_element("canvas")?
            .dyn_into::<web_sys::HtmlCanvasElement>()?;
        canvas.set_width(680);
        canvas.set_height(160);
        canvas.set_attribute("style", "width:100%;height:100%;border-radius:6px")?;
        canvas.set_attribute("aria-label", "Waveform")?;
        let context = canvas
            .get_context("2d")?
            .unwrap()
            .dyn_into::<web_sys::CanvasRenderingContext2d>()?;
        let view = Entity::new_with(|cx| {
            let model = Signals {
                lines: LazyList::new(Samples {
                    reads: Cell::new(0),
                }),
                surface: surface.clone(),
                grid: Value::new(true),
                inverted: Value::new(false),
                selection: Selection::new(),
                gain: Value::new(50),
                commits: Value::default(),
                builds: Cell::new(0),
            };
            let draw = move |grid: bool, gain: i32, inverted: bool| {
                let gain = if inverted { -gain } else { gain };
                context.set_fill_style_str("#132335");
                context.fill_rect(0., 0., 680., 160.);
                if grid {
                    context.set_fill_style_str("#223951");
                    for x in (0..680).step_by(40) {
                        context.fill_rect(x as f64, 0., 1., 160.);
                    }
                    for y in (0..160).step_by(40) {
                        context.fill_rect(0., y as f64, 680., 1.);
                    }
                }
                context.set_stroke_style_str("#55e5ce");
                context.set_line_width(3.);
                context.begin_path();
                for x in 0..680 {
                    context.line_to(x as f64, 80. - 0.7 * gain as f64 * (x as f64 * 0.04).sin());
                }
                context.stroke();
            };
            draw(model.grid.get(), model.gain.get(), model.inverted.get());
            let settings =
                (&model.grid, &model.gain, &model.inverted).derive(|g, v, i| (*g, *v, *i));
            cx.on_change(&settings, move |_, (grid, gain, invert), _| {
                draw(grid, gain, invert)
            });
            model
        });
        let app = WebDom::new(id).mount(view.clone())?;
        app.element(&surface).unwrap().append_child(&canvas)?;
        Ok(Example { _app: app, view })
    }
}
fn main() {}
