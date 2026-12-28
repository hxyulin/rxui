# Rust views and models as JavaScript

The same compiler builds six unchanged RXUI examples into standalone HTML.
It compiles the Rust view and its callbacks. The finished pages keep their
data in memory and work offline without WebAssembly.

This experiment pins [Flux](https://github.com/hxyulin/flux-lang) at
`fd043b23`. Building the separate Cargo workspace requires read access to that
repository. RXUI applications have no dependency on Flux.

### Testing the Flux JavaScript backend

Set `RXUI_FLUXC` to a compiler with `build --emit js --cargo-metadata`
support. The [direct Cargo helper](cargo-module.mjs) passes a locked
package graph to Flux. It takes the library entry point from Cargo and
has no source-linker fallback. Velk uses this path for every portable
editor configuration. It also works with `fluxc` on `PATH`.

With `RXUI_FLUXC` set, the general `compileModule` harness selects this
path for eligible library targets. The tests cover Ropey 1.6.1 with
either its defaults or just `simd`, the Rust lexer, and renamed registry
dependencies. Flux compiles SmallVec’s capacity, growth, indexing and
clone methods directly. It loads the enum or union storage layout selected
by Cargo. Partial source trees and explicit adapters still use the
experiment’s linker. A compiler error stops the build. Leave the variable
unset to test the pinned emitter and original linker in this harness.
RXUI still compiles the DOM view and provides the host bindings.

```sh
export RXUI_FLUXC=/path/to/flux-lang/target/debug/fluxc
node ropey.mjs
node ropey.mjs --union
node ropey.mjs --defaults
node ropey.mjs --defaults --union
node lexer.mjs
node registry.mjs
```

The direct Ropey tests require the Rust `wasm32-unknown-unknown` target.
They check editing against native Rust. They also compile a separate
32-bit Rust reference for tree dimensions and compaction capacity, which
depend on pointer width. They disable WebAssembly before importing the
generated JavaScript module.

## Build and compare

Follow the [browser setup](../../docs/web.md#try-the-examples) and put Bun on
PATH. From the RXUI root run

```sh
npm run test:flux --prefix crates/rxui/tests/browser
```

This runs the host tests and [browser comparison](compare.mjs). Add
`-- --optimize` to use `wasm-opt` and Bun on the WebDom comparison files.
Flux always minifies its output with Bun. For a focused comparison, run
`node experiments/flux-js/compare.mjs tasks scratchpad`.

To repeat the direct-build comparisons in Firefox and WebKit, install their
Playwright builds and set `RXUI_BROWSER`. The control catalogue is still
sampled in Chromium. The older snapshot adapters run only in Chromium.

```sh
(cd crates/rxui/tests/browser && npx --no-install playwright-core install firefox webkit)
RXUI_BROWSER=firefox node experiments/flux-js/compare.mjs
RXUI_BROWSER=webkit node experiments/flux-js/compare.mjs
```

Open any of these direct builds in `target/rxui-flux-js/`. The sizes are
Brotli bytes for all files requested, compressed separately.

| Example | Offline page | Flux | Optimized WebDom |
| --- | --- | ---: | ---: |
| [Counter](../../crates/rxui/examples/counter.rs) | `view.html` | 5,141 | 39,975 |
| [Sign-up](../../crates/rxui/examples/sign_up.rs) | `sign_up-view.html` | 8,443 | 58,745 |
| [Scratchpad](../../crates/rxui/examples/scratchpad.rs) | `scratchpad-view.html` | 9,685 | 59,203 |
| [Board](../../crates/rxui/examples/board.rs) | `board-view.html` | 8,876 | 72,481 |
| [Tasks](../../crates/rxui/examples/tasks.rs) | `tasks-view.html` | 9,364 | 70,584 |
| [Guest List](../../crates/rxui/examples/guest_list.rs) | `guest_list-view.html` | 11,043 | 84,499 |

Measurements used Rust 1.100.1, wasm-bindgen 0.2.130, wasm-opt 133, Bun 1.5.0
and Node 26.15.1. The specialized snapshots are smaller where the markup
can be fixed at build time. Counter used 1,807 bytes, Sign-up 4,271
and Guest List 6,698. These adapters remain separate from the direct builds.

In an earlier 1,024-button test, a loop took 5,454 Brotli bytes. Spelling
out all the handlers separately took 47,787. These are transfer sizes.
The comparison does not measure runtime speed.

The comparison opens the generated files with networking and
WebAssembly disabled. Across 77 direct-build states it checks screenshots,
accessibility trees, focus, input values, selections and validation attributes
against WebDom. The same exercises cover another 50 snapshot states.
The Tasks checks include dialog focus, IME composition, filtering and keyboard
selection. Scratchpad exercises undo, redo, UTF-8 upload errors and downloaded
file contents. A separate list test scrolls through 10,000 items with up to
seven rows mounted at once.

## Compile a view

Pass a source path, view type, zero-argument constructor and output path.
Use a trusted source tree. The [loader](src/source.rs) follows module paths,
including explicit `#[path]` attributes.

```sh
cargo run -p rxui-cli -- web --flux crates/rxui/examples/tasks.rs Tasks new tasks.html
cargo run -p rxui-cli -- web --flux crates/rxui/examples/counter.rs Counter default counter.html
```

An installed CLI can find the [builder](build-app.mjs) through `RXUI_SOURCE`,
set to the checkout root. The builder can also run directly with Node.

```sh
node experiments/flux-js/build-app.mjs crates/rxui/examples/guest_list.rs GuestList new guests.html
```

Flux's `--app` mode compiles the constructor, `View::build`, helpers and
callbacks together. It selects the browser configuration with
`target_arch = "wasm32"` and `feature = "dom"`, resolves local modules and
expands local `macro_rules!` macros. It replaces platform entry points and
RXUI imports, and skips tests. A type error in a module reports its source
file, line and column. Check the application with ordinary RXUI too.
The small [builder API](ui.rs) accepts fewer controls and enforces fewer
element type constraints than the library.

For a dedicated view root, pass `{ root: path }` as the source to
`compileApp`. This selects `--app-root`. Flux loads file modules relative
to that root. The root uses the embedded builder names directly, without
an RXUI import or a platform entry point. This path skips source
linking and browser-specific source rewriting. It still uses the
experiment’s RXUI code generator for the view and callbacks.

Chromium runs a [control catalogue](../../crates/rxui/tests/browser/flux_controls.rs)
in WebDom to collect default styles. By default only the build step needs WebAssembly.
The application needs no captured view or binding manifest. The [browser
host](app.mjs) shares WebDom's element, layout, input, dialog, file and row
helpers. The compiler shares identical function bodies, forwards single-use
temporaries and tells the bundler which control families the view can reach.

- Use `Value` and derived readers for state, validation and control properties.
  Cloned values share a slot. `View::build` runs once. Changes update the
  bindings that read the affected state. Removing a conditional group disposes
  its bindings.
- Implement `Control<V>::show` to build reusable controls with `ui.add`.
  Use `ui.control` to give callbacks a local model. The sign-up form and
  guest list show text input, validation and submission.
- Use `each_by` with stable keys and `rows.part` to nest collections.
  Reordering moves surviving rows. Replacing an item under the same key
  refreshes its callbacks. The board exercises both operations.
- Use `ListValue`, `derive_list`, `ui.list` and `Selection` for fixed-height
  virtual lists. The [row host](rows.mjs) mounts the visible range plus
  one spare row on either side. Deriving the filtered data can still visit
  every item.
- Scratchpad uses `Cx::pick_text_file` and `dom::download_text`.
  Use `.reference(&field)` with an `ElementRef` to focus or reveal an element.
  A click can call `cx.focus(&field)` even if the same action creates the field.
  The host also supports `cx.blur()`, `ui.on_mount` and `ui.on_unmount`.
- [Drawing](drawing.rs) uses `ui.canvas` to draw lines, rectangles and circles.
  Use `Color::rgb`, `rgba` or `hex` for these primitives. The canvas redraws on
  resize and when a value read by the painter changes. The host scales the
  backing store to device pixels. Give the surface an accessibility label.
  Put interactive controls in the DOM so they retain focus and semantics.

## Attach a browser component

Use a component when the browser already has a useful control or when a
library needs a separate build. The [meter view](meter.rs) and its [host](meter.mjs)
run offline with JavaScript alone.

```sh
cargo run -p rxui-cli -- web --flux experiments/flux-js/meter.rs Meter default meter.html --host experiments/flux-js/meter.mjs
```

1. Keep a `dom::Host` in the Flux model. Chain `.attach(&self.tile, "meter", receive)`
   onto an empty element. A handle belongs to one mounted instance at a time.
2. Export `meter(element, emit, signal)` from the module. Append the control
   to the supplied element. Give it its own accessible name and keyboard
   behavior. The host aborts `signal` on removal. Pass it to global listeners.
3. Return an object with `command(action, ...args)`. Rust calls it with
   `self.tile.send("step", &["5"])`. Call `emit(key, value)` to send strings
   to `receive` in a view update. Optional `start()` and `destroy()` methods
   initialize and release resources. Late events from removed instances are ignored.

For a component with a portable Rust model, pass its entry file and an output
path to `compileModule(source, output)` from [snapshot.mjs](snapshot.mjs).
Import the resulting ES module from the host. This keeps application logic
in Rust and lets the host supply browser primitives as function pointers.
The model and view are bundled together and need no Wasm at runtime.

For a Rust library with unsupported dependencies, build a Wasm module separately with Cargo and
`wasm-bindgen --target web`. Re-export its default initializer from the host
module and import its types there. Add `--wasm path/to/engine_bg.wasm` after
`--host path/to/components.mjs`. The standalone page embeds the engine and
calls the initializer with `{ module_or_path: bytes }` before mounting.
It requires WebAssembly and gzip `DecompressionStream`. For a hosted build,
[compileApp](snapshot.mjs) returns the page shell and the bundled module.
Call the module's default export to mount and keep the disposer it returns.

A document component can attach to `ui.document()` and implement
`edit(start, end, inserted)`. The host converts input and IME commits to
UTF-16 replacement ranges. A Wasm engine can use `dom::TextArea::from_element`
to update the mounted text area. Initialize it with `reset` and reset it
again when rejecting a delta. Keep the authoritative document in the engine.

These component hooks are specific to the experimental compiler. Share a
`View::build` with WebDom by putting the mount call behind a model method.
Only the supported Rust subset compiles directly to JavaScript. General Cargo
dependency loading, the complete `Cx` and row APIs, GPU drawing, paths and
text painting still need another host or a component. The optional Guest List
`?capture` entry point runs only in WebDom.

### Precompute a model

For a deterministic Flux module, call its constructor and first update in
Node during the build. [`materialize(value, live)`](materialize.mjs) emits a
JavaScript factory for records, arrays, maps, sets and primitive values.
Pass live browser handles in the same order when mounting. Each invocation
creates fresh data and preserves shared references and cycles within it.

```js
const doc = engine.create(strings, name, source);
const frame = engine.command(doc, "start", 0, 0);
const factory = materialize({ doc, frame }, [strings]);
// Embed the factory expression in a trusted module before bundling.
const code = `export const initial = ${factory};`;
```

Call `initial([browserStrings])` in the browser. Only evaluate code whose
results are valid for every user of the bundle. Unsupported objects and
unbound functions fail the build.

### Translate a Cargo component

[`compileCargoJs`](cargo-js.mjs) is an optional build step for a
`wasm-bindgen` library that must run on a JavaScript-only host. Pass the
Cargo working directory in `root`, build arguments in `args`, the linked
Wasm path in `input`, an existing intermediate directory in `stage` and
the bindings basename in `name`. Import the resulting `<name>.js` from
the component host. Bundle with `compileApp` and auto-start enabled.

Cargo compiles the dependency graph for `wasm32-unknown-unknown`. The
builder requests scalar returns and a single function table. It validates
the linked module with the restricted feature set before generating bindings.
Binaryen 133 translates the module to ES modules. The builder requires the
known memory growth code and uses `ArrayBuffer.transfer` to invalidate
cached binding views. This path retains linear memory at runtime.

An optional `initialize` names a zero-argument, build-only export.
Wizer 11 executes it and removes the export. The builder verifies the
resulting linear memory against a fresh execution. Host calls during
initialization fail the build. Attach the DOM and read clocks or files
after mounting. This is a snapshot of known state. It cannot determine
the allocation graph produced by later user input.

This experiment targets single-threaded components with the tested
`wasm-bindgen` 0.2.130 and Binaryen output. The direct Flux compiler
still accepts only its supported Rust subset. Native system APIs, threads
and unsupported Wasm operations require a different target.

#### Select dependencies automatically

Pass the component's package manifest relative to the Cargo working directory.
Use an existing lockfile and the same wasm32 build arguments as the baseline.

```js
const { selected, rejected, linked } = compileCargoJs({
    ...options,
    partition: "crates/web/Cargo.toml",
});
```

The [partitioner](partition.mjs) follows normal dependencies by Cargo package
ID, including renamed and transitive dependencies. It tries each local library
under the workspace root. If a whole library cannot cross the boundary, it
tries its unconditional top-level `mod name;` files. Both `name.rs` and
`name/mod.rs` work. The report in `stage/partition.json` records selected
files, the imported sources compiled into each one under `linked`, and the
first diagnostic for each rejected file. An empty selection runs the
ordinary build.

The public API can expose free functions and opaque records. The implementation
can use private modules and [local Cargo imports](#compile-a-rust-module).
Flux compiles each imported file once per selected module. An internal call
to a linked function stays in JS. Two independently selected modules can
each include a copy of the same function. The build can also discard unused
imports, so inspect the final artifact when checking which calls are live.

Automatic replacement excludes registry and Git packages, sibling workspaces,
packages with build scripts and libraries that already depend on wasm-bindgen.
It skips tests and rejects other conditional compilation and explicit module
paths. Use an explicit binding site when the code needs browser configuration.
Build scripts and procedural macros must be trusted.

The builder creates a temporary workspace with links to unchanged sources,
a private lockfile and generated Rust bindings in place of the selected files.
It reuses the resolved wasm-bindgen version and builds offline. It removes
the temporary workspace after copying out the linked module. A failed Cargo
build is an error. The caller can run the baseline without `partition`.
Compare results before enabling a split. A successful build only establishes
that the interface links.

#### Keep a Rust module's data in JavaScript

Choose a Rust module whose public functions operate on a
record. Flux compiles that module before linking erases the collection
types. The rest of the Cargo component can still use ordinary crates.
The same source file works in both builds.

For a crate with a `native` feature, select the generated bindings in the
parent module. Keep the record fields private to the implementation.

```rust
#[cfg(feature = "native")]
mod log {
    include!(env!("RXUI_NATIVE_LOG"));
}

#[cfg(not(feature = "native"))]
mod log;
```

Pass the source path relative to the Cargo working directory. The key
`LOG` controls the name of the environment variable.

```js
compileCargoJs({
    ...options,
    args: [...options.args, "--features", "native"],
    manifest: "Cargo.toml",
    nativeModules: { LOG: "src/log.rs" },
});
```

The builder runs `--native` to generate Rust bindings with inline JS.
Use `#[cfg(rxui_flux)]` for code that only the Flux compiler should see.
Flux also enables `cfg(debug_assertions)` to match its handling of
`debug_assert!`, including when the resulting JavaScript is minified.
An owned record becomes an opaque handle. Calls can take the record by
value, by reference or by mutable reference. Records must be concrete
types declared at module scope.

| Rust type | How it crosses the boundary |
| --- | --- |
| Booleans, integers through 32 bits, floats, `String` | Ordinary wasm-bindgen values. Indices are 32 bits. |
| `&str`, `&[u8]`, `&[u32]` | Input only. The JS function receives a string or a copied array. |
| `i64`, `u64` | Two 32-bit words. JS reconstructs a BigInt before arithmetic. |
| Tuples, `Range<T>`, `Option<T>`, `Result<T, E>`, byte arrays of length 1–4 | Fixed layouts for integer, boolean and byte-array fields. These layouts can nest. Immutable references to these values work as inputs. |
| `()`, `Vec<u8>`, `Vec<u32>`, vectors of fixed layouts | Return values. One typed array carries the entire vector. |

A fixed layout has a limit of 32 words. Arguments use scalar words and
aggregate results use a typed array. A tag distinguishes absence from zero.
Returning `Option<[u8; 3]>` takes one word including the tag. For example,
a function returning `Vec<(Range<usize>, [u8; 3])>` sends three words per
span. Flux generates both the packing and the Rust reconstruction.
Mutable slices, borrowed results and vectors of strings are unsupported.

Keep repeated work in one module. Crossing the boundary copies strings
and result vectors. Wizer cannot call imported JS during initialization.
The rest of the component retains its linear memory. Measure the whole
bundle before choosing this split.

[The revision log](collections.rs) keeps a queue, two kinds of map, a
set and shared snapshots in one record. Run `node collections.mjs --bench`
with the Cargo translation tools installed. The [test](collections.mjs)
builds a temporary workspace with a renamed transitive dependency. It checks
that the automatic build selected the entire log library and preserved the
original source, manifest and lockfile. With WebAssembly disabled it compares
both Cargo builds with direct Flux after each of 16,384 operations.

On an Apple M5 Max with Rust 1.100.1, Binaryen 133 and Node 26.15.1,
the scalar build took 18,162 Brotli bytes. Moving the log to JS took
9,797. These are minified modules without an application shell. Across
20 alternating rounds after four warmups, 4,096 edits and restores took
2.09 ms at the median and 2.41 ms at p95 in the scalar build. The JS
log took 2.01 ms and 3.94 ms respectively. Checksums and snapshot copies
run outside the timer. The smaller bundle had a slower tail.

#### Find and compare native modules

From the compiler directory, run the following on a trusted source tree.

```sh
cargo run --release --locked -- --candidates /path/to/crate/src
```

The JSON report lists each Rust file that compiles as a standalone module
and gives the first diagnostic for each rejection. This uses the native
binding generator. A file that needs its parent module or Cargo dependencies
can fail in isolation. Use automatic partitioning for eligible workspace
dependencies or supply a binding site for an explicit module.

For several binding sites, pass the same key-to-path object to
[`nativeVariants`](native.mjs). Build the original component, each module
alone and all together. Use the same optimized host and run the same
correctness checks for each build. Compare complete downloads and record
each operation in the same order in every round.

```js
import { compareNative, nativeVariants } from "./native.mjs";

const baseline = await measure({});
for (const modules of nativeVariants({ SCAN: "src/scan.rs", STATUS: "src/status.rs" })) {
    const result = await measure(modules);
    console.log(Object.keys(modules), compareNative(baseline, result, rounds));
}
```

The application supplies `measure`. It returns `{ brotli, samples }` with
compressed bytes and an array of timings per operation. Use the same number
of samples per round for a given operation. The comparison pairs the medians
within each round. It reports a direction when at least three quarters of
eight or more rounds agree. With at least 20 samples, a p95 increase above
20% also counts as a cost. These are descriptive thresholds.

A candidate saves bytes or consistently wins a timing with no measured cost.
A tradeoff has gains and costs. Short runs get no recommendation. The report
leaves build settings unchanged. See [the revision log](collections.mjs) for
a runnable comparison.

#### Text iterators

[The compiler](src/fusion.rs) follows single-use temporaries between adjacent
library calls. It compiles immediate byte and character reads, UTF-16 counts,
byte predicates and byte prefix or suffix counts into string operations and
loops. The same rule covers a constant byte skip before `take_while`.
Reused iterators keep their cursor. A UTF-8 byte cursor can stop inside a
character at either end without encoding the rest of the string.
`char_indices` computes offsets as it advances. Splitting at a byte index
checks the scalar boundary once. `split_inclusive` supports a character
separator and iteration from either end.

#### Scalar replacement for Rust stack frames and temporary allocations

Set `scalarize: true` to run the [experimental pass](scalar.mjs) before
translation. It needs Binaryen 133's `wasm-dis`, `wasm-as` and `wasm-opt`.
Run `node --test experiments/flux-js/scalar.test.mjs` from the RXUI root.

The pass follows the Rust stack pointer through the generated bindings.
It analyzes callees first. For each pointer argument it records which integer
fields the callee reads or writes, including accesses through other small
helpers. It specializes a call only if the caller can keep the object private.
Other callers still use the original function. A summary covers at most 128
expression nodes including nested calls. Recursive edges have no summary.

The caller must initialize each field before a read. Narrow loads preserve
sign extension and truncation. An unknown pointer use or overlapping fields
rule out promotion. Calls and stack observers can keep the stack reservation
even when the fields move to locals.

For heap storage, the pass recognizes Rust's infallible `box_new_uninit`
helper, which some fixed-length `vec!` expressions use too. Binaryen supplies
function names in a separate map. The pass checks the allocation failure path
for the layout. It follows fresh results through small constructors and
forwarders to the caller. A consumer can read the fields and release the
object in the same call. The release must match the layout and call
`__rust_dealloc` directly or through a recognized wrapper.

A masked index into two initialized 32-bit words can become a select or a
shift. A counted traversal can select among up to eight initialized words
when the loop starts at zero and advances four bytes at its only back edge.
Arbitrary indexing, escaping pointers and unknown destructors keep storage.
Missing function names disable heap promotion. Missing stack metadata
disables stack promotion.

The counts describe static sites before dead-code removal. `boxCandidates`
counts direct bindings and `factoryCalls` counts additional constructor calls.
`elidedBoxes` includes `elidedFactoryCalls`. One constructor can have several
callers. `boxBytes` adds the layout size once per eliminated site.
These totals do not measure runtime allocation frequency.

The optimized Rust fixture in [scalar.test.mjs](scalar.test.mjs) exercises
five allocations. With Rust 1.100.1 and Binaryen 133 the pass eliminated all
five, including the iterator sum and the returned box. The previous pass
eliminated three. After `wasm2js --pedantic -Os`, Bun minification and Brotli
compression, the module shrank from 6,694 to 1,388 bytes. Removing the last
allocator use accounts for much of that result. Applications with persistent
heap objects, including Velk, still carry the allocator.

Use this only with trusted single-threaded Rust components and the standard
Rust allocation contract. The pass assumes valid stack bounds, private
storage and no inspection of released bytes. It can remove the last user
of an allocator. The initial linear memory reservation remains. Inlining
can increase download size, so compare each application before enabling it.

## Bind a reactive model

The following sections describe the older snapshot adapters. Use them when
a fixed page and a few exported actions are enough.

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

The [runtime](reactive.mjs) tracks record fields and collections read during
each binding evaluation. A branch can change those dependencies. Writes in
one action trigger each affected binding once. Nested owned records and
vectors such as `Vec<Vec<u32>>` work in both `--view` and `--app`.
Readers follow object identity, individual properties and array lengths.
A map lookup or membership test tracks one key. Iteration tracks changes
to the whole collection. The snapshot adapter rejects shared handles in
its model. Direct apps can use shared values with tracked payloads.
Both reject interior mutation through `Rc<Cell<T>>` in reactive models. A hidden group detaches its nodes and skips its readers until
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

Use this adapter for the original sign-up pattern. Both direct compilation and
the model adapter support validation across fields and custom submit actions.

## Compile a Rust module

From this directory, run

```sh
cargo run --locked -- --module navigation.rs > /tmp/navigation.mjs
node --input-type=module -e 'import {advance} from "file:///tmp/navigation.mjs"; console.log(advance(3, 5, true))'
cargo run --locked -- --form ../../crates/rxui/examples/sign_up.rs
cargo run --locked -- --counter
cargo test --locked
node --test reactive.test.mjs view.test.mjs
```

Use `--bin FILE.rs` to compile a standalone program with a top-level
`fn main()` returning `()`. Run the emitted module with Node. This mode
selects the checked entry point and follows its calls. It needs no RXUI
imports or browser runtime. Generic entry points, arguments, other return
types and native operating system APIs are unsupported.

```sh
export FLUX_RUN_DIR=/path/to/flux-lang/tests/run
cargo run --locked -- --bin "$FLUX_RUN_DIR/unicode_properties.rs" > /tmp/properties.mjs
node /tmp/properties.mjs
```

Use `--module FILE.rs` for a source tree. This follows local `mod` and
`#[path]` declarations, selects the same browser configuration as `--app`,
and skips test modules. It exports public functions at the root. It preserves
imports and adds no view builders. A bare `FILE.rs` compiles a single file.

Pass a package manifest to [compileModule](snapshot.mjs) or
`compileNativeModule` to resolve local Cargo imports. The fourth argument
selects Cargo features for metadata. Use the application's existing lockfile.

```js
import { compileModule } from "./snapshot.mjs";

compileModule("crates/web/src/engine.rs", "/tmp/engine.mjs", "crates/web/Cargo.toml", [
    "--features", "dom",
]);
```

[The resolver](src/link.rs) follows ordinary wasm32 path dependencies by
their Cargo extern names. It handles grouped imports, aliases, file modules,
named re-exports and a single unambiguous wildcard re-export. For instance,
`use document::{spans, syntax_rgb};` can link two files behind a facade
without compiling its unrelated modules. Within a package, a file can also
import a sibling through `use crate::syntax::tokens;`. Diagnostics keep the
original source path and position.

For direct JS, `compileModule` also follows crates.io libraries reachable
through normal dependencies of the selected package. Cargo supplies the
wasm32 features, versions and extern names. A package can be present in
the graph without Flux reading its source. Only live imports and qualified
paths such as `distance::levenshtein` request modules. A disabled import
does not activate an adapter. [The registry comparison](registry.mjs) runs
three string metrics from a renamed `strsim` 0.11.1 and ten indexing
operations from `str_indices` 0.4.4. Both use the original Cargo sources
without adapters.

[Dependency reachability](src/reach.rs) runs after configuration and before
type checking. It follows references from the application and local libraries
through registry functions, inherent methods and methods on traits declared
in the dependency. This includes code supplied by adapters. A qualified
path or grouped import such as `use dep::{A, B};` inside a discarded
function does not load another crate. Loading a new library can make
earlier functions live. The linker repeats the analysis until the
dependency set stops growing. Set
`RXUI_FLUX_REACH=1` to print the number of discarded functions and the
subset that are trait declarations or implementations.

This pass uses identifiers so that function values and macro arguments count
as references. A reference in a dependency keeps same-named functions in
that package and its transitive dependencies. Application references can
reach every linked package. Module-level imports and non-function items
remain roots.

The [trait resolver](src/reach/traits.rs) groups a method's declaration,
default body and overrides. It follows explicit module paths, grouped
imports and renamed imports. For example, `<T as api::Read>::read` can
keep one trait's group while dropping a same-named method on another
trait. A method call on an inferred receiver, shadowed name or unresolved
path keeps every possible group. Implementations of external traits stay
live because the compiler can insert calls to operators, conversions
and destructors.

An unused function may contain unsupported operations, but the file still
has to parse and expand. All retained code goes through the usual checks.
For example, adding a call to an unsafe helper fails the build.

This is a subset of Rust name resolution. Prefer explicit imports. Multiple
wildcard re-exports, arbitrary parent paths and macro expansion can require
an adapter. Direct selection skips registry build scripts, procedural
macros, alternate registries and Git dependencies. Native bindings and
automatic partitioning retain their local import rules. The optional `--imports` argument for
`--module`, `--native`, `--partition` and `--candidates` takes the JSON graph
produced by [importGraph](partition.mjs) before the command flag.

[The driver](src/main.rs) asks Flux to parse, type check and build MIR.
It passes checked HIR, signatures and MIR to `emit_checked`. A future
JavaScript backend in Flux could accept these inputs and a set of entry
points. The web target still needs a 32-bit layout for constant evaluation.
RXUI would supply its view bindings, DOM runtime and package selection
policy separately.

[The emitter](src/js.rs) specializes internal generic functions for the types
used by the program. It compiles closures with captures, function pointers,
selected trait methods, enum matches and the `?` operator. Use concrete
function signatures at the JavaScript boundary. A closure or generic function
can be used internally but cannot be exported directly.

[The language tests](language.rs) show lazy iterator chains, custom iterators,
early exit, collecting into strings, options and results, and formatting with
width, precision, radix, derived `Debug` and custom `Display`. They run the same
inputs through Rust and JavaScript.

## Read through an immutable slice pointer

[Slice cursors](src/align/pointer.rs) support reads like this one.

```rust
pub fn read(bytes: &[u8], index: usize) -> u8 {
    assert!(index < bytes.len());
    unsafe { *bytes.as_ptr().add(index) }
}
```

The compiler traces a shared slice back to a borrowed input. This includes
subslice views and bytes borrowed from a string. A cursor can be copied or
advanced in a loop. JavaScript stores the slice, its original length and
the element index in locals. Addition permits the one-past-end position.
A read there throws a bounds error. The target never materializes a
machine address.

This supports scalar elements with a known width. Mutable storage, casts,
pointer arguments or returns, writes, constant evaluation and pointers that
escape the function are outside this subset. Native Rust still requires
the caller to uphold every safety condition of the original operation.

## Read aligned integer slices

[Scalar alignment](src/align.rs) accepts a single tail call such as
`unsafe { bytes.align_to::<T>() }` on an immutable `&[u8]`. Flux checks the
method and specializes `T` to a signed or unsigned 8-, 16-, 32- or 64-bit
integer. The web target uses 32-bit `usize` and `isize`. The compiler folds
qualified `core::mem::size_of` calls for these two types and
`core::usize::MAX`, including their `std` equivalents.

The byte allocation starts at offset zero. Subslice offsets determine the
prefix, aligned words and trailing bytes. The runtime reads little-endian
words through typed arrays or a scalar `DataView` fallback. This models a
virtual alignment boundary. It cannot reproduce the address of a native
allocation. Mutable alignment and types with invalid bit patterns
are unsupported. `chunks_exact` supports iteration from both ends, `len`
and `remainder`.

## Infer storage without a sidecar

When compiling an ordinary module, Flux examines complete child modules
before lowering them. This works for an inline `mod` and a separate source
file. The [examples](src/tests.rs) need no package adapter or annotation.

- [Initialized arrays](src/storage.rs) can become vectors when every column
  has the same initialized prefix. [Move analysis](src/storage/shifts.rs)
  tracks the column, offset and copy length through immutable locals.
  It accepts equivalent shifts written with `copy_within`, `ptr::copy`,
  `copy_to` or `copy_from`. Every column must move the exact remaining
  suffix once. Each intermediate offset must be valid under the edit's
  bounds checks. Cross-column copies, unrecognized arithmetic, pointer
  escapes and calls with unknown effects stop inference.
- A [private byte buffer](src/storage/utf8.rs) can become a string when its
  constructor, boundary checks and edits preserve UTF-8.
- A [linear table](src/storage/table.rs) backed by `Vec<(K, V)>` can become
  a JavaScript `Map`. The only writes must update a matching key or append
  a missing one. Keys and values must be primitive, with no float keys.
  A method that exposes order, duplicates or capacity rules out the rewrite.

Each recognizer checks the entire storage module and the bodies of its
methods. A miss leaves the source for the normal compiler checks. Unsupported
unsafe operations still produce diagnostics. Strict partition builds skip
this pass. The pass does not recover arbitrary pointer aliases or hash
table implementations.

## Link a dependency as a module tree

This section describes the source linker used for partial roots and
the pinned emitter. See [the Flux backend](#testing-the-flux-javascript-backend)
for complete library targets that can skip this pass.

For Ropey, pin `ropey = { version = "=1.6.1", default-features = false, features = ["simd"] }`.
Import its public items normally, including nested paths such as
`use ropey::iter::Chars;`. The [Cargo resolver](partition.mjs) checks
the registry, version, enabled features and allowed dependency edges.
A mismatched version or feature set fails when the package is imported.
The build needs no Ropey sidecar or changes to the registry checkout.

```js
import { compileModule } from "./snapshot.mjs";

compileModule("src/document.rs", "/tmp/document.mjs", "Cargo.toml");
```

[Module selection](src/sidecar/automatic.rs) starts at the imported
library root and follows active `mod` declarations. It supports inline
modules, `name.rs` and `name/mod.rs`. It skips disabled modules before
opening their files. Ambiguous files, redirected modules and unsupported
inner attributes produce diagnostics. The linker preserves separate
namespaces and rebases paths and crate visibility within the dependency.

The linker keeps trait implementation headers and associated types.
Flux checks the retained methods and resolves implementations for the
actual receiver and type arguments. Only reachable specializations enter
the JS output.
A custom iterator that inherits `ExactSizeIterator::len` uses its own
`size_hint` and must return identical lower and upper bounds.

To opt another locked crates.io package into this mode, pass an array
of descriptors as the fifth argument to `compileModule`. Set `moduleTree: true`
and supply `name`, `version`, `features` and the permitted Cargo extern names
in `imports`. See the [Ropey descriptor](partition.mjs). Explicit descriptors
replace automatic registry discovery. This mode reads every active module
in the selected crate. Ordinary registry imports retain file-level selection.

The linker carries Cargo's target edition into pattern checking for each
function. This preserves pre-2024 match ergonomics when a dependency uses
`ref mut` in a pattern that already borrows its input. Parsing and other
edition-specific language features still use the combined module's rules.

Ropey's original `str_utils.rs` handles conversions between lines, characters
and UTF-16 offsets. Cargo supplies the edge to `str_indices`.
Flux follows the live paths into its `chars`, `lines_lf` and `utf16` files
and their shared `byte_chunk` implementation. The linker also expands
`mod crlf;` from Ropey's source.

For a field of type `module::Type`, Flux looks up the inline module in
the wrapper's defining file. This distinguishes Ropey's two modules named
`inner`. Flux checks the representation against the selected parent types
and constants before exposing it to the wrapper. An unknown operation in
one of these storage modules fails the build.
The comparisons cover in-memory editing with LF line endings. I/O,
debug integrity checks and alternate newline features are outside the pilot.

[Layout inference](src/sidecar/layout.rs) finds groups of public `usize`
constants re-exported from inline modules in a selected `mod.rs`.
Flux evaluates the original formulas in a separate 64-bit context before
checking the storage. Only the resulting capacities enter the JS program.
The pass supports primitive aliases and records of primitive fields. It
models the inline and heap representations of SmallVec using Cargo's
resolved `union` feature. A standalone expansion without Cargo metadata
uses the default representation. A private `SmallVec<[T; N]>` field with
a literal capacity and a direct SmallVec import becomes a `Vec<T>`.
The browser program cannot observe the inline capacity.

| Ropey 1.6.1 configuration | Maximum leaf bytes | Minimum leaf bytes | Maximum children | Minimum children |
| --- | ---: | ---: | ---: | ---: |
| Default SmallVec layout | 984 | 462 | 24 | 12 |
| SmallVec with `union` | 992 | 465 | 24 | 12 |

## Compile selected dependency code with a sidecar

A [sidecar](src/sidecar.rs) can select individual Rust items when a complete
module tree needs unsupported language features. It can also supply safe
implementations for operations that depend on native storage. Flux checks
the resulting module before emitting the reachable code.

| Directive | What it checks |
| --- | --- |
| `flux_items!`, `flux_methods!`, `flux_traits!` | Each requested item, inherent method or trait implementation must resolve uniquely in the named source file. |
| `flux_file!("file.rs", Trait, ...)` | Include direct data declarations, free functions, inherent implementations and every implementation of the requested traits. Each trait must match. |
| `flux_impl!("file.rs", Type, skip, ...)` | Copy all inherent implementations with their bounds. Each optional exclusion must name a unique method. |
| `#[flux_field(...)]` | The named field must have the expected Rust type before it can change. |
| `#[flux_replace(...)]` | Each replacement must match the original inherent method signature, including the receiver, safety and bounds. Parameter bindings can differ. |
| `#[flux_pattern(...)]`, `#[flux_omit_import(...)]` | Each selected method must contain exactly one occurrence of the specified pattern or top-level import. |
| `flux_storage!` | Check the private storage module and the bodies of its methods before deriving a safe representation. |

### Selecting individual files

Use `flux_file!` when a reviewed source file can share the adapter's
namespace. Declare child modules separately. A requested trait path must
match its spelling and type arguments in that file. Flux also keeps
explicit `Drop` implementations for the destructor check and preserves
manual `std::fmt::Debug` implementations. An unqualified `fmt::Debug`
requires `use std::fmt;`. Unsupported top-level items such as macro
invocations stop expansion. For files with more than one struct, use
`flux_items!` to target a field edit.

Flux retains unconditional private `std` and `core` imports and deduplicates
identical imports across selected files. At the top of a method it can
rebase `use crate::module::Name;` to `use self::Name;` when the selected
file `module.rs` supplies that struct or enum. Imports from a retained
child module keep their module path under `self`. Other paths still need
to resolve in the expanded module.

## Word loops and text measurements

In modules using alignment, [iterator analysis](src/words.rs) follows
single-use integer slice cursors through moves and reborrows. It reads
fixed-width groups directly from the backing slice when the loop only
indexes or measures each group. Bounds checks still apply. A group saved
for later use keeps the ordinary slice representation.

The [byte reduction pass](src/classify.rs) follows specialized MIR from
a function taking `&[u8]` or `&str` and returning `usize`. It recognizes
masked equality and inequality in scalar loops, `filter().count()` and
`map().sum()`. A packed implementation must count the same predicate in
the prefix, every word and the tail. For exact groups, the pass tracks
each word index and checks the remainder width. For variable batches,
the sum must come from that batch. Four 8-bit lanes can sum at most
63 words before the horizontal sum can overflow. A changed predicate,
duplicate word, side effect or unsupported branch keeps normal emission.

On raw bytes, the generated counter handles unaligned views and arbitrary
byte values. On valid UTF-8, counting non-continuation bytes gives the
scalar count. Counting four-byte leads gives the difference between UTF-16
length and scalar count. A guarded scan that skips the final three bytes
also works here because a valid four-byte lead cannot occur there. ASCII
matches use string search. The [registry test](registry.mjs) checks that
all three substitutions occur in `str_indices` and compares the resulting
operations with native Rust.

The [text pass](src/fusion.rs) shares UTF-8 measurements across direct
calls that take and return borrowed strings. In programs using alignment,
single-string measurements returning `usize` can share the encoding too.
As the builder consumes the input, a suffix can reuse the remaining bytes
of a large encoded string.
For windows that need both the bytes and the length, the encoder supplies
both in one pass. Equal UTF-8 and UTF-16 lengths prove that every scalar
is ASCII, so prefix and suffix slices can use checked offsets directly.
Each use checks the actual string. The cache lives for one call chain.
`char::encode_utf8` writes into the caller's buffer and returns a view of
the initialized bytes.

For direct modules, [measurement analysis](src/measure.rs) checks specialized
calls and iterator closures before reusing a result from an aligned
`fn(&str) -> usize`. Indirect calls, printing and unknown operations disable
reuse. Each synchronous export gets a fresh cache. It holds up to 32 input
strings of 128–4,096 UTF-16 units and stops looking up values after 32
consecutive misses. Returning or throwing releases the cache. Repetition
in the input can therefore have a large effect on open time.

### Compiling the Rust lexer

The [lexer comparison](lexer.mjs) uses
`rustc_lexer = { package = "ra-ap-rustc_lexer", version = "=0.186.0" }`.
Flux imports the crate's original root module, including the cursor,
token rules and Unicode version check. There is no lexer adapter.

The [Cargo policy](partition.mjs) selects the original Rust modules from
`unicode-ident` 1.0.27 and `unicode-properties` 0.1.5 with the emoji
feature. Flux compiles their lookup logic and tables directly. The
compiler has no built-in Unicode predicate generator. A single tail
call such as `unsafe { table.get_unchecked(index) }` on a slice with a
`usize` index uses a bounds-checked read in JavaScript. Mutable access
and unchecked ranges remain unsupported.

[Constant emission](src/types.rs) stores large shared lookup tables once
per module. Owned arrays keep independent storage. Byte tables use hex
pairs. Sorted, disjoint inclusive ranges use gaps, widths and payloads.
The [runtime](src/helpers.js) reconstructs the original arrays, including
gaps in the character space.

On the Cargo path, Flux compiles the portable Rust search loops from
`memchr`, including their closures, word reads and byte tails. This
path has no version or feature filter for byte search. The comparison
covers 2.8.3 and 2.8.4.

On the older linker path, those versions with the default std features opt into
[reference discovery](src/sidecar/automatic/reference.rs). The compiler
follows the crate's declared unit-test modules to find a unique helper
for the public re-exports. It checks signatures and compares the helper
bodies to the scalar Rust expressions in the public API documentation.
Renaming arguments or the closure parameter is allowed. Changing the
predicate or search direction fails the comparison. Matching requires
a closed comparison expression over a scalar slice using `position`,
`rposition`, `any` or `all`. Missing evidence or duplicate matches stop
the build.

This selects the six single-shot byte searches shipped in the crate's
reference module. The production implementation passes pointers across
functions and uses platform-specific loads. The lexer needs only
`memchr`. There are no handwritten Rust sidecar files in the automatic
dependency graph.

Flux's own `char` predicates for alphabetic, alphanumeric, numeric, lowercase
and uppercase characters use the tables from its embedded core library.
The compiler emits only the tables those calls need. This keeps the
results consistent with `char::UNICODE_VERSION` across JavaScript engines.

### Checking dependency updates

Signature checks detect source drift. They cannot establish semantic
equivalence. Run the [Ropey](ropey.mjs) and [lexer](lexer.mjs) comparisons
from this directory with the pinned dependencies and serde_json in the
Cargo cache. Each runs the generated JavaScript with WebAssembly disabled.
The lexer comparison covers five Unicode predicates on every
Unicode scalar and all six byte searches. It runs against memchr 2.8.4
by default. With `RXUI_FLUXC`, it also checks all six searches, iterator
counts and alternating forward and reverse iterator positions on subviews
at eight offsets. The older linker uses the portable reference implementation.
Use `--previous-memchr` to check 2.8.3. Check the expanded
source to investigate diagnostics.

```sh
node registry.mjs
node ropey.mjs
node ropey.mjs --union
node lexer.mjs
node lexer.mjs --previous-memchr
cargo run --release --locked -- --expand-crate /path/to/ropey/src/lib.rs
```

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
| `char`, `&str`, `String` | Unicode scalar number or string. UTF-8 byte length, UTF-16 iteration, character counting, whitespace, ASCII case, substring checks, splitting, comparison, cloning, push and clear. |
| `Vec<T>`, `&[T]`, `&mut [T]` | Arrays of supported values, including nested records and vectors. Read-only UTF-8 bytes use a typed array. Operations include rotation, `retain_mut`, `resize_with`, range indexing, `split_at_mut` and `splice` with an owned vector or array. |
| `VecDeque<T>` | Array with front and back operations. Inserting or removing at the front can take linear time. |
| `HashMap`, `BTreeMap` | JS Map. Supports lookup, insertion, removal, mutable entries, iteration and collection from pairs. |
| `HashSet`, `BTreeSet` | JS Set. Supports membership, insertion, removal and iteration. |
| `Rc<T>`, `Arc<T>` | Object with a `value` field. A clone aliases the object. `ptr_eq` compares its identity. |
| `Option<T>`, `Result<T, E>` | Option uses a payload or `null`. Result uses `[0, value]` or `[1, error]`. |
| Enum | A variant number or a tagged array with its fields. Copies detach mutable storage in the active variant. |
| Standard index ranges | `RangeBounds` yields included, excluded and unbounded endpoints. |
| Closures and function pointers | JavaScript functions. Captured writes reach the original binding. |
| Named record | Object with named properties. Pass the same object to actions. Mutable scalar, string and vector arguments use a cell such as `{ value: 0 }`. |

Map and set keys can be integers, booleans, characters and strings.
Hash collections require the default hasher. Do not rely on their iteration
order. Ordered collections sort keys on iteration using Rust ordering.
Cloning a collection clones its elements, preserving shared handles.

Both shared types use JavaScript garbage collection on one thread.
`make_mut` and `unwrap_or_clone` eagerly copy the payload because the JS
runtime cannot report unique ownership. They require a supported clone
without observable effects. Derived clones of records and enums qualify
when the fields they clone also pass this check. Nested shared handles
preserve identity. Reference counts, weak references, custom
destructors and synchronization across threads are unsupported.

JavaScript manages allocations. The generated code has no simulated Rust
heap or allocator. Arithmetic wraps at release widths. Checked indexing,
division by zero and signed division overflow throw a JavaScript
`RangeError`. There is no Rust unwinder. Library calls with observable
capacity, memory layout or pointer requirements are outside the adapter.
A vector splice consumes the owned replacement immediately. A lazy replacement iterator is unsupported.
Outside the storage patterns and immutable slice operations above, the
compiler rejects unsafe code and raw pointers. It also rejects custom destructors, arbitrary
trait objects, async functions, nested options, construction of `RefCell`, atomics and unsupported
library calls. Mutable subslices use fixed-length views. Indexed writes
reach the source array, including writes through a nested slice pattern.

Panic messages can differ for indexing or slicing. If a custom `Display`
implementation prints as a side effect, its output precedes the surrounding
formatted text in JavaScript. Compile and execute only trusted modules.
The experiment provides no sandbox.

The tests compare 748 caret moves with native Rust. They also cover wide
integers, UTF-8 and Unicode scalars, collection operations, traps, binding
signatures, invalid programs and changing reactive dependencies.

## Generated control flow

The [emitter](src/js.rs) inlines straight-line blocks, short branches and
shared returns. It forwards single-use variables after their last assignment
in a block. It records jump positions separately from the emitted source so
string literals cannot be interpreted as jumps.

The [layout pass](src/flow.rs) orders the remaining blocks in reverse
postorder. A forward jump exits a labeled block. A back edge continues a
loop. A jump at the end of a block disappears when control already flows
to the destination. Loops with entries into the middle of the body and
graphs with over 256 remaining blocks use the program-counter switch.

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
and 2 of 1,367 complete files. The current emitter handles **595 isolated
functions and 396 complete files**. The isolated count excludes `main`.
Extracting a function can remove required declarations. Flux reported
diagnostics for 1,521 of the isolated inputs.

All 396 emitted programs matched rustc on standard output and whether
the process succeeded. The survey uses `--bin` semantics for complete
files. It does not rewrite `main` or rely on its position in the file.
The test does not compare stderr or require identical error messages.
The largest file exclusions were unsafe code (408) and custom destructors
(111). These tests measure coverage of compiler fixtures. Application
coverage depends on which language and library features the application uses.
