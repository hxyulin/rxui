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
meantime. The same holds for the attributes for [screen readers](#screen-readers). Add `outline: none` to the canvas rule, because RXUI draws its own
focus ring.

## Tasks

The `web` feature includes `tasks`, and the host runs [tasks](async.md) that views
start. A page has one thread, so everything runs on it between browser events. A
result wakes the page and draws a frame if it changed something.

- `cx.spawn` takes a `Send` future, as on the desktop. Shared application code can use it
  unchanged.
- `cx.spawn_local` takes any future. Use it for one that holds a JavaScript value, such as
  a `fetch` through `wasm_bindgen_futures::JsFuture`, because those are not `Send`. The
  desktop `Application` runs these futures too, on its UI thread.
- `cx.spawn_blocking` runs the job in a later turn of the event loop. The page cannot draw
  or take input until the job ends, so split long work or make it a future. A job that
  waits for another thread never ends, and `std::fs` and `std::net` return errors.

[`rxui::sleep`](async.md) works on both platforms, and its future is `Send`. Browsers add
up to 4 ms to repeated short timers, and run the timers of a hidden page about once a second.

Results are delivered for at most 4 ms at a time, so a burst of them does not hold back
input or frames.

## Input methods and software keyboards

Browsers offer these only to an element that edits text. The host therefore adds a hidden
`<input>` after the canvas, inside a `<span>` without a box, and gives it the page's focus while text in the view has the
view's focus. Otherwise the canvas has the focus. Consequences for the page:

- `document.activeElement` can be that `<input>`, and `:focus` then does not match the
  canvas. Key events come from the element with focus and bubble from there.
- The host moves focus between the two only while one of them has it, so it never takes focus
  from the rest of the page. Unmounting removes the `<span>`.
- A press on the canvas cancels the browser's `mousedown` default, which would move the
  focus back.

A composition shows its preedit in the view, with the candidate window at the caret, and
follows the [rules of the desktop](text-input.md#ime-lifecycle). Its keys, including the
Enter or Escape that ends it, reach no key listener or shortcut. One rule differs: when the
page or window loses focus, the browser commits the text so far instead of dropping it.

A tap on a text input opens the software keyboard, and a second tap opens it again after the
user closed it. Edits of software keyboards arrive as edits, not as keys, so key listeners
may not see them. Selectable labels and read-only inputs open no keyboard. For a password
input the element has `type="password"`, and the browser may remark on that in its console.
A password manager can fill that control while it has the focus, and no other one.

## Clipboard

Copy, cut, paste, undo, redo and select all work in text inputs, text areas and selectable
labels, with Command on Apple systems and Control elsewhere. Their
[`standard_commands`](text-input.md) handlers run first, as on the desktop, so a custom text
client provides its own copy and receives pasted text through `on_text_insert`. The host
reads the platform from `navigator.platform` at run time, and `Shortcut::primary` and
`Modifiers::primary` follow it.

Shortcuts and the browser's Edit menu send `copy`, `cut` and `paste` events, which carry the
text. These need no permission.

| Call | When it can fail |
| --- | --- |
| `cx.write_clipboard_text` in a `Copy` or `Cut` handler started by the shortcut | Never |
| `cx.read_clipboard_text` in a `Paste` handler started by the shortcut | The clipboard has no text. The default paste then changes nothing. |
| `cx.write_clipboard_text` elsewhere, and Copy or Cut in one of the view's own menus | Without a click or key press just before it, or outside HTTPS and localhost |
| `cx.read_clipboard_text` elsewhere | Always, because a browser makes the page wait |
| `cx.request_clipboard_text().await`, and Paste in one of the view's own menus | As for writing, without text, and when the user refuses. Browsers may ask first. |

A browser reports a refused write only later. `cx.write_clipboard_text` returns `Ok` then,
and the host writes the refusal to `console.error`. Run the future of
`cx.request_clipboard_text` with `cx.spawn_local`, because it is not `Send`.

A keymap that binds the platform's paste shortcut to `Paste` itself runs the handler before
the browser sends the event, so the text is not there yet. Leave copy, cut and paste out of
the keymap. The browser keeps the close and quit shortcuts.

## Theme

The view starts in `ThemeMode::System`: it follows `prefers-color-scheme`,
`prefers-contrast` and `forced-colors`, also when they change later.
`prefers-reduced-motion` sets the runtime's reduce-motion preference.
`WebCanvas::theme` fixes a theme instead.

Views change it as on the desktop, with `cx.set_theme`, `cx.set_theme_mode` and
`cx.set_theme_set`, and read it with `cx.theme`, `cx.theme_mode` and
`cx.system_preferences`. A theme from `cx.set_theme` stays until `cx.set_theme_mode`. These
methods and the clipboard ones return `ApplicationError`, as on the desktop.

## One application for the desktop and the browser

A view that uses tasks, `rxui::sleep`, the clipboard and the theme needs no `cfg`. The
[`portable`](../crates/rxui/examples/portable/view.rs) example is one, and
[its `main.rs`](../crates/rxui/examples/portable/main.rs) starts a host for each platform.
CI compiles it for both.

`ApplicationError` is the error of the context methods in both hosts and needs no `native`
feature. `WebError` covers what only a canvas has: mounting, drawing and calls through
`WebApp`. A failed context method becomes `WebError::Application` there.

For a paste button, use `cx.request_clipboard_text`, which works in both hosts.
`cx.read_clipboard_text` works in a `Paste` handler in both, but at other times only on the
desktop. See [clipboard](#clipboard).

## Running the example

[`web_canvas.rs`](../crates/rxui/examples/web_canvas.rs) shows buttons, check
boxes, a task, a theme change, a slider driving an animated meter, a text field and a
scrolling list.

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
`--features webgl` instead of `--features web` for browsers without it. For the `portable`
example, build and convert `portable` instead and add `--out-name web_canvas` to
`wasm-bindgen`, because the page loads that name.
For deployment outside localhost, serve the page over HTTPS.

The example is 6.0 MB, or 1.9 MB with gzip. For a smaller download, set `lto = "fat"`,
`codegen-units = 1` and `opt-level = "s"` in the release profile and run `wasm-opt -Os`
on the output of `wasm-bindgen`. That gave 3.1 MB, or 1.3 MB with gzip, when the example
was 5.2 MB. Avoid `strip = true`, because `wasm-bindgen` then cannot see the enabled Wasm
features. See
[build time and binary size](performance/build.md#browser).

## Browsers without WebGPU

```toml
[dependencies]
rxui = { version = "0.2", features = ["webgl"] }
```

The `webgl` feature includes `web` and adds WebGL2. At mount the host asks the browser for
a WebGPU device. It uses WebGL2 only if there is none, which also covers browsers that
have `navigator.gpu` but no adapter. The canvas is opaque with both. If neither works,
`mount` returns `WebError::WebGpuUnavailable` and leaves the canvas without a context.

The download grows, because wgpu then brings its own validation and shader translation.
In MB for `web_canvas` in the default release profile, after `wasm-bindgen`:

| Features | Size | gzip |
| --- | --- | --- |
| `web` | 6.00 | 1.94 |
| `webgl` | 10.06 | 3.09 |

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
| Device loss | The host requests a new device, builds its surface and painter again and draws. The view keeps its state and takes input meanwhile. If the browser has no device, or the new one is lost before it has drawn for 5 s, the host tries again after 0.5 s, then waits twice as long each time, up to 30 s. The first of these failures goes to `console.error`. Custom painters start with a new state, as `UiPainter` owns it. The canvas stays with WebGPU or WebGL2 as chosen at mount. With WebGL2 the host also waits until the browser restores the context; it then deletes the old objects, for which browsers log warnings once. |
| Redraw on demand | One `requestAnimationFrame` per change. An idle page requests none. Animations request frames until they settle. |
| Collapsed canvas | A drawing buffer with a zero side draws nothing and routes no pointer, wheel or key input. That includes a nonzero CSS size that rounds to zero device pixels. Blur and pointer cancellation still apply, and a pointer release cancels the gesture without activating anything. The caret blink stops and restarts with the caret shown when the canvas has pixels again. |
| Timers | One `setTimeout` covers the earliest `Runtime::next_wakeup` and, while the canvas has pixels, the 500 ms caret blink. |
| Pointer | Pointer Events for mouse, pen and the primary touch: hover, press, release, drag with pointer capture, double and triple click, cancel. A lifted finger ends hover. |
| Wheel | Pixel, line and page deltas. The page scrolls only when the view did not use the wheel step. |
| Pinch | A wheel event with Ctrl, which is how browsers report a trackpad pinch, goes to an `on_pinch` listener under the pointer. Without one it is a wheel event with Ctrl. One event zooms by 28% at most, because a mouse wheel with Ctrl looks the same. |
| Cursor | `Ui::cursor` maps to the CSS `cursor` of the canvas. |
| Keyboard | Key listeners, then `Keymap` shortcuts of application commands, overlay and control defaults, Tab and Shift+Tab focus traversal (see [Tab](#tab-and-the-page)), Enter and Space activation. Keys that did something in the view do not reach the browser, nor do their repeats while the key is held. Text that cannot change keeps only the keys that move in it or select. While text has the focus on Windows and Linux, the browser gets Alt with Left, Right or Home. A key listener that only runs does not count; it calls `prevent_default` to keep a key, such as an arrow or Space that would scroll the page. Keys of an input method composition reach none of these. |
| Text | Typing, Backspace and Delete, arrows, Home and End, word and line movement and deletion, Shift selection, Enter and Escape, in text inputs, text areas and custom text clients. |
| Input methods | Composition with preedit, and software keyboards. See [input methods](#input-methods-and-software-keyboards). |
| Clipboard and history | Copy, cut, paste, select all, undo and redo. See [clipboard](#clipboard). |
| Focus | Canvas `focus` and `blur` activate and deactivate the view. |
| Theme | The view follows the browser's preferences until the application chooses a theme. See [theme](#theme). |

## Screen readers

The host keeps an invisible copy of the view's [semantics](semantics.md) in the page, over the
canvas: one element for each part of the view, with its role, name, value and states in ARIA
attributes. Screen readers and other assistive technology read those elements. **No real screen
reader has been tested with it.** The accessibility tree of Chromium, and the elements in Firefox
and WebKit, are what was checked.

It is on by default, because a browser does not tell whether a screen reader runs. Use
`WebCanvas::accessibility(false)` to leave it out, for example when the page describes the canvas
itself.

- The canvas becomes a `group` that contains the view. Give it an `aria-label`, which names the
  group. The host replaces the attributes `role`, `aria-owns` and `aria-activedescendant` of the
  canvas, and unmounting puts them back.
- The page's focus stays on the canvas or the [text field](#input-methods-and-software-keyboards),
  and `aria-activedescendant` names the element of the control with the view's focus. While text
  has the focus, the text field also has the name, role and states of that text.
- The elements take no pointer input and are no Tab stops. They have `translate="no"`, because a
  translated page would not match the canvas.
- A click from assistive technology activates the control, as on the desktop. Focusing an element
  focuses the control. A slider is an `<input type="range">`, so its value can be changed. Other
  ranges, such as a splitter, take the arrow keys that a browser may send for that.
- A password appears as one bullet for each character, never as text.

An update comes at most ten times a second, with a last one after a movement ends. Changes of the
focus do not wait, and changes of the focused text wait only if it has more than 5,000 bytes. A frame that changes no semantics changes no element.

A screen reader user will notice these limits:

- Moving the caret in a text reads no character, word or line, and a selection is not announced.
  The caret is in the view, and the browser knows only the whole text.
- In a password field, a screen reader may say that it is empty. The browser's own password field
  has the focus, so that typed characters are not spoken, and that field stays empty.
- Commands to set a text, a selection or a scroll position do not reach the view, because browsers
  send no event for them. Reading beyond the visible part of a list does not scroll the view, but
  focusing a control there does.
- A virtual list or table contains only its mounted rows. Their position and the total are known.
- The browser's find-in-page also matches the invisible text, and shows no highlight there.
- Support for `aria-activedescendant` varies between screen readers and browsers.

## Tab and the page

The canvas is one part of the page's Tab order. Tab enters the view at its first control and
Shift+Tab at its last. After the last control, or before the first, the browser moves the focus
to the next element of the page. Inside a `FocusScope::Cycle`, such as an open dialog or menu,
Tab still wraps. If the browser gives the canvas the focus from its own interface, such as the
address bar, or from the page around a frame, the next Tab goes to the first control.

## What is missing

- **CPU renderer.** Without WebGPU, and WebGL2 if you enabled it, `mount` returns
  `WebError::WebGpuUnavailable` and the page must show its own message, as the
  `web_canvas` example does.
- **Reading text by character.** Screen readers get the value of a text, but not the caret or
  the selection. See [screen readers](#screen-readers).
- **Windows and native services.** `cx.open_window`, `cx.set_window_theme`, native menus,
  dialogs and window state belong to the `native` host. Overlays such as menus,
  dialogs and tooltips are untested on the web.
- **Accent color.** Browsers do not report the system accent, so the theme keeps its own.
- **Key state on blur.** Keys held while the canvas loses focus get no release.
- **Pointer precision.** Positions come from integer `offsetX` and `offsetY`,
  measured from the padding edge. Give the canvas no border or padding.
- **Secondary touches** and gestures on a touch screen, such as pinch, are ignored.

## Frame time

Measured once on 24 December 2026 with the release build of the example in headless Chromium
156, on an M5 Max that was also running other builds, at 1280 × 820 and a pixel ratio of 2.
The numbers are the time inside the animation frame callback, so they leave out the browser's
own work and the GPU.

| Case | Frames | Median | 95th percentile | Longest |
| --- | ---: | ---: | ---: | ---: |
| Meter animation after a slider change | 508 | 0.41 ms | 0.59 ms | 0.91 ms |
| Scrolling the list | 823 | 0.27 ms | 0.32 ms | 0.85 ms |

Headless Chromium runs at 60 Hz, and no animation frame came late. An idle page drew none in
1.5 s.

Elements for [screen readers](#screen-readers) cost time only in the frames that update them, at
most ten a second. Measured once on 25 December 2026 in headless Chromium 161 on an M5 Max, at
1000 × 700 and a pixel ratio of 1, for 240 steps that each changed the view. The 95th percentile
shows the frames with an update. Main thread is the average for one step, with the browser's own
style and layout work.

| Case | Accessibility | Median | 95th percentile | Longest | Main thread |
| --- | --- | ---: | ---: | ---: | ---: |
| One changed label of 400 | off | 0.8 ms | 1.0 ms | 1.4 ms | 1.01 ms |
| | on | 0.8 ms | 1.9 ms | 2.1 ms | 1.21 ms |
| Scrolling 40 rows | off | 0.3 ms | 0.5 ms | 0.8 ms | 0.34 ms |
| | on | 0.3 ms | 1.5 ms | 1.9 ms | 0.47 ms |
| Scrolling 400 rows, all mounted | off | 0.4 ms | 0.5 ms | 1.2 ms | 0.66 ms |
| | on | 0.4 ms | 5.6 ms | 6.0 ms | 1.53 ms |

Typing one character in each step, into a text area with a text of this many bytes, 180 steps:

| Bytes | Accessibility | Median | 95th percentile | Longest | Main thread |
| --- | --- | ---: | ---: | ---: | ---: |
| 1,000 | off | 0.3 ms | 0.4 ms | 0.5 ms | 0.78 ms |
| | on | 0.4 ms | 0.7 ms | 1.0 ms | 0.91 ms |
| 20,000 | off | 0.2 ms | 0.3 ms | 0.5 ms | 0.69 ms |
| | on | 0.3 ms | 1.4 ms | 1.6 ms | 1.00 ms |
| 100,000 | off | 0.4 ms | 0.5 ms | 0.6 ms | 1.24 ms |
| | on | 0.3 ms | 4.5 ms | 4.7 ms | 1.59 ms |

The first frame with 400 labels took 31 ms instead of 22 ms. Use a virtual list for long lists.

## Checking the host in a browser

```sh
npm test --prefix crates/rxui/tests/browser
```

This builds a [page](../crates/rxui/tests/browser/page.rs) with the `webgl` feature, drives it
in headless Chromium with a [script](../crates/rxui/tests/browser/check.mjs) and compares the
state of the view. It covers tasks, the clipboard, composition, focus, keys that belong to the
page, the theme, what Chromium tells screen readers, and lost devices with WebGPU and WebGL2. An unexpected error in the console
fails it too. CI runs the same command on Linux.

It needs Node.js 20 or later and the `wasm32-unknown-unknown` target. The first run downloads
the pinned `playwright-core` with its Chromium, and installs the matching `wasm-bindgen` under
`target/web-tools`. Chromium draws with SwiftShader, so no GPU is needed, and real graphics
drivers stay untested.

## Tested browsers

The example has been tried in headless Chromium 156 and in the WebKit 27.2 build of
Playwright. WebGL2 has been tried on macOS in headless Chromium 159 and Firefox 157.
Firefox logs hints about upload speed there. The elements for screen readers were tried in
Chromium 161, Firefox 157 and WebKit 27.2, without a screen reader. Composition was tested in Chromium with
synthetic events only, and touch with emulated taps. Real input methods, Safari, phones, and
browsers on Windows and Linux are untested.
