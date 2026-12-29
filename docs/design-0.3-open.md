# What is open in RXUI 0.3

Part of the [0.3 design](design-0.3.md). `crates/rxui-core` and `crates/rxui` are RXUI 0.3. This page lists what 0.2 had
and 0.3 does not have yet. All paths of code are on the branch `main`, and
`git show main:<path>` reads them.

## Before a release candidate

1. Follow the [migration guide](migrating-to-0.3.md) for an existing app or the [starter guide](guide.md)
   for a new app. Exercise keyboard navigation, the text editor and file opening on each target desktop.
2. Run the [workspace checks](../CONTRIBUTING.md#validate-a-change), including Chromium on CPU, WebGL2 and WebGPU.
   On a Mac run `cargo test -p rxui --features wgpu --test metal_webgpu -- --ignored --test-threads=1`
   to compare native backends and test device recovery.
3. Run the [release budgets](performance/frames-0.3.md#release-budgets) on Apple Silicon.
   [Rehearse packaging](../CONTRIBUTING.md) on macOS and Linux.
4. Keep Windows marked experimental pending a native run. Wine exercises the Windows build.
   Test with screen readers on real desktops. Wayland file drops remain unsupported.

## Tools

[Hot reload](hot-reload.md), the [inspector](inspector.md) and the [command](devtools-cli.md) are back. These parts of
the [design](design-0.3-tools.md) are missing:

| Missing | Why |
| --- | --- |
| Edits without a compiler | They wait for the macro `ui!` |
| Pages for the scene and the memory, `rxui memory` | They come after 0.3.0 |
| `rxui profile`, and a value or view that took the time of a frame | They come after 0.3.0 |
| Changing a value from the inspector or with `rxui set` | A value has no way to read its type from text yet |
| A button that opens the editor | The inspector does not know the editor |
| Parts that ran often without a difference, and rows made again because their keys change, as problems | The details of an element count such runs already |
| Check the 1% idle cost goal across more workloads | The [400-label CPU frame](performance/frames-0.3.md#closed-inspector-on-axiom) meets it. Single-label frames need finer measurements |

## Systems

| Missing | Code on `main` |
| --- | --- |
| A test of [windows on Microsoft Windows](design-0.3-windows.md). Hot reload, the connection of the inspector and pictures of a decoder without a copy are missing there | `crates/rxui-host/`, `crates/rxui/src/native/` |
| GLES (`gles`) | None is planned. The CPU backend is the answer for a weak GPU |

## Behavior

The 962 tests of the crate `rxui` 0.2 were compared by topic with those of 0.3. This was done by their names, and by
their code where a name had no match. "Added" is a test that 0.3 did not have, in the files `src/tests/kept.rs` of
both crates or beside the others of its topic. "Missing" is described below the table.

| Topic | Tests | In 0.3 | Changed on purpose | Added | Missing |
| --- | ---: | --- | --- | --- | --- |
| State, parts and updates | 62 | Covered | Values in place of dependencies of a view. A plain field needs `cx.notify()` | A new size of the window runs no part | |
| Elements and drawing | 103 | Covered, with other tests for pixels | Opacity goes to each element, not to a group. [Custom GPU work](images.md#a-wgpu-viewport-inside-a-desktop-window) renders offscreen | A press on an element that goes | |
| Tasks | 33 | Covered | One queue with a limit of time | | |
| Layout and containers | 64 | Covered where it is not flexbox | No flexbox, no borders in the layout | Equal-column grids and dividers | |
| Pointer, focus and dragging | 63 | Covered | A click ends at its control. A disabled element can keep the focus. Pinch on macOS and WebCanvas | The other buttons, double clicks, order of the focus, rings, held keys | |
| Text input | 53 | Covered | `Movable` keeps the state of an input in another window. A composition goes on if the text changes elsewhere | Pasting, Enter during a composition, characters of several parts, [editors of the application](editors.md) | |
| Text | 26 | Covered for one line, wrapping and links | | | |
| Scrolling and lists | 49 | Covered | A gesture stays in its area. No smooth steps of the wheel | Content that gets smaller, areas in areas, `on_wheel` | |
| Scroll bars and splits | 13 | Covered | The core draws the bars, and they are no elements | A split in too little room | |
| Theme, animation, icons, images | 86 | Covered | One theme for a window, springs only. A new theme and popups have no transition | Density of the controls, `Image::crop` | |
| Popups, dialogs, commands, menus | 59 | Covered | No sequences of keys. A hover card opens only by the pointer | Page behind a dialog, places at the edge, a card in a popup, a [menu bar in the window](controls.md#the-menu-bar) | |
| Other controls | 104 | Covered | Options have the type of the application. A combobox has no list without a popup | Choice of a long select, a toolbar with other items, errors, an empty table, vertical toolbars, reordering by key | |
| Docking | 70 | Covered | A bar stops at the least size and pushes no other one. Tabs without room go into a menu | | |
| Accessibility | 38 | Covered on macOS, Linux and in browsers | | Disabled elements, very long characters | |
| Windows and system | 51 | Covered on macOS and Linux | Requests go through `WindowHandle` and `Cx` | | A test on Windows |
| Browser | 22 | Covered, with the browser check | | | |
| Helper for tests | 12 | Covered | | `TestUi::clipped_controls` | |
| Inspector, connection, hot reload | 54 | Covered | The inspector is a window of its own, and no overlay | F6 and Escape between the inspector and the content | |

The comparison found three mistakes, which are corrected:

- A double click on the edge between two rows opened the second one.
- A select with many options opened at its first one, and not at its choice.
- A toolbar kept the width of an item in its menu after the item changed.

The buttons "back" and "forward" of a mouse are new as `PointerButton::Back` and `PointerButton::Forward`.

## Documents

- The README has no chart of the [comparison with other frameworks](performance/native-comparison.md), because the
  numbers of macOS are missing.
