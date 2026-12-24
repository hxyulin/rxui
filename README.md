<h1 align="center">RXUI</h1>
<p align="center">A declarative desktop UI framework for Rust, with an embeddable wgpu renderer.</p>
<p align="center">
  <a href="https://github.com/hxyulin/rxui/actions/workflows/ci.yml"><img alt="CI status" src="https://github.com/hxyulin/rxui/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="Cargo.toml"><img alt="Rust 1.98.1 or newer" src="https://img.shields.io/badge/rustc-1.98.1%2B-dea584?logo=rust"></a>
  <a href="#license"><img alt="MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue"></a>
</p>
<p align="center">
  <a href="docs/guide.md">Guide</a> ·
  <a href="crates/rxui/examples">Examples</a> ·
  <a href="docs/performance/README.md">Performance</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

You describe each view with builders, from persistent, typed application state.
RXUI reconciles the result against the previous frame by key, lays it out with
Taffy, routes input, publishes accessibility trees through AccessKit, and paints
with its own wgpu drawing implementation. You can supply your device, queue,
encoder and target views, or use the optional desktop host.

The independently versioned [draglet](crates/draglet/README.md) crate supplies
native drag mechanics for any winit application, with standalone AppKit/Win32,
X11 and Wayland demos. It has no RXUI or renderer dependency.

```rust
use rxui::prelude::*;

struct Counter { value: i32 }

impl View for Counter {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().padding(24.).gap(12.)
            .child(label(format!("Count: {}", self.value)))
            .child(button("Increase").key("increase")
                .on_click(cx.listener(|this, _, _cx| this.value += 1)))
    }
}

fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        let counter = cx.new(|_| Counter { value: 0 });
        cx.open_window(WindowOptions::new().title("Counter"), counter)?;
        Ok(())
    })
}
```

<p align="center">
  <a href="crates/rxui/examples/dashboard_window.rs"><img src="docs/images/dashboard.png" alt="A live dashboard: a filterable list of signals on the left, four line charts above a table of current, low and high values, and settings with a slider and a password field on the right." width="840"></a>
</p>

| Area | What RXUI provides |
| --- | --- |
| State | Shared `Entity<T>` state, weak listeners, dependency tracking and explicit flush boundaries |
| Composition | Element builders, keyed reconciliation, components and per-window placements |
| Layout | Flex rows and columns, stacks, absolute overlays, scroll areas, split panes and virtual lists |
| Controls | Buttons, controlled text inputs and text areas with IME and undo, password and placeholder support, rich text with links, tabs, menu bars, context menus and submenus, hover cards, popovers, modals, docking and virtualized trees; icons, separators, badges, key caps, toolbars, toggle buttons, segmented controls, comboboxes with fuzzy matching, list views, data tables, form fields, number fields, disclosures, callouts and toasts |
| Input | Pointer and keyboard routing, capture, focus scopes, Tab traversal and typed commands with key sequences, key contexts and runtime rebinding |
| Styling | Light, dark and high-contrast themes, compact density, inherited text styles and state paints |
| Animation | Implicit state and theme transitions, overlay enter/exit, springs and animated values, reduce motion |
| Accessibility | Roles, names and actions, published through AccessKit only while assistive technology is active |
| Graphics | Images, live framebuffers, group opacity and hooks to record your own wgpu passes |
| Desktop | Multiple windows that open, resize, hide and go fullscreen from code, native menus, file dialogs, clipboard, file drop and saved window geometry |
| Tools | An inspector in the window, a command and MCP server that let scripts and coding agents see and drive an application, and hot reload |
| Async | Scoped local and background futures, plus blocking jobs that finish into live state |

