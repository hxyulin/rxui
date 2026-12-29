# Hot reload

`rxui dev` builds an application, runs it, and applies your edits to the running process
when you save a file. Windows stay open, and entities keep their values. If an edit cannot
apply, it builds and starts the application again and says why.

It works on macOS on Apple silicon, and on x86-64 Linux with glibc. On other systems, the
command ends with a message.

## Running an application

[Install the CLI matching your RXUI version](guide.md#the-first-program). Then run `rxui dev` in your application directory.

The application needs no change. `rxui dev` turns on the `hot-reload` feature of `rxui`
for its own build. If your application gets `rxui` through another crate, give that crate
a feature for it, such as `hot-reload = ["rxui/hot-reload"]`, and pass
`--features ui-kit/hot-reload`. The options are those of `cargo run`:

```sh
rxui dev -p my-app --example small --features extra -- --open file.txt
```

Everything after `--` goes to the application. Ctrl+C ends both. After a compile error,
the application keeps running with its last good code, and the next good save applies.

```text
rxui: building my-app
rxui: running, built in 4.6 s
rxui: reloaded in 652 ms (src/lib.rs)
rxui: restarting: the fields of `my_app::Item` changed
```

These are the medians of 12 edits of a text, from saving the file:

| Application | macOS, Apple silicon: until the views are built | Linux, x86-64 with 32 threads: until the frame is sent |
| --- | --- | --- |
| Small, 30 lines | 0.45 s (0.43 to 0.57) | 0.19 s (0.18 to 0.19) |
| The dashboard and the controls of the examples, 780 lines | 0.90 s (0.78 to 1.31) | 0.38 s (0.37 to 0.39) |

The first two edits after the start are slower and do not count here. The time in the message starts
when `rxui dev` notices the edit, about 0.03 to 0.05 s after saving. It ends when all views are built.

## What an edit changes

| Edit | Result |
| --- | --- |
| `View::build`, parts, rows, controls of your own, canvases, and what they call | Shown at once |
| Listeners, bindings and commands of elements | The new ones, because `build` gives them again |
| Handlers of an entity: `on_change`, `sender`, `after`, `listener`, `on_close_request`, and the end of `spawn` | The new code, also in entities from before the edit. See the [limits](#limits) |
| `derive`, `derive_list` and `derive_list_by` | The new code. All derived values are computed again |
| New views, and views or windows opened later | Work, and later edits to them too |
| `src/lib.rs` beside `src/main.rs`, and other crates of the workspace | Shown at once |
| Generic and inlined functions | Shown at once |
| Code that only runs at the start, such as `main`, the menus and `App::texts`, or a constructor that only `main` calls | Restart |
| Fields, variants or their types, in a view or anywhere inside it, such as `Item` in a `Vec<Item>` | Restart |
| Methods added to a trait that has trait objects | Restart |
| A method that existing trait objects call, such as one of a `RowSource` | Restart if only code from the start makes such objects. Otherwise it applies to new objects, and a message names the method |
| `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`, the toolchain file, build scripts and the files they watch, macro crates | Restart |
| `rxui` itself, and the crates it uses, if they have a path | Restart |
| A `.rs` file that no crate uses | A message says so |

If `build` or a part panics, its old elements stay with their old functions, and a message says so.
What is around it is new. The next good edit repairs it.

## What stays

- Everything in entities: fields, values, lists and selections. Statics and thread-locals stay too,
  including a `LazyLock` or `OnceLock`. One starts again when an edit changes its type or first value,
  and a message names it.
- Elements that are found again, with their focus, scroll offset, text selection and undo steps. An
  element is found by its place, its kind and its key, as in a [part](state.md) that runs again.
- What `ui.keep` keeps, by its key and type.
- The state of controls from `ui.add`, also if their lines move. A control without a key goes on as the
  one that had its place among the controls of the same type. So a new slider before another one takes
  its state. `ui.add_keyed` avoids that.
- Open popups and dialogs, and what is in them.
- Movables and the panels of a dock, also while nothing shows them. They are then built again when
  they are shown next.
- The contents of rows, if their template gets other elements. The first row in sight stays where it is.

A restart begins with nothing of this.

## Limits

- A list that `build` makes itself, as `ui.each_by` and `derive_list_by` in `build` do, has new rows after
  each edit. Their focus and state go. A list in a field of the view does not have this problem.
- If the template of a row gets other elements, a row outside of the visible area does not stay. It
  usually does while it has the focus or an open popup.
- A handler of an entity keeps its old code if it captures something else than before, or if its function
  has another number of closures than before. The compiler numbers the closures of a function, and
  these numbers name the handlers. A message names the function. If only code from the start leads to
  the handler, the application restarts instead.
- Two handlers in one function that capture the same types under the same names change places in
  running entities if an edit swaps them.
- Futures and jobs that run keep their old code until they end. The same is true of function pointers
  and boxed closures in fields. `rxui dev` only notices this if nothing but code from the start leads to
  that code. Then it restarts the application.
- Types are compared by their debug information: size, fields, offsets and variants. A
  change of meaning without a change of shape, such as a number that now counts seconds
  instead of minutes, is not visible there.
- A `static mut` starts again with each patch, and a message names it. With an
  `opt-level` above 0, so do most other statics that the changed crates define. Such code
  reads the static directly, which only works inside of one library.
- On Linux, a thread-local can also start again if optimized code finds it together with
  one that is new. The message names it.
- On Linux, `rxui dev` needs a C compiler as the linker, which is the default. It works
  with rust-lld, LLD, GNU ld, mold and wild. An application with a static libc cannot
  load code.
- On Linux, the build of `rxui dev` always puts debug information into the executable,
  whatever `split-debuginfo` says. The executable of a small application has 600 MB.
- Only the debug profile reloads. `subsecond`, which redirects the calls, does nothing
  without `debug_assertions`.
- Each patch stays in memory until the application ends.
- C and other foreign code only changes through its build script, with a restart.

## How it works

The first build is an ordinary `cargo build` with a profile named `rxui-dev`, in its own
directory below `target`, so `cargo build` and `cargo test` keep their files. `rxui`
stands in for rustc during this build and records the command of each crate that has a
path. A `RUSTC_WRAPPER`, `RUSTC_WORKSPACE_WRAPPER` or `build.rustc-wrapper` of your own
still runs.

After an edit, `rxui dev` repeats the recorded commands for the changed crates and those
that use them. It compares the types in the old and the new debug information, links the
new object files into a library, and tells the application to load it. The
[`subsecond`](https://docs.rs/subsecond) crate then leads the calls of `build`
and of handlers to the new code.

RXUI then builds the views of all windows again. A view, a part and the content of a popup each
collect their new elements, functions and followers first. Only then these replace the old ones.

A replaced function gets what the old one captured. So `rxui dev` also compares what it captured, in the
debug information, and never replaces it if something differs.

A patch does not contain the addresses of the running process when rustc compiles it. So
`rxui dev` changes the references in the object files before it links them. On macOS, the
linker makes a table of the addresses. On Linux, `rxui dev` makes the table itself, and
small functions that find thread-locals: those of the executable have a fixed distance
from the thread pointer, and those of an earlier patch have an entry that the loader
filled in. If it finds a kind of reference that it does not know, the application
restarts.

The application takes code only from the `rxui dev` that started it. The two share a
socket without a name, which no other process can open. When `rxui dev` ends, the
application exits. Leave the `hot-reload` feature out of the builds you ship.
