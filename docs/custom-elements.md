# Custom elements

Measurement and hit testing need the default `layout` feature;
preparation and painting need `rendering`.

A custom element is an application-defined leaf. It takes part in layout like a
label or image, receives pointer input through the ordinary listeners, and paints
with the RXUI drawing painter. Implement `CustomElement` and wrap the value with
`custom(...)`:

```rust
use rxui::{CustomElement, CustomMeasure, ElementInfo, NumericValue, UiError, custom, prelude::*};
use rxui::drawing::{PaintSession, Rect};

#[derive(PartialEq)]
struct Meter { fraction: f32 }
impl CustomElement for Meter {
    type State = ();
    fn measure(&self, request: CustomMeasure<'_>) -> [f32; 2] {
        [request.known[0].unwrap_or(120.), 8.]
    }
    fn paint(&self, _: &(), element: &ElementInfo<'_>, paint: &mut PaintSession<'_, '_>)
        -> Result<(), UiError> {
        let b = element.content_bounds;
        paint.fill_rect(Rect::new(b.x, b.y, b.width * self.fraction, b.height), element.color)?;
        Ok(())
    }
}

custom(Meter { fraction: 0.4 })
    .key("progress")
    .fill_width()
    .accessibility_role(SemanticRole::ProgressIndicator)
    .accessibility_label("Upload")
    .accessibility_numeric_value(NumericValue { value: 0.4, min: 0., max: 1., step: None })
```

## Contract

- **Description.** The value is part of the view's owned description and is rebuilt
  on every evaluation. Reconciliation keeps the retained node while the element type
  stays the same. `measure_eq(previous)` decides whether a description change invalidates
  measurement. It defaults to `self == previous`, preserving `PartialEq` behavior.
  Override it to ignore paint-only fields: returning true promises identical
  `measure` and `baseline` output for every identical input. For example the
  meter above can return `true` because `fraction` only affects painting.
  Constraints, styles and font changes still invalidate measurement independently.
  Painting, hit testing and semantics always use the latest description.
- **Repainting.** RXUI draws a frame only if something in the window looks different.
  `paint_eq(previous)` decides that for a new description, and also defaults to
  `self == previous`. A value that shares its content, such as samples behind an `Rc`,
  must not compare equal after that content changed: compare a revision number as well,
  or return `false` from `paint_eq` to draw whenever the view is evaluated. If the
  content changes without an evaluation, call `AppContext::request_redraw`.
