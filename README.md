<h1 align="center">RXUI</h1>
<p align="center">User interfaces for desktop applications and browsers, in Rust.</p>
<p align="center">
  <a href="https://github.com/hxyulin/rxui/actions/workflows/ci.yml"><img alt="CI status" src="https://github.com/hxyulin/rxui/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="Cargo.toml"><img alt="Rust 1.98.1 or newer" src="https://img.shields.io/badge/rustc-1.98.1%2B-dea584?logo=rust"></a>
  <a href="#license"><img alt="MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue"></a>
</p>
<p align="center">
  <a href="docs/design-0.3-api.md">API</a> ·
  <a href="crates/rxui/examples">Examples</a> ·
  <a href="docs/design-0.3.md">Design</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

This is the development version of RXUI 0.3. Its API differs from the one of 0.2, which is on the
branch `main` and on [crates.io](https://crates.io/crates/rxui). 0.3 is not released.

A view creates its elements once. After that, a `Value` updates what shows it, and nothing else runs.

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

The CPU or the GPU draws. The CPU is the default, because it needs much less memory. The GPU is Metal on macOS and
wgpu elsewhere.

## Systems

| System | State |
| --- | --- |
| macOS 14 or newer | Windows, menus, dialogs for files, screen readers |
| Linux with Wayland or X11 | Windows, dialogs for files, screen readers |
| Browsers | A view on a canvas, without screen readers |
| Windows | No windows yet. `App` is missing there, and the rest of the crate compiles |

`rxui dev` applies edits [while an application runs](docs/hot-reload.md), on macOS with Apple silicon and on
x86-64 Linux. The inspector and the other commands of `rxui` do not work with 0.3 yet. [What is
open](docs/design-0.3-open.md) lists what waits.

## Features

| Feature | Adds |
| --- | --- |
| `native` (default) | `App`, with windows on macOS and Linux. It includes `accessibility` |
| `wgpu` | The GPU on Linux, WebGPU in browsers, and views in a program that draws with wgpu |
| `accessibility` | The tree for screen readers, without a window |
| `image-decoding` | PNG and JPEG files as images |
| `web` | A view on the canvas of a page, on `wasm32` |
| `webgl` | `web` and `wgpu`, with WebGL2 for browsers without WebGPU |

Without the default feature, `TestUi` still tests views, and `embed` shows them in a program with windows of its own.

## Documentation

- [The API](docs/design-0.3-api.md) has all names and a complete program. Start there.
- [The design](docs/design-0.3.md) explains how it works and links the pages about each part.
- [Migration](docs/design-0.3-migration.md) says how to move from 0.2.
- The other pages in `docs/` describe 0.2. [What is open](docs/design-0.3-open.md) lists them.

Run an example with `cargo run -p rxui --example tasks`.

The independently versioned [draglet](crates/draglet/README.md) crate supplies native drags between windows for any
winit application.

## Acknowledgements

RXUI's API is inspired by [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui),
the framework behind the Zed editor.

## Contributing

Bug reports, examples and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md)
covers setup, the checks to run and what to include in a pull request.

## License

RXUI is available under either the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option.

Unless you explicitly state otherwise, any contribution you intentionally submit
for inclusion in this project, as defined in the Apache-2.0 license, is dual
licensed as above, without any additional terms or conditions.

The Source Sans 3 test font uses the SIL Open Font License 1.1; see the
[font notes](crates/rxui/tests/fonts/README.md).
