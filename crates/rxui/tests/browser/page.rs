//! The page of the browser check: one view, and functions that tell the script its state.
//! `check.mjs` builds, serves and drives it.

#[cfg(target_arch = "wasm32")]
mod page {
    use rxui::{
        prelude::*,
        sleep,
        web::{WebApp, WebCanvas},
    };
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::Duration,
    };
    use wasm_bindgen::{JsCast, JsError, prelude::wasm_bindgen};

    struct Page {
        /// Shows only the first input.
        single: bool,
        first: String,
        second: String,
        keys: u32,
        shared: u32,
        local: u32,
        focus: FocusHandle,
        /// Whether the last build of the view had the dark theme.
        dark: Rc<Cell<bool>>,
    }
    impl View for Page {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            self.dark.set(cx.theme() == Theme::dark());
            // The script clicks in the middle of these rows, which are 40 px apart.
            let column = column()
                .fill_width()
                .padding(10.)
                .gap(10.)
                // A key listener here once kept the browser from copying and pasting.
                .on_key_down(cx.listener(|page, _: &KeyInput, _| page.keys += 1))
                .child(
                    text_input(self.first.clone())
                        .key("first")
                        .height(30.)
                        .on_change(cx.listener(|page, event: &TextChangeEvent, _| {
                            page.first = event.value.clone();
                        })),
                );
            if self.single {
                return column;
            }
            column
                .child(
                    text_input(self.second.clone())
                        .key("second")
                        .height(30.)
                        .focus_handle(self.focus.clone())
                        .on_change(cx.listener(|page, event: &TextChangeEvent, _| {
                            page.second = event.value.clone();
                        })),
                )
                .child(
                    button("Tasks")
                        .key("tasks")
                        .height(30.)
                        .on_click(cx.listener(|_, _, cx| {
                            let wait = || sleep(Duration::from_millis(50));
                            cx.spawn(wait(), |page, _, _| page.shared += 1).detach();
                            // An `Rc` makes this future stay on the page's thread.
                            let local = Rc::new(1);
                            let work = async move {
                                sleep(Duration::from_millis(600)).await;
                                *local
                            };
                            cx.spawn_local(work, |page, count, _| {
                                page.local += count.unwrap_or_default();
                            })
                            .detach();
                        })),
                )
                .child(
                    button("Focus second")
                        .key("focus-second")
                        .height(30.)
                        .on_click(cx.listener(|page, _, cx| {
                            let _ = page.focus.focus(cx);
                        })),
                )
                .child(
                    button("Leave")
                        .key("leave")
                        .height(30.)
                        .on_click(cx.listener(|_, _, _| focus_outside())),
                )
                .child(
                    label("Text that can be selected")
                        .selectable(true)
                        .height(30.),
                )
                .child(label(format!("Tasks: {} {}", self.shared, self.local)))
        }
    }
    /// Moves the page's focus while the host runs a listener or an update.
    fn focus_outside() {
        web_sys::window()
            .and_then(|window| window.document())
            .and_then(|document| document.get_element_by_id("outside"))
            .expect("the page has an element outside the canvas")
            .unchecked_into::<web_sys::HtmlElement>()
            .focus()
            .expect("a button takes the focus");
    }

    thread_local!(static APP: RefCell<Option<WebApp<Page>>> = const { RefCell::new(None) });

    fn update<R>(f: impl FnOnce(&mut Page, &mut Context<'_, Page>) -> R) -> Result<R, JsError> {
        APP.with_borrow(|app| {
            let app = app
                .as_ref()
                .ok_or(JsError::new("the view is not mounted"))?;
            let root = app.root().clone();
            Ok(app.update(|cx| root.update(cx, f))?)
        })
    }

    #[wasm_bindgen]
    pub async fn mount(single: bool) -> Result<(), JsError> {
        rxui::web::log_panics();
        let app = WebCanvas::new("rxui")
            .font(include_bytes!("../fonts/SourceSans3-Regular.otf").as_slice())
            .mount(|cx| {
                cx.new(|_| Page {
                    single,
                    first: "first text".into(),
                    second: "second".into(),
                    keys: 0,
                    shared: 0,
                    local: 0,
                    focus: FocusHandle::new(),
                    dark: Rc::default(),
                })
            })
            .await?;
        APP.set(Some(app));
        Ok(())
    }
    /// First text, second text, seen key presses, finished tasks of both kinds, and theme.
    #[wasm_bindgen]
    pub fn state() -> Result<Vec<String>, JsError> {
        APP.with_borrow(|app| {
            let app = app
                .as_ref()
                .ok_or(JsError::new("the view is not mounted"))?;
            let root = app.root().clone();
            Ok(app.update(|cx| {
                let page = root.read(cx);
                vec![
                    page.first.clone(),
                    page.second.clone(),
                    page.keys.to_string(),
                    page.shared.to_string(),
                    page.local.to_string(),
                    if page.dark.get() { "dark" } else { "light" }.into(),
                ]
            })?)
        })
    }
    #[wasm_bindgen]
    pub fn leave_in_update() -> Result<(), JsError> {
        update(|_, _| focus_outside())
    }
    /// Asks for the clipboard and cancels before the answer.
    #[wasm_bindgen]
    pub fn cancel_paste() -> Result<(), JsError> {
        update(|_, cx| drop(cx.request_clipboard_text()))
    }
    #[wasm_bindgen]
    pub fn choose_light() -> Result<(), JsError> {
        Ok(update(|_, cx| cx.set_theme_mode(ThemeMode::Light))??)
    }
}

fn main() {}
