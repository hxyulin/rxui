# Views, state and hosting

This page describes the state runtime, how a view becomes retained elements, what survives
an update, and the steps of a host that does not use `Application`.

## Entities and updates

An `Entity<T>` owns state that persists between frames. Cloning it shares the state,
including any `Task` stored in it. A `Mount<T>` is one placement of an entity. Mounting the
same entity twice gives two independent placements.

The runtime works without a window, layout or a GPU:

```rust
use rxui::Runtime;

let mut runtime = Runtime::new();
let (counter, mount) = runtime.update(|cx| {
    let counter = cx.new(|_| 0_u32);
    let mount = cx.mount(&counter).unwrap();
    (counter, mount)
});

let increment = runtime.evaluate(&mount, |_, cx| {
    cx.listener(|count, _: &(), _cx| *count += 1)
}).unwrap();

runtime.update(|cx| increment.dispatch(&(), cx)).unwrap();
runtime.flush().unwrap();
assert!(runtime.is_dirty(&mount).unwrap());
assert_eq!(runtime.evaluate(&mount, |count, _| *count).unwrap(), 1);
```

The [counter_state example](../crates/rxui/examples/counter_state.rs) is a console program
on the same runtime: `cargo run -p rxui --example counter_state`.

- **Updates are synchronous.** An update marks every mount that read the entity as dirty. An
  update or listener that leaves its state as it was calls `cx.unchanged()`, which skips the
  invalidation and the observers.
- **Reads are tracked during evaluation.** Each evaluation that returns replaces the read set
  of the one before. Reads in an ordinary update do not subscribe. `ViewContext` can read
  state and create listeners, but cannot change state.
- **Listeners are weak.** A listener belongs to its owner and mount and receives the current
  `&mut T`. `dispatch` returns `Dispatch::TargetGone`
  and runs nothing when the mount or the owner is gone.
- **Effects wait for `flush`.** Deferred work and change observers run when the host calls
  `flush`, so several input events can share one evaluation. Observers see the final state,
  and pending notifications from one source merge. Keep the returned `Subscription` alive to
  keep an observer. A callback budget stops effect cycles with an error; the remaining work
  stays queued until you retry or clear it.
- **Invalid access is an error.** `Entity::read` and `Entity::update` panic, for example when
  the entity is already being updated. `try_read` and `try_update` return `AccessError`. Weak
  updates and listener dispatch return a result. Handles of another runtime or of a released
  entity are rejected.
- **There is no rollback.** After a panic in an update, access to the entity is restored and
  its mounts are dirty, but the changes stay. A panic during evaluation keeps the previous
  read set and leaves the mount dirty. A returned `Result::Err` is ordinary data.

## Views and identity

A `View` returns `impl IntoElement`. Builders such as `row`, `label` and `button` return an
`Element`, a description that owns its strings, properties and children.

`Ui::new(&mut runtime, root)` creates one placement of a root view. A child
`.child(entity)` creates a mount at its position. The child tracks its own reads: placing it
does not subscribe the parent to its state, and it can evaluate while the parent stays as it
is. Placements of one entity share its data, and each has its own focus, pointer capture and
scroll offsets.

RXUI compares each new description with the retained elements:

- Keys are integers or strings, unique among siblings. A keyed element of the same kind
  survives a reorder.
- An element without a key is matched by its position and kind.
- A changed kind, another entity at the same place, or a removal disposes the element and
  everything inside it. IDs of removed elements are not used again.
- A removed child mount releases its listeners, even if the application still holds the
  entity.
- A component cannot contain itself or one of its ancestors. RXUI reports this as an error
  before it builds the tree.

## Parts: content that follows a value

A change to a view builds and compares the whole view. `cx.memo(value, build)` makes a part
that is built again only when `value` differs from the last one:

```rust
let table = cx.memo((self.revision, self.selected), |this, _, cx| {
    table(cx)
        .columns([TableColumn::new("name", "Name").fill()])
        .rows(this.rows.len(), |row| [label(this.rows[row].clone())])
        .into_element()
});
column().child(label(self.status.clone())).child(table.fill_width().flex_grow(1.))
```

`build` gets the current state of the view, the value and a context of its own. A builder
that borrows from the view, such as a table, needs `.into_element()` at the end. A part is
also built when:

- it is new, or its last build failed,
- another entity, a `use_state` of its own, the theme, the window size, or a scroll or
  anchor handle that `build` read changes,
- a frame or wakeup that `build` asked for is due.

Listeners from `cx.listener` reach the current state of the view, also in a part that was
not built again. What a listener captures stays as it was when the part was built, so a
captured value belongs in the value of the part.

**The value must contain everything that `build` reads from the view, and everything that it
or a listener in it captures.** RXUI cannot see a read of a single field. It also cannot see
reads of globals, the locale or the contents of a `Cell`, so these belong in the value too.
If something is missing, a release build keeps the old content until the part is built for
another reason. For a long list or a history, use a number that the view increases with each
change.

