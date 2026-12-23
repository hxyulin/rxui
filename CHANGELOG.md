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

### Changed

- `TestUi` has a second type parameter for its text measurement. It defaults to
  `UiPainter` with the `rendering` feature, so `TestUi<T>` keeps its meaning.
- **Breaking:** `TOOLTIP_DELAY` is now `HOVER_OPEN_DELAY`, which hover cards share.

### Fixed

- Focus that a closing popover returns to its owner no longer notifies that owner's
  focus listeners as a fresh entry.
- `rxui-draw` compiles for `wasm32`: upload buffers are released after submitted
  work completes without requiring them to be `Send`.

## [0.1.0] - 2026-10-25

Initial release.

[0.1.0]: https://github.com/hxyulin/rxui/releases/tag/v0.1.0
