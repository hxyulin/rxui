//! The page of the browser check and of the measurements in a browser: views, and functions that
//! tell the scripts their state. `check.mjs` builds, serves and drives it.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
use rxui::{
    Canvas, Color, ElementRef, Gradient, Image, KeyCode, ListValue, Plot, Series, Stroke, Ui,
    Value, View,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[path = "access.rs"]
mod access;
#[path = "../../examples/code_editor/editor.rs"]
#[allow(dead_code, reason = "the example has a longer text")]
mod code_editor;
// `controls_states.rs` has them as its own.
use rxui::controls;
#[path = "../../tools/shared/controls_states.rs"]
#[allow(dead_code, reason = "another example uses the rest")]
mod controls_states;
#[path = "../../tools/shared/data_page.rs"]
#[allow(dead_code, reason = "another example uses the rest")]
mod data_page;

#[path = "../../tools/shared/dashboard.rs"]
#[allow(dead_code, reason = "another example uses the rest")]
mod dashboard;

/// Two inputs, a button and a list.
struct Form {
    first: Value<String>,
    second: Value<String>,
    clicks: Value<u32>,
    rows: ListValue<String>,
    list: ElementRef,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(10.).gap(10.).show(|ui| {
            for value in [&self.first, &self.second] {
                ui.text_input(value)
                    .height(30.)
                    .padding(4.)
                    .border(1.)
                    .border_color(Color::rgba(120, 130, 150, 255));
            }
            ui.button("Count")
                .height(30.)
                .on_click(|this, _| this.clicks.update(|n| *n += 1));
            ui.list(&self.rows, 20., |ui| {
                ui.row().show(|ui| {
                    ui.text(|_, row, out| out.push(row));
                });
            })
            .reference(&self.list)
            .on_pinch(|_, event, cx| {
                if event.delta > 0. && event.modifiers.control {
                    cx.prevent_default();
                }
            });
        });
    }
}

/// 400 labels in rows of 20, as in `whole_frame`.
struct Grid(Vec<Value<String>>);
impl View for Grid {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(10.).gap(5.).show(|ui| {
            for row in self.0.chunks(20) {
                ui.row().gap(2.).show(|ui| {
                    for cell in row {
                        ui.label(cell).width(52.).height(20.);
                    }
                });
            }
        });
    }
}

/// A list that fills the canvas.
struct Rows(ListValue<String>);
impl View for Rows {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.0, 20., |ui| {
            ui.row().show(|ui| {
                ui.text(|_, row, out| out.push(row)).fill_width();
            });
        });
    }
}

/// One of each kind of shape. The check looks at the middle of them.
struct Shapes(Series);
impl View for Shapes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        // From red to blue, to the right and down.
        let [red, blue] = [Color::rgba(255, 0, 0, 255), Color::rgba(0, 0, 255, 255)];
        ui.row().show(|ui| {
            ui.block()
                .width(100.)
                .height(10.)
                .background(Gradient::right(red, blue));
            ui.block()
                .width(10.)
                .height(10.)
                .background(Gradient::down(red, blue));
            // Four pixels, each shown as five by five: red, green, blue and white.
            let pixels = [
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [255; 4],
            ];
            let image = Image::from_rgba([2, 2], pixels.concat()).expect("it has four pixels");
            ui.image(image).width(10.).height(10.);
        });
        ui.canvas(|this, c: &mut Canvas| {
            let color = Color::rgba(255, 0, 0, 255);
            let thick = Stroke::new(20., color);
            c.fill_rect([20., 20., 40., 40.], 0., color);
            c.line([100., 40.], [180., 40.], thick);
            c.arc([240., 40.], 20., 0. ..3., thick);
            c.fill_polygon(&[[20., 100.], [80., 100.], [80., 160.], [20., 160.]], color);
            c.polyline(&[[100., 130.], [140., 130.], [180., 130.]], thick);
            let plot = Plot::new([200., 100., 100., 60.], 0. ..2.);
            c.series(&this.0, &plot, thick);
        });
    }
}

