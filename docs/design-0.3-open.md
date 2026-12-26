# What is open in RXUI 0.3

Part of the [0.3 design](design-0.3.md). `crates/rxui-core` and `crates/rxui` are RXUI 0.3. This page lists what 0.2 had
and 0.3 does not have yet, and what still describes 0.2. All paths of code are on the branch `main`, and
`git show main:<path>` reads them.

## Tools

They are [designed](design-0.3-tools.md) and not built. Each of them comes back with its feature.

| Tool | Code on `main` | What can move |
| --- | --- | --- |
| Inspector in the window (`devtools`) | `crates/rxui/src/inspector.rs`, `inspector_panel.rs`, `inspector_panel/`, `inspection.rs`, with `inspector_tests.rs` and `inspection_tests.rs` | The questions it answers. The panel is a view of 0.2 |
| Connection for the command (`devtools`) | `crates/rxui/src/native/devtools.rs`, `native/devtools/`, `tests/native_devtools.rs` | Protocol, sessions and server, almost unchanged |
| Hot reload (`hot-reload`) | `crates/rxui/src/native/hot_reload.rs` | Loading changed code. Building a view again is new |
| Cost of the inspector | `crates/rxui/benches/inspector.rs` | The question |

`crates/rxui-cli` is still in the workspace, with its version 0.2.0. It compiles alone and its tests run. It works with
applications that use RXUI 0.2, and an application with 0.3 has nothing that it can connect to.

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
| Accessibility | 38 | Covered on macOS and Linux | | Disabled elements, very long characters | Browsers, 10 of these tests |
| Windows and system | 51 | Covered on macOS and Linux | Requests go through `WindowHandle` and `Cx` | | Windows |
| Browser | 22 | Covered, with the browser check | | | Accessibility |
| Helper for tests | 12 | Covered | | | A search for controls that no scrolling can show |
| Inspector, connection, hot reload | 54 | | | | The [tools](#tools) |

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
| An error at the input inside of a number field | `field` marks the frame around it. A screen reader reads the new text of the error, but not that the input is wrong |

## Examples

These are the examples in `crates/rxui/examples` on `main`. "Exists" names the example of 0.3 that already shows the
same.

| Example of 0.2 | What to do |
| --- | --- |
| `counter_window` | Translate. It is the first program of a new user |
| `gallery`, `theme_gallery` | Translate as one page. `controls_window` is a start |
| `dashboard_window` | Translate. The README showed its picture |
| `docking_window` | Translate. The page "docking" of `hands` has the same parts |
| `command_palette` | Translate. It needs `matcher` and `dialog` |
| `tree_panel_window`, `virtual_list_window`, `variable_list_window`, `measured_rows_window` | Translate as one program with lists |
| `text_area_window`, `rich_text_links` | Translate. The page "writing" of `hands` has text areas |
| `document_window`, `native_menu_window` | Translate as one program with menus, files and closing. `app_window` has the parts |
| `animation_window` | Translate |
| `wgpu_app` | Translate. The test `tests/embed.rs` has such a program |
| `images_window`, `framebuffer_window` | Translate the first. `hud_window` shows the second with a video |
| `custom_text_client_window` | Wait. 0.3 has no input for editors of an application |
| `docking_surfaces_window` | Delete. Exists as `two_windows` |
| `counter_custom_host` | Delete. `embed` replaces own hosts |
| `counter_state`, `local_tasks` | Delete. Exists as `monitor` |
| `containers_window`, `layout_window`, `opacity_window`, `workspace_window`, `tabs_window` | Delete. Tests and the documents show single parts |
| `desktop_window`, `native_feel_window`, `window_state` | Delete. Exists as `app_window` and `settings` |
| `text_input_window`, `text_editing_transfer_window` | Delete. Exists as `sign_up` and `contacts` |
| `web_canvas`, `portable` | Delete. Exists as `web_dashboard` and `web_hud` |

The benchmarks in `crates/rxui/benches` can go. The examples `core_cost`, `control_cost`, `docking_cost`,
`scroll_cost`, `canvas_cost`, `animation_cost`, `notify_cost`, `space_cost` and `whole_frame` replace them.

## Documents

These pages describe 0.2, and their code does not compile with 0.3. The pages of the design have the content for most
of them.

| Page of 0.2 | What to do | Source in 0.3 |
| --- | --- | --- |
| `guide.md` | Write again | [API](design-0.3-api.md) |
| `design.md`, `declarative-core.md`, `widgets-design.md` | Delete | [Design](design-0.3.md), [controls](design-0.3-controls.md) |
| `application.md`, `window-state-and-files.md`, `native-services.md`, `native-menus.md`, `native-feel.md` | Join into one page | [Application](design-0.3-app.md) |
| `async.md` | Write again | [Reactions](design-0.3-reactions.md), [interaction](design-0.3-interaction.md) |
| `layout.md` | Write again | [Layout](design-0.3.md#layout) |
| `interaction.md`, `focus-and-tabs.md`, `overlays-and-commands.md` | Join into one page | [Interaction](design-0.3-interaction.md), [dialogs](design-0.3-dialogs.md) |
| `controls.md`, `forms-and-feedback.md`, `search-and-lists.md`, `tables.md`, `virtual-lists.md`, `virtual-trees.md` | Join into one page | [Controls](design-0.3-controls.md) |
| `text-input.md`, `rich-text.md`, `fonts.md` | Join into one page | [Interaction](design-0.3-interaction.md), [style](design-0.3-style.md) |
| `styling.md`, `icons.md` | Join into one page | [Style](design-0.3-style.md) |
| `images.md`, `compositing.md` | Write the first again, delete the second | [Images](design-0.3-images.md), [video](design-0.3-video.md) |
| `animation.md` | Write again | [Interaction](design-0.3-interaction.md#animation) |
| `custom-elements.md` | Write again | [Canvas](design-0.3-canvas.md) |
| `docking.md` | Write again | [Docking](design-0.3-docking.md) |
| `semantics.md` | Write again | [Accessibility](design-0.3-accessibility.md) |
| `web.md` | Write again | [Web](design-0.3-web.md) |
| `wgpu-embedding.md` | Write again | [Application](design-0.3-app.md), [backends](design-0.3-backends.md) |
| `inspector.md`, `devtools-cli.md`, `hot-reload.md` | Keep until the tools move, then correct them | [Tools](design-0.3-tools.md) |
| `performance/*.md`, except for `frames-0.3.md` and `cpu-and-gpu-0.3.md` | Measure again or delete. The numbers are those of 0.2 | |
| `images/*` | Make again, from the examples | |

Other files:

- `CHANGELOG.md` lists changes of 0.2 as unreleased, which belong to `main`. The section of 0.3 is still to be written.
- The README is short on purpose. It needs pictures, and a comparison with other frameworks measured with 0.3.
