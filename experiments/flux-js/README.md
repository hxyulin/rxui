# Rust models and event handlers as JavaScript

The [guest list](../../crates/rxui/examples/guest_list.rs),
[counter](../../crates/rxui/examples/counter.rs) and
[sign-up form](../../crates/rxui/examples/sign_up.rs) each run in one HTML file.
WebDom builds the controls once in Chromium. Flux compiles the Rust behavior
for the browser. All three pages run offline with WebAssembly disabled.
The examples keep data in memory and never send it to a server.

This experiment pins [Flux](https://github.com/hxyulin/flux-lang) at
`fd043b23`. Building the separate Cargo workspace requires read access to that
repository. RXUI applications have no dependency on Flux.

## Build and compare

Follow the [browser setup](../../docs/web.md#try-the-examples) and put Bun on
PATH. From the RXUI root run

```sh
node experiments/flux-js/compare.mjs
```

Open `target/rxui-flux-js/guest_list-flux.html`, `sign_up-flux.html` or
`flux.html` directly. The default command requires no Binaryen tools. Add `--optimize` to
use `wasm-opt` and Bun for the WebDom comparison files. This does not change
how Flux compiles the handlers.

| Page | Raw bytes | gzip bytes | Brotli bytes |
| --- | ---: | ---: | ---: |
| Counter, optimized WebDom | 106,648 | 46,073 | 39,775 |
| Counter, Flux | 7,254 | 2,208 | 1,807 |
| Sign-up, optimized WebDom | 164,846 | 68,281 | 58,550 |
| Sign-up, Flux | 17,020 | 4,544 | 3,902 |
| Guest list, optimized WebDom | 165,626 | 69,401 | 59,246 |
| Guest list, Flux | 25,092 | 6,759 | 5,805 |

The totals include all files requested, compressed separately. Measurements used
Rust 1.100.1, wasm-bindgen 0.2.130, wasm-opt 133, Bun 1.5.0 and Node 26.15.1.
A WebDom download includes the view builder and reactive runtime. The Flux
download includes the rendered markup, styles, templates and only the behavior
needed by the page. These ratios apply to these small examples.

[The browser test](compare.mjs) opens each generated file with networking
and WebAssembly disabled. It compares screenshots, accessibility snapshots,
focus, input values, selections and validation attributes with the live WebDom
page. The eight counter states cover clicks, keyboard use and resizing. The
17 form states include rejected edits, age boundaries, overflow, Unicode
whitespace, composition, repeated submission, literal markup in the name,
Escape and focus restoration.

## Bind a reactive model

The [guest list model](../../crates/rxui/examples/guest_list/model.rs) is
ordinary Rust. The desktop and WebDom example uses `Value<Guests>` with
derived readers and actions. Flux compiles that same file separately.
Try entering the confirmation first. Changing the first address rechecks the
confirmation. Enter and the button use the same guarded action. Undo changes
the collection, both inputs and the conditional panel in one update.

The [build recipe](compare.mjs) passes a list of Playwright locators and
Rust export names to [buildReactive](snapshot.mjs). For a view with one
dynamic label and one button, the complete binding list can be this small.

```js
const html = await buildReactive(page, scratch, "model.rs", {
    init: "start",
    bindings: [
        [page.locator("[data-rx=label]"), { text: "summary" }],
        [page.getByRole("button", { name: "Reset" }), { click: "reset" }],
    ],
});
```

The compiler checks each export against the record returned by `init`.
Each locator must identify a single element in the snapshot.

| Binding | Rust signature for model `M` |
| --- | --- |
| `init` | `fn() -> M` |
| `text` | `fn(&M) -> String` or borrowed text |
| `edit` | `fn(&mut M, String)` |
| `error` | `fn(&M) -> Option<String>` or optional borrowed text |
| `click`, `submit` | `fn(&mut M)` |
| `when`, `disabled`, `checked` | `fn(&M) -> bool` |
| `toggle` | `fn(&mut M, bool)` |

The [runtime](reactive.mjs) tracks record fields and vectors read during
each binding evaluation. A branch can change those dependencies. Writes in
one action trigger each affected binding once. A hidden group detaches its
nodes and skips its readers until the group returns. The runtime reuses
WebDom's input, composition, checkbox, caret and disabled-state helpers.

Capture the layout with all bound groups visible, disabled bindings in
their disabled state, and error slots empty. For field errors, supply a
`showErrors` callback that reveals a representative error after capture.
The builder copies the shared error style and live region. It clears bound
label text and initializes the offline view from `init`. Use synthetic data.

This supports arbitrary combinations of the listed bindings in a captured
layout. The recipe is still explicit. It cannot translate an arbitrary
`impl View`, create a variable number of controls, or capture mutually
exclusive groups in one pass. The guest list renders the roster as text.
Use WebDom when a view needs the full RXUI runtime.

The 18 guest-list comparison states include editing either address,
Unicode whitespace, provisional and committed IME input, duplicate guests,
conditional controls, checkbox clicks and keyboard toggling, undo, reset
and resizing.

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

Use this adapter for the original sign-up pattern. Use the model bindings
above for validation across fields or custom submit actions.

## Compile a Rust module

From this directory, run

```sh
cargo run --locked -- navigation.rs > /tmp/navigation.mjs
node --input-type=module -e 'import {advance} from "file:///tmp/navigation.mjs"; console.log(advance(3, 5, true))'
cargo run --locked -- --form ../../crates/rxui/examples/sign_up.rs
cargo run --locked -- --counter
cargo test --locked
node --test reactive.test.mjs
```

[The driver](src/main.rs) asks Flux to parse, type check and build MIR.
[The emitter](src/js.rs) accepts safe, non-generic functions and flat named
records with scalar, string or vector fields. It handles direct calls,
branches, loops, early returns and selected pattern matches.

## Standard library boundary

[The library adapter](src/stdlib.rs) matches Flux-resolved library paths
and types. It emits operations on JavaScript values and includes helpers
only for the operations a module uses. Application functions keep their
own MIR even if their names match a library function.

| Rust | JavaScript representation and supported behavior |
| --- | --- |
| `bool`, `i8` through `u32`, `usize` | Boolean or Number with width conversion after arithmetic. Web indices are 32-bit. |
| Signed and unsigned 64- and 128-bit integers | BigInt with explicit width. Pass BigInt values at the JS boundary. |
| `char`, `&str`, `String` | Unicode scalar number or string. UTF-8 byte length, character counting, whitespace, ASCII case, substring checks, splitting, comparison, cloning, push and clear. |
| `Vec<T>`, `&[T]` | Arrays of supported scalars or strings. Read-only UTF-8 bytes use a typed array. Supports push, pop, remove, indexing, get, last, contains, clone, clear and iteration. |
| `Option<T>`, parsed `u32` | A non-null payload or `null`. Includes string pairs from `split_once`, predicates, matching and defaults. |
| Named record | Object with named properties. Pass the same object to actions. Mutable scalar, string and vector arguments use a cell such as `{ value: 0 }`. |

JavaScript manages allocations. The generated code has no simulated Rust
heap or allocator. Arithmetic wraps at release widths. Checked indexing,
division by zero and signed division overflow throw a JavaScript
`RangeError`. There is no Rust unwinder. Library calls with observable
capacity, memory layout or pointer requirements are outside the adapter.
Unsafe blocks, raw pointers, custom destructors, general trait dispatch,
closures, arbitrary enums, nested options, floats and unsupported MIR are
rejected. This is a target for trusted modules. It provides no sandbox.

The tests compare 748 caret moves with native Rust. They also cover wide
integers, UTF-8 and Unicode scalars, collection operations, traps, binding
signatures, invalid programs and changing reactive dependencies.

## Measure compiler coverage

Run the optional [survey](src/survey.rs) from this directory against the
pinned Flux checkout. It tries each top-level Rust file in `tests/run`
and separately tries each top-level function except `main`. It never
executes the generated modules.

```sh
FLUX_RUN_DIR=/path/to/flux-lang/tests/run cargo test --release --locked survey -- --ignored --nocapture
```

At `fd043b23`, the compiler emitted 220 of 2,947 isolated functions and
2 of 1,367 complete files. The two files exercise division traps. Of the
isolated functions, 1,651 failed the input restrictions and 781 had Flux
diagnostics, including missing surrounding declarations. That left 515
functions for the backend, of which 295 used unsupported features. Common
gaps included formatting arguments, closures and borrowed return values.
These counts measure emission on compiler fixtures. They say little about
the share of a particular app that can run correctly in JavaScript.
