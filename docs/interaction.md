# Input, scrolling and split panes

RXUI keeps application data in entities and interaction in each retained UI
placement. These controls use the same `cx.listener(...)` bindings as buttons and
text inputs. A listener receives its owner's current mutable state and a typed
context; no central message enum or separate input dispatcher is required.

Try the standalone [workspace example](../crates/rxui/examples/workspace_window.rs):

```sh
cargo run -p rxui --example workspace_window --features native --locked
```

It includes a controlled sidebar, a nested vertical split, two fixed-height virtual lists,
programmatic scrolling, an editable name, a captured draggable card and file rows to
drop on it. A second
window shares pane sizes, selection and card position, while the framework keeps
scroll, capture, hover and focus separate. Custom interaction values stored in the
shared entity still follow ordinary shared-state semantics.

## Routed listeners

Elements expose `on_pointer_down`, `on_pointer_move`, `on_pointer_up` and
`on_pointer_cancel`, plus corresponding `_capture` builders. `on_key_down` and
`on_key_up` also have capture variants. Ordinary callbacks run from the target up
to its ancestors; capture callbacks run from the root down to the target first.
The target's callbacks report `EventPhase::Target` in either traversal. Passive
children can target an ancestor with a pointer listener. Bounds, clipping,
sibling paint order, disabled state, inertness and pointer policies still apply.

```rust
column().size(180., 100.).focusable(true).cursor(Cursor::Grab)
    .on_pointer_down(cx.listener(|this, event: &PointerInput, _| {
        if event.button == Some(PointerButton::Primary) {
            this.drag_origin = this.position;
            event.capture_pointer();
            event.focus();
            event.prevent_default();
        }
    }))
    .on_pointer_move(cx.listener(|this, event: &PointerInput, _| {
        if let Some(delta) = event.drag_delta() {
            this.position = [this.drag_origin[0] + delta[0],
                             this.drag_origin[1] + delta[1]];
        }
    }))
```

