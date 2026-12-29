//! Exercise the HTML host with a canvas owned by the application and a large list.
use rxui::{
    controls::{checkbox, slider, switch},
    *,
};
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
            #[cfg(target_arch = "wasm32")]
            let surface = ui.block();
            #[cfg(not(target_arch = "wasm32"))]
            let surface = ui
                .canvas(pictures::waveform)
                .radius(6.)
                .background(Color::hex(0x132335));
            surface
                .height(80.)
                .fill_width()
                .on_click(|this, _| this.inverted.update(|v| *v = !*v))
                .accessibility_role(Role::Canvas)
                .accessibility_label("Waveform")
                .accessibility_items(|this, items| {
                    let [w, h] = items.size();
                    items
                        .add(1, Role::Button, [0., 0., w, h])
                        .label("Invert waveform")
                        .value(format!("Gain {}%", this.gain.get()))
                        .selected(this.inverted.get())
                        .pressable();
                    if this.grid.get() {
                        items
                            .add(2, Role::Label, [0., 0., w, h])
                            .label("Grid visible");
                    }
                })
                .on_accessibility_press(|this, key, _| {
                    if key == 1 {
                        this.inverted.update(|v| *v = !*v);
                    }
                })
                .reference(&self.surface);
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

fn samples(gain: i32, inverted: bool) -> impl Iterator<Item = [f64; 2]> {
    let gain = if inverted { -gain } else { gain };
    (0..680).map(move |x| [x as f64, 80. - 0.7 * gain as f64 * (x as f64 * 0.04).sin()])
}

impl Signals {
    fn new(surface: ElementRef) -> Self {
        Self {
            lines: LazyList::new(Samples {
                reads: Cell::new(0),
            }),
            surface,
            grid: Value::new(true),
            inverted: Value::new(false),
            selection: Selection::new(),
            gain: Value::new(50),
            commits: Value::default(),
            builds: Cell::new(0),
        }
    }
}
#[cfg(target_arch = "wasm32")]
mod page {
    use super::*;
    use rxui::{
        controls::field,
        dom::{DomApp, WebDom},
    };
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    pub struct Example {
        _app: DomApp,
        view: Entity<Signals>,
    }
    #[wasm_bindgen]
    impl Example {
        pub fn reset(&self) {
            self.view.read(|v| v.gain.writer().set(25));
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
        canvas.set_attribute("aria-hidden", "true")?;
        let context = canvas
            .get_context("2d")?
            .unwrap()
            .dyn_into::<web_sys::CanvasRenderingContext2d>()?;
        let view = Entity::new_with(|cx| {
            let model = Signals::new(surface.clone());
            let draw = move |grid: bool, gain: i32, inverted: bool| {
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
                for [x, y] in samples(gain, inverted) {
                    context.line_to(x, y);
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

    struct Message {
        flagged: bool,
        text: Value<String>,
        disabled: Value<bool>,
        submits: Value<u32>,
        recipients: Value<Vec<String>>,
    }

    impl View for Message {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().padding(16.).gap(12.).show(|ui| {
                field("Message").show(ui, |ui| {
                    ui.text_area(&self.text)
                        .submit_with_enter()
                        .disabled(&self.disabled)
                        .on_submit(|this, _| this.submits.update(|n| *n += 1));
                });
                ui.text_input_with(|_, out| write!(out, "Reference text"))
                    .accessibility_label("Reference");
                // No visual binding reads this field. The accessibility facts
                // must follow the entity on their own.
                ui.button("Flag")
                    .bind_accessibility_label(|this, out| write!(out, "Flagged {}", this.flagged))
                    .bind_accessibility_description(|this, out| {
                        write!(out, "Review {}", this.flagged)
                    })
                    .bind_accessibility_invalid(|this| this.flagged)
                    .on_click(|this, cx| {
                        this.flagged = !this.flagged;
                        cx.notify();
                    });
                ui.label("Flag status")
                    .bind_accessibility_hidden(|this| this.flagged);
                ui.column()
                    .roving_focus()
                    .accessibility_role(Role::Menu)
                    .accessibility_label("Delivery")
                    .show(|ui| {
                        ui.row_button("Send")
                            .accessibility_role(Role::MenuItem)
                            .on_click(|this, _| this.submits.update(|n| *n += 1))
                            .show(|ui| {
                                ui.label("Send now");
                                ui.spacer();
                                ui.label("Ctrl+Enter");
                            });
                        ui.row_button("Draft")
                            .accessibility_role(Role::MenuItem)
                            .bind_disabled(|this| !this.disabled.get())
                            .show(|ui| {
                                ui.label("Save as draft");
                            });
                        ui.button("Other")
                            .accessibility_role(Role::MenuItem)
                            .tab_stop(false);
                        ui.when(
                            |this| !this.disabled.get(),
                            |_, ui| {
                                ui.button("Schedule").accessibility_role(Role::MenuItem);
                            },
                        );
                    });
                ui.each_by(&self.recipients, String::clone, |ui| {
                    ui.button("Remove")
                        .bind_accessibility_label(|this, name, out| {
                            let n = this.recipients.with(Vec::len);
                            write!(out, "Remove {} of {n}", name.as_str())
                        })
                        .on_click(|this, name, _| {
                            this.recipients
                                .update(|all| all.retain(|s| s != name.as_str()));
                        });
                });
            });
        }
    }

    #[wasm_bindgen]
    pub struct Editing {
        _app: DomApp,
        view: Entity<Message>,
    }

    #[wasm_bindgen]
    impl Editing {
        pub fn contents(&self) -> String {
            self.view.read(|v| v.text.get())
        }
        pub fn update(&self, text: String) {
            self.view.read(|v| v.text.set(text));
        }
        pub fn disable(&self, disabled: bool) {
            self.view.read(|v| v.disabled.set(disabled));
        }
        pub fn submits(&self) -> u32 {
            self.view.read(|v| v.submits.get())
        }
    }

    #[wasm_bindgen]
    pub fn start_editing(id: &str) -> Result<Editing, JsValue> {
        let view = Entity::new(Message {
            flagged: false,
            text: Value::new("A🌏B".into()),
            disabled: Value::new(false),
            submits: Value::new(0),
            recipients: Value::new(vec!["Ada".into(), "Bea".into()]),
        });
        let app = WebDom::new(id).mount(view.clone())?;
        Ok(Editing { _app: app, view })
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod pictures;
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Some(folder) = std::env::args_os().nth(1) {
        pictures::capture(std::path::Path::new(&folder));
    }
}
