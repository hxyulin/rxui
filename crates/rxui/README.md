# rxui

User interfaces for desktop applications and browsers. A view creates its elements once. After that, a `Value`
updates what shows it.

To use the crates.io release candidate, pin the exact version in `Cargo.toml`.

```toml
[dependencies]
rxui = "=0.3.0-rc.1"
```

For a source checkout, run `cargo add rxui --path /path/to/rxui/crates/rxui` in your app.

```rust,no_run
use rxui::*;

#[derive(Default)]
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
    let window = WindowOptions::new("Counter").size([240., 80.]);
    App::new("org.example.counter").run_window(window, Counter::default())
}
```

RXUI runs on macOS and Linux. Browsers can use a canvas or experimental HTML controls.
Windows support is experimental. Windows CI tests the libraries and application packages.
[Desktop checks](https://github.com/hxyulin/rxui/blob/main/docs/design-0.3-windows.md#run-the-native-windows-checks)
for mouse capture and Direct3D 12 still need a Windows machine.

- The [guide](https://github.com/hxyulin/rxui/blob/main/docs/guide.md) starts here and links a page for each topic.
- The [repository README](https://github.com/hxyulin/rxui/blob/main/README.md) has pictures, features and limits.
- The [examples](https://github.com/hxyulin/rxui/tree/main/crates/rxui/examples) are complete programs with tests.
- [Custom content](https://github.com/hxyulin/rxui/blob/main/docs/custom-content.md) covers canvas drawing,
  texture snapshots and embedding.
- [From 0.2 to 0.3](https://github.com/hxyulin/rxui/blob/main/docs/migrating-to-0.3.md) is for applications that use
  0.2.

The built-in icons are a subset of [Lucide](https://lucide.dev), licensed under
ISC, with icons derived from Feather under MIT. The full notice is in
[`rxui-core/src/icon/LICENSE-lucide.txt`](https://github.com/hxyulin/rxui/blob/main/crates/rxui-core/src/icon/LICENSE-lucide.txt).
