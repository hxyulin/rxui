# RXUI 0.3 in a browser

Status: built in `crates/rxui-core`. `src/host/web` shows a view in a canvas, `examples/web_dashboard` and
`examples/web_hud` are pages with it, and `tests/browser` checks and measures it. The measurements
are from before the canvas, the dialogs, senders and reactions were merged.

```rust
WebCanvas::new("app")
    .font(include_bytes!("font.otf"))
    .rendering(Rendering::Auto)
    .spawn(|| Entity::new(Dashboard::new(40)));
```

`mount` does the same and returns a `WebApp`. Dropping that removes the view and its listeners.

## Backend

`Rendering::Auto` means the CPU in a browser too. `Gpu` is a wish: it tries WebGPU, then WebGL2 if
the feature `webgl` is on, then the CPU.

| Way | Result |
| --- | --- |
| CPU backend and `putImageData` | Chosen for `Auto` |
| wgpu with WebGPU | Behind the feature `wgpu`, for pages with large changes in each frame |
| wgpu with WebGL2 | Behind the feature `webgl`. It nearly doubles the download |
| CPU backend and `createImageBitmap` | Rejected. It always takes the whole picture |
| CPU backend and a WebGL texture | Rejected. It costs more than the canvas with a hint, see below |
| Shared memory and workers | Rejected. The page needs special headers, and Rust a nightly standard library |

### Measurements

Headless Chromium 161 on an Apple laptop, scale factor 2, all pages with the same 335 KB font. The
builds use `opt-level = "s"`, `lto = "fat"` and one codegen unit. The size is WebAssembly and
JavaScript after Brotli. The start is the median of nine loads without a cache from this computer,
from the request of the page to the end of the first frame. It contains no download time.

| Page | Raw | gzip | Brotli | After `wasm-opt`, Brotli | Start |
| --- | --- | --- | --- | --- | --- |
| 0.3, CPU | 2656 KB | 989 KB | 755 KB | 725 KB | 57 ms |
| 0.3, WebGPU | 2994 KB | 1074 KB | 811 KB | 771 KB | 48 ms |
| 0.3, WebGL2 | 5754 KB | 1941 KB | 1432 KB | 1350 KB | 73 ms |
| 0.2, WebGPU | 4534 KB | 1596 KB | 1181 KB | 1130 KB | 54 ms |
| 0.2, WebGL2 | 7262 KB | 2458 KB | 1783 KB | 1694 KB | 91 ms |

`wasm-opt -Os` also removed the names of functions. Its files were only measured, not run.

Each cell has two numbers for a frame, in milliseconds. The first is the time of the program on the
one thread of the page. The second is the CPU time of all processes of the browser, with its GPU
process. The time of the GPU itself is not in it. There was one change in each frame, 60 per second,
and no page missed a frame.

| Page | One of 400 labels | All 400 labels | List, 1100x520 | List, 1920x1080 |
| --- | --- | --- | --- | --- |
| 0.3, CPU | 0.05, 0.71 | 2.48, 3.42 | 0.86, 1.53 | 3.18, 4.34 |
| 0.3, WebGPU | 0.13, 1.64 | 0.32, 1.93 | 0.16, 1.70 | 0.13, 1.66 |
| 0.3, WebGL2 | 0.23, 1.83 | 0.38, 1.91 | 0.23, 1.58 | 0.23, 1.69 |
| 0.2, WebGPU | 0.77, 2.85 | 1.08, 2.64 | 1.17, 1.43 | 1.18, 1.40 |
| 0.2, WebGL2 | 0.62, 2.23 | 1.00, 2.43 | 1.46, 1.72 | 1.45, 1.72 |

Each frame cell is one run of 180 frames. Differences of a few tenths of a millisecond mean little.

- **For the CPU:** the download is the smallest, and a small change costs less than half. It needs
  no adapter and no device that can get lost.
- **Against the CPU:** the cost grows with the changed pixels. A list that fills 1920x1080 at scale
  factor 2 takes 3 ms of the thread here. A phone or an old computer can take several times that.
  Nobody measured one.
- **Without WebGPU**, the choice is between the CPU and WebGL2. WebGL2 saves 2 to 3 ms in large
  changes, but it adds 677 KB to a download of 755 KB. The CPU is the better default there.

### Builds for the CPU

