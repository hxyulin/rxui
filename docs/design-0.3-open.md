# What is open in RXUI 0.3

Part of the [0.3 design](design-0.3.md). `crates/rxui-core` and `crates/rxui` are RXUI 0.3. This page lists what 0.2 had
and 0.3 does not have yet. All paths of code are on the branch `main`, and
`git show main:<path>` reads them.

## Tools

They are [designed](design-0.3-tools.md) and not built. Each of them comes back with its feature. [Hot
reload](hot-reload.md) is back, except for edits without a compiler. Those wait for the macro `ui!`.

| Tool | Code on `main` | What can move |
| --- | --- | --- |
| Inspector in the window (`devtools`) | `crates/rxui/src/inspector.rs`, `inspector_panel.rs`, `inspector_panel/`, `inspection.rs`, with `inspector_tests.rs` and `inspection_tests.rs` | The questions it answers. The panel is a view of 0.2 |
| Connection for the command (`devtools`) | `crates/rxui/src/native/devtools.rs`, `native/devtools/`, `tests/native_devtools.rs` | Protocol, sessions and server, almost unchanged |
| Cost of the inspector | `crates/rxui/benches/inspector.rs` | The question |

`crates/rxui-cli` is still in the workspace, with its version 0.2.0. It compiles alone and its tests run. `rxui dev`
works with applications that use RXUI 0.3. The other commands work with 0.2, and an application with 0.3 has
nothing that they can connect to.

## Systems

| Missing | Code on `main` |
| --- | --- |
| Windows of Microsoft Windows | `crates/rxui-host/`, `crates/rxui/src/native/`, and `native/menu_backend/windows.rs` for menus. The crate compiles there, without `App` |
| GLES (`gles`) | None is planned. The CPU backend is the answer for a weak GPU |

## Behavior

The 962 tests of the crate `rxui` 0.2 were compared by topic with those of 0.3. This was done by their names, and by
their code where a name had no match. "Added" is a test that 0.3 did not have, in the files `src/tests/kept.rs` of
both crates or beside the others of its topic. "Missing" is described below the table.

| Topic | Tests | In 0.3 | Changed on purpose | Added | Missing |
| --- | ---: | --- | --- | --- | --- |
| State, parts and updates | 62 | Covered | Values in place of dependencies of a view. A plain field needs `cx.notify()` | A new size of the window runs no part | |
| Elements and drawing | 103 | Covered, with other tests for pixels | Opacity goes to each element, not to a group. No own pipelines inside of a view | A press on an element that goes | Round clips |
| Tasks | 33 | Covered | One queue with a limit of time | | |
| Layout and containers | 64 | Covered where it is not flexbox | No flexbox, no borders in the layout | | Baselines, `grid`, the place of an element |
| Pointer, focus and dragging | 63 | Covered | A click ends at its control. A disabled element can keep the focus. No pinch | The other buttons, double clicks, order of the focus, rings, held keys | An element that Tab leaves out |
| Text input | 53 | Covered | `Movable` keeps the state of an input in another window. A composition goes on if the text changes elsewhere | Pasting, Enter during a composition, characters of several parts | Input for own editors |
| Text | 26 | Covered for one line, wrapping and links | | | A largest number of lines, and an ellipsis at the start or in the middle |
| Scrolling and lists | 49 | Covered | A gesture stays in its area. No smooth steps of the wheel | Content that gets smaller, areas in areas, `on_wheel` | |
| Scroll bars and splits | 13 | Covered | The core draws the bars, and they are no elements | A split in too little room | |
| Theme, animation, icons, images | 86 | Covered | One theme for a window, springs only. A new theme and popups have no transition | Density of the controls | A part of an image, the accent of the system |
| Popups, dialogs, commands, menus | 59 | Covered | No sequences of keys. A hover card opens only by the pointer | Page behind a dialog, places at the edge, a card in a popup | A menu bar in the window, order of dialog buttons |
| Other controls | 104 | Covered | Options have the type of the application. A combobox has no list without a popup | Choice of a long select, a toolbar with other items, errors, an empty table | Vertical toolbars, moving columns, an error at the input of a number field |
| Docking | 70 | Covered | A bar stops at the least size and pushes no other one. Tabs without room go into a menu | | |
| Accessibility | 38 | Covered on macOS, Linux and in browsers | | Disabled elements, very long characters | |
| Windows and system | 51 | Covered on macOS and Linux | Requests go through `WindowHandle` and `Cx` | | Windows |
| Browser | 22 | Covered, with the browser check | | | |
| Helper for tests | 12 | Covered | | | A search for controls that no scrolling can show |
| Inspector, connection, hot reload | 54 | Hot reload covered | | | The [tools](#tools) |

The comparison found three mistakes, which are corrected:

- A double click on the edge between two rows opened the second one.
- A select with many options opened at its first one, and not at its choice.
- A toolbar kept the width of an item in its menu after the item changed.

The buttons "back" and "forward" of a mouse are new as `PointerButton::Back` and `PointerButton::Forward`.

What is missing, and not designed on another page:

| Missing | Today |
| --- | --- |
| `clip()` and scroll areas that cut at round corners | They cut at a rectangle. A picture in a round box covers its corners |
| `max_lines` for a label, with an ellipsis in the last line | A label has one line, or as many as it needs |
| An ellipsis at the start or in the middle, for paths | It is at the end |
| Children of a row on one baseline | `Align` has start, center and end |
| The place of an element, for the application | `ElementRef` can only focus and reveal. Listeners get the place in their element |
| An element with a focus that Tab leaves out | `focusable` means both |
| A part of an image | The application makes another image |
| A theme from the accent color of the system | `SystemSettings::accent_color` and `Theme::generate` exist. The application has to connect them |
| Buttons of a dialog in the order of the system | The application writes them in an order |
| A progress without a number | `spinner()` |
| `color` on a container for the texts inside | It has no effect there. Each text gets its own color |
| Timers and tasks in `Entity::new_with` | `Setup` has none. A view starts them in `ui.on_mount` |
| An icon inside of an input | The application puts one beside it |
| An error at the input inside of a number field | `field` marks the frame around it. A screen reader reads the new text of the error, but not that the input is wrong |

## Documents

- `inspector.md` and `devtools-cli.md` describe 0.2 until the [tools](#tools) move.
- The README has no comparison with other frameworks. Nobody measured one with 0.3.
