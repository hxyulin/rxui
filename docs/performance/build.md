# Build time and binary size

Recorded on 2026-12-24 at `da040ec`, on an Apple M5 Max with 18 CPUs and 128 GB, macOS 27.2
and Rust 1.100.1. Windows and Linux were not measured.

- A clean build of a minimal native application takes 16 seconds in debug and 22 seconds
  in release.
- After an edit to a view, a debug build takes 0.6 to 1.0 seconds.
- After the same edit, a release build takes 3.8 seconds, plus 2.5 seconds for each
  further type of window root view.
- The minimal application is 13.0 MB. Thin LTO, one codegen unit and stripping bring it
  to 9.0 MB.

## How it was measured

Builds used `cargo` without a compiler cache. Clean builds started from an empty target
directory on a RAM disk. One build ran at a time. Tables give the median, the range in
parentheses and the number of runs. The load average was between 1 and 11, because
other programs were running. File sizes are in MB of 1,000,000 bytes.

The applications were separate crates that depend on RXUI with `native`:

- `min` is the counter from the README. `dash` is `dashboard_window.rs`.
- `r1`, `r2`, `r4` and `r8` have 1 to 8 windows, each with its own root view type. Each
  view is a small form with five listeners. `r1k16` and `r8k16` add 16 child view types.
- `s1`, `s8` and `s8k16` have the same views. A separate crate opens every window
  with one root view type, and the application's view is its child.

The view edit adds or removes a button with a listener. Raw data:
[clean builds](build/clean.csv), [rebuilds](build/incremental.csv) and
[frame times](build/frames.csv). The first two debug repeats of each view edit warm the
incremental cache, and the tables leave them out.

## Clean builds

| Application `min` | Time (s) | CPU time (s) |
| --- | --- | --- |
| Debug | 16.1 (15.9–16.6), 3 runs | 84 |
| Release | 22.0 (21.6–22.4), 3 runs | 208 |

The slowest crates, from `cargo build --timings`. Times overlap, because crates build in
parallel.

| Crate | Debug (s) | Release (s) | Comes from |
| --- | --- | --- | --- |
| `read-fonts` 0.47 and 0.37 | 4.5 and 2.2 | 7.0 and 4.3 | `rendering`, text |
| `naga` | 3.1 | 5.7 | `rendering`, wgpu |
| `wgpu-core` | 2.8 | 5.1 | `rendering`, wgpu |
| `rxui` | 4.2 | 4.2 | |
| the application | 1.7 | 3.8 | |
| `skrifa` 0.50 and 0.40 | 1.3 and 1.1 | 2.5 and 2.1 | `rendering`, text |
| `swash` | 1.0 | 2.7 | `rendering`, text |
| `wgpu-hal` | 1.0 | 2.5 | `rendering`, wgpu |
| `rxui-draw` | 1.8 | 2.1 | `rendering` |
| `harfrust` | 1.1 | 2.1 | `rendering`, text |
| `objc2-app-kit`, `objc2-foundation`, two versions each | 0.9 to 1.5 | up to 1.7 | `native` |

`read-fonts` and `skrifa` build twice. `swash` 0.2.11 uses the newer versions.
`cosmic-text` 0.19 and its `harfrust` 0.5 use the older ones. The AppKit bindings
build twice because `winit` 0.30 and `accesskit_macos` use version 0.2. RXUI cannot
remove either duplicate until those crates update.

## Rebuilds after an edit

### In a view of the application

| Application | Debug (s) | Release (s) |
| --- | --- | --- |
| `min` | 0.64 (0.63–0.64), 6 runs | 3.76 (3.76–3.78), 3 runs |
| `dash` | 0.68 (0.67–0.70), 6 runs | 3.86 (3.86–3.86), 3 runs |
| `r1` | 0.63 (0.63–0.64), 6 runs | |
| `r2` | | 6.22, 1 run |
| `r4` | | 11.16, 1 run |
| `r8` | 0.86 (0.85–0.86), 6 runs | 21.03, 1 run |
| `r1k16` | 0.75 (0.74–0.75), 5 runs | |
| `r8k16` | 0.95 (0.94–0.96), 5 runs | 21.12, 1 run |
| `s1` | 0.54 (0.54–0.55), 6 runs | 1.05 (1.04–1.05), 3 runs |
| `s8` | 0.60 (0.59–0.62), 6 runs | 1.15 (1.14–1.15), 3 runs |
| `s8k16` | 0.70 (0.70–0.70), 5 runs | 1.69, 1 run |
| `gallery` in this workspace | 0.97 (0.97–0.97), 5 runs | |
| `dashboard_window` in this workspace | 0.68 (0.68–0.69), 5 runs | |

