//! A number and two buttons. Start here.
use rxui::*;

struct Counter {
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

fn main() -> Result<(), AppError> {
    App::new("org.example.counter").run(|cx| {
        let counter = Entity::new(Counter {
            count: Value::new(0),
        });
        cx.open_window(WindowOptions::new("Counter").size([240., 80.]), &counter);
    })
}

#[test]
fn the_buttons_count() {
    let mut t = TestUi::new(
        Counter {
            count: Value::new(0),
        },
        [240., 80.],
    );
    t.click("More");
    t.click("More");
    t.click("Less");
    t.find("1");
}
