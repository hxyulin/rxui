# Browser canvas host

The `web` feature adds `rxui::web`, a host that mounts one view on an existing
`<canvas>` and draws it with WebGPU, or with [WebGL2](#browsers-without-webgpu) where
you ask for that. The host accepts pointer and keyboard input
and draws frames on demand. The feature compiles on every target, but `WebCanvas`, `WebApp` and
`WebError` exist only on `wasm32`.

## Mounting a view

```toml
[dependencies]
rxui = { version = "0.2", features = ["web"] }
```

```rust,ignore
use rxui::{prelude::*, web::WebCanvas};

struct Hello;
impl View for Hello {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        label("Hello from a canvas")
    }
}

fn main() {
    rxui::web::log_panics();
    WebCanvas::new("app")
        .font(include_bytes!("SourceSans3-Regular.otf").as_slice())
        .spawn(|cx| cx.new(|_| Hello));
}
```

`WebCanvas::new` takes the `id` of a canvas already in the document. `spawn` mounts
in the background and keeps the view for the lifetime of the page. `mount` is the
asynchronous form. It returns a `WebApp` handle. Dropping the handle removes
the listeners, restores the canvas attributes the host changed and stops drawing.
A failed mount does the same before it returns. `WebApp::update` changes state from outside a view
listener, for example when a `fetch` completes. `WebApp::set_theme` replaces the
theme and `WebApp::request_redraw` schedules one frame.

Register at least one font. WebAssembly cannot read system fonts, so text without
a registered font draws nothing.

The page owns the canvas box. Size it with CSS. The host reads its CSS size and
`devicePixelRatio` each frame and sets the drawing buffer to match. The host sets
`tabindex="0"` when the canvas has none and `touch-action: none`, and writes the
`cursor` style. Unmounting removes that `tabindex` and puts back the earlier
inline `touch-action` and `cursor`, unless the page changed them in the
meantime. Add `outline: none` to the canvas rule, because RXUI draws its own
focus ring.

## Running the example

[`web_canvas.rs`](../crates/rxui/examples/web_canvas.rs) shows buttons, a check
box, a slider driving an animated meter, a text field and a scrolling list.

Run these commands from the RXUI workspace root. The `wasm-bindgen` CLI
must match the crate in `Cargo.lock`. This installs the matching version
under `target/` so you can keep another version on your PATH.

```sh
rustup target add wasm32-unknown-unknown
cargo tree -p rxui --features web --target wasm32-unknown-unknown -i wasm-bindgen --locked
cargo install wasm-bindgen-cli --version 0.2.130 --locked --root target/web-tools
cargo build -p rxui --example web_canvas --features web --locked \
    --target wasm32-unknown-unknown --release
target/web-tools/bin/wasm-bindgen --target web --out-dir target/web_canvas \
    target/wasm32-unknown-unknown/release/examples/web_canvas.wasm
cp crates/rxui/examples/web_canvas.html target/web_canvas/index.html
python3 -m http.server --directory target/web_canvas --bind 127.0.0.1 8000
```

Open `http://127.0.0.1:8000/` in a browser with WebGPU enabled. Build with
`--features webgl` instead of `--features web` for browsers without it.
For deployment outside localhost, serve the page over HTTPS.

The example is 5.2 MB, or 1.7 MB with gzip. For a smaller download, set `lto = "fat"`,
`codegen-units = 1` and `opt-level = "s"` in the release profile and run `wasm-opt -Os`
on the output of `wasm-bindgen`. That gives 3.1 MB, or 1.3 MB with gzip. Avoid
`strip = true`, because `wasm-bindgen` then cannot see the enabled Wasm features. See
[build time and binary size](performance/build.md#browser).

## Browsers without WebGPU

```toml
[dependencies]
rxui = { version = "0.2", features = ["webgl"] }
```

The `webgl` feature includes `web` and adds WebGL2. At mount the host asks the browser for
a WebGPU adapter. It uses WebGL2 only if there is none, which also covers browsers that
have `navigator.gpu` but no adapter. If neither works, `mount` returns
`WebError::WebGpuUnavailable` and leaves the canvas without a context.

The download grows, because wgpu then brings its own validation and shader translation.
In MB for `web_canvas` in the default release profile, after `wasm-bindgen`:

| Features | Size | gzip |
| --- | --- | --- |
| `web` | 5.30 | 1.72 |
| `webgl` | 9.32 | 2.88 |

A page with text, boxes, shadows, scrolling under rounded clips, images, paths, gradients,
a `Trace`, markers, a group with opacity and a framebuffer with MSAA looks the same both
ways. In Chromium 159 two pixels of 640 × 900 differed, by 1 of 255.

These limits remain with WebGL2:

- Your own shaders cannot use storage buffers, compute or `textureGather`.
- Your own vertex buffers cannot have a stride of zero, and a buffer with indices cannot
  hold vertices too.
- `PointBuffer::as_wgpu` returns `None`, because points are in a texture.
- A text of more than 42 glyphs uploads 48 bytes for each glyph when it is drawn, instead
  of 48 bytes for the whole text.

## What works

| Area | Behavior |
| --- | --- |
| Rendering | WebGPU, or WebGL2 with the `webgl` feature, through `rxui-draw`'s managed surface. Colors are sRGB in both. The clear color is the theme background. |
| Size and scale | The CSS size and `devicePixelRatio` are read each frame. A `ResizeObserver` and the window `resize` event request that frame. The buffer is clamped to the device's texture limit. |
| Redraw on demand | One `requestAnimationFrame` per change. An idle page requests none. Animations request frames until they settle. |
| Collapsed canvas | A drawing buffer with a zero side draws nothing and routes no pointer, wheel or key input. That includes a nonzero CSS size that rounds to zero device pixels. Blur and pointer cancellation still apply, and a pointer release cancels the gesture without activating anything. The caret blink stops and restarts with the caret shown when the canvas has pixels again. |
| Timers | One `setTimeout` covers the earliest `Runtime::next_wakeup` and, while the canvas has pixels, the 500 ms caret blink. |
| Pointer | Pointer Events for mouse, pen and the primary touch: hover, press, release, drag with pointer capture, double and triple click, cancel. A lifted finger ends hover. |
| Wheel | Pixel, line and page deltas. The page scrolls only when the view did not use the wheel step. |
| Pinch | A wheel event with Ctrl, which is how browsers report a trackpad pinch, goes to an `on_pinch` listener under the pointer. Without one it is a wheel event with Ctrl. One event zooms by 28% at most, because a mouse wheel with Ctrl looks the same. |
| Cursor | `Ui::cursor` maps to the CSS `cursor` of the canvas. |
| Keyboard | Key listeners, then `Keymap` shortcuts of application commands, overlay and control defaults, Tab and Shift+Tab focus traversal, Enter and Space activation. Handled keys do not reach the browser. Keys of an input method composition reach none of these. |
| Text | Typing, Backspace and Delete, arrows, Home and End, word and line movement and deletion, Shift selection, Enter and Escape, in text inputs, text areas and custom text clients. |
| Focus | Canvas `focus` and `blur` activate and deactivate the view. |
| Theme | `prefers-color-scheme` picks light or dark once at mount unless `WebCanvas::theme` is set. |

## What is missing

- **CPU renderer.** Without WebGPU, and WebGL2 if you enabled it, `mount` returns
  `WebError::WebGpuUnavailable` and the page must show its own message, as the
  `web_canvas` example does.
- **Accessibility.** No DOM mirror or AccessKit web adapter exists, so screen
  readers see an empty canvas.
- **Input methods.** Composition events are not handled. Keys pressed during a
  composition go to the browser, including the Enter or Escape that ends it. They
  run no key listener, shortcut, overlay dismissal or control default, and the
  host does not cancel their browser default. There is no hidden text field, so
  composed text is not inserted and software keyboards on phones do not open.
- **Native editing commands.** Copy, cut, paste, select all, undo and redo have
  no key bindings on the web, and the host provides no clipboard service. A
  shortcut that an application's keymap binds to its own command does dispatch, as
  on the desktop.
- **Tasks.** The host installs no executor and no `Promise` adapter. Run futures
  with `wasm_bindgen_futures::spawn_local` and bring results back with
  `WebApp::update`.
- **Windows and native services.** `cx.open_window`, `cx.set_theme`, native menus,
  dialogs and window state belong to the `native` host. Overlays such as menus,
  dialogs and tooltips are untested on the web.
- **Theme following.** The theme does not track later `prefers-color-scheme`,
  contrast or accent changes.
- **Device loss.** A lost device or surface is reported to `console.error` and
  drawing stops until the page reloads.
- **Focus leaving the canvas.** Tab wraps inside the view and never moves to the
  next page element.
- **Key state on blur.** Keys held while the canvas loses focus get no release.
- **Pointer precision.** Positions come from integer `offsetX` and `offsetY`,
  measured from the padding edge. Give the canvas no border or padding.
- **Secondary touches** and gestures on a touch screen, such as pinch, are ignored.

## Tested browsers

The example has been tried in headless Chromium 156 and in the WebKit 27.2 build of
Playwright. WebGL2 has been tried on macOS in headless Chromium 159 and Firefox 157.
Firefox logs hints about upload speed there. Safari, phones, and browsers on Windows and
Linux are untested.