`cargo check` took 0.15 seconds.

A release build has no incremental cache, so it compiles `Ui<T>` again for every root
view type. That work ran on about two of the 18 CPUs: `r8` used 43 seconds of CPU time
in 21 seconds. More CPUs do not help.

### In RXUI

| Edited file | `dash`, debug (s), 4 runs | `dash`, release (s), 2 runs |
| --- | --- | --- |
| `ui.rs`, a method of `Ui<T>` | 1.51 (1.51–1.52) | 7.82 (7.81–7.82) |
| `theme.rs` | 1.30 (1.29–1.30) | 7.83 (7.82–7.83) |
| `rxui-draw`, `pass.rs` | 1.62 (1.61–1.62) | 9.02 (8.98–9.02) |

### Debug profile of the application

| Setting | Clean build of `dash` (s), 3 runs | View edit (s), 4 runs | Target directory |
| --- | --- | --- | --- |
| Default | 16.2 (15.8–16.4) | 0.69 (0.68–0.69) | 2.1 GB |
| `debug = false` for dependencies | 14.3 (14.0–14.8) | 0.68 (0.68–0.69) | 1.0 GB |
| `debug = "line-tables-only"` | 13.8 (13.7–13.9) | 0.58 (0.58–0.59) | 1.4 GB |

## Release profiles

Clean build time is for `min`. Rows without a range ran once. The `dash` rebuild also
ran once. Frame time is the CPU time per frame of the `workspace` scenario in the
`dashboard` benchmark, p50 over 300 frames, as the median of six alternating runs.
Stripping does not change the code, so stripped rows use the frame time of the same
profile without it.

