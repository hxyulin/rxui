//! A number and two buttons. Start here.
use rxui::*;

#[derive(Default)]
pub(crate) struct Counter {
    count: Value<i32>,
}

impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .padding(16.)
            .gap(12.)
            .align(Align::Center)
            .show(|ui| {
                ui.button("Less")
                    .on_click(|this, _| this.count.update(|n| *n -= 1));
                ui.text(|this, out| write!(out, "{}", this.count.get()));
                ui.button("More")
                    .on_click(|this, _| this.count.update(|n| *n += 1));
            });
    }
}

#[cfg(all(target_arch = "wasm32", feature = "dom"))]
fn main() {
    rxui::dom::WebDom::new("app").spawn(Entity::new(Counter::default()));
}

#[cfg(all(target_arch = "wasm32", feature = "web", not(feature = "dom")))]
fn main() {
    rxui::web::WebCanvas::new("app")
        .rendering(Rendering::Gpu)
        .font(include_bytes!("../tests/fonts/SourceSans3-Regular.otf"))
        .spawn(|| Entity::new(Counter::default()));
}

#[cfg(not(any(
    all(target_arch = "wasm32", any(feature = "dom", feature = "web")),
    all(not(target_arch = "wasm32"), feature = "native")
)))]
fn main() {
    let _ = Counter::default();
    eprintln!("Enable native for desktop. For wasm32, enable dom or web.");
}

#[cfg(all(not(target_arch = "wasm32"), feature = "native"))]
fn main() -> Result<(), AppError> {
    let window = WindowOptions::new("Counter").size([240., 80.]);
    App::new("org.example.counter").run_window(window, Counter::default())
}

#[test]
fn the_buttons_count() {
    let mut t = TestUi::new(Counter::default(), [240., 80.]);
    t.click("More");
    t.click("More");
    t.click("Less");
    t.find("1");
}