| Build | Brotli | Start | All 400 labels | List, 1920x1080 |
| --- | --- | --- | --- | --- |
| `opt-level = "s"` | 755 KB | 57 ms | 2.48, 3.42 | 3.18, 4.34 |
| `opt-level = 3` | 827 KB | 52 ms | 2.15, 2.93 | 3.95, 5.28 |
| `opt-level = 3` and `+simd128` | 833 KB | 44 ms | 1.60, 2.20 | 2.90, 4.01 |

SIMD makes level 3 about a quarter faster for 6 KB. An application has to set it, because it is a
flag of the compiler. `opt-level = "s"` with SIMD was not measured.

### Pixels into the canvas

This is plain JavaScript that fills pixels and shows them, in milliseconds of CPU time of all
processes: a small change, then everything.

| Way | 1100x520 at 2 | 1920x1080 at 2 |
| --- | --- | --- |
| `putImageData` | 1.60, 7.70 | 1.54, 23.89 |
| `putImageData` with `willReadFrequently` | 1.22, 1.76 | 1.72, 4.03 |
| `putImageData` with `desynchronized` | 1.50, 7.64 | 1.57, 24.46 |
| `createImageBitmap` | 5.85, 6.06 | 15.85, 15.78 |
| WebGL texture | 1.78, 3.42 | 1.76, 7.30 |

So the canvas asks for `willReadFrequently`. The browser then keeps its pixels in normal memory. The
hint matters more than any other choice here.

### How the GPU starts

- The host asks a WebGPU canvas for its image only if there is something to draw. The browser shows an
  image that nobody drew to as black.
- WebGPU asks for `Limits::default()` with the texture sizes of the adapter.
- WebGL2 asks for `Limits::downlevel_webgl2_defaults()` with the texture sizes of the adapter, on an
  instance with `Backends::GL` that got the canvas. It asks for no features.
- WebGL2 has no storage buffers. If the device allows fewer than two in a shader stage, the spaces
  and colors lie in `Rgba32Float` textures, which the vertex shader reads with `textureLoad`. The
  instances stay a vertex buffer. The two ways differ in one small file of WGSL each.
- The fragment shader reads the points of paths and series from the instances as storage. On WebGL2
  it reads them from a texture with a copy of the instances. So each backend draws every shape of a
  canvas. [Canvas for 0.3](design-0.3-canvas.md) describes the copy.
- A WebGPU canvas has no sRGB format, only a view with one. WebGL2 has the format, but no views.
- Adapter and device come asynchronously, so `mount` is asynchronous.
- A canvas keeps its first kind of context. So the host asks for a WebGPU device before it takes the
  canvas. If WebGL2 takes the canvas and then gives no device, the CPU cannot follow, and `mount`
  fails. This case is not tested.
- A lost device or context starts again. The check does both.

## Host

A browser has no loop that RXUI could own. Each event is a call from outside, and the page goes on
after it. So the host is a set of listeners, and a frame is one `requestAnimationFrame`.

| Part | Shared | Reason |
| --- | --- | --- |
| `Renderer`, `WindowCanvas`, `AnyBackend` | Yes | They know no window system |
| `Capture`: release of held input, pointer lock, fullscreen | Yes | It asks a trait for the system |
| `Unseen`: messages without frames | Yes | It only needs a clock |
| `Host`, `Shell`, `Report` | No | They contain winit |
| Pointer and keys | No | They translate events of winit |
| Pacing, surfaces | No | The browser paces, and one bitmap is enough |

The shared files are included a second time with `#[path]`, because their module needs winit. The
final crate should have a module for them that names no window system.

winit runs in browsers too. It is rejected, because it has no text input there, takes over the
canvas, and gives no clipboard events. 0.2 came to the same result.

- **Frames.** A change asks for one animation frame. An idle page asks for none. A hidden tab gets
  none from the browser, so nothing is drawn there.
- **Changes from the page.** Any code of the page can set a `Value`, and no loop looks afterwards.
  So a change wakes the host itself on wasm32. Other systems compile nothing for it.
- **Resizing** draws inside of the `ResizeObserver`, before the browser shows the page. Otherwise it
  stretches the old picture for one frame.
- **Pointer** events with capture. A finger that moves scrolls, unless an element captured the
  pointer. If the browser cancels a pointer or a finger scrolls, each button that is down goes to
  `pointer_cancelled`.
