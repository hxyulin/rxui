# Browsers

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

## The CPU or the GPU

The CPU draws by default. The feature `wgpu` adds WebGPU, and `webgl` adds WebGL2 for browsers without it. WebGL2
makes the download much larger. `.rendering(Rendering::Gpu)` then tries WebGPU, WebGL2 and the CPU in this order.

For a small download, build with `opt-level = "s"`, `lto = "fat"` and `codegen-units = 1`.

## What is different in a page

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

## Limits

- The check of the repository runs in headless Chromium. Firefox and Safari were not tested.
- Nobody has tried a phone, an input method or a screen reader. Scrolling with a finger works, but stops at once.
- Files cannot be dropped into the canvas.
- A dock opens no windows, and a panel cannot move to another canvas.
