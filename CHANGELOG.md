# Changelog

RXUI follows [Semantic Versioning](https://semver.org). Below 1.0, a minor
version may contain breaking changes. The independently versioned
[draglet](crates/draglet/README.md) crate keeps its own version.

## [Unreleased]

### Added

- Screen readers can use a view in the browser: invisible elements over the canvas have its
  roles, names, values and states, follow its focus and take clicks. No real screen reader has
  been tested yet. `WebCanvas::accessibility(false)` turns it off. The `web` feature now
  includes `accessibility`, and the download grows by 0.08 MB with gzip. See
  [docs/web.md](docs/web.md#screen-readers).
- `webgl` feature: the browser host draws with WebGL2 where the browser has no WebGPU
  adapter or device. The download grows by 1.2 MB with gzip. See
  [docs/web.md](docs/web.md#browsers-without-webgpu).
- Gradients, polylines, markers and `Trace` work on devices without storage buffers.
- The browser host runs tasks: `cx.spawn`, `cx.spawn_local` and `cx.spawn_blocking` work in
  a view on a canvas, and their results draw a frame. The `web` feature now includes `tasks`.
- `rxui::sleep` works in the browser host too.
- The browser host copies, cuts, pastes, selects all, undoes and redoes in text, through the
  shortcuts and the view's own menus. Views can call `cx.write_clipboard_text`, and
  `cx.read_clipboard_text` during a paste.
- `cx.request_clipboard_text` reads the clipboard in a future, in the browser host and on the
  desktop. A browser needs it outside a paste, for example for a Paste button.
- Input methods and software keyboards work in the browser host, through a hidden `<input>`
  that has the page's focus while text in the view is focused.
- The browser host replaces a lost graphics device and draws again. Before, drawing stopped
  until the page was loaded again.
- `TextRenderer::prepare_together` generates the glyphs that several texts lack together.
- `cx.set_theme`, `cx.set_theme_mode`, `cx.set_theme_set` and the matching getters work in the
  browser host. Without a chosen theme, the view follows later changes of the browser's color
  scheme and contrast, and of its reduced motion preference.
- `Shortcut::primary` and `Modifiers::primary` mean Command in browsers on Apple systems.
- `cx.memo(value, build)` makes a part of a view that is built again only when `value` or
  something else that it read changes. Debug builds build it anyway and log a warning if
  it is different although the value is equal. See
  [parts](docs/declarative-core.md#parts-content-that-follows-a-value).
- The inspector and `rxui inspect` show how often a part was built.
- `CustomElement::paint_bounds` states the area that a custom element paints in, so that
  the texts around it can share GPU draws.
- The desktop `Application` runs `cx.spawn_local` futures on the UI thread. Before, only
  custom hosts could, and the call panicked in an `Application`.
- The `portable` example is one view that runs on the desktop and in a browser.
- `Painter::prepare_in_background` creates the pipelines of `Painter::prepare` on up to
  three threads.
- `AppContext::graphics` in `rxui-host` returns the device of new windows, on macOS
  usually before the first window.

### Changed

- **Breaking:** `PointBuffer::as_wgpu` returns an `Option`. It is `None` on devices
  without storage buffers, where points are in a texture.
- `WebCanvas::mount` returns `WebError::WebGpuUnavailable` also when `navigator.gpu`
  exists but the browser offers no adapter.
- **Breaking:** a custom image shader (`TextureMaterialOptions::shader`) no longer gets the
  innermost rounded clip at locations 7 to 9. Use `GraphicsContext::rounded_clip_shader`,
  which covers nested clips too. No built-in shader read this record, so drawing now binds
  one vertex buffer less.
- The first frame of the first launch on a machine is ready sooner. The desktop
  `Application` creates its GPU pipelines on three threads, on macOS while the window
  opens. On an M5 Max, the first frame of the gallery is submitted after 188 ms instead of
  260 ms when macOS has not compiled the shaders yet. See
  [docs/performance/startup.md](docs/performance/startup.md#pipelines-at-the-first-launch).
- `Painter::prepare` no longer creates the pipelines of text drawn as distance fields.
  They are created on first use, or by `painter.text().prepare(...)`.
- Frames where little changes cost less. Painting reads boxes and labels without
  interaction state directly from the retained tree. When only descriptions change,
  `UiPainter::prepare` visits only those elements. With 400 labels of which one
  changes, preparing and drawing a frame offscreen takes half as many instructions.
- Labels without a fixed size cost less when their text changes. Layout measures such
  a label three times instead of five, and `UiPainter::prepare` visits only the
  elements that moved or resized. With 400 such labels, preparing and drawing a frame
  offscreen takes 12% fewer instructions when one label changes and 5% fewer when all do.
- Layout places rows and columns itself when their children keep their natural size.
  Taffy lays out the others, and the results are the same. With 400 labels without a
  fixed size, preparing and drawing a frame offscreen takes 30% fewer instructions when
  all change and 17% fewer when one does. In nested boxes it takes 41% and 12% fewer.
- After a layout or a scroll, RXUI writes the positions of only those elements that can
  have moved, and skips the rest of the tree. With 400 labels of which one changes its
  width, preparing and drawing a frame offscreen takes 11% fewer instructions, and 16%
  fewer in nested boxes.
- Short text in one style costs much less to measure and lay out. rxui-draw keeps the glyphs
  and pair spacing of each font in a table, so most words no longer need the shaper. The
  layouts are the same. With 400 labels that all change, preparing and drawing a frame
  offscreen takes 53% fewer instructions with a fixed size and 47% fewer without. With five
  words in each label it takes 63% fewer. See
  [docs/fonts.md](docs/fonts.md#text-without-the-shaper) for what needs the shaper.
- Evaluating a view again costs about half as much. An `Element` is one pointer, so builder
  calls no longer copy it, and RXUI reuses the memory of the descriptions it replaces. When
  one value changes, `Ui::prepare` takes 51% fewer instructions for the gallery with 631
  elements and 53% fewer for the dashboard with 215.
- RXUI draws the backgrounds of several labels and buttons before their texts, as long as
  no box touches an earlier text. The pixels stay the same. Drawing a frame with 400
  labels with backgrounds offscreen takes 73% fewer instructions when none changes.
- Texts and boxes with clips of their own share GPU draws where the clips cut nothing, as
  in the cells of a table. Stroked icons no longer separate the texts around them. The
  dashboard example needs 31 GPU draws instead of 70, and the gallery 15% to 36% fewer.
- Frames with many new glyphs are shorter, such as the first frame, a change of scale or the
  first Chinese text. RXUI generates the new glyphs of a frame on up to six threads when there
  are enough of them, and uploads them together. The text is complete in the same frame. On
  macOS, these threads and those that prepare GPU pipelines run at the priority of the thread
  that starts them, so that other programs do not delay the frame. On an M5 Max, a new scale
  of the gallery prepares in 1.4 ms instead of 5.7 ms, and 500 Chinese characters in 4.3 ms
  instead of 14 ms. The browser host stays on one thread.
- Text needs about half the space in the glyph atlas. RXUI drew each outline glyph once to
  find out its kind and again for its exact position, and kept both images. Now it keeps only
  the second one. On an M5 Max, preparing 500 new Chinese characters takes 1.2 ms instead of
  1.8 ms, and text that is already in the atlas prepares about 15% faster. New emoji cost
  about 1 µs more each.
- The browser host keeps a key from the browser only if the key did something in the view or
  a listener called `prevent_default`. Before, any key listener that ran stopped the
  browser's own shortcuts and dead keys. Call `prevent_default` for keys that would scroll
  the page.
- **Breaking:** Clipboard failures are `ApplicationError::Clipboard` instead of
  `ApplicationError::Native`.
- `ApplicationError` no longer needs the `native` feature. The context methods of the browser
  host return it too, so shared code names one error type.
- **Breaking:** `UiError::Layout` is gone, because layout can no longer fail that way.
- The re-exported `taffy` no longer has its `taffy_tree` feature on. Enable it in your own
  dependency to use `TaffyTree`. Taffy's block layout, if your build turns it on, has no
  effect in RXUI: such elements are rows or columns.

### Fixed

- A `container_width` or `container_size` element inside a child view inside another container
  follows its size again. It could keep the content for its old size when both had to be
  built and the outer one gave the child view no change.
- A child view inside a container that has to be built now waits for it. Before, the child
  view was evaluated first, also if the container was about to remove it, and could panic
  when it read state that had changed. Below a hidden container it waits until that is shown.
- In the browser host, Tab and Shift+Tab leave the view after its last or first control, and
  enter it at the first or last one. Before, Tab wrapped inside the view, and the rest of the
  page was out of reach. A held Tab stays in the view.
- In the browser host, a held Space on a button no longer scrolls the page. Text that cannot
  change leaves the page the keys that do nothing in it, such as Space and Page Down.
- On macOS, `WindowHandle::set_fullscreen` works while the window still animates into or out
  of fullscreen. Before, the window could stay fullscreen while `is_fullscreen` was false.
- A box with `Element::border_colors` but no `border_color`, background or shadow now
  paints its border.
- Text that does not wrap no longer loses its first word when that word runs against the
  direction of the paragraph, such as a number before Hebrew or Arabic.
- On some Macs, new glyphs could rarely appear with a damaged square of up to 16 by 16 pixels.
- `Icon::ELLIPSIS`, `Icon::ELLIPSIS_VERTICAL` and other dots that are stroked as wide as
  they are no longer fail to prepare at large sizes, such as 40 points at a scale of 2.

## [0.2.0] - 2026-12-24

### Added

- `web` feature: `rxui::web::WebCanvas` mounts one view on a WebGPU `<canvas>` on
  `wasm32`, with pointer, wheel, keyboard and basic text input, resize and
  device-pixel-ratio handling, and frames only on change. See
  [docs/web.md](docs/web.md) for the limits. The `web_canvas` example runs it.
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
  "More" button. See [docs/controls.md](docs/controls.md#toolbars).
- `WindowHandle::set_title`, `title`, `set_size`, `set_minimized`, `set_maximized`,
  `is_maximized`, `set_fullscreen`, `is_fullscreen`, `set_visible`, `focus` and
  `request_attention` change an open window without winit types. See
  [changing an open window](docs/application.md#changing-an-open-window).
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
  [headless testing](docs/application.md#headless-testing).
- `TestUi::settle`, `is_visible`, `focused_key` and `clipped_controls`, with
  `Ui::clipped_controls` and `ElementInfo::visible_bounds` behind them.
- `hover_card` and `hover_card_at`: popups with any content that the pointer and
  Tab can enter, anchored to an element or to an area within one, such as an editor
  token or a chart point. See [docs/controls.md](docs/controls.md#hover-cards).
- `OverlayAnchor::Area` places a popover against a rectangle inside an element.
- `Menu` and `MenuBar`: one description for native menu bars, `menu_bar` in the
  window, `menu_button`, `context_menu` and `menu_popover`. Menus have submenus,
  checked and radio items, sections, type-ahead, F10 and Alt for the bar, and live
  captions and state for typed commands. See
  [docs/overlays-and-commands.md](docs/overlays-and-commands.md#menus).
- `CommandAction::checked` and `radio`, shown by menus including native ones.
- `SemanticRole::MenuBar`, `MenuItemCheckBox` and `MenuItemRadio`.
- Shift with a mouse wheel scrolls horizontally on Windows and Linux too.
- `ViewContext::window_size` gives a view the logical window size, and evaluates the
  view again when it changes.
- `ViewContext::container_width` and `container_size` build content from the size of
  its container, without a frame for the wrong size. See
  [containers](docs/layout.md#containers-content-chosen-from-its-own-size).
- Debug builds log a warning, once per container, when a container has content but no
  width or height to show it in.
- `devtools` feature: an inspector inside the window lists controls that are cut off,
  scroll areas that cannot scroll and containers without a size, and marks them in the
  content. It has a tree of all elements, the box of an element you pick, the focus and
  pointer target, and a graph of frame times. Its panel moves to three edges, resizes
  and works with the keyboard. `Application::inspector` or `Ui::enable_inspector` enables it, and
  `ToggleInspector` opens it, by default on Primary+Shift+I. `Ui::inspect` and
  `TestUi::inspect` return the same data as an `Inspection`. See
  [docs/inspector.md](docs/inspector.md).
- `Trace`, a line over a long or growing history that reduces it to a few points per
  pixel and reads only new samples. See [docs/custom-elements.md](docs/custom-elements.md).
- `Painter::graphics` returns the context that owns the painter, so custom elements can
  create point buffers and other resources.
- `rxui-cli`: the `rxui` command lists, inspects, draws, drives and measures the
  windows of a running application on macOS and Linux, for scripts and coding agents.
  The application needs the `devtools` feature and `RXUI_DEVTOOLS=1`. Only the same user
  can connect. See [docs/devtools-cli.md](docs/devtools-cli.md).
- `rxui mcp`: the same commands as tools of a Model Context Protocol server over standard
  input and output, for coding agents. See
  [docs/devtools-cli.md](docs/devtools-cli.md#coding-agents).
- `rxui dev` builds and runs an application and applies edits to it while it runs.
  Entities and statics keep their values. It builds and restarts by itself when an edit
  cannot apply, such as a changed field of a type, and says why. It works on macOS on
  Apple silicon and on x86-64 Linux with glibc, with the new `hot-reload` feature. See
  [docs/hot-reload.md](docs/hot-reload.md).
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
  [reading where an element is](docs/overlays-and-commands.md#reading-where-an-element-is).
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
  [text in custom elements](docs/custom-elements.md#text).
- `Element::accessibility_text` publishes the lines, caret and selection of an editor
  that paints itself, through the `AccessibleText` trait. Assistive technology can set the
  selection and the text. See
  [docs/semantics.md](docs/semantics.md#text-that-an-element-paints-itself).
- `Element::on_pinch` receives trackpad pinches as `PinchInput`, on macOS and in browsers.
  `Ui::pinch` and `TestUi::pinch` route them in custom hosts and tests. See
  [docs/interaction.md](docs/interaction.md).
- `rxui::drawing` has every type that its functions mention, such as `TextStyle`,
  `TextSpan`, `TextWrap`, `TextError` and `GradientStop`.
- `ListView::on_open` and `VirtualTree::on_open` ask the application to open an item, such
  as a file, for Enter or a double click. Both send `OpenEvent { key }`. See
  [opening items](docs/search-and-lists.md#opening-items).
- `Element::wrap`, `row_gap` and `column_gap` for rows and columns that continue on
  another line. See [wrapping](docs/layout.md#wrapping).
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
  [docs/tables.md](docs/tables.md).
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
  to open an item. See [the rule](docs/widgets-design.md#principles).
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
  [routed listeners](docs/interaction.md#routed-listeners).
- **Breaking:** `CustomMeasure` has a lifetime and is no longer `Copy`, `Clone` or
  `PartialEq`, because it lends the text measurement.
- **Breaking:** `SemanticAction` has a `SetLineSelection` variant, for `Element::accessibility_text`.
- **Breaking:** calling an `Application` hook builder again adds a hook instead of
  replacing the earlier one, so a plugin can be a function from `Application` to
  `Application`. One veto of `close_requested` or `quit_requested` wins. See
  [several hooks and plugins](docs/application.md#several-hooks-and-plugins).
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

[Unreleased]: https://github.com/hxyulin/rxui/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/hxyulin/rxui/releases/tag/v0.2.0
[0.1.0]: https://github.com/hxyulin/rxui/releases/tag/v0.1.0