- **Raw keys** count from their press in the canvas to their release. If the canvas or the page
  loses the focus, all held keys and buttons are released. Browsers on a Mac do not tell the release
  of a key while Command is held, so the release of Command releases the others too.
- **Focus of the window** means that the canvas or its hidden field has the focus.
- **Pointer lock and fullscreen** use the interfaces of the browser. It allows them only in answer
  to a click or a key, so the host asks for them before the event ends. `is_waiting_for_lock()` is true
  until the browser tells the result. The user can end both with Escape, and the application hears
  it.
  Motion is what the browser gives as `movementX` and `movementY`, whose unit depends on it.
- **Wheel.** The page scrolls if nothing in the canvas did. `wheel` returns true if a listener
  prevented it, or the page would scroll then. A finger tells the phases `Began`, `Changed` and `Ended`. A
  wheel or touchpad tells none.
- **Clipboard.** The browser gives the text only in its own `copy`, `cut` and `paste` events. So the
  host leaves these shortcuts to the browser and gives the key to the core in the event.
- **Input method** through a hidden text field. It contains the text of the focused input for
  [assistive technology](#accessibility), so an edit of the browser is a range of this text. Without
  accessibility the field is empty, as in 0.2.
- **Tab** leaves the canvas at both ends. The core has `set_tab_leaves` and `focus_from_outside` for
  it. Tab stays inside of an open popup.
- **Keys of a Mac.** One build runs on all systems, so Command or Control is a question at run time.
  All places ask `has_mac_keys`, and `Modifiers::command` and `word` are no longer `const` for it.

## Threads and clocks

The core needed two changes: the wake described above, and a clock for senders.

- The clock of the standard library panics in a browser. `cx.sender` limits the time of its
  handlers, and uses the clock of the page there. Without the feature `web`, it counts messages.
- Messages wait for a frame as elsewhere. If none takes them for 50 ms, a timer handles them,
  because a hidden page gets no frames. Browsers run the timers of a hidden page about once in a second or
  later. Each time handles messages for 10 ms, so a flood can fill a sender there. The check stops
  the frames of a visible page instead of hiding it.
- `Value::writer` compiles and works. Without other threads, its lock is always free.
- The CPU backend asks how many threads there are. A browser gives no answer, so it takes one.
- Nothing in the core blocks. An application must not block either, because the page would stop.
- [Tasks](design-0.3-interaction.md#tasks) run on the thread of the page. `cx.spawn_local` takes a
  future that waits for a promise of the page, and the page stands still during `cx.spawn_blocking`.

## Video

A `<video>` of the page lies below the canvas. `above_page()` makes the canvas transparent where the
view draws nothing. The browser decodes, scales and mixes the video, and a new picture runs no code
of RXUI. The example has a `<video>` with a stream from a moving canvas. No video file was decoded.

`above_page()` always takes the CPU backend. The browser mixes in sRGB, and only this backend adapts
its alpha to that. `putImageData` takes straight alpha, so the host converts. The way there and back
is exact, and a test covers all values.

A `VideoStream` with pixels from the program is not offered in a browser.

## Accessibility

Browsers read elements, not pixels. So the host keeps one invisible element for each accessible
element of the view, over its place in the canvas. Together they are the mirror. It is built from
the [tree](design-0.3-accessibility.md) that the core gives to the other hosts. A page needs no code
for it, except an `aria-label` on the canvas. The code is in `aria.rs`, `mirror.rs` and `field.rs`.

A browser does not tell whether a screen reader runs. So the mirror is on by default, as in 0.2, and
starts after the first picture. `WebCanvas::accessibility(false)` turns it off, for a page that
describes the canvas itself. `web` contains the feature `accessibility` for it.

| What a screen reader needs | How the page gives it |
| --- | --- |
| Role, name, value, states, place | Attributes and the place of a `<div>`. A slider is an `<input type="range">`, because a `<div>` cannot take a new value |
| Focus of the view | `aria-activedescendant` on the canvas. The focus of the page stays on the canvas or the field |
| Focus from the screen reader | The mirror passes it to the view, and the page gets it back at the canvas |
| Press, new value, expand, select | The events `click`, `input`, `focusin`, and the arrow keys that browsers send for other controls |
| Next row of a long list | A scroll area of the view is one in the mirror too. If the browser scrolls it to show an element, the view follows |
| Position among 10,000 rows | `aria-posinset` and `aria-setsize`, or `aria-rowindex` and `aria-rowcount` in a table. Only the rows near the visible ones exist |
| Live messages | `aria-live`. Only the text node changes, or a browser says nothing |
| Popups and dialogs | A dialog is modal, and what is behind it is hidden |

**The focused input is the hidden field.** The field has the role, the name, the text and the
selection of the input. So a screen reader finds one input and reads it by character. Its element in
the mirror only says where the field belongs. A password is not in the page: its field is always
empty, and without the focus the mirror has one dot for each character.

**A table** has its header outside of the part that scrolls. The grid names both with `aria-owns`, so
the header is row 1.

### Updates

The core reports what changed, and the mirror looks only at that. It compares the new description of
an element with the last one and writes the difference. So a changed label changes one text node. A
frame without such a change does nothing in the page.

Updates come at most ten times per second, because nobody can follow more by ear. A key and an action
of a screen reader do not wait. If the focused text is longer than 5,000 bytes, a key waits too. A
view that is drawn again and again gets an update each 0.3 seconds, also while it moves.

### What it costs

The same builds as [above](#measurements), on the CPU, in one run. The page has 1,000 labels.

| | Without the mirror | With it | While the browser gives its tree away |
| --- | --- | --- | --- |
| One label changes, 60 per second | 0.07, 0.88 | 0.07, 0.84 | 0.12, 1.34 |
| All labels change, 60 per second | 1.88, 2.50 | 2.49, 3.55 | 2.80, 4.23 |
| The longest frame then | 1.9 | 7.4 | 8.8 |

The last column asks Chromium for its accessibility tree first, which it then keeps up to date as for
a screen reader. The first mirror of this page takes 10.5 ms, after the first picture.

A list that scrolls by 8 pixels in each frame took 1.03, 1.98 ms before and 1.32, 3.06 ms now. The
start did not change beyond its noise. The download of the page `web_dashboard` grew from 970 to
1014 KB after Brotli.

### Rejected

- **A second element for the focused input,** as in 0.2. A screen reader finds two inputs, and the
  one with the focus is empty.
- **Comparing the whole tree.** Its cost grows with the view and not with the change.
- **Waiting for a key or a gesture that only a screen reader sends.** Browsers offer none, and the
  page would be empty until then.

## Size of the download

The CPU page has 2656 KB before compression:

| Part | KB |
| --- | --- |
| Shaping, font files and outlines (`harfrust`, `read-fonts`, `skrifa`, `zeno`, `swash`, `cosmic-text`) | about 955 |
| Names of functions, which `wasm-opt` can remove | 387 |
| RXUI itself, with the page of the check | 371 |
| The font | 335 |
| JavaScript | 36 |
| Tables and the rest | about 570 |

- `wgpu` for WebGPU adds 56 KB after Brotli.
- `webgl` adds 677 KB, mostly `naga` and `wgpu-core`.
- Compared with 0.2, 0.3 loses `taffy`, `msdfgen` and the old core.
- Text is the largest part. The browser could shape and draw text instead, but then its places and
  pixels would differ between browsers and from other systems. This is rejected for now.

## Limits

- Checked in headless Chromium. In Playwright's WebKit, showing, typing, clicking and Tab worked in
  a short trial. Firefox is untested: the installed one did not run even an empty page with this
  Playwright.
- No phone, no real touch screen and no real input method was used. The events came from the check.
- Touchscreen scrolling has no momentum. WebCanvas handles trackpad pinch through Ctrl+wheel.
  It does not recognize a two-finger touchscreen pinch.
- One canvas with one font set for each host. A `Movable` cannot go to another canvas. Fonts have to be in the program or loaded by it.
- The page sets the size of the canvas with CSS, without border and padding.
- No screen reader was used with a page. The check reads the accessibility tree of Chromium and acts on
  the elements as a screen reader does. What Safari and Firefox make of them is not known.
- The mirror is after the canvas in the page, and a popup is after all other content, not beside its
  anchor.
- The focused input is one pixel wide at the caret, so a screen reader marks this place and not the
  whole input.
- A press by a screen reader does not move the focus, unless the view does. Screen readers usually
  focus a control first.
- An input that shows a password and then hides it again leaves the text in the page for up to a tenth
  of a second.
- Browsers limit the height of an element to some ten million pixels. In a longer list, a screen
  reader cannot scroll to the rows after that.
- "Find in page" of the browser finds the invisible text of the mirror, but marks nothing.