/// Exercise retained painter data in a browser, including WebGL2 texture reads.
#[derive(Default)]
struct Artwork(Value<bool>);
impl View for Artwork {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        use rxui::{CanvasPath, TextureVertex};
        let disk = CanvasPath::from_svg("M10 60a50 50 0 1 0 100 0a50 50 0 1 0 -100 0Z")
            .expect("valid disk");
        let image = Image::from_rgba([1, 1], vec![0, 255, 0, 255]).expect("one texel");
        let quad = [[0., 0.], [120., 0.], [120., 120.], [0., 120.]]
            .map(|p| TextureVertex::new(p, [0., 0.]));
        let circle: Vec<_> = (0..500)
            .map(|i| {
                let t = i as f32 * std::f32::consts::TAU / 500.;
                [60. + 40. * t.cos(), 200. + 40. * t.sin()]
            })
            .collect();
        ui.canvas(move |s, c| {
            let red = Color::hex(0xff0000);
            let blue = Color::hex(0x0000ff);
            c.clipped_path(&disk[0], |c| {
                c.target(1, |c| c.textured_mesh(&image, &quad, &[0, 1, 2, 0, 2, 3]));
            });
            c.fill_gradient_stops(
                [140., 10., 100., 100.],
                0.,
                Gradient::radial(red, blue),
                &[(0.5, Color::hex(0x00ff00))],
            );
            c.polygon(&circle, Stroke::new(6., if s.0.get() { blue } else { red }));
        })
        .fill()
        .on_pointer_down(|s, event, _| {
            if event.target == Some(1) {
                s.0.update(|v| *v = !*v);
            }
        });
    }
}

/// Writes down what the window and the system tell. The keys L, U and F lock and unlock the pointer
/// and change fullscreen, and C and V use the clipboard. S follows the settings.
/// After D, it does not want to close.
struct Native(Rc<RefCell<Vec<String>>>, Cell<bool>);
impl Native {
    fn log(&self, text: String) {
        self.0.borrow_mut().push(text);
    }
}
impl View for Native {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|_, cx| {
            cx.on_close_request(|this, request, cx| {
                this.log(format!("close {}", request.is_quit()));
                if this.1.get() {
                    cx.prevent_default();
                }
            });
        });
        ui.stack()
            .width(400.)
            .height(300.)
            .background(Color::rgba(14, 22, 34, 255))
            .on_raw_key(|this, e, cx| {
                this.log(format!("key {:?} {}", e.code, e.is_pressed));
                let Some(window) = cx.window().filter(|_| e.is_pressed) else {
                    return;
                };
                match e.code {
                    KeyCode::Char('C') => this.log(format!("copy {}", cx.write_clipboard("mine"))),
                    KeyCode::Char('T') => {
                        cx.spawn(
                            rxui::sleep(std::time::Duration::from_millis(20)),
                            |this, result, _| {
                                result.unwrap();
                                this.log("awake".into());
                            },
                        )
                        .detach();
                    }
                    KeyCode::Char('W') => {
                        cx.try_write_clipboard("mine", |this, result, _| {
                            this.log(format!("written {}", result.is_ok()));
                        })
                        .detach();
                    }
                    KeyCode::Char('V') => {
                        cx.read_clipboard(|this, text, _| this.log(format!("paste {text:?}")));
                    }
                    KeyCode::Char('S') => {
                        let system = cx.system();
                        this.log(format!("scheme {:?}", system.color_scheme.get()));
                        cx.on_change(&system.color_scheme, |this, scheme, _| {
                            this.log(format!("scheme {scheme:?}"));
                        });
                        cx.on_change(&system.reduce_motion, |this, less, _| {
                            this.log(format!("less motion {less}"));
                        });
                    }
                    KeyCode::Char('D') => this.1.set(true),
                    KeyCode::Char('L') => window.lock_pointer(),
                    KeyCode::Char('U') => window.unlock_pointer(),
                    KeyCode::Char('F') => window.set_fullscreen(!window.is_fullscreen()),
                    _ => {}
                }
            })
            .on_window(|this, event, _| this.log(format!("{event:?}")))
            .on_raw_motion(|this, e, _| this.log(format!("motion {:?}", e.delta)))
            .on_pointer_down(|this, e, _| {
                this.log(format!("down {:?}", e.button.expect("a press has one")))
            })
            .on_pointer_up(|this, e, _| {
                this.log(format!("up {:?}", e.button.expect("a release has one")))
            })
            .show(|_| {});
    }
}

#[cfg(target_arch = "wasm32")]
mod page {
    use super::{
        Artwork, Form, Grid, Native, Rows, Shapes, access, code_editor, controls_states, dashboard,
        data_page,
    };
    use rxui::{
        ElementRef, Entity, ListValue, Rendering, Sender, Series, Value,
        web::{WebApp, WebBackend, WebCanvas, WebError, log_panics},
    };
    use std::{cell::RefCell, rc::Rc};
    use wasm_bindgen::{JsError, prelude::wasm_bindgen};

