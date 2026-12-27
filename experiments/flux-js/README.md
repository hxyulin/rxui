# Rust event handlers as JavaScript

The [RXUI counter](../../crates/rxui/examples/counter.rs) runs in a single HTML file
with 290 bytes of minified JavaScript. The page keeps the buttons, text, focus
styles and layout that WebDom created at build time. The browser only needs to run
the two Rust updates and write the count to the label.

This is an experiment with [Flux](https://github.com/hxyulin/flux-lang) at
`fd043b23`. Its Cargo workspace is independent of RXUI. Building it requires
read access to that repository. The RXUI crates have no dependency on Flux.

## Compile a Rust file

From the RXUI repository root, run the following with Cargo and Node installed.

```sh
cd experiments/flux-js
cargo run --locked -- navigation.rs > /tmp/navigation.mjs
node --input-type=module -e 'import {advance} from "file:///tmp/navigation.mjs"; console.log(advance(3, 5, true))'
cargo run --locked -- --counter
cargo test --locked
```

The first example prints `4`. The second command with `--counter` prints the
generated handlers. The tests execute the modules in Node. They compare the
[navigation example](navigation.rs) with native Rust on 748 inputs and check
wrapping arithmetic, branches, loops, mutable cells and compiler errors.

[The driver](src/main.rs) asks Flux to parse, lower, type check and build MIR
for a single file without the standard library. [The emitter](src/js.rs)
maps scalar locals to JavaScript variables. Each branch selects the next MIR
block. Straight-line callbacks skip that dispatch loop. Public functions become
named ES module exports. Private helpers stay inside the module.

The subset includes `i32`, `u32`, `bool`, unit, comparisons, casts, bitwise
operations, wrapping addition, subtraction and multiplication, branches, loops
and direct calls. Shifts mask the count to five bits. Multiplication uses
`Math.imul`. Pass a mutable scalar argument as a distinct object such as
`{ value: 0 }` with a value of the correct Rust type.

Keep inputs to plain top-level functions. Strings, allocation, structs, generic
functions, arbitrary references, library calls, division, remainder and panic
handling are outside this subset. Unsupported MIR and Flux diagnostics stop
emission. Check the original Rust with the normal application build as well.

## Compare the same counter three ways

From the RXUI root, follow the [browser test setup](../../docs/web.md#try-the-examples).
Use Bun and Binaryen on PATH. The optional `--wasm2js` comparison also needs the
version of `wasm-bindgen` from RXUI's lockfile on PATH.

```sh
node experiments/flux-js/compare.mjs --wasm2js
```

Open `target/rxui-flux-js/flux.html` directly. The other standalone file is
`binaryen.html`. The WebDom baseline uses a local HTTP server during the test.

| Counter bundle | Raw bytes | gzip bytes | Brotli bytes |
| --- | ---: | ---: | ---: |
| WebDom with Wasm | 106,525 | 45,991 | 39,705 |
| WebDom translated by Binaryen | 188,229 | 58,577 | 49,720 |
| WebDom snapshot with Flux handlers | 7,212 | 2,201 | 1,800 |

These are the totals for the files Chromium requested, compressed separately.
The snapshot alone was 1,664 bytes with Brotli. Adding the handlers and wiring
cost 136 more bytes after compression. Measurements used Rust 1.100.1,
wasm-bindgen 0.2.130, Binaryen 133, Bun 1.5.0 and Node 26.15.1.

- **WebDom** builds and updates the view in the browser.
- **Binaryen** translates the application and runtime together. The normal
  build has two tables, which this version of `wasm2js` rejects. The test
  rebuilds with integer handles, strips the stale Wasm feature declaration
  before running wasm-bindgen and replaces its loader. This path depends on
  the generated glue format. The test covers normal interactions and makes
  no guarantee about equivalent Wasm traps.
- **Flux** uses Chromium and Wasm once at build time to capture the initial
  HTML and CSS. [The counter adapter](src/counter.rs) uses Flux's syntax tree
  to lift the two `update` closures as functions taking `&mut i32`.
  [The harness](compare.mjs) connects them to the two buttons and one label.
  That wiring and the type of the cell are specific to this counter.

The harness disables WebAssembly in both JavaScript pages and checks that each
loads only its HTML file. It compares screenshots, accessibility snapshots,
button focus and text against WebDom in eight states covering hover, clicks,
Tab, Space, Enter, a two-digit value and resizing.

The size saving comes from leaving the view builder and reactive runtime out of
the download. This experiment does not compile arbitrary RXUI views or Velk's
editor. A useful next case is a form with text input and derived validation.
It would test whether RXUI can generate the event bindings from the initial
view and how to share strings with browser controls.
