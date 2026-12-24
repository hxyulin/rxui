//! Browser canvas example: standard controls drawn on one `<canvas>`.
//! Click or use Tab and Enter, drag the slider, scroll the list and type in the field.
//! Build and serve it with the commands in `docs/web.md`; the page is `web_canvas.html`.

#[cfg(target_arch = "wasm32")]
mod app {
    use rxui::{AppContext, prelude::*, web::WebCanvas};
    use std::time::Duration;

    struct Demo {
        count: i32,
        level: f32,
        locked: bool,
        dark: bool,
        name: String,
        selected: Option<u32>,
        report: String,
        loading: Option<Task>,
    }
    impl Demo {
        fn new(cx: &mut AppContext<'_>) -> Entity<Self> {
            // The view follows the browser until someone uses the check box.
            let dark = cx
                .system_preferences()
                .is_ok_and(|p| p.color_scheme == Some(ColorScheme::Dark));
            cx.new(|_| Self {
                count: 0,
                level: 0.4,
                locked: false,
                dark,
                name: "browser".into(),
                selected: None,
                report: "Nothing loaded".into(),
                loading: None,
            })
        }
    }

    impl View for Demo {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let meter = cx.animate(
                "meter",
                self.level,
                Transition::spring(Spring::new(Duration::from_millis(450), 0.55)),
            );
            column()
                .fill_width()
                .padding(24.)
                .gap(12.)
                .child(label("RXUI on a browser canvas").text_role(TextRole::Title))
                .child(label(format!("Counter: {}", self.count)).text_role(TextRole::Heading))
                .child(
                    row()
                        .gap(8.)
                        .child(
                            button("Decrease")
                                .key("decrease")
                                .disabled(self.locked)
                                .on_click(cx.listener(|this, _, _| this.count -= 1)),
                        )
                        .child(
                            button("Increase")
                                .key("increase")
                                .variant(ButtonVariant::Primary)
                                .disabled(self.locked)
                                .on_click(cx.listener(|this, _, _| this.count += 1)),
                        )
                        .child(
                            checkbox(self.locked, "Lock counter")
                                .key("locked")
                                .on_change(cx.listener(|this, event: &ToggleEvent, _| {
                                    this.locked = event.checked;
                                })),
                        )
                        .child(checkbox(self.dark, "Dark theme").key("dark").on_change(
                            cx.listener(|this, event: &ToggleEvent, cx| {
                                this.dark = event.checked;
                                let mode = match event.checked {
                                    true => ThemeMode::Dark,
                                    false => ThemeMode::Light,
                                };
                                if let Err(error) = cx.set_theme_mode(mode) {
                                    this.report = error.to_string();
                                }
                            }),
                        )),
                )
                .child(
                    row()
                        .gap(8.)
                        .align_items(AlignItems::CENTER)
                        .child(
                            button("Load")
                                .key("load")
                                .disabled(self.loading.is_some())
                                .on_click(cx.listener(|this, _, cx| {
                                    this.report = "Loading".into();
                                    let work = rxui::sleep(Duration::from_millis(800));
                                    this.loading = Some(cx.spawn(work, |this, _, _| {
                                        this.report = "Loaded after 800 ms".into();
                                        this.loading = None;
                                    }));
                                })),
                        )
                        .child(label(self.report.clone())),
                )
                .child(slider(self.level).key("level").range(0., 1.).on_change(
                    cx.listener(|this, event: &SliderEvent, _| this.level = event.value),
                ))
                .child(
                    row()
                        .height(8.)
                        .fill_width()
                        .radius(4.)
                        .background(ThemeColor::Surface)
                        .child(
                            row()
                                .height(8.)
                                .width(480. * meter.clamp(0., 1.))
                                .radius(4.)
                                .background(ThemeColor::Accent),
                        ),
                )
                .child(
                    text_input(self.name.clone())
                        .key("name")
                        .fill_width()
                        .placeholder("Type here")
                        .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
                            this.name = edit.value.clone();
                        })),
                )
                .child(label(format!("Hello, {}", self.name)).color(ThemeColor::TextMuted))
                .child(
                    column()
                        .height(160.)
                        .fill_width()
                        .scroll_y()
                        .key("items")
                        .padding(4.)
                        .background(ThemeColor::Surface)
                        .border(1., ThemeColor::Divider)
                        .radius(6.)
                        .children((1..=40).map(|id: u32| {
                            button(format!("Item {id}"))
                                .key(id)
                                .list_row(self.selected == Some(id))
                                .on_click(cx.listener(move |this, _, _| this.selected = Some(id)))
                        })),
                )
        }
    }

    pub fn start() {
        rxui::web::log_panics();
        // The browser exposes no system fonts to WebAssembly, so the page ships one.
        let canvas = WebCanvas::new("rxui")
            .font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf").as_slice());
        wasm_bindgen_futures::spawn_local(async {
            match canvas.mount(Demo::new).await {
                Ok(app) => app.forget(),
                Err(error) => {
                    web_sys::console::error_1(&error.to_string().into());
                    show_unsupported();
                }
            }
        });
    }

    /// Replaces the canvas with the message of the page.
    fn show_unsupported() {
        let document = web_sys::window().and_then(|window| window.document());
        let element = |id| document.as_ref()?.get_element_by_id(id);
        if let (Some(canvas), Some(message)) = (element("rxui"), element("unsupported")) {
            canvas.remove();
            let _ = message.remove_attribute("hidden");
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    app::start();
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("web_canvas runs in a browser; build it for wasm32-unknown-unknown (docs/web.md)");
}
