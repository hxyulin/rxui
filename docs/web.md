# Browsers

Two hosts can show a Rust view in a browser. Try `WebDom` for forms and lists with browser controls.
Use [`WebCanvas`](#canvas) for RXUI drawing, custom editors, docks and GPU rendering.

## HTML

The experimental `dom` feature runs `View::build` once at startup in WebAssembly.
A small JavaScript module creates the HTML elements. The browser handles fonts, layout and text editing.
Rust keeps the view, bindings and listeners alive. A change updates the elements that read the value.
A dynamic part can replace its own children. There is no HTML generation step on the server.

The [counter](../crates/rxui/examples/counter.rs), [sign-up form](../crates/rxui/examples/sign_up.rs)
and [task list](../crates/rxui/examples/tasks.rs) share their views with the desktop versions.
Only the entry point changes. By default, `WebDom` chooses the light or dark theme from
the browser preference when it starts. Set `.theme(Theme::light())` to choose one explicitly.

```toml
[dependencies]
rxui = { version = "0.3", default-features = false, features = ["dom"] }
```

```rust,ignore
use rxui::{dom::WebDom, *};

fn main() {
    WebDom::new("app").spawn(Entity::new(Counter::default()));
}
```

Give the mount point an ID and a height. Load the module produced by `wasm-bindgen --target web`.
Keep its `snippets` directory beside it when serving the unbundled files.

```html
<main id="app" style="height:100dvh"></main>
<script type="module">
  import init from "./counter.js";
  await init();
</script>
```

`spawn` keeps the view until the page closes. To remove a view, keep the `DomApp` returned by
`WebDom::new("app").mount(view)?` and drop it when done. Each mount needs an empty element.
Use `app.element(&reference)` to get a real HTML element marked with `.reference(&reference)`.
The [signal monitor](../crates/rxui/tests/browser/dom.rs) puts its own 2D canvas inside a block.
It draws the waveform from the same values as the HTML controls. Look up the element again if
a dynamic part replaces it.

### Edit a text file

[Scratchpad](../crates/rxui/examples/scratchpad.rs) uses the same `ui.text_area` and document state on
desktop and in the browser. The browser supplies selection, undo, redo and composition. The
[file picker and downloader](../crates/rxui/examples/scratchpad.js) are the only JavaScript specific to the editor.

Open a local UTF-8 text file or type in the empty document. **Save copy** downloads the current
text in the browser and asks for a destination on desktop. Line endings become LF. **Edited** means
the text differs from the original. The editor asks before replacing edits with an opened file.
Closing the page loses unsaved edits. The binding sends the text of the whole document to Rust
on each edit, so this example is intended for small files.

### Try the examples

From this repository, install the Rust target and the browser test dependencies once.

```sh
rustup target add wasm32-unknown-unknown
npm ci --ignore-scripts --prefix crates/rxui/tests/browser
(cd crates/rxui/tests/browser && npx --no-install playwright-core install --no-shell chromium)
node crates/rxui/tests/browser/dom.mjs --serve
```

Open any of the printed URLs. Omit `--serve` to exercise the pages in Chromium and print the bytes
for each page. The script builds with the `web-small` profile and installs a matching `wasm-bindgen-cli`
under `target` if needed. Add `--optimize` to run Binaryen's `wasm-opt` and bundle the JavaScript with Bun.
The optimized page needs only its `.html`, `.min.js` and `_bg.wasm` files. Serve Wasm as `application/wasm`.

To compare the same views at 420 × 460 logical pixels, run the following from the repository root.

```sh
node crates/rxui/tests/browser/dom.mjs --pictures target/dom-pictures
```

Each pair has a `-cpu.png` from RXUI's offscreen CPU renderer and an `-html.png` from Chromium.
The pictures include form errors, a focused dialog, edited text and both themes of the signal monitor.
System fonts and antialiasing can differ. The browser tests check geometry and interaction directly.

### Download size

KiB for all assets requested by each page, including HTML, CSS, JavaScript and Wasm.
The script compresses each file separately. HTTP headers and caching are excluded.
These examples use system fonts. The signal monitor generates its samples on demand.
The Wasm build registers timers, computed values, change handlers and writers on first use.
This lets the linker leave out unused code. A page that uses no icon setters can omit the icon paths.

| Page | Standard Brotli | Optimized raw | Optimized gzip | Optimized Brotli |
| --- | ---: | ---: | ---: | ---: |
| Counter | 41.6 | 102.1 | 44.2 | 38.1 |
| Sign-up form | 58.7 | 155.2 | 64.2 | 55.1 |
| Scratchpad editor | 59.3 | 149.3 | 64.0 | 55.2 |
| Task list | 70.3 | 179.0 | 78.0 | 66.6 |
| Signal monitor with 100,000 rows | 99.4 | 264.6 | 113.9 | 95.2 |

Measured with Rust 1.100.1, wasm-bindgen 0.2.130, Binaryen 133, Bun 1.5.0 and Node 26.15.1.
Use the same commands without and with `--optimize` to compare builds.

### What works in HTML

- Rows, columns, wrapping, basic stacks, scrolling, text and buttons use CSS. The browser can
  measure and wrap text differently from the desktop host. Built-in icons work on labels and buttons.
  Custom SVG paths and icons inside inputs are outside this subset.
- Text fields use browser editing. Labels, validation, submission, checkboxes, switches, sliders
  and modal dialogs support the interactions in the examples.
- `ui.each` shows all rows. `ui.list` needs a fixed row height and a bounded viewport.
  It mounts nearby rows and supports single selection by click and arrow keys.
- Use `ui.is_dom()` to choose a browser-specific control where necessary.
  Images, RXUI canvas drawing, size-dependent content and non-dialog popups are outside this subset.
  Unsupported element kinds return an error during mount. Unsupported style properties and
  event types can have no effect.
- The tests cover Chromium, including synthetic composition events. Other browsers, actual input
  methods and screen readers still need testing.

## Canvas

RXUI shows a view in a canvas of a page. The view is the same as in a window.

```rust,ignore
use rxui::{web::{WebCanvas, log_panics}, *};

fn main() {
    log_panics();
    WebCanvas::new("app") // the ID of the canvas
        .font(include_bytes!("font.otf"))
        .spawn(|| Entity::new(Dashboard::new()));
}
```

```toml
[dependencies]
rxui = { version = "0.3", default-features = false, features = ["web"] }
```

- **A font is necessary.** A browser gives no access to the fonts of the system.
- **The page sets the size of the canvas** with CSS, without a border and padding.
- `mount(..).await` does the same as `spawn` and returns a `WebApp`. Dropping it removes the view.

The examples [`web_dashboard`](../crates/rxui/examples/web_dashboard.rs) and
[`web_hud`](../crates/rxui/examples/web_hud.rs) have their HTML file beside them. This builds both and serves them:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli
node crates/rxui/tests/browser/serve.mjs
```

`wasm-bindgen-cli` needs the same version as `wasm-bindgen` in `Cargo.lock`.

### The CPU or the GPU

The CPU draws by default. The feature `wgpu` adds WebGPU, and `webgl` adds WebGL2 for browsers without it. WebGL2
makes the download much larger. `.rendering(Rendering::Gpu)` then tries WebGPU, WebGL2 and the CPU in this order.

For a small download, build with `opt-level = "s"`, `lto = "fat"` and `codegen-units = 1`.

### What is different in a page

| | In a browser |
| --- | --- |
| Windows | There is one. `cx.open_window` and `cx.quit` only write to the log |
| Tasks | They run on the thread of the page. `cx.spawn_blocking` stops the page, and `cx.spawn_local` waits for a promise |
| The clipboard, `open_url`, fullscreen, the pointer lock | Only in a listener for a click or a key |
| Dialogs for files | There are none. The answer is `None` |
| Leaving the page | The browser asks its own question if a view [refuses to close](application.md#closing) |
| Tab | Leaves the canvas at both ends |
| The wheel | Scrolls the page if nothing in the canvas scrolls |
| Screen readers | RXUI keeps invisible elements in the page for them. `accessibility(false)` turns this off |
| Video | Put a `<video>` below the canvas, and call `above_page()` |

### Limits

- The check of the repository runs in headless Chromium. Firefox and Safari were not tested.
- Nobody has tried a phone, an input method or a screen reader. Scrolling with a finger works, but stops at once.
- Files cannot be dropped into the canvas.
- A dock opens no windows, and a panel cannot move to another canvas.
