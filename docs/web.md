# Browsers

Two hosts can show a Rust view in a browser. Try `WebDom` for forms and lists with browser controls.
Use [`WebCanvas`](#canvas) for RXUI drawing, custom editors, docks and GPU rendering.

The manifests below show the crates.io version for rc.1. Until publication, build from the checkout. Replace
`version = "=0.3.0-rc.1"` with `path = "/path/to/rxui/crates/rxui"`.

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
rxui = { version = "=0.3.0-rc.1", default-features = false, features = ["dom"] }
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

### Custom content and accessibility

Build a reusable control from supported RXUI elements to keep HTML buttons,
inputs and labels. WebDom updates real elements in place. It uses no virtual DOM
diff and needs no canvas for those controls.

For a browser-specific visual, mark a `ui.block()` with `.reference(&reference)`.
After mounting, `app.element(&reference)` gives you the HTML element. Append an
SVG, HTML widget or canvas there. Look it up again if a dynamic part replaces it.
The rest of the view stays in HTML. A browser canvas here is independent of
the full-page [WebCanvas renderer](#canvas).

- Keep the native semantics of embedded HTML controls. Avoid duplicating them
  in an accessibility layer.
- For one static graphic, use `.accessibility_role(Role::Image)` and
  `.accessibility_label(...)` on the block.
- For a drawing with interactive parts, supply their meaning in Rust. Mark a
  purely visual canvas or SVG inside the block with `aria-hidden="true"` to
  avoid a second announcement. Keep the block itself accessible.

The [signal monitor](../crates/rxui/tests/browser/dom.rs) uses the same
accessibility declaration for a desktop `ui.canvas` and an HTML block.

```rust,ignore
surface
    .accessibility_label("Waveform")
    .accessibility_items(|view, items| {
        let [w, h] = items.size();
        items.add(1, Role::Button, [0., 0., w, h])
            .label("Invert waveform")
            .selected(view.inverted.get())
            .pressable();
    })
    .on_accessibility_press(|view, key, _| {
        if key == 1 {
            view.inverted.update(|v| *v = !*v);
        }
    });
```

Use stable keys and local coordinates in logical pixels. WebDom maintains
the accessible children as the drawing resizes or its values change. It
keeps keyboard focus on a retained button when its state changes. Handle
pointer input on the visual or its block. Pressable items receive keyboard
and assistive activation through `on_accessibility_press`.

This covers named graphics, labels and simple actions. Other pressable roles
can fall back to buttons. A drawing cannot tell RXUI how a custom editor
handles text selection or how a complex widget should navigate. Use semantic
HTML for those interactions or provide the widget's own accessibility support.

### Edit a text file

[Scratchpad](../crates/rxui/examples/scratchpad.rs) uses the same `ui.text_area` and document state on
desktop and in the browser. The browser supplies selection, undo, redo and composition.
WebDom provides the file picker and download, so the example needs no custom JavaScript.

Call these from a user gesture such as a button click.

```rust,ignore
cx.pick_text_file("text/*,.rs,.toml", |view, result, _| match result {
    Ok(Some(file)) => view.receive(file.name, file.text),
    Ok(None) => {}
    Err(error) => view.error.set(Some(error.to_string())),
});
// In the Save copy handler
dom::download_text(&name, &text);
```

An empty filter accepts all files. The picker reads the entire file as strict UTF-8.
It strips a leading byte order mark and preserves line endings. Cancellation returns
`Ok(None)`. The callback runs only while the view exists. A download starts a copy.
The browser does not report whether the user saved it.

For a parser that accepts `std::io::Read`, use `cx.pick_text_source` with
the same callback shape. Pass `dom::text_reader(&file.text)` to the parser.
The decoded file stays in JavaScript. Each read encodes into the supplied
byte slice, so Rust can avoid a second document-sized string.

Open a local UTF-8 text file or type in the empty document. **Save copy** downloads the current
text in the browser and asks for a destination on desktop. Line endings become LF. **Edited** means
the text differs from the original. The editor asks before replacing edits with an opened file.
Closing the page loses unsaved edits.

### Incremental edits

In WebDom, `ui.text_input(&value)` and `ui.text_area(&value)` send a range and its replacement to
Rust for a directly bound `Value<String>`. RXUI updates the string in place and leaves the
browser's selection and history alone. Marked text stays in the field until composition ends.
RXUI sends one edit if the browser's final text differs from the model. A model change made
during composition takes effect when composition ends. When a programmatic change refreshes
a focused field, RXUI maps both ends of the selection through the changed span.
An `on_propose` listener receives the complete proposed string so it can reject or transform it.

In a text area with `on_submit`, Command+Enter or Ctrl+Enter submits. Use `submit_with_enter`
to submit on plain Enter and insert a line break on Shift+Enter. Holding Enter triggers a
submission only once. Read-only fields still support focus, selection and copying. Disabling
a text field directly keeps it in the accessibility tree with its disabled state and skips it
when tabbing. Use `controls::field` to give a text field a visible accessible name and to expose
validation errors as its description.

A small transfer does not guarantee constant work. The browser still owns a complete text
control. RXUI can compare the previous and current text for uncertain edits such as history.
Editing a Rust string can move its suffix. Scratchpad also recomputes word and line counts.

For a rope or a custom history engine, keep a `dom::TextArea` handle in the view. Supply a
snapshot reader and an edit callback when building the element.

```rust,ignore
self.area.show(
    ui,
    |view| view.document.to_string(),
    |view, edit, _| view.document.replace_utf16(edit.range, &edit.text),
).accessibility_label("Document").fill();
```

Here `replace_utf16` is an application method. The range counts UTF-16 code units in the
previous LF-normalized document. Return `true` after applying the exact replacement.
Return `false` to restore the field from the reader. The reader otherwise runs only when the
element mounts. Mirror application changes with `area.replace(range, inserted)` and use
`area.reset(&snapshot)` after a file load or if replacement returns false. Neither method
emits another input event. Use `area.element()` to connect selection and keyboard handlers.

### Window large documents

For a document with many lines, combine `dom::TextArea` with `TextWindow`.
The latter is available with the `dom` feature on native targets too, so you can
test the projection without a browser. It stores row counts and continuation
positions. Your document retains the text, selection and undo history.

```rust,ignore
let mut window = TextWindow::new(512);
window.reset(document.lines().map(|line| line.chars().count()));
window.scroll(first_visible_row, visible_rows);
if window.fit() {
    let rows = window.mounted();
    let (line, column) = window.start(rows.start);
    // Read this slice from the document. Preserve a trailing empty line.
    area.reset(&document.display_rows(line, column, rows.len()));
    area.highlight(colors);
}
let map = window.projection(|line, column| document.utf16_offset(line, column));
let (local, clipped) = map.selection([anchor, head]);
area.show_window(&window, caret_row, local, reveal);
```

After a scroll or edit, call `window.project_into(&mut map, offset)` to refresh
an existing projection. This reuses the storage for display-only line breaks.
Supply the same document offset function as for `projection`.

Here `document.lines()` includes the final empty line and excludes LF from
each length. `display_rows` is an application method. It inserts a display-only
LF between adjacent rows, including continuations of a single long line.
Use `window.start(row)` and `window.row(line, column)` to map between the two.
The width uses the same units as your line lengths. Only the browser selection,
edit and color ranges count UTF-16 units.

Mount the text area alone in a sized row with a fixed line height, zero border
and zero padding. Call `area.watch_window` once after mount. Its callback receives
the first visible row and height in rows. Forward them to `window.scroll` and
refresh the field when `fit` returns true. Use `window.reveal` for keyboard jumps.
After an edit, pass the affected range of complete logical lines and their new
lengths to `window.replace_lines`, then call `fit` again. Rebuild the display
slice when either returns true. A color is a pair such as `(0..2, [198, 120, 221])`.

To reuse storage across updates, keep a `dom::Highlights::default()` in the
view. Call `clear()` before each pass and `push(range, rgb)` for each span
in order. Finish with `area.set_highlights(&spans)`.
Supply sorted, disjoint ranges. Text is never interpreted as HTML.

Cache the `TextProjection` until the mounted rows or document change.
The application's `utf16_offset` returns an absolute UTF-16 offset, including the
full document length for the line past the end. Use `map.local(offset)` for
document positions and `map.document(offset)` for browser positions. Both sides of
a display-only LF map to the same source position. Keep the original selection
when `clipped` is true. Use `map.replacement([anchor, head], edit.range)` to
recover the full range of a clipped edit such as typing after Select All.
Copy from the document so offscreen text is included and display breaks are omitted.
Browser Find and assistive tools can read only mounted rows. For whole-file
reading, expose a selectable text view of the original document on demand.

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

The [native test](../crates/rxui/tests/browser/pictures.rs) records inputs, text,
control state and bounds in `native.json`. The [browser replay](../crates/rxui/tests/browser/parity.mjs)
applies the same inputs in Chromium. It checks 15 states across five views,
including validation, focus, dialogs, editing, custom drawing and both themes.
Each state writes `-cpu.png`, `-html.png`, an amplified `-diff.png` and
`-html.json`. The browser CI job keeps the files on failure.

The replay compares state exactly. For a dialog that initially takes focus
itself, browser focus on a control inside the dialog also counts. To allow
for different system fonts, control bounds can differ by 10 logical pixels.
On a 0–255 scale, the mean absolute RGB difference may reach 6 over the
page, 65 in a 40 × 40 tile and 4 over a custom drawing. Chromium's accessibility
tree and keyboard actions are checked separately.

### Ship a single HTML file

`node crates/rxui/tests/browser/dom.mjs --optimize` also writes `target/Scratchpad.html`.
Open it directly from disk. To do the same for an app that starts automatically,
bundle the wasm-bindgen web module and its imports into one JavaScript file.
Use the [Node helper](../crates/rxui/web/standalone.mjs) at build time.

```js
import { readFileSync, writeFileSync } from "node:fs";
import { inlineModule } from "./crates/rxui/web/standalone.mjs";

const entry = inlineModule(readFileSync("app.min.js"), readFileSync("app_bg.wasm"));
writeFileSync("App.html", `<!doctype html><meta charset="utf-8">
<main id="app" style="height:100dvh"></main>
<script type="module">${entry}</script>`);
```

The helper embeds both files with gzip and base64. It needs inline scripts,
blob module imports and `DecompressionStream("gzip")`. Pass `{ gzip: false }` as
the third argument to omit compression. Include any other assets separately.
For hosted pages the three files can be cached independently and avoid base64 overhead.

### Download size

KiB for all assets requested by each page, including HTML, CSS, JavaScript and Wasm.
The script compresses each file separately. HTTP headers and caching are excluded.
These examples use system fonts. The signal monitor generates its samples on demand.
The Wasm build registers timers, computed values, change handlers and writers on first use.
This lets the linker leave out unused code. A page that uses no icon setters can omit the icon paths.

| Page | Standard Brotli | Optimized raw | Optimized gzip | Optimized Brotli |
| --- | ---: | ---: | ---: | ---: |
| Counter | 43.0 | 104.8 | 45.2 | 39.0 |
| Sign-up form | 61.4 | 161.7 | 66.8 | 57.3 |
| Scratchpad editor | 62.1 | 156.0 | 66.7 | 57.5 |
| Task list | 73.0 | 185.4 | 80.5 | 68.9 |
| Signal monitor with 100,000 rows and the editing fixture | 111.0 | 304.9 | 127.7 | 105.9 |

Measured with Rust 1.100.1, wasm-bindgen 0.2.130, Binaryen 133, Bun 1.5.0 and Node 26.15.1.
Use the same commands without and with `--optimize` to compare builds.
The separate offline Scratchpad file was 89.5 KiB on disk.

### Compile an RXUI view to JavaScript

The experimental [Flux target](../experiments/flux-js/README.md#compile-a-view)
compiles the same Rust views used by WebDom for Counter, Board, Sign-up,
Guest List, Tasks and Scratchpad. The generated HTML file runs offline
with WebAssembly disabled. During the build, Chromium samples the default
styles from a separate WebDom page. Install the [browser tools](#try-the-examples)
and Bun first. The compiler also needs read access to the pinned Flux repository.

From the RXUI root, pass the source file, view type, zero-argument constructor
and output path.

```sh
cargo run -p rxui-cli -- web --flux crates/rxui/examples/tasks.rs Tasks new tasks.html
```

Flux supports a subset of the RXUI API. Tasks uses a filtered virtual list.
Scratchpad opens local text files. The [drawing example](../experiments/flux-js/drawing.rs)
paints shapes into a 2D canvas while the buttons and fields stay in the DOM.

For a custom element, pass [a component module](../experiments/flux-js/README.md#attach-a-browser-component)
with `--host`. It can own a browser control or call a separately compiled Rust
engine. With `--wasm`, the page embeds that engine and requires WebAssembly.
Use WebDom for the complete Rust browser lifecycle and WebCanvas for custom GPU content.

### Compare hosts

Both hosts run Rust compiled to Wasm. With Binaryen and Bun installed, run
`node crates/rxui/tests/browser/dom.mjs --canvas-sizes` to build the same
counter and sign-up views for both hosts. The command checks that Chromium
exposes a button on each canvas page. It prints total bytes per page and
the Brotli-compressed Wasm portion in `wasmBrotli`.

| Optimized page, KiB with Brotli | WebDom | WebCanvas CPU | WebCanvas with WebGPU |
| --- | ---: | ---: | ---: |
| Counter | 39.0 | 883.5 | 933.9 |
| Sign-up form | 57.3 | 891.0 | 941.9 |

The WebCanvas builds include RXUI layout, text and drawing plus a 327 KiB
uncompressed Source Sans font. The WebGPU build retains the CPU fallback.
The sizes cover a first visit with an empty cache. The renderer is shared
across controls, so the ratios for these two small views do not predict the
size of a larger application.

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
- Chromium tests check the accessibility tree, keyboard input and composition through the
  DevTools Protocol. Other browsers, OS input methods and screen readers still need testing.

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
rxui = { version = "=0.3.0-rc.1", default-features = false, features = ["web"] }
```

- **A font is necessary.** A browser gives no access to the fonts of the system.
- **The page sets the size of the canvas** with CSS, without a border and padding.
- `mount(..).await` does the same as `spawn` and returns a `WebApp`. Dropping it removes the view.

The examples [`web_dashboard`](../crates/rxui/examples/web_dashboard.rs) and
[`web_hud`](../crates/rxui/examples/web_hud.rs) have their HTML file beside them. This builds both and serves them:

```sh
rustup target add wasm32-unknown-unknown
node crates/rxui/tests/browser/serve.mjs
```

The script uses a `wasm-bindgen` executable matching `Cargo.lock`.
If necessary, it installs `wasm-bindgen-cli` under `target/web-tools`.

### The CPU or the GPU

The CPU draws by default. The feature `wgpu` adds WebGPU, and `webgl` adds WebGL2 for browsers without it. WebGL2
makes the download much larger. `.rendering(Rendering::Gpu)` then tries WebGPU, WebGL2 and the CPU in this order.

After 0.3.0-rc.1, inspect `app.backend()` for the actual `WebBackend::Cpu`, `WebBackend::WebGpu`
or `WebBackend::WebGl2` on that canvas. To handle fallback yourself, call
`.require_backend(WebBackend::WebGpu)` before `.mount(...).await`. If the backend is unavailable,
mounting fails before the view is created. A browser can reserve the canvas context even on failure,
so use a fresh canvas when retrying with another API. `.above_page()` needs the CPU.

A JavaScript caller can use `app.request_frame()` to process pending changes. Requests coalesce.
Value and theme changes already wake the page. Themes apply to every canvas on that page.

Use the same [canvas drawing API](drawing.md) on all three backends. The [Chromium tests](../crates/rxui/tests/browser/check.mjs)
check clipped meshes, pointer targets, gradient stops and dense strokes on each backend.
Run `node crates/rxui/tests/browser/check.mjs "native painter"` after the [browser setup](../CONTRIBUTING.md#validate-a-change)
to isolate those checks.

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
| Ctrl+wheel, including trackpad pinch | Sends [`on_pinch`](interaction.md#pinch-to-zoom) with `PinchPhase::Changed`. Page zoom stays available unless a listener calls `cx.prevent_default()` |
| Screen readers | RXUI keeps invisible elements in the page for them. `accessibility(false)` turns this off |
| Video | Put a `<video>` below the canvas, and call `above_page()` |

### Limits

- The check of the repository runs in headless Chromium. Firefox and Safari were not tested.
- Nobody has tried a phone, an input method or a screen reader. Scrolling with a finger works, but stops at once.
- Files cannot be dropped into the canvas.
- A dock opens no windows, and a panel cannot move to another canvas.