## Gallery

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="crates/rxui/examples/gallery.rs"><picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/gallery-dark.png">
        <source media="(prefers-color-scheme: light)" srcset="docs/images/gallery-light.png">
        <img src="docs/images/gallery-light.png" alt="The component gallery: buttons with icons, a toolbar with toggle buttons and segmented controls, text inputs, check boxes, switches, radios, a slider, a progress bar, selects, a combobox, tabs, form fields with a validation error and callouts." width="420">
      </picture></a>
      <br><sub><a href="crates/rxui/examples/gallery.rs">Component gallery</a>: every built-in control, with live theme and density switching</sub>
    </td>
    <td width="50%" valign="top">
      <a href="crates/rxui/examples/docking_window.rs"><img src="docs/images/docking-workspace.png" alt="A docking layout like an editor: a file list on the left, tabs with highlighted source code in the middle, and output and problems below." width="420"></a>
      <br><sub><a href="crates/rxui/examples/docking_window.rs">Docking</a>: tab groups that drag, split and close over a layout tree the application owns</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="crates/rxui/examples/command_palette.rs"><img src="docs/images/command-palette.png" alt="A command palette with the query file: six matching commands with the matched letters highlighted and each shortcut in a key cap." width="420"></a>
      <br><sub><a href="crates/rxui/examples/command_palette.rs">Command palette</a>: fuzzy matching over commands, with their shortcuts</sub>
    </td>
    <td width="50%" valign="top">
      <a href="crates/rxui/examples/tree_panel_window.rs"><img src="docs/images/virtual-tree.png" alt="A tree of folders and files with one row selected, and a short scrollbar thumb." width="420"></a>
      <br><sub><a href="crates/rxui/examples/tree_panel_window.rs">Virtual tree</a>: 100,100 rows with keyboard navigation and multiple selection</sub>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/inspector.md"><img src="docs/images/inspector.png" alt="The dashboard with the inspector open at its right edge, showing the tree of elements." width="420"></a>
      <br><sub><a href="docs/inspector.md">Inspector</a>: the element tree, layout problems and frame times inside the running window</sub>
    </td>
  </tr>
</table>

## Status

The current release is `0.2.0`; see the [changelog](CHANGELOG.md). The API is
not yet stable: expect breaking changes between minor versions while RXUI is
below 1.0.

The native host runs on macOS, Windows and Linux. Native menu bars are
macOS and Windows only; `menu_bar` shows the same menus in the window elsewhere.
The browser host is experimental.

## Performance

The same window in five frameworks on macOS, with 120 updates per second. Shorter is better,
and each group of bars has its own scale.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/comparison-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/images/comparison-light.svg">
    <img src="docs/images/comparison-light.svg" alt="Bar charts. Millions of CPU instructions per frame when one of 400 labels changes: 2.8 in RXUI, 2.8 in GPUI, 4.2 in Rune, 3.9 in AppKit and 7.9 in SwiftUI. When all change: 27.4, 40.7, 22.7, 270 and 277. When all change and resize: 56.4, 46.4, 48.5, 344 and 261. Memory in MB while idle: 49 in RXUI, 45 in GPUI, 44 in Rune, 19 in AppKit, 24 in SwiftUI, and 32 for Metal alone. While all labels change: 167, 160, 166, 81, 54, and 149 for Metal alone." width="840">
  </picture>
</p>

An idle window does almost no work in any of them. With all labels changing, AppKit and SwiftUI
draw only 39 to 57 frames per second, and the others 120. RXUI, GPUI and Rune draw with Metal
themselves, and "Metal alone" only clears its window. The system draws part of an AppKit or
SwiftUI window in another process, which the chart leaves out. The frameworks also use different
text and layout libraries.
[Performance](docs/performance/README.md) has the method, the limits and more measurements.

## Embedding in a wgpu application

Enable `rendering` without the desktop host. Construct `UiPainter::new(&device,
&queue)`, prepare the UI, and call `record` with your encoder and a
`UiRenderTarget`. Submit your commands, then call `resources.after_submit(&queue)`.
RXUI does not acquire your surface, submit, present, or replace device callbacks.

`Image::from_view` imports raw texture views. `ExternalTexture` follows replacement
views after resize while preserving image identity. Custom elements can prepare
application pipelines and draw through the raw wgpu pass.

See [the embedding contract](docs/wgpu-embedding.md) and the standalone example:

```shell
cargo run -p rxui --example wgpu_app --no-default-features --features rendering
```

## Getting started

RXUI requires Rust 1.98.1 or newer. Add it with the features you need:

```toml
[dependencies]
rxui = { version = "0.2", features = ["native"] }
```

