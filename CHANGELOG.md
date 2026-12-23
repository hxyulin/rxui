# Changelog

RXUI follows [Semantic Versioning](https://semver.org). Below 1.0, a minor
version may contain breaking changes. The independently versioned
[draglet](crates/draglet/README.md) crate keeps its own version.

## Unreleased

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
- `Trace`, a line over a long or growing history that keeps reduced points on the GPU
  and uploads only new ones. See [docs/custom-elements.md](docs/custom-elements.md).
- `Painter::graphics` returns the context that owns the painter, so custom elements can
  create point buffers and other resources.
- `rxui-cli`: the `rxui` command lists, inspects, draws, drives and measures the
  windows of a running application on macOS and Linux, for scripts and coding agents.
  The application needs the `devtools` feature and `RXUI_DEVTOOLS=1`. Only the same user
  can connect. See [docs/devtools-cli.md](docs/devtools-cli.md).
- `rxui mcp`: the same commands as tools of a Model Context Protocol server over standard
  input and output, for coding agents. See
  [docs/devtools-cli.md](docs/devtools-cli.md#coding-agents).
- `dashboard_window` example: charts, a table and side panels with live values.

### Changed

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

### Fixed

- A list, tree or other control scrolls the page to its highlighted row only while it
  has focus. Pages with a list further down opened scrolled to it.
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

[0.1.0]: https://github.com/hxyulin/rxui/releases/tag/v0.1.0