- **Measurement.** `measure` returns the content size in logical units, excluding
  padding and border. `CustomMeasure` carries the sizes layout already fixed
  (`known`), the space the parent offers (`available`, a Taffy `AvailableSpace`)
  and the inherited font size and text style. It also [measures text](#text). Explicit sizes from `width`, `height` and friends
  win over the measurement. Non-finite or negative results fail preparation with
  `UiError::InvalidGeometry`. Font size and typography changes measure it again.
- **Baseline.** `baseline` returns the distance from the top of the content box to the
  first line's baseline, for a row with [baseline alignment](layout.md#sizing-and-flex-distribution).
  Without one, the bottom edge aligns.
- **Hit testing.** `hit_test` receives a point relative to the border box. It
  narrows targeting for elements that already take pointer input (pointer
  listeners, a cursor, `focusable(true)` or `PointerEvents::Block`) and for wheel
  scrolling. The default accepts the whole box.
- **Preparation.** `prepare` runs in `UiPainter::prepare` for every visible custom
  element, outside any render pass. `CustomPrepare` lends the RXUI drawing `Painter`
  (text, path and image preparation), the `TextSystem` for shaping, the frame's
  render format and the raster scale. Load fonts through `UiPainter::fonts_mut`
  instead, so text measurement is invalidated.
- **Paint bounds.** `paint` may draw anywhere, so RXUI draws everything earlier first.
  Return the area that `paint` draws in from `paint_bounds`, and the texts around the
  element can share GPU draws. Leave out the antialiased edge, the background and the
  border. If `paint` draws outside the area, earlier text can cover the drawing. A path
  with sharp corners reaches up to four physical pixels beyond its `bounds()` when it is
  filled or stroked with sharp joins: include them, `4. / raster_scale` in logical units.
  Bounds that are not finite count as `None`.
- **State.** `State` is created with `Default` on first preparation and retained
  by the painter per element identity, like prepared text. It is replaced when the
  element at that identity changes to a type with a different state type, and
  dropped when the element is removed or `UiPainter::forget` releases the placement.
- **Painting.** `paint` records draws after the element's shadow, background and
  border, and before focus decoration. The session is already transformed to
  logical units and clipped to the element's clip, including a rounded ancestor
  clip. `ElementInfo` gives bounds, resolved paint (text color, background, radii),
  typography and interaction state. Keep ink inside the element's bounds: culling
  and opacity layers only account for the bounds.
- **Semantics.** Custom elements default to `SemanticRole::Container`. Describe them
  with the ordinary builders: `accessibility_role`, `accessibility_label`, and the
  value and state builders in the [semantics contract](semantics.md).

Custom elements are leaves and reject children. Compose them with containers to
mix them with labels and images.

## Text

`CustomMeasure::measure_text` measures as a label at the same place would: with the
inherited style, the fonts and family mapping of the window, and its shaping kept for the
next layout. `CustomPrepare::layout_text` lays the same text out for painting, so both
agree, including wrapping, alignment and an ellipsis:

```rust
use rxui::{CustomElement, CustomMeasure, CustomPrepare, ElementInfo, TextWidth, UiError};
use rxui::drawing::{PaintSession, PreparedText, TextDraw};

#[derive(PartialEq)]
struct Caption(String);
impl CustomElement for Caption {
    type State = Option<PreparedText>;
    fn measure(&self, mut request: CustomMeasure<'_>) -> [f32; 2] {
        request.measure_text(&self.0, request.text_width()).size
    }
    fn baseline(&self, size: [f32; 2], mut request: CustomMeasure<'_>) -> Option<f32> {
        request.measure_text(&self.0, TextWidth::Available(size[0])).baseline
    }
    fn prepare(&self, state: &mut Self::State, element: &ElementInfo<'_>,
        cx: &mut CustomPrepare<'_>) -> Result<(), UiError> {
        let b = element.content_bounds;
        // A real element does this only when the text, width, style or density changed.
        let width = TextWidth::Available(b.width);
        let layout = cx.layout_text(&self.0, width, element.font_size, element.text_style)?;
        let options = cx.text_raster_options([b.x, b.y]);
        *state = Some(cx.painter.prepare_text(&layout, options)?);
        Ok(())
    }
    fn paint(&self, state: &Self::State, element: &ElementInfo<'_>,
        paint: &mut PaintSession<'_, '_>) -> Result<(), UiError> {
        let b = element.content_bounds;
        if let Some(text) = state {
            paint.draw_text(text, TextDraw::new([b.x, b.y]).color(element.color))?;
        }
        Ok(())
    }
}
```

- `measure_text_with` and `layout_text` take a font size and style, for a smaller unit
  behind a value. `cx.text_style(font_size, style)` returns only the drawing style, for
  an element that fills its own `TextBuffer`.
- One element can measure several texts. The first 64 keep their shaping, by the order
  of the calls, so measure them in the same order each time. For a long document,
  measure the lines in view, or compute the size from the line height.
- `FixedMeasure` answers `measure_text` too, so such an element works in tests with the
  `layout` feature alone. Your own `TextMeasure` does without a change; implement
  `measure_custom_text` to cache by the index of the text.

## Large canvases

Give the content of a canvas a component of its own, and let the parent hold only the
offset. Panning then evaluates the parent alone and keeps the descriptions of the content:

```rust
use rxui::prelude::*;

struct Canvas { offset: [f32; 2], nodes: Entity<Nodes> }
impl View for Canvas {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let [x, y] = self.offset;
        column()
            .fill_width()
            .fill_height()
            .clip()
            .on_wheel(cx.listener(|this, e: &WheelInput, _| {
                e.prevent_default();
                this.offset = [this.offset[0] - e.delta[0], this.offset[1] - e.delta[1]];
            }))
            .child(column().absolute().left(x).top(y).child(self.nodes.clone()))
    }
}
```

With 2,000 labelled boxes, `Ui::prepare` took 0.5 ms per step on an M5 Max, and 1.8 ms with
the boxes in the canvas's own view. The step still places every element, so mount only the
nodes in view when there are many more. Zoom changes the content, so it evaluates `Nodes`.
[Pinches](interaction.md#routed-listeners) reach the canvas through `on_pinch`.

## Controls in your own crate

A control needs no component of its own. Write a function that takes the current value
and the application's `Listener`, and returns an `Element`:

```rust
use rxui::{Dispatch, Element, prelude::*};

pub struct LevelEvent { pub value: f32 }

/// A level from 0 to 1. The application stores the value.
pub fn level(value: f32, change: Listener<LevelEvent>) -> Element {
    column()
        .size(100., 20.)
        .focusable(true)
        .accessibility_role(SemanticRole::Slider)
        .accessibility_orientation(Axis::Horizontal)
        .on_pointer_down(change.map(|e: &PointerInput| LevelEvent {
            value: (e.local_position[0] / e.bounds.width).clamp(0., 1.),
        }))
        .on_key_down(Listener::new(move |input: &KeyInput, cx| {
            let step = match input.event.key {
                KeyboardKey::ArrowLeft => -0.1,
                KeyboardKey::ArrowRight => 0.1,
                _ => return Ok(Dispatch::Unchanged),
            };
            input.prevent_default();
            change.dispatch(&LevelEvent { value: (value + step).clamp(0., 1.) }, cx)
        }))
}
```

- **Listeners.** `Listener::new` handles an event without a component, and
  `Listener::map` converts an event for the application's listener. Return the
  application's result, or `Dispatch::Unchanged` when nothing visible changed.
- **Behavior on another element.** Every `on_*` call
  [adds a listener](interaction.md#routed-listeners), so a function that takes an
  `Element` can add `on_hover` without replacing the application's.
- **Popups.** `popover(...).passive()` leaves the window behind it interactive, and
  `.surface(...)` gives the popup its role. See
  [overlays](overlays-and-commands.md#controlled-popovers-and-dialogs).
- **Focus.** `roving_focus` makes a group one Tab stop with arrow keys between its
  items. `FocusHandle::focus_bound` moves focus from a listener made with
  `Listener::new`. See [the focus API](focus-and-tabs.md#focus-api).
- **Accessibility.** The [state builders](semantics.md#custom-widget-roles-and-state)
  cover positions in a set, multiple selection and orientation.
- **Application hooks.** A crate that needs them exports an `install` function; see
  [plugins](application.md#several-hooks-and-plugins).

[tests/outside_controls.rs](../crates/rxui/tests/outside_controls.rs) builds and tests
such controls through the public API alone.

## Lines over long or live data

`Trace` from `rxui::drawing` draws a chart line whose cost follows its width in pixels
instead of the number of samples. The application keeps its history and lends it
through `TraceSource`. An index must keep naming the same sample, so count the
samples you drop from the front.

```rust
use rxui::drawing::{TraceSample, TraceSource};
use std::{collections::VecDeque, ops::Range};

struct History { dropped: u64, samples: VecDeque<(f64, f64)> }
impl TraceSource for History {
    fn range(&self) -> Range<u64> {
        self.dropped..self.dropped + self.samples.len() as u64
    }
    fn sample(&self, index: u64) -> TraceSample {
        let (time, value) = self.samples[(index - self.dropped) as usize];
        TraceSample::new(time, value)
    }
}
```

Keep one `Trace` per line in the element's `State`. In `prepare`, call
`trace.prepare(cx.painter, cx.format, view, &history)` with the data at the edges of
the plot and its size in physical pixels. In `paint`, clip the session to the plot and
call `trace.draw(&mut paint, bounds, style)`. `style` is a `PolylineDraw`; give it
`LineJoin::Round`, because miters turn noise into spikes, and a width in physical pixels.

- Each slice of the horizontal axis, at most a pixel wide, keeps its lowest and highest
  sample. A one-sample spike stays visible at any zoom.
- New samples add only their own points. Moving the view by less than a quarter of its
  width, or zooming within a factor of two, reads no samples. Past that the trace reads
  the samples around the view again, at about 2 ns each on an M5 Max.
- Each draw uploads the points in view, at most about three per pixel.
- `TraceSample::break_before` and values that are not finite leave gaps.
  `Trace::stepped` holds each value until the next.
- Positions are `f64` and are stored relative to a nearby origin. Subtract your own
  origin first if a clock or counter exceeds 2^53.
- Call `Trace::reset` after editing samples in place.
- Dashes are not supported. Draw the few segments of a dashed line with `draw_lines`.
- Preparation fails on devices without storage buffers in vertex shaders, such as
  WebGL2.

Axes, legends, units, cursors and hit testing stay in the application. The
[dashboard measurements](performance/dashboard.md#how-to-draw-chart-lines) compare
`Trace` with line segments and raw points.

## Testing

`TestUi` tests layout, input, focus and semantics of a view with custom elements
without a GPU; see [headless testing](application.md#headless-testing). `measure`,
`hit_test`, listeners and accessibility properties work as in a window.

`prepare` and `paint` are skipped, because `prepare` lends a device that would accept
work and draw nothing. They run only in `TestUi::render`, which needs a GPU. If input
handling reads geometry that `prepare` publishes, such as an axis range, that geometry
stays at its default in these tests. Compute it in the view, `measure` or the listener
to test it without a GPU.

## Text input clients

A focusable element can take typed text and IME composition, so an application can
build its own editor (rope-backed, multi-cursor, modal) with the same keyboard
layouts, dead keys and input methods as the built-in [text inputs](text-input.md).
Mark it with `.text_input_client(true)` and listen for committed text and
composition:

```rust
use rxui::{Bounds, custom, prelude::*};

custom(EditorSurface { /* rope snapshot, carets, scroll */ })
    .key("editor")
    .fill_width().fill_height()
    .text_input_client(true)
    .ime_cursor_area(Bounds { x: caret_x, y: caret_y, width: 1., height: line_height })
    .on_pointer_down(cx.listener(|this, event: &PointerInput, _| {
        event.focus();
        // Place the caret from event.local_position.
    }))
    .on_key_down(cx.listener(|this, event: &KeyInput, _| {
        // Editing keys, shortcuts and modal commands; prevent_default() keeps a
        // key's text out of on_text_insert and Tab from moving focus.
    }))
    .on_text_insert(cx.listener(|this, event: &TextInsertInput, _| {
        this.preedit = None; // an IME commit replaces the preedit
        this.insert_at_carets(&event.text);
    }))
    .on_ime(cx.listener(|this, event: &ImeInput, _| match &event.event {
        ImeEvent::Preedit { text, cursor } => this.preedit = Some((text.clone(), *cursor)),
        ImeEvent::Cancel(_) => this.preedit = None,
    }))
```

The application owns the document, carets, selection, preedit display and
undo; RXUI only routes input and drives the platform IME. The flag works on any
element, but a custom element painting its own text is the intended client.

- **Opt-in.** `.text_input_client(value)` also makes the element focusable unless
  `.focusable(...)` was already called, for either value, so a view can switch it
  off (for example while read-only) without losing focus. The element is a client
  while it is focused, enabled (visible, not inert, inside any open modal) and the
  placement is active; `Ui::focused_text_client` reports it. Text inputs, text
  areas and selectable labels ignore the flag. A focusable element without it gets
  no text or IME events, even if it has the listeners.
- **Routing.** `on_text_insert` and `on_ime` run from the focused client up to the
  root (target and bubble phases, no capture phase), so a wrapping container can
  handle a child's text. `stop_propagation()` ends the route. Like other listeners,
  they invalidate their owner, and the next text event reconciles the updated
  description first, so successive events without a frame see the application's
  latest state.
- **Keys first.** Every key reaches key listeners, capture then bubble, before its
  text. A key-down listener that calls `prevent_default()` suppresses the text that
  key would insert, as for `j` as a motion in a Vim-style normal mode, and the
  host's default for that key. Shortcuts with Command or Control (without Alt)
  insert no text. Editing keys (arrows, Backspace, Delete, Enter, Home/End, Page
  Up/Down) arrive only as key events; clients implement them.
- **Committed text.** `TextInsertInput::source` is `Keyboard` for typed text,
  `Ime` for an IME commit and `Paste` for the standard Paste command's host default.
  The text is the platform's output, unnormalized: it can hold several characters
  or a line break. Keyboard text and paste are dropped while the client is
  composing, as in built-in inputs; an IME commit then ends the composition.
- **Composition.** `ImeEvent::Preedit` carries the composing text and the IME's
  selection or caret as UTF-8 byte offsets into it (`None` hides the composition
  caret). Display it at the caret without changing the document. An empty preedit
  clears the display while composition continues; outside composition it is not
  delivered. Invalid offsets or control characters fail `Ui::text_input` with
  `UiError::InvalidTextValue`. A commit ends composition through
  `on_text_insert` with source `Ime` and sends no cancellation; the commit may be
  empty, which still replaces the preedit.
- **Cancellation.** `ImeEvent::Cancel(reason)` ends composition without a commit:
  `Host` (Escape, or the platform disabled the IME), `FocusChanged`, `Deactivated`
  (the window lost activation), `Pointer` (a primary press on the composing client
  or its descendants, delivered before that press's listeners run, even if they
  prevent the default), `Unavailable` (the flag was switched off, or the element
  became inert, hidden or non-focusable) and `Removed`. A removed client's
  cancellation goes to the listeners captured at its last preedit, so a surviving
  owner can clean up. Cancellations that do not come from a text or pointer event
  are delivered during the next preparation, before further input; any framework
  cancellation changes `Ui::ime_reset_revision` so the host restarts the platform
  session. These mirror the built-in inputs.
- **Candidate window.** `.ime_cursor_area(bounds)` gives the caret rectangle in
  logical units relative to the element's border box. Rebuild it in the view as
  the caret moves; `Ui::ime_cursor_area` translates it to window coordinates from
  the prepared geometry, and the native host forwards changes to the platform.
  Without it, the content box is used. Non-finite values or a negative size make
  `Ui::ime_cursor_area` fail with `UiError::InvalidGeometry`.
  A custom editor that measures its caret during `CustomElement::prepare` can use
  `.ime_cursor_area_with(move || Some(geometry.borrow().caret))` instead. The
  provider reads retained application geometry when queried; the native host
  queries again after custom preparation, before submitting that same frame.
  No follow-up animation frame is needed just to publish the measured rectangle.
  The callback must only read geometry, and may also be called before preparation.
  Returning `None` uses the content box; the last static/deferred setter wins.
- **Tab.** Tab and Shift+Tab reach key listeners before the host moves focus.
  Calling `prevent_default()` on the key-down keeps focus in the client, so it can
  indent or insert a tab. Leave a way out of the editor for keyboard users, for
  example only capturing Tab in an insert mode, as the example does.
- **Clipboard and commands.** The default Paste command inserts clipboard text
  with source `Paste`. Copy, Cut, Undo, Redo and Select All are disabled for a
  client unless it registers its own handlers with `.on_command::<C>(...)`; read
  and write the clipboard through `AppContext::read_clipboard_text` and
  `write_clipboard_text`.
- **Accessibility.** Name the client with `accessibility_label`, and publish its text,
  caret and selection with `accessibility_text`. See
  [text that an element paints itself](semantics.md#text-that-an-element-paints-itself).

The native host enables the platform IME while a client is focused (it does not,
as it does for password inputs, refuse composition), places the candidate window
at the reported area, and routes winit's key text, `Ime::Preedit`, `Ime::Commit`
and `Ime::Disabled` to the client. It schedules no caret blink for clients;
animate the caret with the client's own timing if needed.

### Custom hosts

A custom host feeds a client through the same entry point as the built-in inputs:

1. Route each key through `Ui::key`. Unless its `default_prevented` is set, apply
   the host's Tab traversal; then, while `Ui::focused_text_client()` is `Some`,
   send the key's produced text as `TextInputEvent::Insert` and Escape as
   `TextInputEvent::CancelComposition`. Send no other editing events.
2. Send IME preedits, commits and platform cancellation as
   `TextInputEvent::Preedit`, `Commit` and `CancelComposition`, and clipboard
   text as `Paste`.
3. Enable the platform IME while `Ui::accepts_ime()` is true, restart it when
   `Ui::focused_element()` or `Ui::ime_reset_revision()` changes, and place the
   candidate window at `Ui::ime_cursor_area` after input and after each
   preparation.

```sh
cargo run -p rxui --example custom_text_client_window --features native --locked
```

The [example](../crates/rxui/examples/custom_text_client_window.rs) is a small
editor with insert and normal modes, Tab indentation and IME composition.

### Crisp coverage text

For text drawn directly in the logical window coordinate system, prepare with
`cx.text_raster_options(origin)` and draw at that same `origin`. Compute the origin
only after clamping scrolling or revealing a caret. For a virtualized line it
includes the line's top, any horizontal window offset, editor insets and current
scroll. Separate overlays need their own origins.

Retain the shaped layout and prepare new GPU text only when layout, density, or
fractional physical origin changes; whole physical-pixel translations reuse the
same prepared resource. The phase key can be computed with
`origin.map(|v| (v * cx.raster_scale).rem_euclid(1.))`. Do not round only the origin
to a quarter-pixel bin for the cache key: each glyph's fractional local position
can cross a different bin boundary. The RXUI drawing glyph cache bounds the actual
quarter-pixel raster variants.

The helper assumes RXUI's positive uniform draw scale. If custom painting adds
rotation, shear or nonuniform scaling, select RXUI drawing's ordinary filtered text
preparation or use its explicit placement contract for a suitable final transform.
