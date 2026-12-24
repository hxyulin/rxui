# Hot reload

`rxui dev` builds an application, runs it, and applies your edits to the running process
when you save a file. Windows stay open and entities keep their values. If an edit cannot
apply, it builds and starts the application again and says why.

It works on macOS on Apple silicon, and on x86-64 Linux with glibc. On other systems, the
command ends with a message.

## Running an application

```sh
cargo install rxui-cli
cd my-app
rxui dev
```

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

On an Apple silicon Mac, an edit took 0.5 to 0.8 s from saving to the evaluated view in a
small application of two crates, and 0.8 to 0.9 s in the gallery example. These are
medians of 12 saves. The slowest save took 1.9 s.

On a Linux workstation with 32 threads, the medians of 12 saves were 0.4 s in a small
application of two crates and 0.7 s in the gallery example. The slowest of these saves
took 0.7 s. The first save after the start is slower, up to 2 s in the gallery.

## What an edit changes

| Edit | Result |
| --- | --- |
| Code in `View::view`, and functions it calls | Shown at once |
| Listeners made in a view | New behavior, because the view is evaluated again |
| New view types, and views or windows opened later | Work, and later edits to them too |
| `src/lib.rs` beside `src/main.rs`, and other crates of the workspace | Shown at once |
| Generic and inlined functions | Shown at once |
| Code that only runs at the start, such as `main`, or a constructor that only `main` calls | Restart |
| Fields, variants or their types, in an entity or anywhere inside it, such as `Item` in a `Vec<Item>` | Restart |
| Methods added to a trait that has trait objects | Restart |
| A method that existing trait objects call | Restart if only code from the start makes such objects. Otherwise it applies to new objects, and a message names the method |
| `Cargo.toml`, `Cargo.lock`, `.cargo/config.toml`, the toolchain file, build scripts and the files they watch, macro crates | Restart |
| `rxui` itself, and the crates it uses, if they have a path | Restart |
| A `.rs` file that no crate uses | A message says so |

## What keeps its value

- Entities, focus, scroll positions and the contents of inputs stay.
- Statics and thread-locals stay, including a `LazyLock` or `OnceLock`. One starts again
  when an edit changes its type or first value, and a message names it.
- `ViewContext::use_state` finds its value by the place of the call. It starts again when
  an edit moves the call to another line.

After a restart, everything starts again.

## Limits

- Running tasks, observers and commands registered earlier keep their old code. `rxui dev`
  only notices this if nothing but code from the start leads to that code. The same is
  true of function pointers in entities.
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
[`subsecond`](https://docs.rs/subsecond) crate then leads the calls of views to the new
code, and RXUI evaluates every view again.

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
