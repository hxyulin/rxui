# RXUI design

This page explains the model behind RXUI and the reasons for it. For the exact behavior, read
[views, state and hosting](declarative-core.md) and the page of each area.

The priorities are a clear API, simplicity and predictable performance.

- Views describe the UI for the current state through element builders.
- Views and shared models use one typed handle, `Entity<T>`.
- State changes are synchronous on the UI thread. The UI work that follows is deferred and
  merged.
- A finished update invalidates the entity and the views that read it. There is no `notify()`
  call to forget.
- State of a widget belongs to its place in a window, not to the data that it shows.
- The application host is convenient, and every layer below it can be used without it.

## Layers

| Layer | Owns |
| --- | --- |
| `rxui-draw` | GPU resources, frames, passes, text shaping and glyph preparation |
| `rxui-host` | Native windows and surfaces, resize, suspension, presentation and redraw scheduling |
| RXUI runtime | Entities, dependencies, reconciliation, Taffy layout, interaction state, focus, painting and semantic output |
| RXUI native host | The connection of the runtime to `rxui-host`, native input, AccessKit, clipboard, IME, cursors and the application lifecycle |
| Application | Domain data, composition of views, commands, services and custom rendering resources |

The runtime opens no window and needs no GPU, so tests can run it headless. An application
with its own wgpu device supplies input, a viewport and a render target, and RXUI paints into
its encoder. See [embedding](wgpu-embedding.md). The [browser host](web.md) is a separate,
smaller host with its own lifecycle.

Repeated native resume restores presentation. It does not create models or windows again:
state survives a replaced surface and a suspended window.

## Who owns which state

| State | Owner |
| --- | --- |
| Data of one component: filters, the active tab | Fields of a view entity |
| Shared data: documents, projects, settings | Model entities, held by the views and services that use them |
| Interaction: hover, capture, scroll, selection, IME composition | The retained element in one placement |
| Prepared text, pipelines and custom renderer resources | Rendering caches or resources that the application owns |

Each piece of application data has one owner. Compute or cache derived values from that owner
instead of keeping a second copy that can change on its own.

The lifetime of an entity and the lifetime of a mount are different. Closing a window releases
its mounts with their widget state and callbacks. A document that another window shows stays
alive.

RXUI cannot see a change through ordinary Rust interior mutability. Change shared data with
the update API.

## Contexts

| Context | Purpose |
| --- | --- |
| `AppContext` | Create entities and windows, and run operations of the application |
| `Context<T>` | Change the current `T`, update other entities, and start tasks and effects |
| `ViewContext<T>` | Read tracked state, bind listeners and describe the UI of the current mount |

A view receives `&self` and an update receives `&mut T`. `ViewContext` cannot change state,
so evaluating a view has no side effects on application data. References from a context
cannot outlive the update, cross an `await` or move to another thread.

## Updates

```rust,ignore
document.update(cx, |document, cx| {
    document.title = "Untitled".into();
    document.modified = true;
});
```

1. RXUI checks the handle and takes exclusive access to the entity.
2. The closure runs synchronously.
3. RXUI releases the access and marks the entity and its dependents dirty.
4. At the next flush, observers and deferred work run without holding the entity.
5. Evaluation and redraw of the affected windows happen once, however many updates came
   before.

Two increments in one closure change the value by two at once. The UI follows in the next
frame.

An update is a boundary for borrowing and scheduling, not a transaction. RXUI does not undo
changes when the application code fails later.

Invalidation works on whole entities. RXUI does not look at which field changed and does not
require `T: PartialEq`. This keeps the rule simple, at the cost of an evaluation when
nothing visible changed. `cx.unchanged()` avoids it. Split a model into several entities when
its parts change at different rates.

## Listeners

```rust,ignore
button("Increase").on_click(cx.listener(|this, event, cx| this.value += this.step))
```

The callback receives the current value of its component, not a copy from the time when the
view was described. Nothing needs to be cloned into the closure, and there is no central
message type. A captured value, such as a document ID, is a snapshot as in any Rust closure.

A listener holds its owner weakly, so a stale callback neither revives its owner nor reaches
another one. A listener passed to a child stays bound to the component that created it.

Pointer, keyboard and assistive activation run the same listener.

## Components and dependencies

Reading an entity in `view` makes the mount depend on the whole entity. When an evaluation no
longer reads it, the dependency ends. Reads in an update handler create none.

Placing a child `Entity<View>` creates a boundary. The parent does not follow the fields of
the child unless it reads them. An entity keeps its own state, so placing it again does not
pass new constructor arguments to it: update the child, or let it read a shared model.

A part without state is an ordinary function:

```rust,ignore
fn counter_controls(value: i32, increment: Listener<ClickEvent>) -> impl IntoElement {
    row()
        .child(label(format!("{value}")))
        .child(button("+").on_click(increment))
}
```

`view` cannot create entities, because each call would make new state. Create child entities
in an initializer or an update. For state of one placement, use `cx.use_state`.

## Identity

| Identity | Meaning |
| --- | --- |
| Entity | One persistent value |
| Mount | One placement of a view in a window |
| Key | A child within its parent |

Children that do not change can rely on their position. Children of a changing list need
stable keys, so that focus and editing state follow the item and not the position. Keys are
unique among siblings only.

## Which change costs what

| Change | Work |
| --- | --- |
| Hover, selection, caret blink | Painting; shaped text is kept |
| Text color or opacity | Painting; text layout is kept |
| Text or font | Shaping, layout and prepared text of that element |
| Width or constraints | The affected layout, and wrapping of text |
| A callback | Nothing beyond the new handler |

Preparation finishes before RXUI acquires a surface, so shaping and uploads do not hold a
frame. The whole visible UI is painted for each new frame: RXUI has no partial redraw of a
surface.

## Controlled values

The application's value is authoritative for text fields and other controls. A control
proposes a change and shows what the application answers. This gives validation, undo and
shared values one place. Text edits are answered in order without waiting for a frame, so
fast typing loses no characters. IME composition stays in the control until it is committed.

## Scheduling

Rendering is on demand: an idle application draws nothing. Timers such as the caret blink use
deadlines, and animation asks for each next frame.

Background work computes owned data and returns to the UI thread as an update. State and tasks
continue while a window is hidden or has no surface. A failed presentation does not stop them.
