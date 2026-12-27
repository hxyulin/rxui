# Rust event handlers as JavaScript

The [counter](../../crates/rxui/examples/counter.rs) and
[sign-up form](../../crates/rxui/examples/sign_up.rs) each run in a single HTML
file. WebDom builds the controls once in Chromium. Flux compiles the Rust
callbacks for use in the browser. The finished pages run offline with WebAssembly
disabled. The sign-up example validates locally and has no account service.

This experiment pins [Flux](https://github.com/hxyulin/flux-lang) at
`fd043b23`. Building the separate Cargo workspace requires read access to that
repository. RXUI applications have no dependency on Flux.

## Build and compare

Follow the [browser setup](../../docs/web.md#try-the-examples) and put Bun on
PATH. From the RXUI root run

```sh
node experiments/flux-js/compare.mjs
```

Open `target/rxui-flux-js/sign_up-flux.html` or `target/rxui-flux-js/flux.html`
directly. The default command requires no Binaryen tools. Add `--optimize` to
use `wasm-opt` and Bun for the WebDom comparison files. This does not change
how Flux compiles the handlers.

| Page | Raw bytes | gzip bytes | Brotli bytes |
| --- | ---: | ---: | ---: |
| Counter, optimized WebDom | 106,648 | 46,073 | 39,775 |
| Counter, Flux | 7,254 | 2,208 | 1,807 |
| Sign-up, optimized WebDom | 164,846 | 68,281 | 58,550 |
| Sign-up, Flux | 17,154 | 4,566 | 3,918 |

The totals include all files requested, compressed separately. Measurements used
Rust 1.100.1, wasm-bindgen 0.2.130, wasm-opt 133, Bun 1.5.0 and Node 26.15.1.
A WebDom download includes the view builder and reactive runtime. The Flux
download includes the rendered markup, styles, templates and only the behavior
needed by the page. These ratios apply to the two small examples.

[The browser test](compare.mjs) opens each generated file with networking
and WebAssembly disabled. It compares screenshots, accessibility snapshots,
focus, input values, selections and validation attributes with the live WebDom
page. The eight counter states cover clicks, keyboard use and resizing. The
17 form states include rejected edits, age boundaries, overflow, Unicode
whitespace, composition, repeated submission, literal markup in the name,
Escape and focus restoration.

## Reuse the form pattern

[The compiler adapter](src/bindings.rs) pairs each `Entry::new(check)` with
`self.field(ui, "Label", &self.entry, accepts)` by Rust member. Each callback
must be a self-contained closure. Flux checks the validator as
`fn(&str) -> Option<&'static str>` and the filter as `fn(char) -> bool`.
The generated ES module exports `label_N`, `accept_N` and `check_N` for each
field. At build time the accessible labels connect these rules to the rendered
inputs. Both missing and duplicate bindings fail the build.

[The snapshot builder](snapshot.mjs) takes a fresh Playwright page showing
the view, a scratch directory, the Rust file, synthetic valid values keyed by
label and the field echoed in the confirmation. For example, from this directory

```js
import { buildForm } from "./snapshot.mjs";

const html = await buildForm(
    page, scratch, "../../crates/rxui/examples/sign_up.rs",
    { Name: "EXAMPLE_NAME", Email: "demo@example.org", Age: "36" },
    "Name",
);
```

The builder submits the form twice. Use a local example with no external side
effects. An empty submission captures the error presentation. A valid one
captures the dialog. Use a distinct sample for the echoed field. The generated
page substitutes the live value as text, so typed markup stays literal.

[The form runtime](runtime.mjs) implements a specific interaction pattern.

- Initially empty, uniquely labelled text inputs share one error presentation.
  A rejected character rejects the complete proposed edit.
- A single submit button or Enter reveals errors. Later edits revalidate their
  own field. Every field must pass before the dialog can open.
- One confirmation label echoes a field. The default button and Escape close
  the dialog. The runtime shares WebDom's composition, submit key, caret and
  dialog helpers.

The compiler lifts the field rules and the counter's two updates. The form
runtime supplies the submit policy and dialog behavior. Cross-field validation,
network requests, arbitrary submit callbacks and dynamic control trees need
additional support. Use WebDom for views outside the supported patterns.

## Compile a Rust module

From this directory, run

```sh
cargo run --locked -- navigation.rs > /tmp/navigation.mjs
node --input-type=module -e 'import {advance} from "file:///tmp/navigation.mjs"; console.log(advance(3, 5, true))'
cargo run --locked -- --form ../../crates/rxui/examples/sign_up.rs
cargo run --locked -- --counter
cargo test --locked
```

[The driver](src/main.rs) asks Flux to parse, type check and build MIR.
[The emitter](src/js.rs) supports plain top-level functions, direct calls,
branches, loops, `i32`, `u32`, `bool`, unit, wrapping arithmetic, comparisons,
bitwise operations and casts. Pass a mutable scalar as a distinct object such
as `{ value: 0 }`.

[The text operations](src/text.rs) map `&str` to JavaScript strings, `char`
to Unicode scalar numbers and `Option<&str>` to a string or `null`. Supported
operations include trimming with Rust whitespace semantics, emptiness, splitting
once at a character, character containment, ASCII digit checks, `then_some` for
text and matching a parsed `u32` against ranges. A failed parse is distinct from
a value outside the allowed range. The compiler rejects unsupported calls and
MIR. Owned strings, arbitrary enums, allocation, generic functions, division,
remainder and panic handling are outside this subset.

The Node tests compare 748 caret moves against native Rust. They also check
integer boundaries, the sign-up validators, a second form with reordered
members, mutable cells and compiler diagnostics.