    thread_local! {
        static APP: RefCell<Option<WebApp>> = const { RefCell::new(None) };
        static FORM: RefCell<Option<[Value<String>; 2]>> = const { RefCell::new(None) };
        static CLICKS: Value<u32> = Value::new(0);
        static LOG: Rc<RefCell<Vec<String>>> = Rc::default();
        static SERIES: RefCell<Option<Series>> = const { RefCell::new(None) };
        static SENDER: RefCell<Option<Sender<u32>>> = const { RefCell::new(None) };
        static PARTS: RefCell<Option<Entity<access::Parts>>> = const { RefCell::new(None) };
        static CODE: RefCell<Option<Entity<code_editor::Editor>>> = const { RefCell::new(None) };
        static LABELS: RefCell<Vec<Value<String>>> = const { RefCell::new(Vec::new()) };
    }
    fn rows() -> ListValue<String> {
        ListValue::from_iter((0..10_000).map(|i| {
            format!("Row {i:05} with a text that is as long as a line of a small log file")
        }))
    }
    /// Shows a view in the canvas `rxui`. Returns what draws it.
    #[wasm_bindgen]
    pub async fn mount(
        view: String,
        gpu: bool,
        above: bool,
        silent: bool,
    ) -> Result<String, JsError> {
        log_panics();
        let rendering = if gpu { Rendering::Gpu } else { Rendering::Auto };
        let mut canvas = WebCanvas::new("rxui")
            .font(include_bytes!("../fonts/SourceSans3-Regular.otf"))
            .theme_mode(rxui::ThemeMode::Dark)
            .background(rxui::Color::rgb(23, 26, 33))
            .accessibility(!silent)
            .rendering(rendering);
        if above {
            canvas = canvas.above_page();
        }
        let app: Result<WebApp, WebError> = match view.as_str() {
            "labels" => {
                let cells: Vec<_> = (0..400).map(|i| Value::new(text(0, i))).collect();
                LABELS.set(cells.clone());
                canvas.mount(|| Entity::new(Grid(cells))).await
            }
            "many" => {
                let cells: Vec<_> = (0..1000).map(|i| Value::new(text(0, i))).collect();
                LABELS.set(cells.clone());
                canvas.mount(|| Entity::new(access::Many(cells))).await
            }
            "parts" => {
                let parts = Entity::new(access::Parts::new());
                PARTS.set(Some(parts.clone()));
                canvas.mount(|| parts).await
            }
            "code" => {
                let text = "let a = 1;\nend".to_owned();
                let editor = Entity::new(code_editor::Editor::new(text));
                CODE.set(Some(editor.clone()));
                canvas.mount(|| editor).await
            }
            "controls" => {
                let page = controls_states::Page::default();
                canvas.mount(|| Entity::new(page)).await
            }
            "data" => canvas.mount(data_page::Page::new).await,
            "dashboard" => {
                let page = dashboard::Dashboard::new(40);
                canvas.mount(|| Entity::new(page)).await
            }
            "dock" => canvas.mount(|| Entity::new(access::Docks::new())).await,
            "list" => canvas.mount(|| Entity::new(Rows(rows()))).await,
            "artwork" => canvas.mount(|| Entity::new(Artwork::default())).await,
            "shapes" => {
                let series = Series::new(16);
                (0..16).for_each(|_| series.push(1.));
                SERIES.set(Some(series.clone()));
                canvas.mount(|| Entity::new(Shapes(series))).await
            }
            "native" => {
                canvas
                    .mount(|| Entity::new(Native(LOG.with(Rc::clone), Default::default())))
                    .await
            }
            _ => {
                let [first, second] = ["first", "second"].map(|text| Value::new(text.to_owned()));
                FORM.set(Some([first.clone(), second.clone()]));
                let form = Form {
                    first,
                    second,
                    clicks: CLICKS.with(Value::clone),
                    rows: rows(),
                    list: ElementRef::default(),
                };
                let form = Entity::new(form);
                let sender = form.update(|_, cx| {
                    cx.sender(|form: &mut Form, n, _| form.clicks.update(|clicks| *clicks += n))
                });
                SENDER.set(Some(sender));
                canvas.mount(|| form).await
            }
        };
        let app = app?;
        let name = if app.is_gpu() { "gpu" } else { "cpu" };
        APP.set(Some(app));
        Ok(name.into())
    }
    #[wasm_bindgen]
    pub fn backend() -> String {
        APP.with_borrow(|app| format!("{:?}", app.as_ref().unwrap().backend()))
    }

