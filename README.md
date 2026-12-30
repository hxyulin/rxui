<h1 align="center">RXUI</h1>
<p align="center">User interfaces for desktop applications and browsers, in Rust.</p>
<p align="center">
  <a href="https://github.com/hxyulin/rxui/actions/workflows/ci.yml"><img alt="CI status" src="https://github.com/hxyulin/rxui/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="Cargo.toml"><img alt="Rust 1.98.1 or newer" src="https://img.shields.io/badge/rustc-1.98.1%2B-dea584?logo=rust"></a>
  <a href="#license"><img alt="MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue"></a>
</p>
<p align="center">
  <a href="docs/guide.md">Guide</a> ·
  <a href="crates/rxui/examples">Examples</a> ·
  <a href="docs/migrating-to-0.3.md">From 0.2 to 0.3</a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/gallery-controls-dark.png">
  <img alt="The gallery with buttons, choices, numbers, fields and messages" src="docs/images/gallery-controls-light.png">
</picture>

[**RXUI 0.3.0-rc.2**](https://crates.io/crates/rxui/0.3.0-rc.2) is the second release candidate.
See [what changed](CHANGELOG.md#030-rc2---2026-12-30) or [try the counter](docs/guide.md#the-first-program).
The [0.2 branch](https://github.com/hxyulin/rxui/tree/release/0.2)
keeps the previous API and its documentation. See the [migration guide](docs/migrating-to-0.3.md)
before upgrading an existing app.

In 0.3, `View::build` creates the elements of a view once. A button can change a `Value`
and update just the text, drawing or layout that reads it. Use the same view in
[a desktop window](docs/application.md), [a browser](docs/web.md) or [a host application](docs/embedding.md).

## Try RXUI

Use Rust 1.98.1 or newer. From the repository root, run the controls gallery on macOS or Linux.

```sh
cargo run --locked -p rxui --example gallery
```

To create a desktop app with a headless test, install the matching CLI from crates.io.
Run these commands in a directory where `counter` does not already exist.

```sh
cargo install rxui-cli --version 0.3.0-rc.2 --locked
rxui new counter
cd counter
cargo test
cargo run
```

Close the window and run `rxui bundle` to [build a local release](docs/guide.md#build-a-local-release).
Use `rxui bundle --archive` to [package the app for distribution](docs/guide.md#package-a-desktop-app).
The [guide](docs/guide.md#the-first-program) also covers adding RXUI to an existing Cargo project.

## How a view works

The buttons below change the count. Only the number between them reads it.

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

## Building an application

- buttons, inputs, sliders, selects, tabs, menus, dialogs, toasts and other [controls](docs/controls.md),
- [lists, tables and trees](docs/lists.md) that create elements only for visible rows,
- a [dock](docs/docking.md) with panels that move between windows,
- text input for [an editor of your own](docs/editors.md), such as one for code,
- [charts and drawings](docs/drawing.md), [images and live video](docs/images.md),
- light, dark and high contrast [themes](docs/style.md) that follow the system,
- names and states for [screen readers](docs/accessibility.md),
- [tests](docs/testing.md) that need no window and no screen.

![A dashboard with charts, a table and a dock](docs/images/dashboard.png)

## Systems

| System | State |
| --- | --- |
| macOS 14 or newer | Works |
| Linux with Wayland or X11 | Works |
| Browsers | Canvas and experimental [HTML controls](docs/web.md#html). Tested in Chromium only |
| Microsoft Windows 10 22H2 and 11 | Experimental. [Windows CI and Wine coverage](docs/design-0.3-windows.md#what-was-tried) |

[Accessibility tests](docs/accessibility.md#check-linux-accessibility-through-at-spi) cover the tree and Linux AT-SPI actions.
Hands-on screen reader testing is limited.

## Rendering and custom content

Desktop apps start on the CPU by default. They can [switch while running](docs/application.md#the-cpu-or-the-gpu)
or let `Rendering::Adaptive` choose. GPU rendering uses Metal on macOS and the `wgpu` feature on Linux and Windows.
A live video stream holds the current renderer until you drop the stream.

| What you want to draw | Where to start |
| --- | --- |
| Charts, paths, text or interactive overlays | Use [Canvas](docs/drawing.md) with the window's renderer. |
| A scene from your own wgpu renderer | Display a [texture snapshot](docs/images.md#a-wgpu-viewport-inside-a-desktop-window) in a CPU or Metal window. Each snapshot copies the texture and waits for completion. |
| RXUI controls inside another application | Use [Embedded](docs/embedding.md) to draw into memory or a wgpu texture. Your host supplies input and time. |

[Custom content and live updates](docs/custom-content.md) covers coordinates, background work and resource lifetime.
For measurements, see the [CPU and GPU comparison](docs/performance/cpu-and-gpu-0.3.md) and
[0.2 versus 0.3](docs/performance/native-comparison.md#rxui-02-and-03-before-rc1).

## Features

| Feature | Adds |
| --- | --- |
| `native` (default) | `App`, with windows on macOS, Linux and Windows. It includes `accessibility` |
| `wgpu` | The GPU on Linux and Windows, WebGPU in browsers, and views in a program that draws with wgpu |
| `accessibility` | The tree for screen readers, without a window |
| `image-decoding` | PNG and JPEG files as images |
| `devtools` | The [inspector](docs/inspector.md), and what the [`rxui` command](docs/devtools-cli.md) connects to. Only for development |
| `hot-reload` | What `rxui dev` needs. It turns the feature on itself |
| `dom` | Experimental [HTML controls and CSS layout](docs/web.md#html) on `wasm32` |
| `web` | A view in the canvas of a page, on `wasm32` |
| `webgl` | `web` and `wgpu`, with WebGL2 for browsers without WebGPU |

## Documents

Start with the [guide](docs/guide.md). It goes from the program above to an application with several windows, and links
a page for each topic. [From 0.2 to 0.3](docs/migrating-to-0.3.md) is for applications that use 0.2. The
[design](docs/design-0.3.md) is for people who work on RXUI itself.

Run any desktop example with `cargo run -p rxui --example <name>`. Some examples need the features listed below.

| Example | Shows |
| --- | --- |
| [`counter`](crates/rxui/examples/counter.rs) | The counter above |
| [`gallery`](crates/rxui/examples/gallery) | All ready-made controls, in all themes |
| [`dashboard`](crates/rxui/examples/dashboard.rs) | Live charts, a table, a dock and a renderer selector |
| [`notes`](crates/rxui/examples/notes.rs) | A window for each item of a list. The guide explains it |
| [`scratchpad`](crates/rxui/examples/scratchpad.rs) | A [plain text editor](docs/web.md#edit-a-text-file) for desktop and HTML |
| [`editor`](crates/rxui/examples/editor.rs) | Files, menus, and a question before closing |
| [`code_editor`](crates/rxui/examples/code_editor) | An editor that keeps and draws its text itself |
| [`tasks`](crates/rxui/examples/tasks.rs), [`contacts`](crates/rxui/examples/contacts.rs) | A list with a search, a dialog, and undo |
| [`lists`](crates/rxui/examples/lists.rs) | A tree, long lists, and rows of different heights |
| [`chat`](crates/rxui/examples/chat.rs) | Text that wraps, links, and a list that stays at its end |
| [`sign_up`](crates/rxui/examples/sign_up.rs), [`settings`](crates/rxui/examples/settings.rs) | Form validation and a dialog with a custom control |
| [`command_palette`](crates/rxui/examples/command_palette.rs) | Commands that a few letters find |
| [`monitor`](crates/rxui/examples/monitor.rs) | A chart and an alarm with numbers from a thread |
| [`images`](crates/rxui/examples/images.rs), [`animation`](crates/rxui/examples/animation.rs) | Pictures from tasks, and springs |
| [`hud`](crates/rxui/examples/hud.rs) | A layer above live video, with raw keys and a locked pointer |
| [`viewport`](crates/rxui/examples/viewport.rs) | A wgpu shader under an RXUI overlay. Add `--features wgpu` |
| [`embed`](crates/rxui/examples/embed.rs) | A panel in a program that draws with wgpu. Add `--features wgpu` |
| [`web_dashboard`](crates/rxui/examples/web_dashboard.rs), [`web_hud`](crates/rxui/examples/web_hud.rs) | The same views in a [browser](docs/web.md) |

[`rxui dev`](docs/hot-reload.md) applies your edits to a running application, on macOS with Apple silicon and on
x86-64 Linux.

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
