//! The page of the browser check and of the measurements in a browser: views, and functions that
//! tell the scripts their state. `check.mjs` builds, serves and drives it.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
use rxui_slice::{ElementRef, ListValue, Ui, Value, View, scene::Paint};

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
                    .border_color(Paint::rgba(120, 130, 150, 255));
            }
            ui.button("Count")
                .height(30.)
                .on_click(|this, _| this.clicks.update(|n| *n += 1));
            ui.list(&self.rows, 20., |ui| {
                ui.row().show(|ui| {
                    ui.text(|_, row, out| out.push(row));
                });
            })
            .reference(&self.list);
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

#[cfg(target_arch = "wasm32")]
mod page {
    use super::{Form, Grid, Rows};
    use rxui_slice::{
        ElementRef, Entity, ListValue, Value,
        web::{Rendering, WebApp, WebCanvas, WebError, log_panics},
    };
    use std::cell::RefCell;
    use wasm_bindgen::{JsError, prelude::wasm_bindgen};

    thread_local! {
        static APP: RefCell<Option<WebApp>> = const { RefCell::new(None) };
        static FORM: RefCell<Option<[Value<String>; 2]>> = const { RefCell::new(None) };
        static CLICKS: Value<u32> = Value::new(0);
        static LABELS: RefCell<Vec<Value<String>>> = const { RefCell::new(Vec::new()) };
    }
    fn rows() -> ListValue<String> {
        ListValue::new((0..10_000).map(|i| {
            format!("Row {i:05} with a text that is as long as a line of a small log file")
        }))
    }
    /// Shows a view in the canvas `rxui`. Returns what draws it.
    #[wasm_bindgen]
    pub async fn mount(view: String, gpu: bool, above: bool) -> Result<String, JsError> {
        log_panics();
        let rendering = if gpu { Rendering::Gpu } else { Rendering::Auto };
        let mut canvas = WebCanvas::new("rxui")
            .font(include_bytes!(
                "../../../rxui/tests/fonts/SourceSans3-Regular.otf"
            ))
            .background([0.09, 0.1, 0.13, 1.])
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
            "list" => canvas.mount(|| Entity::new(Rows(rows()))).await,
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
                canvas.mount(|| Entity::new(form)).await
            }
        };
        let app = app?;
        let name = if app.is_gpu() { "gpu" } else { "cpu" };
        APP.set(Some(app));
        Ok(name.into())
    }
    #[wasm_bindgen]
    pub fn unmount() {
        APP.set(None);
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
