# Rust views and models as JavaScript

The [task board](../../crates/rxui/examples/board.rs) and
[counter](../../crates/rxui/examples/counter.rs) compile directly from
their RXUI views. The [guest list](../../crates/rxui/examples/guest_list.rs)
and [sign-up form](../../crates/rxui/examples/sign_up.rs) use the earlier
snapshot adapters. Each produces one offline HTML file. The examples keep
data in memory and run with WebAssembly disabled.

This experiment pins [Flux](https://github.com/hxyulin/flux-lang) at
`fd043b23`. Building the separate Cargo workspace requires read access to that
repository. RXUI applications have no dependency on Flux.

## Build and compare

Follow the [browser setup](../../docs/web.md#try-the-examples) and put Bun on
PATH. From the RXUI root run

```sh
node experiments/flux-js/compare.mjs
```

Open `board-view.html`, `view.html`, `guest_list-flux.html`, `sign_up-flux.html`
or `flux.html` in `target/rxui-flux-js/` directly. The default command
requires no Binaryen tools. Add `--optimize` to
use `wasm-opt` and Bun for the WebDom comparison files. This does not change
how Flux compiles the handlers.

| Page | Raw bytes | gzip bytes | Brotli bytes |
| --- | ---: | ---: | ---: |
| Counter, optimized WebDom | 107,288 | 46,277 | 39,933 |
| Counter, compiled view | 18,735 | 6,238 | 5,510 |
| Counter, snapshot | 7,254 | 2,208 | 1,807 |
| Sign-up, optimized WebDom | 165,535 | 68,420 | 58,644 |
| Sign-up, Flux | 17,792 | 5,046 | 4,377 |
| Guest list, optimized WebDom | 239,963 | 100,019 | 84,479 |
| Guest list, Flux | 27,392 | 7,661 | 6,693 |
| Task board, optimized WebDom | 202,695 | 85,102 | 72,317 |
| Task board, compiled view | 28,629 | 9,012 | 7,945 |

The totals include all files requested, compressed separately. Measurements used
Rust 1.100.1, wasm-bindgen 0.2.130, wasm-opt 133, Bun 1.5.0 and Node 26.15.1.
The two counter builds show the cost of flexibility. Compiling the view
ships a small DOM builder and reactive runtime. The specialized snapshot
already contains the counter's markup and needs only the actions.

[The browser test](compare.mjs) opens each generated file with networking
and WebAssembly disabled. It compares screenshots, accessibility snapshots,
focus, input values, selections and validation attributes with the live WebDom
page. The eight counter states cover clicks, keyboard use and resizing. The
17 form states include rejected edits, age boundaries, overflow, Unicode
whitespace, composition, repeated submission, literal markup in the name,
Escape and focus restoration.

## Compile a view

Pass the source file, view type, zero-argument constructor and output path
to [the builder](build-app.mjs). From the RXUI root run

```sh
node experiments/flux-js/build-app.mjs crates/rxui/examples/board.rs Board new board.html
node experiments/flux-js/build-app.mjs crates/rxui/examples/counter.rs Counter default counter.html
```

Flux's `--app` mode compiles the constructor, `View::build`, helpers and
callbacks together. It skips the platform `main` functions, top-level
`#[test]` functions and RXUI imports. It checks the rest against a small
[RXUI API](ui.rs). Keep the view in one source file. Check it with ordinary
RXUI too, since this adapter does not enforce the full set of element types.

Chromium runs a [control catalogue](../../crates/rxui/tests/browser/flux_controls.rs)
in WebDom to collect default styles. Only this build step needs WebAssembly.
The application itself needs no WebDom capture, binding manifest or sample rows.
The [browser host](app.mjs) builds its DOM from the compiled Rust module.
It shares WebDom's element, text, layout, input and row helpers.

- Use rows, columns, stacks, scrolling, spacers, labels, buttons and text inputs.
  Closures can capture values from helpers, branches and loops. Keep live
  `Value` handles in the view model. Clones share a slot.
- `build` runs once. Use `text`, `part` or `when` for changes after startup.
  A part replaces its children when its reads change. Hiding a branch disposes
  its readers. Changing the truth value of a condition mounts or removes it.
- Use `each_by` with a `Value<Vec<T>>` and `rows.part` to nest collections.
  Use stable string or integer keys that are unique within each list.
  The row callback receives the item fields directly. Reordering moves the
  existing row. Replacing an item under the same key refreshes its callbacks.
  Moving between lists creates a new row in the destination.

The ten board states cover empty lists, editing, Unicode, literal markup,
moving tasks, reordering projects, removing siblings, clearing, repopulating
and resizing. The comparison also checks surviving DOM nodes and detached
buttons. Both counter builds run the same eight states.

This is a subset of RXUI. It lacks the full `Cx` and `Row` APIs, virtual
lists, custom painters, arbitrary controls and external crate loading.
Use WebDom for applications that need those features.

## Bind a reactive model

The [guest list model](../../crates/rxui/examples/guest_list/model.rs) is
ordinary Rust. The desktop and WebDom example uses `Value<Guests>` with
derived readers and actions. Flux compiles that same file separately.
Try entering the confirmation first. Changing the first address rechecks the
confirmation. Enter and the button use the same guarded action. Undo changes
the collection, both inputs and the conditional panel in one update.

Declare a binding beside the RXUI control. The example's
[bind! macro](../../crates/rxui/examples/guest_list/bindings.rs)
introduces the model function for Rust to call and an optional element
reference for capture. For example, the counter above the list uses

```rust,ignore
bind!(self, count, text: summary);
ui.text(move |this, out| this.state.with(|s| out.push(&text(s))))
    .bound(count);
```

The `?capture` mount displays each conditional group and one sample row.
WebDom resolves the references to elements. [buildReactive](snapshot.mjs)
reads the bindings, checks the DOM structure and removes the capture
annotations. The compiler checks the signatures against the type returned
by `init`. The comparison script needs no list of guest controls or action names.

| Binding | Rust signature for model `M` |
| --- | --- |
| `init` | `fn() -> M` |
| `text` | `fn(&M) -> String` or borrowed text |
| `edit` | `fn(&mut M, String)` |
| `error` | `fn(&M) -> Option<String>` or optional borrowed text |
| `click`, `submit` | `fn(&mut M)` |
| `when`, `disabled`, `checked` | `fn(&M) -> bool` |
| `toggle` | `fn(&mut M, bool)` |
| `each` | `fn(&M) -> Vec<String>` |
| `row_text` | `fn(&M, &str) -> String` |
| `row_label` | `fn(&str) -> String` |
| `row_click` | `fn(&mut M, &str)` |

The [runtime](reactive.mjs) tracks record fields and vectors read during
each binding evaluation. A branch can change those dependencies. Writes in
one action trigger each affected binding once. Nested owned records and
vectors such as `Vec<Vec<u32>>` work in both `--view` and `--app`.
Readers follow object identity, individual properties and array lengths.
The compiler rejects shared mutable handles such as `Rc<Cell<T>>` even
inside records. A hidden group detaches its nodes and skips its readers until
the group returns. The runtime reuses
WebDom's input, composition, checkbox, caret and disabled-state helpers.

Capture the layout with all bound groups visible, disabled bindings in
their disabled state, and error slots empty. For field errors, supply a
`showErrors` callback that reveals a representative error after capture.
The builder copies the shared error style and live region. It clears bound
label text and initializes the offline view from `init`. Use synthetic data.

In the snapshot adapter, each list needs unique string keys and a flat
template of labels and buttons. The runtime moves existing rows by key and gives each action
the current key. The key also supplies the accessible button name.
Nested lists, row inputs and mutually exclusive layouts that cannot be
shown together are outside this adapter. Use the compiled view for nested lists.

The 25 guest-list states cover cross-field validation, Unicode whitespace,
IME composition, duplicate guests, keyboard toggles, editing, removing,
undoing, resetting and resizing. They check focus and the identity of
surviving rows as the list changes.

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
node --test reactive.test.mjs view.test.mjs
```

[The driver](src/main.rs) asks Flux to parse, type check and build MIR.
[The emitter](src/js.rs) specializes internal generic functions for the types
used by the program. It compiles closures with captures, function pointers,
selected trait methods, enum matches and the `?` operator. Use concrete
function signatures at the JavaScript boundary. A closure or generic function
can be used internally but cannot be exported directly.

[The language tests](language.rs) show lazy iterator chains, custom iterators,
early exit, collecting into strings, options and results, and formatting with
width, precision, radix, derived `Debug` and custom `Display`. They run the same
inputs through Rust and JavaScript.

## Standard library boundary

[The library adapter](src/stdlib.rs) matches Flux-resolved library paths
and types. It emits operations on JavaScript values and includes helpers
only for the operations a module uses. Application functions keep their
own MIR even if their names match a library function.

| Rust | JavaScript representation and supported behavior |
| --- | --- |
| `bool`, `i8` through `u32`, `usize` | Boolean or Number with width conversion after arithmetic. Web indices are 32-bit. |
| Signed and unsigned 64- and 128-bit integers | BigInt with explicit width. Pass BigInt values at the JS boundary. |
| Floating point | JavaScript numbers. Formatting supports `f64`. Formatting `f32` is rejected. |
| `char`, `&str`, `String` | Unicode scalar number or string. UTF-8 byte length, character counting, whitespace, ASCII case, substring checks, splitting, comparison, cloning, push and clear. |
| `Vec<T>`, `&[T]`, `&mut [T]` | Arrays of supported values, including nested records and vectors. Read-only UTF-8 bytes use a typed array. Operations include rotation, `retain_mut`, `resize_with`, range indexing and `split_at_mut`. |
| `Option<T>`, `Result<T, E>` | Option uses a payload or `null`. Result uses `[0, value]` or `[1, error]`. |
| Enum | A variant number or a tagged array with its fields. |
| Closures and function pointers | JavaScript functions. Captured writes reach the original binding. |
| Named record | Object with named properties. Pass the same object to actions. Mutable scalar, string and vector arguments use a cell such as `{ value: 0 }`. |

JavaScript manages allocations. The generated code has no simulated Rust
heap or allocator. Arithmetic wraps at release widths. Checked indexing,
division by zero and signed division overflow throw a JavaScript
`RangeError`. There is no Rust unwinder. Library calls with observable
capacity, memory layout or pointer requirements are outside the adapter.
The compiler rejects unsafe code, raw pointers, custom destructors, arbitrary
trait objects, async functions, nested options, `RefCell`, atomics and unsupported
library calls. Mutable subslices use fixed-length views. Indexed writes
reach the source array, including writes through a nested slice pattern.

Panic messages can differ for indexing or slicing. If a custom `Display`
implementation prints as a side effect, its output precedes the surrounding
formatted text in JavaScript. Compile and execute only trusted modules.
The experiment provides no sandbox.

The tests compare 748 caret moves with native Rust. They also cover wide
integers, UTF-8 and Unicode scalars, collection operations, traps, binding
signatures, invalid programs and changing reactive dependencies.

## Measure compiler coverage

Run the optional [survey](src/survey.rs) from this directory against the
pinned Flux checkout. The first test counts emission without executing generated
code. The second builds runnable fixtures with rustc and executes both versions.
Use a trusted checkout. The tests require Node and rustc on PATH. Set
`SURVEY_JOBS` to limit concurrent rustc and Node processes.

```sh
export FLUX_RUN_DIR=/path/to/flux-lang/tests/run
cargo test --release --locked survey::survey -- --ignored --nocapture
cargo test --release --locked emitted_files_print_what_rustc_builds_print -- --ignored --nocapture
```

At `fd043b23`, the previous emitter handled 220 of 2,947 isolated functions
and 2 of 1,367 complete files. The current emitter handles **593 isolated
functions and 373 complete files**. The isolated count excludes `main`.
Extracting a function can remove required declarations. Flux reported
diagnostics for 1,520 of the isolated inputs.

Of the 373 complete files, 371 built with rustc. All 371 matched JavaScript
on standard output and whether the process succeeded. The two other files,
`str_ascii_owned.rs` and `unicode_properties.rs`, count only toward emission.
The test does not compare stderr or require identical error messages.
The largest file exclusions were unsafe code (410) and custom destructors
(111). These tests measure coverage of compiler fixtures. Application
coverage depends on which language and library features the application uses.