Debug builds find most of these mistakes. They build a part each time its view is evaluated,
so they always show the current content and gain no speed. If the result is different
although the value is equal, they log one warning through the `log` facade, with the file and
line of the `memo` call. To tell whether a difference comes from the state, a debug build can
run `build` twice for one change.

The check compares what is painted, the layout, element keys, accessibility, the cursor,
pointer events, the placement of overlays, and the label and state of commands. Check the
value yourself for what it does not see:

- listeners and what they capture, handles, scroll settings, the order of focus, drag and
  drop, docking options, and settings of text input and editing,
- a part that reads the frame time, asks for a frame or wakeup, or shows a running animation,
- an element that is different in every build, such as a new image or a custom element that
  is not equal to one built from the same state, and what is in it.

If `build` reads the view through its own `Entity` handle, the part follows every change of
the view, as it would follow another entity.

Layout treats a part as a child view in the same place. The returned element is a box around
the content, and the sizing builders on it set its size, for example `.fill_width()` or
`.flex_grow(1.)`.

| Use | When |
| --- | --- |
| A part | The state belongs to this view, and the content follows from a few of its values. |
| A child view | The content has state of its own, appears in several places, or changes much more often than the view around it. The compiler and the tracked reads then rule out old content, but you have to split the state. |
| Neither | The content is small, so there is little to save. |

A part does not keep the rest of the view from being evaluated. Content that changes with
every sample or pointer move belongs in a child view, so that only that view is evaluated.

## State of one placement

`cx.use_state(|_| initial)` returns an `Entity<S>` for presentation state, such as an open
disclosure. RXUI creates it at the first evaluation and releases it when the placement is
removed. The slot is identified by the call site and the state type.
`cx.use_keyed_state(key, init)` gives one slot per key, for rows built in a loop. A slot
stays for as long as the placement, even if a later evaluation does not call it. Two windows
that show one entity have separate slots.

`cx.theme()` returns the theme of the placement, with overrides from the elements above it.
A view that reads it is evaluated again when that theme changes. Other views keep the
cheaper path that only repaints.

`cx.request_animation_frame()` asks for another evaluation on the next frame, and
`cx.frame_time()` returns its time. The host goes idle when no view asks. See
[animation](animation.md) for values that move by themselves.

## Mount and unmount callbacks

`ViewContext::on_mount` registers work for the first flush after the first successful
evaluation of a placement. It runs once per placement. If the placement is removed before
that flush, it does not run.

`ViewContext::on_unmount` registers cleanup for a flush after the last reference to the
mount is released. Each successful evaluation replaces the cleanup, and an evaluation that
does not register one clears it. A failed evaluation keeps the previous one.

Both callbacks receive `AppContext`, so they can update entities. Capture resources or
entity handles, not the `Mount` of the placement itself. `synchronize` only queues cleanup;
`flush` runs it.

## Hosting a view yourself

`Application` does this for native windows. A custom host follows this order:

1. Route input and finished work through synchronous updates, then flush effects.
2. Call `ui.prepare(&mut runtime, logical_size, &mut measurer)`. It evaluates dirty views,
   updates the retained elements and computes the affected layout.
3. With the `rendering` feature, call `painter.prepare(&ui, format, raster_scale)` before you
   acquire a surface frame. It prepares pipelines and changed text. Use the same `UiPainter`
   as the measurer, and register its fonts first.
4. Acquire a frame, begin a pass, call `painter.paint(&ui, &mut pass, draw_scale)`, then
   submit and present.

`Ui` owns no window, fonts, device or executor. `TextMeasure` supplies text sizes and a
generation number that changes with the fonts. Tests can supply fixed sizes; `UiPainter`
shapes real text. Layout is in logical units, and the host applies one scale when it paints.
`Ui` returns whether anything changed, so that the host can redraw on demand.

One `UiPainter` can prepare several placements on the same device. Call `forget(&ui)` when
you remove one. `UiPainter` rejects stale or missing resources before it records draws.

The [custom host example](../crates/rxui/examples/counter_custom_host.rs) implements an
rxui-host `Handler`. See also [embedding in a wgpu application](wgpu-embedding.md) and
[custom hosting](application.md).

## What an update costs

- An idle `prepare` checks the root and each mounted component for changes. It does not
  build descriptions or run layout.
- A dirty component builds and compares its whole description. A component that describes
  1,000 children does that work for a change to one of them. Split it into child views, put
  what stays the same into [parts](#parts-content-that-follows-a-value), or use a
  [virtual list](virtual-lists.md).
- Changes of color, position, hover and focus reuse layout and prepared text. A change of
  text or font measures that element again.
- Prepared text is kept by element, text, width, font generation and raster scale.
- An ordinary scroll container keeps all of its children, and its geometry work grows with
  them. A virtual list keeps only the rows near the viewport.

## Errors

A description is validated before the reads of its component are committed. Duplicate keys,
invalid sizes or colors, and children in a leaf element return `UiError`. A failure in a
later child or in measurement can follow components that are already updated, because there
is no rollback of the whole tree. Geometry is unavailable after a failure until a `prepare`
succeeds.