    #[wasm_bindgen]
    pub async fn strict_probe(above: bool) -> Result<String, JsError> {
        let mut canvas = WebCanvas::new("probe").require_backend(WebBackend::WebGpu);
        if above {
            canvas = canvas.above_page();
        }
        let made = std::cell::Cell::new(false);
        let result = canvas
            .mount(|| {
                made.set(true);
                Entity::new(Artwork::default())
            })
            .await;
        match result {
            Err(WebError::BackendUnavailable(WebBackend::WebGpu, _)) if !made.get() => {
                Ok("unavailable".into())
            }
            Ok(app) => Ok(format!("{:?}", app.backend())),
            Err(error) => Err(error.into()),
        }
    }

    #[wasm_bindgen]
    pub fn unmount() {
        APP.set(None);
    }
    /// Half of the samples get a lower value.
    #[wasm_bindgen]
    pub fn push_samples() {
        SERIES.with_borrow(|series| series.iter().for_each(|s| s.extend([0.2; 8])));
    }
    /// Both texts and the number of clicks.
    #[wasm_bindgen]
    pub fn state() -> Vec<String> {
        let mut state = FORM.with_borrow(|form| {
            let texts = form.iter().flatten();
            texts.map(Value::get).collect::<Vec<_>>()
        });
        state.push(CLICKS.with(Value::get).to_string());
        state
    }
    /// Changes the theme from JavaScript, outside the canvas event loop.
    #[wasm_bindgen]
    pub fn set_light(light: bool) {
        PARTS.with_borrow(|parts| {
            let mode = if light {
                rxui::ThemeMode::Light
            } else {
                rxui::ThemeMode::Dark
            };
            parts
                .as_ref()
                .expect("the view is `parts`")
                .update(|_, cx| cx.set_theme_mode(mode));
        });
    }
    /// The state of the view `parts`: saves, links, volume, name, secret, notes and the item.
    #[wasm_bindgen]
    pub fn parts() -> Vec<String> {
        PARTS.with_borrow(|parts| {
            let Some(parts) = parts else {
                return Vec::new();
            };
            parts.read(|p| {
                vec![
                    p.saves.get().to_string(),
                    p.links.get().to_string(),
                    p.gain.get().to_string(),
                    p.name.get(),
                    p.secret.get(),
                    p.notes.get(),
                    p.bar.get().map_or("none".into(), |bar| bar.to_string()),
                ]
            })
        })
    }
    /// The text of the view `code`.
    #[wasm_bindgen]
    pub fn code() -> String {
        CODE.with_borrow(|code| {
            let code = code.as_ref().expect("the view is `code`");
            code.read(|code| code.document.with(|document| document.text.clone()))
        })
    }
    /// The slider of `parts` refuses other values.
    #[wasm_bindgen]
    pub fn lock() {
        PARTS.with_borrow(|parts| {
            parts.iter().for_each(|p| p.read(|p| p.is_locked.set(true)));
        });
    }
    /// What the view `native` heard since the last call.
    #[wasm_bindgen]
    pub fn log() -> Vec<String> {
        LOG.with(|log| log.take())
    }
    /// Sends messages that each add one click.
    #[wasm_bindgen]
    pub fn send(count: u32) {
        SENDER.with_borrow(|sender| {
            for _ in 0..count {
                sender.as_ref().map(|sender| sender.send(1).is_ok());
            }
        });
    }
    /// Changes the first text from outside of the view.
    #[wasm_bindgen]
    pub fn set_first(text: String) {
        FORM.with_borrow(|form| {
            if let Some([first, _]) = form {
                first.set(text);
            }
        });
    }
    fn text(t: usize, i: usize) -> String {
        let n = (t * 401 + i * 7919) % 100_000;
        format!("{}.{:02}", n / 100, n % 100)
    }
    /// Changes the first `count` labels.
    #[wasm_bindgen]
    pub fn change(t: usize, count: usize) {
        LABELS.with_borrow(|labels| {
            for (i, label) in labels.iter().take(count).enumerate() {
                label.set(text(t, i));
            }
        });
    }
}

fn main() {}
