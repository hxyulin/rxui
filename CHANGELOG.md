# Changelog

RXUI follows [Semantic Versioning](https://semver.org). Below 1.0, a minor
version may contain breaking changes. The independently versioned
[draglet](crates/draglet/README.md) crate keeps its own version.

## [Unreleased]

- Shortcuts and commands work without a focus when a [menu bar](docs/controls.md#the-menu-bar) comes before
  the element that handles them. Commands also stay enabled while the bar itself has the focus.
- The first time a key opens a menu of a menu bar in the window, its first command is highlighted. Until now
  it counted as disabled.
- [`Ui::content_from`](docs/state.md#content-for-a-part-of-a-view) makes content that runs again only when
  something selected from its view changes, or a value that it reads. `Ui::content` also runs after each
  `cx.notify()` of the view.
- Web applications download about 40 kB less after compression. Icons and glyphs now share one copy of the rasterizer.

## [0.3.0-rc.2] - 2026-12-30

- Dock tabs use the space of the hidden overflow button. Resizing the dock or changing a title
  keeps the selected tab in view without resizing an adjacent toolbar.
- [Dock tab strips](docs/docking.md#settings-of-the-dock) can host custom controls for the active panel.
- [Timed animations](docs/animation.md) support fixed durations and cubic Bézier easing.
- [Canvas traces](docs/drawing.md#charts) draw dense samples and carry dash spacing across segments.
  Translucent joins keep even coverage. Long traces retain the dash phase across clipped regions.
  Flat lines now limit pointer hits to the length of the stroke.
- Cut waits for clipboard confirmation. A failed write leaves the selection intact.
- The default Cmd/Ctrl+W shortcut leaves a window open while a modal dialog has focus.
- [Splitters](docs/controls.md#resizing-panes) support custom scrolling layouts and reset gestures.
  Two-pane splits can opt into a reset position.
- [Table headers](docs/lists.md#tables) accept a local background color.
- Disabled primary buttons use the theme text color when a light accent needs a tint on a dark surface.
- An idle WebCanvas redraws when JavaScript changes the effective theme or loads a font.
- A [dock](docs/docking.md#settings-of-the-dock) can set its own divider thickness and tab height.
  Drop previews account for the divider.
- [Service callbacks](docs/application.md#handling-service-errors) report file dialog errors,
  clipboard writes and requests to open or reveal files and URLs. Dropping the task cancels the reply.
- [Inline dock panels](docs/docking.md#inline-panels) can use `Content` as a view.
  `DockState::set_layout_hiding_missing` keeps omitted panels closed when importing an open-only layout.
- [Row buttons](docs/controls.md#buttons-with-custom-content) support custom content and accessible names.
  A row or column with `roving_focus()` gives its buttons a single Tab stop and arrow navigation.
- [`App::try_run` and `Cx::try_open_window`](docs/application.md#reporting-startup-and-window-errors)
  report startup failures and window refusals. Desktop menu bars can minimize and zoom windows.
- [`Cx::observe`](docs/state.md) follows a child entity's explicit notifications.
  [`rxui::sleep`](docs/tasks.md#waiting-inside-a-future) waits inside a desktop or browser task.
- [`Affine`](docs/drawing.md) projects points and paths with six coefficients.
  [`TestUi::semantic_action`](docs/testing.md) exercises advertised accessibility actions.
- [WebCanvas](docs/web.md#canvas) can require a specific backend.
  `WebApp` reports the active backend and accepts explicit frame requests.

## [0.3.0-rc.1] - 2026-12-30

The first release candidate targets macOS, Linux and the web. Windows support is experimental.
Wayland file drops use [`draglet` 0.2.1](https://crates.io/crates/draglet/0.2.1).

Version 0.3 replaces `View::view` with `View::build` and reactive values.
[From 0.2 to 0.3](docs/migrating-to-0.3.md) walks through the changes to an existing application.

### Changed

- Closing a window cancels its pending file selection even when another window shows the same view.
  Close handlers installed after a view appears now account for every window showing it.
- The editor example asks about new edits after a different window cancels Quit.
- Interrupted slider, split, table and dock drags restore the previous value without committing.
  A cancelled middle click leaves the dock tab open.
- `Embedded::wakes_at` includes animations, transitions and the deadline to hide overlay scrollbars.
- Canvas images and textured meshes select detail levels using the scale of their drawing space.
- Wayland file drops honor a refusal at the last pointer position and preserve an early copy action.
- On macOS, RXUI can reuse its own Finder document handler.
- `App::run_single` handles long state directory paths on macOS and Linux.
- Floating-point `number_field` values keep fractions unless you set a step or precision.
  Set `.decimals(0)` to round to whole numbers.
- `PointerEvent::is_cancelled` distinguishes interrupted drags from normal releases.
  Embedded hosts can forward a lost press with `Embedded::pointer_cancelled`.
- `select` labels accept `Cow<str>`, `Box<str>` and `char` again. Generic element helpers
  can use `rxui::kinds::Placed` for accessibility labels and tooltips.
- On Wayland, dropping files from another application now sends `DragEvent<Files>`.
  The target can refuse a drop in `on_drag_over` with `cx.prevent_default()`.
- The selected label, option list and type-ahead search follow changes to a `select` label.
  The empty message in a `combobox` can also follow a value.
  See [updating an early port](docs/migrating-to-0.3.md#updating-an-early-03-port) for changes to label types and event matches.
- Desktop apps can ship a PNG icon and an asset directory. `App::assets_dir()` finds installed
  files. [`rxui bundle --installer`](docs/guide.md#create-an-installer) creates DMG, DEB and MSI packages.
- [`rxui bundle --archive`](docs/guide.md#package-a-desktop-app) builds a locked release and creates
  a versioned ZIP on macOS and Windows or a compressed tarball on Linux.
- `rxui new` pins generated apps to the installed release candidate. Development snapshots still need `--path`.
- Dropping a reactive source releases its captured resources without waiting for a frame.
  A canvas can change pointer targets or release cached paths without rewriting identical geometry.
- CPU, Metal and wgpu share frame and upload checks. CPU drawing rejects overflowing row strides.
- Fixed a shader compilation error that could leave a WebGL2 canvas blank before its first frame.
- On Windows, the event loop waits for new input when Wine repeatedly signals an old paint request.
- `rxui new` rejects Windows device names such as `AUX` and `COM1` on every platform.
- The [default themes](docs/style.md) distinguish hover, focus, selection and disabled controls.
  The gallery shows a responsive grid, reorderable table columns and a vertical toolbar.

- Reuse glyph positions and copy cached glyphs on a clear background. Updating all 400 labels on the
  [M5 Max benchmark](docs/performance/frames-0.3.md#changing-400-labels-on-axiom) takes 36% fewer CPU instructions.

- **Breaking:** a view creates its elements once, in `View::build`. A `Value`, a `ListValue` or a computed value updates
  the elements that follow it. In 0.2, `View::view` ran again after each change.
- **Breaking:** a change of a plain field needs `cx.notify()`. Debug builds warn if it is missing.
- **Breaking:** layout has rules of its own in place of flexbox. A border takes no room.
- **Breaking:** controls are in `rxui::controls`. They take a value of the application and write to it, or propose a
  change with `on_propose`. A listener of a control takes `ui` first: `.on_commit(ui, |this, size, cx| ..)`.
- **Breaking:** popups and dialogs follow a value. They have no background until they call `raised()`.
- **Breaking:** the feature `native` is on by default. It contains the menus, the dialogs for files, the docking between
  windows and the opening of files, which had features of their own.
- The CPU draws by default. `App::rendering(Rendering::Gpu)` asks for the GPU: Metal on macOS, and wgpu on Linux and Windows with
  the feature `wgpu`.
- **Breaking:** the icon of the windows is `App::icon` in place of `WindowOptions::icon`.
- **Breaking:** `Image::from_rgba([width, height], pixels)` replaces `Image::from_rgba8`.
- `TestUi` finds elements by their text and role, and fails if there is not exactly one.
- The gesture of a wheel stays in the area where it began.
- The inspector has a window of its own. `rxui::inspector::install()` replaces `Application::inspector()`. It tells why an
  element has its size, which value a property follows, and what changed it last.
- The `rxui` command speaks another version of its protocol, so it needs an application with RXUI 0.3.
- `rxui dev` keeps the focus, scroll offsets, popups and docks of all windows, and handlers of entities get the new code.

### Added

- Draw and hit-test [quadratic and cubic Bézier paths](docs/drawing.md#curves) with
  `CanvasPath`, `Canvas::stroke_path` and `Canvas::fill_path`. Contours that exceed the
  analytic point budget use triangles automatically.
- Draw [independent canvas layers](docs/drawing.md#retained-layers) with shared pointer
  targets using `ui.canvas_layers()`. Canvases support nested path clips, radial and
  linear gradients, and indexed color and image meshes across CPU, Metal and WebGPU.
- Tessellated paths have antialiased edges, bevel and miter joins and flat end caps.
  Dense round strokes can remove detail below 0.15 pixels. `Stroke::preserve_points()`
  retains every supplied vertex.
- [Import SVG contours](docs/drawing.md#svg-paths-and-dashes), fill paths with
  holes, draw dashed curves and add color stops to linear or radial canvas gradients.
- Retained strokes carry a spatial index for GPU drawing. Complex path clips
  cache pixel coverage. Consecutive triangles sharing a texture and mip levels
  use one draw. Backend authors should read `Draw::Image`'s new `instances` range.

- [Desktop applications](docs/application.md) can copy images and file paths, handle Finder document
  opens with `on_open_files`, and use `run_single` to forward later launches to the first process.
  `rxui bundle` reads `package.metadata.rxui.document_types` for macOS.
- Live renderer switches prepare GPU pipelines on a worker. Wayland windows can draw the first
  frame of the new renderer even if the compositor withheld the previous frame callback.
- Handle [trackpad zoom](docs/interaction.md#pinch-to-zoom) with `on_pinch` on macOS and WebCanvas.
  Embedded hosts can forward gestures and tests can send them with `TestUi::pinch`.
- The experimental [HTML host](docs/web.md#html) runs the counter, sign-up form, task list and
  [Scratchpad editor](docs/web.md#edit-a-text-file) with the same Rust views as on desktop.
  It follows the browser's color scheme at startup and uses RXUI's colors, control sizes and built-in icons.
  Enable the `dom` feature for `WebDom`.

- `Canvas::scale_factor()` gives the pixel density of the display. A canvas that uses it draws
  again on a move to a display with a different density.

- [Desktop wgpu viewports](docs/images.md#a-wgpu-viewport-inside-a-desktop-window) with `Image::from_wgpu`.
  An application can keep native Metal or CPU rendering. `Rendering::wgpu_device` shares the host device when available.
- `ui.grid(columns)` and `ui.divider()`, vertical toolbars and reorderable table columns.
- `Canvas::offscreen_line` for editors, `TestUi::clipped_controls` and inspector navigation with F6 and Escape.

- `rxui new` creates a desktop application with a test. `rxui bundle` builds a local release for the current system.
- `App::run_window` opens a single view. `App::state_dir` finds the directory for saved application state.
- `TextLine::lay_out` measures a line and its caret positions outside a canvas.
- Labels and icons inherit the nearest container text color unless they have their own.
- Single-line text inputs take leading and trailing icons. `Image::crop` extracts a rectangle of pixels.
- `Setup` can start timers and tasks in `Entity::new_with`.
- On macOS an isolated redraw such as a blinking caret no longer keeps the display link running for eight more refreshes.
- Desktop applications can change the renderer with `Cx::set_rendering`, handle a failure with
  `Cx::try_set_rendering` and follow `Rendering::current()`. `Rendering::Adaptive` chooses by workload.

- `rxui why`, `rxui values` and `rxui updates` show the causes of changes, also as tools for a coding agent.
- `ListValue`, with rows that keep their elements when the list changes, and lists that filter and sort another one.
- `Selection` and `MultiSelection` for lists, tables and trees.
- `LazyList`, for rows that are not in memory.
- `dock`, with panels that keep their focus, text and scroll offsets when they move between windows, and with
  layouts as text.
- `ui.movable`, for a view that moves between places and windows.
- `ui.video` and `WindowOptions::video` for live video. Pictures of a hardware decoder need no copy on macOS and
  Linux.
- An editor of the application can take typed text and input methods: `on_text`, `text_context` and `accepts_text` on an
  element, `Canvas::lay_out` and `Canvas::document_line` for its lines. [An editor of your own](docs/editors.md)
  describes it, and the example `code_editor` is one. It replaces `text_input_client`, `on_ime` and
  `accessibility_text`.
- `TestUi::compose`, `commit` and `replace_text`, and what the system finds in a text.
- On macOS and Wayland, input methods know the text around the caret, also in `text_input` and `text_area`.
- `Series` and `Plot` for charts with thousands of samples.
- Raw keys, relative motion, a locked pointer and fullscreen. A window that loses the focus releases all held keys.
- `cx.on_close_request` asks an entity before a window closes and before the application quits.
- Selected text across several labels, and links in a text.
- Compact controls with `Density::Compact`.
- `Embedded` draws a view into a texture of a wgpu program, or into memory.
- The feature `webgl`, for browsers without WebGPU, and names and states for screen readers in browsers.
- `TestUi::picture` draws a window without a GPU.
- Windows on Microsoft Windows, drawn with the CPU or Direct3D 12. They have not run on a real machine yet.
- `controls::menu_bar` shows the menus of `cx.set_menus` in the window, on systems without a menu bar of their own. Alt,
  F10 and letters reach it.
- `ui.when_some` shows elements for the content of an `Option`, and keeps them from one item to the next.
- `controls::dialog_buttons` puts the buttons of a dialog in the order of the system.
- `select`, `radio`, `segmented`, `tabs` and `Menu` take their choices from a list, with `options`, `tabs` and `items`.
- `Value::toggle` and `Value::take`, and `fill()` for both directions.
- Debug builds report mistakes that compile, with the line in the application, and `TestUi::warnings` lists them. Among
  them are an input that cannot change its text, a popup without room, `fill_height()` directly in a scroll area, and a
  reference that two elements share. A panic about a value, a list or an entity that is used inside of itself says what
  to write instead.

### Removed

- The crates `rxui-draw` and `rxui-host`. Programs that use the painter alone stay on `rxui-draw` 0.2.
- Themes for a part of a window and sequences of keys. Pinch gestures work on macOS and WebCanvas.
- The features `layout`, `rendering`, `tasks` and `gles`.

## [0.2.0] - 2026-12-24

### Added

- `web` feature: `rxui::web::WebCanvas` mounts one view on a WebGPU `<canvas>` on
  `wasm32`, with pointer, wheel, keyboard and basic text input, resize and
  device-pixel-ratio handling, and frames only on change. See
  [docs/web.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/web.md) for the limits. The `web_canvas` example runs it.
- `Keymap` binds shortcuts to command types, with key sequences
  (`Shortcut::then`), `Element::key_context` and rebinding at run time through
  `AppContext::set_keymap`. `Element::on_key_sequence` reports pending chords.
- Typed drag and drop between elements of a window: `Element::on_drag_start`,
  `on_drag_over`, `on_drag_leave`, `on_drop` and `on_drag_end`, with `drag_preview`
  and scrolling near the edge of a scroll area.
- A dock header dragged near an edge scrolls an overflowing header strip, or a dock
  smaller than its panes, and the drop target follows.
- A dock smaller than its panes shows a scrollbar on each axis that overflows.
  `Dock::scrollbar_style` chooses the style and `Dock::scroll_handle` binds the
  viewport.
- `Toolbar::overflow_menu` moves the buttons that do not fit into a menu behind a
  "More" button. See [docs/controls.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/controls.md#toolbars).
- `WindowHandle::set_title`, `title`, `set_size`, `set_minimized`, `set_maximized`,
  `is_maximized`, `set_fullscreen`, `is_fullscreen`, `set_visible`, `focus` and
  `request_attention` change an open window without winit types. See
  [changing an open window](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/application.md#changing-an-open-window).
- `WindowOptions::icon`, `maximized`, `fullscreen` and `visible`.
- `Application::app_id` sets the Wayland `app_id` and X11 `WM_CLASS`, with
  `ApplicationError::InvalidAppId` for an invalid one.
- `rxui::host::AppContext::set_visible` shows a hidden window with its content.
- `PointerButton::Back` and `PointerButton::Forward`.
- Expand and Collapse accessibility actions on every activatable element with an
  expanded state, including selects, comboboxes and disclosures.
- `TestUi::with_fonts` tests interaction, layout, focus and accessibility without a
  GPU, shaping text on the CPU with fonts the test supplies. `TestUi::with_measure`
  and `FixedMeasure` do the same with the `layout` feature alone. `TestUi::render`
  fails with `UiError::NoGraphicsDevice` without a device. See
  [headless testing](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/application.md#headless-testing).
- `TestUi::settle`, `is_visible`, `focused_key` and `clipped_controls`, with
  `Ui::clipped_controls` and `ElementInfo::visible_bounds` behind them.
- `hover_card` and `hover_card_at`: popups with any content that the pointer and
  Tab can enter, anchored to an element or to an area within one, such as an editor
  token or a chart point. See [docs/controls.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/controls.md#hover-cards).
- `OverlayAnchor::Area` places a popover against a rectangle inside an element.
- `Menu` and `MenuBar`: one description for native menu bars, `menu_bar` in the
  window, `menu_button`, `context_menu` and `menu_popover`. Menus have submenus,
  checked and radio items, sections, type-ahead, F10 and Alt for the bar, and live
  captions and state for typed commands. See
  [docs/overlays-and-commands.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/overlays-and-commands.md#menus).
- `CommandAction::checked` and `radio`, shown by menus including native ones.
- `SemanticRole::MenuBar`, `MenuItemCheckBox` and `MenuItemRadio`.
- Shift with a mouse wheel scrolls horizontally on Windows and Linux too.
- `ViewContext::window_size` gives a view the logical window size, and evaluates the
  view again when it changes.
- `ViewContext::container_width` and `container_size` build content from the size of
  its container, without a frame for the wrong size. See
  [containers](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/layout.md#containers-content-chosen-from-its-own-size).
- Debug builds log a warning, once per container, when a container has content but no
  width or height to show it in.
- `devtools` feature: an inspector inside the window lists controls that are cut off,
  scroll areas that cannot scroll and containers without a size, and marks them in the
  content. It has a tree of all elements, the box of an element you pick, the focus and
  pointer target, and a graph of frame times. Its panel moves to three edges, resizes
  and works with the keyboard. `Application::inspector` or `Ui::enable_inspector` enables it, and
  `ToggleInspector` opens it, by default on Primary+Shift+I. `Ui::inspect` and
  `TestUi::inspect` return the same data as an `Inspection`. See
  [docs/inspector.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/inspector.md).
- `Trace`, a line over a long or growing history that reduces it to a few points per
  pixel and reads only new samples. See [docs/custom-elements.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/custom-elements.md).
- `Painter::graphics` returns the context that owns the painter, so custom elements can
  create point buffers and other resources.
- `rxui-cli`: the `rxui` command lists, inspects, draws, drives and measures the
  windows of a running application on macOS and Linux, for scripts and coding agents.
  The application needs the `devtools` feature and `RXUI_DEVTOOLS=1`. Only the same user
  can connect. See [docs/devtools-cli.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/devtools-cli.md).
- `rxui mcp`: the same commands as tools of a Model Context Protocol server over standard
  input and output, for coding agents. See
  [docs/devtools-cli.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/devtools-cli.md#coding-agents).
- `rxui dev` builds and runs an application and applies edits to it while it runs.
  Entities and statics keep their values. It builds and restarts by itself when an edit
  cannot apply, such as a changed field of a type, and says why. It works on macOS on
  Apple silicon and on x86-64 Linux with glibc, with the new `hot-reload` feature. See
  [docs/hot-reload.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/hot-reload.md).
- `dashboard_window` example: charts, a table and side panels with live values.
- `TextOverflow::Lines` wraps text to a number of lines and ends the last one with an
  ellipsis. `EllipsisStart` and `EllipsisMiddle` shorten one line at its start or
  middle, such as a path.
- `Element::font_feature` and `TextSpan::font_feature` set OpenType features by tag,
  such as `tnum` for digits of equal width.
- `ThemeColor::Scrim` and `ThemeColor::RaisedBorder` for the backdrop of dialogs and the
  outline of popovers, menus and dialogs. The presets look as before.
- `Dock::min_size` returns the smallest size that fits every pane.
- `AnchorHandle::bounds` tells a view or listener where an element is, and evaluates the
  view again when that changes. See
  [reading where an element is](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/overlays-and-commands.md#reading-where-an-element-is).
- `Listener::new` creates a listener without a component, and `Listener::map` converts
  its events, so a crate can build controls from functions.
- `Overlay::passive` leaves the window behind a popover interactive, and
  `Overlay::surface` changes the element that holds its content.
- `Element::roving_focus` makes a container one Tab stop with arrow keys between its
  items. `FocusHandle::focus_bound` moves focus from a listener without a component.
- `Element::accessibility_position_in_set`, `accessibility_set_size`,
  `accessibility_multiselectable` and `accessibility_orientation`.
- `CustomElement::baseline` and `TextMeasure::text_baseline` for rows that align
  baselines.
- `CustomMeasure::measure_text` measures text as a label would, and
  `CustomPrepare::layout_text` and `text_style` give the matching layout and style for
  painting. `CustomMeasure` has the inherited `text_style`. See
  [text in custom elements](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/custom-elements.md#text).
- `Element::accessibility_text` publishes the lines, caret and selection of an editor
  that paints itself, through the `AccessibleText` trait. Assistive technology can set the
  selection and the text. See
  [docs/semantics.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/semantics.md#text-that-an-element-paints-itself).
- `Element::on_pinch` receives trackpad pinches as `PinchInput`, on macOS and in browsers.
  `Ui::pinch` and `TestUi::pinch` route them in custom hosts and tests. See
  [docs/interaction.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/interaction.md).
- `rxui::drawing` has every type that its functions mention, such as `TextStyle`,
  `TextSpan`, `TextWrap`, `TextError` and `GradientStop`.
- `ListView::on_open` and `VirtualTree::on_open` ask the application to open an item, such
  as a file, for Enter or a double click. Both send `OpenEvent { key }`. See
  [opening items](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/search-and-lists.md#opening-items).
- `Element::wrap`, `row_gap` and `column_gap` for rows and columns that continue on
  another line. See [wrapping](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/layout.md#wrapping).
- `Element::margin_left`, `margin_right`, `margin_top`, `margin_bottom`, `padding_top` and
  `padding_bottom` set one side. `margin_left_auto`, `margin_right_auto`,
  `margin_top_auto`, `margin_bottom_auto`, `margin_x_auto` and `margin_y_auto` push an
  element to the end or center it.
- `Element::max_width_percent` and `max_height_percent`, and `width_auto` and
  `height_auto` to undo an earlier size.
- Standard controls such as `Slider`, `Select` and `Badge` have `width_percent`,
  `max_width`, `flex_shrink`, `align_self` and the margin builders.
- `AlignItems`, `AlignSelf` and `JustifyContent` at the crate root and in the prelude.
- `table`: rows under a header that stays in place, for logs, parameters, files and other
  long lists. Columns have fixed or filling widths and can be sorted and resized. Rows can
  be selected and opened as in a list view. Only visible rows are described. See
  [docs/tables.md](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/tables.md).
- `SemanticNode::row_count`, `column_count` and `sort_direction`, published through
  AccessKit.

### Changed

- A label shows a new text without a new layout if the text has the size of the old one, as
  a number with tabular digits often does. In a row or column, a width or height that is set
  and cannot shrink only has to fit both texts.
- **Breaking:** `TextMeasure::measure` and `text_baseline` must give equal answers to equal
  requests until `generation` changes. `Ui` now keeps answers instead of asking again.
- `GraphicsContext` asks wgpu for low memory use. With Vulkan on an Intel GPU, a window with
  one button holds 52 MB of graphics memory instead of 254 MB.
- **Breaking:** `on_change` always proposes a new value, and `on_open` asks the application
  to open an item. See [the rule](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/widgets-design.md#principles).
  - `Tabs::on_select` is `Tabs::on_change`, and `TabSelectEvent` is `TabChangeEvent`.
  - `Disclosure::on_toggle` is `Disclosure::on_change`.
- `FontFamily::Monospace` is Menlo on macOS and Consolas on Windows instead of Courier New.
- A scrollbar shows no thumb while there is nothing to scroll.
- A click on a row of a list view or tree no longer scrolls a row that the edge cuts off
  into view, so the second click of a double click reaches the same row.
- **Breaking:** `virtual_tree` returns a `VirtualTree` instead of an `Element`. Call
  `.into_element()` for element builders that it does not have.
- Dragging a dock divider resizes only the panes next to it, and pushes the next pane
  along the axis once one has its minimum. One motion can send a `DockEvent::Resize`
  for several splits. The `RangeInfo` of a dock divider covers the row of panes it can
  push. Nested panes no longer shrink in proportion during such a drag.
- **Breaking:** the scroll viewport of a dock is now a child of its root element. Use
  `Dock::scroll_handle` instead of `scroll_handle` on the converted element.
- A window draws no frame if nothing in it looks different, such as after an update to
  hidden state. `Application::frame_submitted` does not run for such an update.
  `AppContext::request_redraw` always draws, and so do applications with a
  `prepare_graphics` or `render_graphics` hook. A `CustomElement` whose `==` ignores
  content that it paints needs a `paint_eq`. Custom hosts can do the same with
  `Ui::paint_revision`, and handlers of `rxui-host` with `PrepareAction::Unchanged`.
- A frame uploads only the vertex data that differs from the last frame.
- **Breaking:** `Ui` and `ComposedUi` no longer have a type parameter for the root view.
  Write `Ui` instead of `Ui<MyView>`, and drop `T: View` from functions that only pass a
  `Ui` on. `Ui::entity` is gone: keep a clone of the entity given to `Ui::new`.
  `TestUi::entity` and `WebApp::root` stay. After an edit to a view, a release build takes
  0.5 instead of 3.8 seconds, or 0.8 instead of 21 with eight types of window.
- **Breaking:** calling an `on_*` builder of an element or control again adds a listener
  instead of replacing the earlier one. They run in the order they were added. That
  includes `Slider`, `Toggle`, `Select`, `Tabs`, `Split`, `Dock`, `Overlay`, `MenuItem`
  and the other standard controls. See
  [routed listeners](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/interaction.md#routed-listeners).
- **Breaking:** `CustomMeasure` has a lifetime and is no longer `Copy`, `Clone` or
  `PartialEq`, because it lends the text measurement.
- **Breaking:** `SemanticAction` has a `SetLineSelection` variant, for `Element::accessibility_text`.
- **Breaking:** calling an `Application` hook builder again adds a hook instead of
  replacing the earlier one, so a plugin can be a function from `Application` to
  `Application`. One veto of `close_requested` or `quit_requested` wins. See
  [several hooks and plugins](https://github.com/hxyulin/rxui/blob/v0.2.0/docs/application.md#several-hooks-and-plugins).
- **Breaking:** a scroll container shrinks to the space its flex parent has along the
  scrolling axis, instead of growing to its content and leaving nothing to scroll.
  Fixed sizes and an explicit `flex_shrink` stay as they are.
- **Breaking:** `CommandAction::shortcut` is gone; bind keys in a `Keymap`. `Shortcut`
  is a sequence of `KeyChord`s, so its `key` and `modifiers` fields moved to
  `Shortcut::chords`.
- Character keys without Control, Alt or Command no longer trigger shortcuts while a
  text input has focus, unless the input itself is the binding's key context.
- `TestUi` has a second type parameter for its text measurement. It defaults to
  `UiPainter` with the `rendering` feature, so `TestUi<T>` keeps its meaning.
- **Breaking:** `NativeMenuBar` and `NativeMenu` are now `MenuBar` and `Menu`, and need
  no feature. Put the macOS application menu in `MenuBar::application_menu`.
- **Breaking:** `menu`, `menu_item` and `menu_separator` are replaced by `Menu`. Use
  `menu_button` or `context_menu`, or `menu_popover` where the application keeps the
  open state. `MenuItem::variant(ButtonVariant::Danger)` is `MenuItem::danger()`.
- **Breaking:** `Application::menu_bar` does nothing on Linux instead of failing.
  `Application::HAS_NATIVE_MENU_BAR` tells whether it shows a bar.
- **Breaking:** `CommandInfo` has a `mark` field and `DismissReason` a `Selected`
  variant.
- **Breaking:** `TOOLTIP_DELAY` is now `HOVER_OPEN_DELAY`, which hover cards share.
- `FontFamily::Monospace` resolves once to the nearest installed fixed-pitch face, and
  prefers an upright one. Shaping no longer compares every installed font per word.
- **Breaking:** wgpu is now 31 and taffy 0.17. RXUI re-exports both, so their changes
  reach applications. `Frame::finish` returns `Option<SubmissionIndex>`.
- **Breaking:** enums that describe a closed set, such as `PointerEvent`, `TextRole`,
  `DockEvent` and `FrameError`, are no longer `#[non_exhaustive]`. Remove the fallback
  arm from matches on them. Error enums that may still grow keep the attribute.
- **Breaking:** structs that applications only receive are `#[non_exhaustive]`, so later
  releases can add fields to them. These are the events of input, controls, tabs, docking
  and drags, snapshots such as `ElementInfo`, `SemanticNode`, `ScrollState` and
  `CommandInfo`, counters such as `UiStats`, and outputs of `rxui-draw` and `rxui-host`
  such as `TextLine`, `FontInfo` and `WindowUpdate`. Add `..` to patterns that name their
  fields. To test a listener, send the input through `TestUi` instead of building its
  event.
- **Breaking:** the X11 and Wayland parts of `draglet` and `rxui-host` do not exist on
  macOS and Windows, where they never worked.
- `FocusHandle::focus` and `blur` take effect at the next layout, so a change can focus
  an element that it adds.
- Frames with small changes take less CPU time: 33% less for one changed label among 400.
  Neighboring short texts become one GPU draw.
- Shortening a text with an ellipsis measures fewer lengths. A dashboard whose readouts
  follow the pointer makes 6% fewer allocations per frame than in 0.2.0-alpha.
- Windows that change on every frame take about 130 MB less memory on Apple silicon, and
  idle ones about 17 MB less. `GraphicsContext::request` enables
  `wgpu::Features::MAPPABLE_PRIMARY_BUFFERS` on GPUs that share memory with the CPU. Enable
  it on a device you pass to `GraphicsContext::from_wgpu` for the same effect.
- Applications start faster. Fonts load on their own thread, and macOS creates the GPU
  device while the application launches. A window appears with its first frame drawn on
  macOS and Windows. The first frame of `counter_window` came after 98 ms, before 183 ms.
- A flood of wakes or task results no longer stops drawing and input. The host handles
  them for 4 ms at a time.
- Resizing a window no longer lays out text far out of view. A step with 1,000 wrapped
  paragraphs took 5 ms, before 51 ms.
- With a screen reader or another accessibility client, an update visits only the
  elements it affects.
- On macOS 14 and later, frames that follow each other start with a refresh of the
  display. They no longer fill the presentation queue, where each frame waited behind
  older ones. A change after a pause is still drawn at once.
- An idle application sleeps until its next event, instead of waking every 100 ms.
- Applications with many views compile faster and link again on macOS, because the
  layout engine is compiled once and not for each view.
- Tasks use `futures-timer` in place of `async-io`, which removes several dependencies on
  macOS and Windows.

### Fixed

- After a text measurement fails, the next `Ui::prepare` measures the text again. Labels kept
  an empty size until their text changed.
- Text between two underlined or struck-through spans of one line, such as the comma between
  two links, is no longer underlined or struck through itself.
- `PointerInput::click_count` starts again at 1 when another element is under the second
  press. Quick clicks on two list rows, or on a row that moved, counted as a double click.
- A window opened maximized on X11 asks for it again once it is on screen. Window
  managers ignore the request for a hidden window.
- A NUL character in `WindowOptions::title` no longer panics on X11.
- `AlignItems::BASELINE` aligns the first lines of labels, rich text, button captions
  and text inputs. It aligned the bottom edges of their boxes.
- A link that an ellipsis shortened or hid no longer makes `Ui::prepare` fail.
- A text span at the start of a word no longer applies its font family to the rest of it.
- A dock without room for all its panes scrolls instead of hiding the last ones.
- Dropping a dock panel on the divider of a dock nested in another panel no longer panics.
  The pane around the nested dock takes it, as the preview shows.
- Polylines keep their width through sharp turns and short segments.
- `url` 2.5.9 fixes a stack overflow, RUSTSEC-2026-0592.
- A list, tree or other control scrolls the page to its highlighted row only while it
  has focus. Pages with a list further down opened scrolled to it.
- A click on a list or tree row that the edge cuts off no longer scrolls it into
  view under the pointer.
- Moving through rows wider than their viewport keeps the horizontal scroll offset. Each
  arrow key scrolled back to the start.
- Shift+F10 and the Menu key open a dock header's context menu again. They matched key
  names that hosts no longer send.
- Focus that a closing popover returns to its owner no longer notifies that owner's
  focus listeners as a fresh entry.
- Mounting a row that is a view no longer evaluates its virtual list again, and a
  measured list of such rows no longer fails when its height estimates are poor.
- `rxui-draw` compiles for `wasm32`: upload buffers are released after submitted
  work completes without requiring them to be `Send`.

## [0.1.0] - 2026-10-25

Initial release.

[Unreleased]: https://github.com/hxyulin/rxui/compare/v0.3.0-rc.2...HEAD
[0.3.0-rc.2]: https://github.com/hxyulin/rxui/compare/v0.3.0-rc.1...v0.3.0-rc.2
[0.3.0-rc.1]: https://github.com/hxyulin/rxui/compare/v0.2.0...v0.3.0-rc.1
[0.2.0]: https://github.com/hxyulin/rxui/releases/tag/v0.2.0
[0.1.0]: https://github.com/hxyulin/rxui/releases/tag/v0.1.0