`PointerInput` carries logical window position, position relative to the executing
element, current border/parent-content bounds, modifiers, changed/held buttons,
and the original captured position/bounds. `target` is the routed target;
`current_target` is the executing listener; `hit_target` independently reports the
element under the pointer. Keyboard callbacks carry logical key identity,
pressed/released state, repeat and modifiers. Character keys are distinct from
IME/committed text insertion, which reaches built-in inputs or a
[text input client](custom-elements.md#text-input-clients) after the key's listeners;
`prevent_default()` on the key-down suppresses that text.

An element can have several listeners for one event. Each `on_*` call adds one, and
they run in the order they were added, so a control's own listener does not replace the
application's. They share one event: `stop_propagation()` skips the elements after this
one but not its other listeners, and `prevent_default()` from any of them counts. The
event is handled if any listener handled it, and a listener whose component is gone does
not stop the others. The same holds for `on_click`, `on_change` and `on_submit` of
buttons and text inputs, and for every `on_*` builder of the standard controls, tabs,
splits, docks, menu items and overlays.

A control's event is a proposal, and no listener returns a decision about it. Each
listener gets the same proposal, whatever an earlier one did with it. The state that the
application stores after the last listener counts, so let one listener decide and the
others only observe. A policy that must return one answer, such as `Dock::drop_policy`,
is not a listener: setting it again replaces it.

Requests apply after the element's listeners ran. `stop_propagation()` ends the remaining route
without cancelling the default action. `prevent_default()` cancels that dispatch's
control default without ending propagation. Capturing or requesting focus on an
ancestor does not automatically override the descendant's default; prevent it
when taking ownership of the interaction. `.focusable(true)` includes a custom
container in sequential/accessible focus without creating button or editing
behavior. `.cursor(...)` applies under the pointer; the capture owner's cursor
wins during a drag. The full cursor set, including diagonal resizes, busy states,
drag feedback and `Cursor::Hidden`, is listed in [native feel](native-feel.md#cursors).

`capture_pointer()` routes subsequent motion and release to the requesting
element while a mouse button is held. Matching release ends capture automatically;
`release_pointer()` can end it explicitly. Leaving the viewport preserves capture.
Escape, host cancellation/deactivation, removal, hiding, inertness, changed control
axis and unavailable pointer input cancel it. Removal snapshots the old cancellation
route so surviving owner/ancestor listeners can still clean up before the next
prepared tree is exposed. A removed component's expired listener remains inert.
`cancel_reason` distinguishes Escape, Host and TargetUnavailable.

`click_count` reports consecutive primary presses at one spot (2 for the press
of a double-click, 3 for a triple-click) on the down event, and 1 on every other
event. The native host counts clicks within 500 ms and 4 logical units on the same
target; custom hosts pass their count to `Ui::pointer_with_text_clicks`, while
`Ui::pointer` always reports 1. A press on another element than the press before it
reports 1, whatever the host counted.

`on_hover` delivers a `HoverEvent` with `hovered: true` when the pointer's hit
target moves into the element's subtree and `hovered: false` when it moves out.
Leaves run innermost first, enters outermost first, so a card and its button
both see the pointer arrive. Leaving the window, native deactivation, removal,
hiding and disabling deliver leaves too. Like pointer listeners, a hover listener
makes the element a pointer target. For paint-only feedback on controls,
`hover_style` needs no listener.

`on_wheel` receives `WheelInput` for wheel and trackpad scrolling, from the element
under the pointer up to the root (target and bubble phases, no capture phase), with
logical content motion and modifiers. Default container scrolling follows unless a
listener calls `prevent_default()`, for example to zoom a canvas on Ctrl+wheel.
`WheelInput::source` says whether the delta is precise (`WheelSource::Precise`,
trackpads) or converted mouse-wheel steps (`WheelSource::Lines`); smooth scroll
containers animate only steps. Custom hosts call `Ui::wheel` for precise deltas and
`Ui::wheel_with_source` for steps; `Ui::scroll` remains the direct default
scrolling alone.

Shift with a mouse wheel scrolls horizontally on every native platform.

`on_pinch` receives `PinchInput` for a trackpad pinch, along the same route as the wheel.
Multiply the zoom by `1. + delta` and keep the point under `local_position` in place.
`gesture` is Started, Changed, Ended or Cancelled. Each event goes to the element under
the pointer at that moment, so listen on the canvas and not on its moving content.
Nothing zooms or scrolls by default.

- winit reports pinches on macOS only, among the desktop platforms.
- Browsers report them as wheel events with Ctrl, without a start or an end. A listener
  under the pointer receives them as `PinchPhase::Changed`; otherwise they stay wheel
  events. Ctrl with a mouse wheel looks the same there.
- On other platforms, zoom on `on_wheel` with Ctrl as well.

`Ui::pinch` routes the gesture in a custom host, and `TestUi::pinch` in a test.

`PointerButton` covers the primary, secondary, middle, back and forward buttons.
Back and forward presses route like the others and have no default action, so a
root `on_pointer_down` listener can navigate history. The native host drops any
further buttons. In the browser, back and forward stay with the page's own history
and do not reach views.

Capture is per UI and covers one mouse gesture with any of those buttons. It routes events delivered by the host; it is not an OS-wide drag session,
touch/pen API or cross-window capture service. To move or resize something, use the
capture pattern above: capture on press, follow `drag_delta()` on motion, and finish
on release or cancellation. To carry a value from one element to another, use drag
and drop.

## Drag and drop between elements

A drag carries one typed value from a source element to a target in the same window:

```rust
struct FileId(usize);

// Source
button(name)
    .on_drag_start(cx.listener(move |this, event: &DragStartEvent, _| {
        this.dragged = Some(id);
        event.start(FileId(id));
    }))
    .on_drag_end(cx.listener(|this, _: &DragEndEvent, _| this.dragged = None))

// Target
folder
    .on_drag_over(cx.listener(|this, event: &DragEvent<FileId>, cx| {
        if this.is_open(event.payload.0) {
            event.reject();
        }
        if std::mem::replace(&mut this.over_folder, true) {
            cx.unchanged();
        }
    }))
    .on_drag_leave(cx.listener(|this, _: &DragLeaveEvent, _| this.over_folder = false))
    .on_drop(cx.listener(|this, event: &DragEvent<FileId>, _| {
        this.move_file(event.payload.0, event.modifiers.alt);
    }))

// Preview, anywhere in the view
root.children(self.dragged.map(|id| drag_preview(label(self.name(id))).key("dragged")))
```

- **Start.** A primary press that moves 6 units asks the innermost source under the
  press. The drag begins only if its listener calls `start`. A shorter press clicks as
  usual. Text inputs, selectable text, scrollbars and splitters inside a source keep
  their own gesture, and so does a press that is captured or whose default is
  prevented.
- **Target.** The innermost element under the pointer with a listener for the payload's
  type is the target. An outer target does not see the drag, even if the inner one
  rejects it. One element can take several types. Every listener for the
  type runs, and any of them can reject.
- **Accept or reject.** `on_drop` alone accepts its type everywhere on the element.
  `on_drag_over` can call `reject()` for a value or position. It runs when the drag
  enters or moves, when a modifier key changes, and when content moves under a still
  pointer. The cursor is `NoDrop` over a target that rejects and `Grabbing` elsewhere.
- **End.** On release, `on_drag_over` runs once more at the release position. Then
  `on_drop`, `on_drag_leave` and `on_drag_end` run, in that order. `DragEndEvent::dropped`
  says whether a target took the value.
- **Cancel.** Escape, window deactivation and host cancellation run `on_drag_leave` and
  `on_drag_end` without a drop. Escape is consumed, so it does not also close a popover.
- **Preview.** `drag_preview` places its content below the pointer and moves it without
  evaluating the view. It takes no input or focus and is hidden from assistive
  technology. It returns an `Overlay`, so `width`, `padding` and `gap` apply.
- **Scrolling.** A drag held within 32 units of a scroll area's edge scrolls it, faster
  nearer the edge. It needs a host that calls `Runtime::begin_frame`, as the native and
  web hosts do.

The source may disappear during the drag, for example when its row scrolls out of a
virtual list. Hover listeners stay quiet until the drag ends, and pointer listeners do
not run. Drag listeners make their element a pointer target.

A drag has no keyboard equivalent. Offer the same change through a command or menu
item, as with any pointer-only gesture.

[Docking](docking.md) keeps its own header drags. Files dragged in from other
applications arrive through `Application::file_drop`, which has
[no position](window-state-and-files.md#native-file-notifications). Dragging out to
other applications is not provided.

## Scroll references and visible controls

Existing `.scroll_y()`, `.scroll_x()` and `.scroll()` builders continue to provide
retained scrolling without a visible bar. As in CSS, a scroll container's padding
belongs to the scrollable area: content clips at the padding box and scrolls under
the padding, the end padding is reachable, and focus reveal keeps the padding
between a revealed child and the edge. Attach `.scroll_handle(handle.clone())`
to a scroll-enabled viewport for commands/metrics, or use a stock scroll area:

```rust
scroll_area(column().children(rows))
    .handle(self.rows.clone())
    .axes(ScrollAxes::Vertical)
    .fill_width().height(320.)
```

`scroll_area(content)` defaults to vertical scrolling and a 12-unit persistent
scrollbar gutter. `.axes(ScrollAxes::Horizontal | Both)`, `.scrollbars(false)` and
`.scrollbar_size(...)` select the presentation, and
`.scrollbar_style(ScrollbarStyle::Overlay)` draws thin bars over the content
without gutters, as on macOS ([conventions](native-feel.md#platform-conventions)).
It needs bounded parent space;
its default flex growth/basis and zero minima allow it to occupy the remaining
space below a fixed header. Gutters stay reserved when content fits, avoiding
layout jumps. `scrollbar(handle, axis)` can also be placed separately in the same
UI. Unbound/zero-range bars are disabled, omit focus and resize actions, and keep
painting their track/thumb where geometry is available.

Bars support captured thumb dragging, clicking the track to center the thumb,
axis arrows, PageUp/PageDown, Home/End and accessible numeric actions. Wheel input
over the bar routes to its bound viewport. Escape restores the initial offset;
other cancellation ends the gesture at its current offset. Offsets clamp when
content or the viewport changes. Ordinary wheel motion still chains unused motion
through the viewport's scroll ancestors.

`ScrollHandle` is a cloneable placement reference, not a shared offset value. Bind
one handle to at most one viewport per UI. Duplicate bindings or a handle attached
to a non-scroll element produce `UiError`. Sharing a handle across windows is
supported: a listener/view context resolves the handle in its originating UI.
Initialization and ordinary application updates have no implicit placement.

```rust
button("Top").on_click(cx.listener(|this, _, cx| {
    this.rows.scroll_to(cx, [0., 0.]).expect("live viewport");
}))
```

`state(cx)` returns `Option<ScrollState>` with logical offsets, ranges, and the
size and bounds of the scrollport (the viewport's padding box). It is absent before the first layout or after removal. Reading
it in a `ViewContext` subscribes that mount to metrics; normal successful evaluation
replaces the read set, so stopping the read unsubscribes it. Listener/update reads
are snapshots and do not subscribe. First layout and queued commands can require
another evaluation before preparation settles. Four settling passes diagnose a
layout/metric feedback loop with `UnstableControlLayout`, leaving geometry unavailable
until a corrected retry.

Capture an explicit `ScrollPlacement` **inside a listener** when later work needs
that exact viewport:

```rust
let placement = this.rows.placement(cx)?;
// Capture placement in a task completion or app command:
placement.scroll_by(cx, [0., 120.])?;
```

An explicit placement resolves outside event dispatch, checks runtime identity,
and does not keep a removed viewport/window alive. Removal/replacement/closure
makes it `Disposed`. Commands queue until UI preparation, apply in order against
current geometry, and clamp then. A stale queued target cannot scroll its replacement.
Nonfinite offsets/deltas are rejected. `needs_prepare()` includes queued commands.

`.scroll_behavior(ScrollBehavior::Smooth | Instant)` on a scroll element,
`scroll_area` or virtual list selects whether mouse-wheel steps and `scroll_to`,
`scroll_by` and the reveal commands animate; the default,
`ScrollBehavior::platform()`, is Smooth on macOS and Windows and Instant elsewhere.
`jump_to` always applies immediately. Trackpad deltas, scrollbar and keyboard range
input, assistive actions and focus or caret reveal stay direct and end a smooth
scroll in flight. Smooth motion needs a frame clock and honors reduce motion; see
[animation](animation.md#smooth-scrolling).

## Controlled splits

```rust
split_row(sidebar, editor)
    .position(self.sidebar)
    .min_first(160.).min_second(400.)
    .divider_size(8.)
    .on_resize(cx.listener(|this, event: &ResizeEvent, _| {
        this.sidebar = event.position;
    }))
```

`split_row` changes the first pane's width; `split_column` changes its height.
They can nest and size naturally in bounded flex space. `SplitPosition::Fraction`
is a fraction of the space available for both panes, excluding the divider;
`Pixels` requests a logical first-pane size. Both pane minima constrain the
actual allocation. An oversized pixel request stays in application state so it
can be honored again when the window grows; merely pressing/releasing the divider
does not replace it with the current constrained size. Below the sum of the minima,
panes retain their minima, the split clips overflow, and the divider is read-only.

`ResizeEvent` proposes `position`, actual `first_size`, `available` space and a
`ResizePhase`: Begin, Drag, End, Cancel, Keyboard or Accessibility. The application
can accept, normalize or reject a proposal. Dragging retains the configured
fraction/pixels mode. Escape's Cancel restores the configured position at press;
host/removal cancellation ends at the current application position. Without an
`on_resize` listener the divider is read-only.

Dividers have a full hit strip and a narrower painted line. They use the resize
cursor, sequential focus, axis arrows in 8-unit increments and Home/End. Semantic
snapshots expose logical numeric values/min/max/step; AccessKit uses ScrollBar and
Splitter roles, numeric SetValue/Increment/Decrement actions, and physical separator
orientation for splits. These actions use the same retained/controlled update path.
Native AX actions and pointer dragging were exercised on macOS; full VoiceOver
navigation/announcement usability is not established by those checks.

## Hosting and performance boundaries

Application forwards logical mouse/keyboard events, modifiers, cancellation,
native cursors and accessible range actions. Custom hosts prepare geometry before
input, route pointer events through `pointer_with_text` when using shaped editing,
and call `Ui::key`. Honor its `default_prevented` result before applying ordinary
Tab, button or text defaults. Ui handles range keys and capture Escape itself.
Forward `PointerEvent::Cancelled` on platform/device cancellation or deactivation;
`set_active(false)` also queues cancellation callbacks for the next preparation.
`needs_prepare()` includes that pending work. Dispose a placement's GPU caches
with `painter.forget(&ui)` and drop the UI when removing it.

Pointer payloads and warmed routing buffers avoid per-motion payload/path allocation;
optional listener configuration is boxed only on elements that use it. Listener
callbacks conservatively invalidate their owner unless they call
`cx.unchanged()`, which also reports `Dispatch::Unchanged` so the host need not
redraw; a pointer-move listener outside a drag should. Use child entities to keep
large pane descriptions outside a frequently resized parent. Stock scrollbar
motion has no application callback and changes geometry without view evaluation,
text measurement or Taffy layout unless a view explicitly reads metrics. Split
resizing changes layout and may reflow/measure text; retaining a pane description
does not remove that work.

All rows remain retained and scrolling refreshes tree geometry. There is no
virtualization or constant-cost large-list guarantee. See the
[CPU measurements](performance/interaction.md) for reproducible workloads and limits.
The later [scrolling diagnosis](performance/scrolling.md) exercises real text,
recording, queue submission and native accessibility publication; geometry-only
timings do not establish a native frame budget.
[Focus groups and controlled tabs](focus-and-tabs.md) now supply remembered
placement-local focus, keyboard cycling, selection/close proposals and retained
or selected-only panels. The [controlled docking tree](docking.md) composes those
controls and adds pointer header drops with previews. Cross-native-window detach
remains separate work.

## Raw keyboard input and deactivation

`Element::raw_keyboard(true)` suppresses keyboard defaults while the focused
route includes that element. Put it on the root to cover the whole window, or
on a focusable view for a local control mode. With no focused element the root
route applies. Listeners still receive capture, target and bubble events, including
Tab, Escape, Enter/Space, modifiers, repeats and releases. Commands, focus traversal,
control activation, gesture Escape cancellation and native text/IME defaults do
not run. `Ui::raw_keyboard()` exposes the current policy to custom hosts; native
hosting also disables IME while that route is raw. Explicit pointer and command
operations retain their usual behavior.

A root `on_key_down_capture` listener can already call `prevent_default()` to
suppress defaults for selected keys, including standard shortcuts. It does not
stop propagation; call `stop_propagation()` separately if children should not see
the key. Raw mode applies the same prevention automatically for every key in its
route and also suppresses native IME commits. Capture listeners are a useful place
to collect held input independently of the focused child:

```rust
column()
    .raw_keyboard(self.control_mode)
    .on_key_down_capture(cx.listener(|this, input: &KeyInput, _| {
        if this.control_mode && input.event.physical_key == PhysicalKey::KeyW {
            this.forward = true;
        }
    }))
    .on_key_up_capture(cx.listener(|this, input: &KeyInput, _| {
        if input.event.physical_key == PhysicalKey::KeyW {
            this.forward = false;
        }
    }))
```

`KeyEvent::key` remains the layout-dependent logical identity. `physical_key`
identifies a position independently of the active layout: for example, a French
layout can produce logical `"z"` at `PhysicalKey::KeyW`. Common positions have typed
variants, function keys use `Function(number)`, and other identified positions use
`Code(String)` with winit KeyCode spelling. `Native(String)` preserves native
unidentified codes; `Unidentified` is available to custom hosts without physical
information. Logical Shift, Control, Alt, Super, lock keys, Insert, Pause,
PrintScreen, ContextMenu and function keys now have typed `KeyboardKey` variants
instead of `Other` strings. Existing `KeyEvent` literals must supply `physical_key`;
use `Default::default()` when the host has no physical identity.

`WindowInput` tracks physical keys and the buttons in `PointerButton::ALL`. Native deactivation drains the held state, sends key-up
and `PointerEvent::CancelledUp` for held buttons, cancels pointer gestures and then
calls `Ui::set_active(false)`. Cancelled button releases reach the capture owner
without clicking controls or committing a gesture; the following cancellation
ends capture. Key releases retain the press's logical and physical identities,
have `repeat: false` and cleared modifiers. Repeats do not add held keys. Late
native releases are deduplicated, and synthetic focus-gain presses never re-arm
controls. `Ui::key` accepts releases while inactive so custom hosts can safely
release after deactivating too; inactive presses remain suppressed.

`Application::window_active_changed` runs after these releases and pointer unlock,
with a `WindowHandle` and a fresh `AppContext` for updating view state.
`WindowHandle::is_active` provides a snapshot. Clear application control mode on
loss and require an explicit action to re-enter it. A key-up follows the current
focus route; the framework cannot release state in a removed listener. Applications
collecting held input should use a stable root capture listener and clear their
input snapshot on the activation callback as well.