| Feature | Adds |
| --- | --- |
| `layout` (default) | Elements, layout and input, headless with host-supplied text measurement, and `TestUi` for tests |
| `rendering` | `UiPainter` on your own wgpu device, encoder and render targets, and `TestUi` with real fonts, [without a GPU](docs/application.md#headless-testing) |
| `gles` | The wgpu GLES backend; the native runner supplies the display handle. See [backend selection](docs/application.md#native-backends-and-surface-latency) |
| `native` | The desktop `Application` host, AccessKit, clipboard and background tasks |
| `native-docking` | Opt-in experimental cross-window dock dragging on macOS/Windows; see [docking](docs/docking.md#experimental-native-cross-window-dragging) |
| `native-menus` | Menu bars and Close/Quit handling on macOS and Windows |
| `native-dialogs` | Parent-bound file and message dialogs |
| `desktop-services` | Opening URLs and files, and revealing files in the file manager |
| `web` | Experimental browser host that mounts one view on a WebGPU canvas on `wasm32`; see [what works and what is missing](docs/web.md) |
| `webgl` | `web`, with WebGL2 for [browsers without WebGPU](docs/web.md#browsers-without-webgpu) |
| `image-decoding` | PNG and JPEG decoding |
| `devtools` | An [inspector](docs/inspector.md) inside the window for layout, clipping, focus and frame times, and the connection for the [`rxui` command](docs/devtools-cli.md) and its MCP server |
| `hot-reload` | Edits to a running application, which `rxui dev` turns on by itself; for development only, see [hot reload](docs/hot-reload.md) |
| `accessibility`, `tasks` | AccessKit translation or background tasks without the native host |

With `--no-default-features`, only the state runtime remains.

Run any of the [examples](crates/rxui/examples) with
`cargo run -p rxui --example <name> --features native`, starting with `gallery`.

## Documentation

| Read | For |
| --- | --- |
| [Guide](docs/guide.md) | A tour of every feature area, with code |
| [Design](docs/design.md) | The architecture and why it is shaped this way |
| [Declarative core](docs/declarative-core.md) | Hosting sequence, identity, reuse and input |
| [Application](docs/application.md) and [async](docs/async.md) | Windows, close policy, custom hosts and tasks |
| [Layout](docs/layout.md), [interaction](docs/interaction.md) and [focus and tabs](docs/focus-and-tabs.md) | Arranging content and routing input |
| [Virtual lists](docs/virtual-lists.md) and [trees](docs/virtual-trees.md) | Bounded row construction, hierarchical navigation and controlled selection |
| [Search and lists](docs/search-and-lists.md) | Comboboxes, fuzzy matching and selectable list views |
| [Tables](docs/tables.md) | Virtualized rows under a header, with sortable and resizable columns |
| [Forms and feedback](docs/forms-and-feedback.md) | Labelled fields, number fields, disclosures, callouts and toasts |
| [Text input](docs/text-input.md), [fonts](docs/fonts.md) and [semantics](docs/semantics.md) | Editing, IME, font registration and accessibility |
| [Styling](docs/styling.md), [images](docs/images.md) and [compositing](docs/compositing.md) | Themes, pictures and group opacity |
| [Animation](docs/animation.md) | Transitions, overlay motion, smooth scrolling, animated values and reduce motion |
| [Custom elements](docs/custom-elements.md) | Leaves that measure, hit-test and paint themselves, and text input clients for custom editors |
| [Standard controls](docs/controls.md) | Check boxes, switches, toggle buttons, radio groups, segmented controls, toolbars, sliders, progress, selects, tooltips, hover cards, separators, badges and key caps |
| [Icons](docs/icons.md) | Built-in Lucide icons, application icons from SVG path data, and icon buttons |
| [Overlays and commands](docs/overlays-and-commands.md) and [docking](docs/docking.md) | Menus, dialogs, shortcuts and dock layouts |
| [Inspector](docs/inspector.md) | Finding out why something is laid out, cut off, focused or slow |
| [Devtools command](docs/devtools-cli.md) | Letting scripts and coding agents see, drive and measure an application |
| [Hot reload](docs/hot-reload.md) | Editing the application while it runs with `rxui dev`, and the edits that restart it |
| [Browser canvas host](docs/web.md) (experimental) | Mounting a view on a WebGPU canvas, and the current limits |
| [Performance](docs/performance/README.md) | Measurements, comparisons with GPUI, Rune, AppKit and SwiftUI, and how to repeat them |
| [Native menus](docs/native-menus.md), [services](docs/native-services.md), [window state](docs/window-state-and-files.md) and [native feel](docs/native-feel.md) | Desktop integration |

`cargo doc -p rxui --all-features --open` builds the API reference.

## Acknowledgements

RXUI's API is inspired by [GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui),
the framework behind the Zed editor.

## Contributing

Bug reports, examples and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md)
covers setup, the drawing implementation, the checks to run and
what to include in a pull request.

## License

RXUI is available under either the [MIT license](LICENSE-MIT) or the
[Apache License 2.0](LICENSE-APACHE), at your option.

Unless you explicitly state otherwise, any contribution you intentionally submit
for inclusion in this project, as defined in the Apache-2.0 license, is dual
licensed as above, without any additional terms or conditions.

The Source Sans 3 test font uses the SIL Open Font License 1.1; see the
[font notes](crates/rxui/tests/fonts/README.md).