| Profile | `min` (MB) | `dash` (MB) | `gallery` (MB) | Clean build (s) | Rebuild `dash` (s) | Frame CPU (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| Default | 13.0 | 13.6 | 14.3 | 21.3 (21.1–21.6) | 3.9 | 2.13 (2.13–2.16) |
| `strip` | 10.2 | 10.7 | 11.2 | 22.1 (21.9–22.5) | 3.9 | 2.13 |
| `lto = "thin"` | 13.1 | 13.8 | | 21.7 (21.7–22.7) | 7.1 | 2.15 (2.15–2.16) |
| `codegen-units = 1` | 10.7 | 11.2 | | 34.3 (34.3–35.6) | 8.9 | 2.13 (2.12–2.14) |
| thin LTO, 1 unit, `strip` | 9.0 | 9.4 | 9.9 | 33.8 (33.8–33.9) | 12.7 | 2.07 (2.07–2.08) |
| fat LTO | 10.0 | 10.4 | | 54.7 | 41.0 | |
| fat LTO, 1 unit, `strip` | 7.9 | 8.3 | 8.8 | 57.6 (57.6–57.6) | 38.3 | 2.06 (2.06–2.07) |
| `strip`, `panic = "abort"` | 8.2 | 8.6 | | 21.4 | 3.6 | |
| thin LTO, 1 unit, `strip`, abort | 7.8 | 8.1 | | 31.4 | 11.9 | see below |
| fat LTO, 1 unit, `strip`, abort | 6.9 | 7.2 | | 54.9 | 36.9 | |
| `opt-level = "s"`, `strip` | 10.0 | 10.5 | | 19.2 | 3.1 | 2.82 (2.81–2.84) |
| `"s"`, fat LTO, 1 unit, `strip` | 6.3 | 6.6 | 7.0 | 46.1 | 29.1 | 2.56 (2.55–2.65) |
| `"s"`, fat LTO, 1 unit, `strip`, abort | 5.3 | 5.6 | | 43.3 | 27.4 | |

- `opt-level = "s"` costs 20 to 32% more CPU time per frame. Without LTO it saves only 2%
  of the size.
- `panic = "abort"` took 4% less CPU time per frame than thin LTO with one unit alone, in
  a separate comparison of five runs: 2.04 (2.04–2.06) against 2.13 (2.13–2.16) ms.
- The repository has no repeatable startup benchmark, so startup was not measured.

### What `panic = "abort"` loses

A test application started a background task that panics. With the default profile, the
completion callback received `Err(TaskError::Panicked(..))` and the application went
on. With `panic = "abort"`, the process ended with exit code 134. Blocking jobs behaved
the same way. File and message dialogs also catch panics of their backend, and
lose that too. The panic message still reaches standard error.

### Browser

Sizes in MB of `web_canvas`. Compressed sizes matter most, because a server sends those.
A panic always aborts on this target.

| Profile | After `wasm-bindgen` | gzip | brotli | Build (s), 1 run |
| --- | --- | --- | --- | --- |
| Default | 5.22 | 1.68 | 1.19 | 20.0 |
| thin LTO, 1 unit | 4.79 | 1.64 | 1.18 | 27.1 |
| fat LTO, 1 unit | 4.62 | 1.59 | 1.16 | 36.9 |
| `"s"`, fat LTO, 1 unit | 3.92 | 1.38 | 1.03 | 30.6 |
| Default, then `wasm-opt -O3` | 3.89 | 1.55 | 1.15 | 20.0 + 3.1 |
| fat LTO, 1 unit, then `wasm-opt -O3` | 3.79 | 1.51 | 1.12 | 36.9 + 2.9 |
| `"s"`, fat LTO, 1 unit, then `wasm-opt -Os` | 3.06 | 1.29 | 0.99 | 30.6 + 1.3 |

`strip = true` makes `wasm-bindgen` warn that it cannot see the enabled Wasm
features. Use `wasm-opt` instead. Frame time in a browser was not measured.

## What fills the binary

`dash` with the default profile has 7.2 MiB of code. `cargo bloat` assigns it to
crates as follows. The assignment of generic code is a guess.

| Crate | Code (KiB) | Share |
| --- | --- | --- |
| `naga` | 1,230 | 17% |
| `std` | 1,130 | 15% |
| `rxui` | 1,020 | 15% |
| `wgpu_core` | 978 | 13% |
| `harfrust` | 374 | 5% |
| `rxui_draw` | 365 | 5% |
| `skrifa` | 253 | 3% |
| `read_fonts` | 195 | 3% |
| `wgpu_hal` | 188 | 3% |
| `swash` | 187 | 3% |

The largest functions are Taffy's grid track sizing (55 KiB), `swash`'s bitmap resize
(47 KiB) and `naga`'s Metal writer (41 KiB). The largest RXUI function is
`Ui::prepare_content` at 22 KiB.

### Code for each view type

`Ui<T>` is generic over the root view of a window. Child views do not create another
`Ui<T>`.

| Per view type | Functions | Code | Stripped file |
| --- | --- | --- | --- |
| Root view of a window | 336 | 305 KiB | 316 KB, or 151 KB with thin LTO and one unit |
| Child view | 59 | 17 KiB | |

In `r8`, code that depends on a root view type takes 2,436 of 9,151 KiB: 2,685 function
instances of 441 functions. Of these, 2,193 instances and 1,781 KiB are methods of
`Ui<T>`. The rest is mostly `UiPainter` (402 KiB) and `AccessKitTree` (157 KiB), whose
methods take `&Ui<T>`. The table divides by eight and includes the view's own code. The
functions with the most code across the eight types:

| Function | KiB |
| --- | --- |
| `Ui::prepare_content` | 174 |
| `UiPainter::paint_placement` | 147 |
| `AccessKitTree::update` | 115 |
| `Ui::reconcile` | 109 |
| `UiPainter::prepare` | 94 |
| `UiPainter::prepare_composition` | 87 |
| `Ui::text_input` | 86 |
| `Ui::key` | 79 |
| `Ui::resolve_subtree` | 72 |
| `Ui::pointer` | 70 |

No single function dominates, so moving a few of them out gains little.

### What moving `Ui<T>` out of the generic part would save

11,000 lines in 467 functions are in `impl<T: View> Ui<T>` blocks. They use `T` only
through the `owner` field, in about 18 places. Child views already run through the
object-safe `MountedView` trait, which has the mount identity, the dirty check and the
evaluation. `Ui<T>` could keep `entity()` and wrap a part without generics.

The `s` applications show the effect without a change to RXUI, because `Ui<T>`
is then compiled once, outside the application.

| | Now | One root view type |
| --- | --- | --- |
| View edit, one window, debug | 0.63 s | 0.54 s |
| View edit, one window, release | 3.8 s | 1.05 s |
| View edit, eight windows, release | 21.0 s | 1.15 s |
| The same with thin LTO, one unit, `strip` | 44.8 s | 8.6 s |
| Stripped size, one window | 10.5 MB | 10.7 MB |
| Stripped size, eight windows | 12.7 MB | 10.9 MB |
| The same with thin LTO and one unit | 10.3 MB | 9.5 MB |
| LLVM IR lines in the application, one window | 372,000 | 125,000 |

An application with one window gains build time, but no size.

`Application::run` has a smaller copy of the problem. The native host is generic over
the closure passed to `run`, about 72 KiB. A trial that boxed the closure in four lines
reduced the release edit of `s1` from 1.05 to 0.53 seconds and the debug edit from
0.54 to 0.45 seconds. Without the change to `Ui<T>` it saves about 0.1 seconds in
release and 0.02 in debug.

## Cost of each feature

A small `native` application that turns on one feature and calls it. The release size
is stripped.

| Feature | Added size, release (MB) | Debug clean build (s), 3 runs |
| --- | --- | --- |
| `native` alone | 10.22 in total | 16.0 (16.0–16.5) |
| `native-docking` | 0.14 | 16.1 (16.1–16.2) |
| `native-dialogs` | 0.21 | 16.2 (16.2–16.2) |
| `native-menus` | 0.33 | 16.2 (16.2–16.4) |
| `desktop-services` | 0.09 | 16.1 (16.1–16.2) |
| `image-decoding` | 0.70 | 16.3 (16.3–16.4) |
| `devtools` | 1.96 | 17.8 (17.7–17.9) |
| `gles` | 0 on macOS | 16.0 (16.0–16.1) |

One release build of each took 21.5 to 23.4 seconds, and 25.3 seconds with `devtools`.
Enable `devtools` only for development.

The library alone, without `native`, as a clean debug build with three runs each:

| Features | Time (s) | Crates |
| --- | --- | --- |
| none | 0.3 (0.3–0.3) | |
| `tasks` | 0.8 (0.8–1.1) | 17 |
| `layout` | 3.6 (3.6–3.9) | 9 |
| `accessibility` | 3.6 (3.6–3.7) | 11 |
| `image-decoding` | 5.0 (5.0–5.2) | 28 |
| `devtools` | 5.2 (5.2–5.8) | 24 |
| `rendering` | 12.6 (12.6–13.3) | 108 |
| `native` | not measured alone | 150 |

## The `__eh_frame` linker warning

Linking the `rxui` unit tests on macOS prints:

```text
ld: __eh_frame section too large (max 16MB) to encode dwarf unwind offsets in compact
unwind table, performance of exception handling might be affected
```

The tests define 199 root view types. Code generic over them takes 80 of the 109 MiB of
code, and the unwind data grows with it to 24.8 MiB. Each entry of the compact
unwind table has 24 bits for a position in that data. 179,274 of about 528,000 functions
lie past the limit and have no position. When a panic passes such a function, the
unwinder has to search for its entry. By the linker's text this affects speed, not the
result. The slowdown was not measured.

Applications are far from the limit:

| Build | `__eh_frame` |
| --- | --- |
| `r1`, debug | 4.9 MiB |
| `r8`, debug | 6.0 MiB |
| `r8`, release | 1.0 MiB |

At 0.15 MiB for each root view type, a debug build of this kind would reach 16 MiB
at about 70 types. No measured release build comes near it, and none of its functions
lacks a position. Compiling `Ui<T>` once would remove the cause.
