# rxui

User interfaces for desktop applications and browsers. A view creates its elements once. After that, a `Value`
updates what shows it.

```rust,no_run
use rxui::*;

struct Counter {
    count: Value<i32>,
}

impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(24.).gap(12.).show(|ui| {
            ui.label(&self.count);
            ui.button("Increase").on_click(|this, _| this.count.update(|n| *n += 1));
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.counter").run(|cx| {
        let counter = Entity::new(Counter { count: Value::new(0) });
        cx.open_window(WindowOptions::new("Counter"), &counter);
    })
}
```

The [repository README](https://github.com/hxyulin/rxui/blob/main/README.md) has the features and systems. Fonts, drawing,
windows and controls are all in this crate.

The built-in icons are a subset of [Lucide](https://lucide.dev), licensed under
ISC, with icons derived from Feather under MIT. The full notice is in
[`src/icon/LICENSE-lucide.txt`](https://github.com/hxyulin/rxui/blob/main/crates/rxui/src/icon/LICENSE-lucide.txt).
