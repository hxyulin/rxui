# RXUI 0.3 reactions

Part of the [0.3 design](design-0.3.md). Status: proposed, built in `crates/rxui-slice`.

An application gets data from other threads and has to act on it. It also shows properties that
depend on several values. This page describes both.

```rust,ignore
let page = Entity::new(Page::new());
let link = page.update(|this, cx| {
    cx.on_change(&this.connected, |this, connected, _cx| {
        if !connected {
            this.reset();
        }
    });
    cx.sender(|this, message, cx| this.receive(message, cx))
});
std::thread::spawn(move || link.send(Message::Lost));
```

## Messages from other threads

`cx.sender(|this, message, cx| ...)` returns a `Sender<M>`, which is `Send` and `Clone`. Each message
runs the function on the UI thread, before the bindings of a frame. A message wakes a sleeping window.

`Value::writer` stays. It is for data of which only the newest value counts.

- **Order.** Messages of one sender and its clones arrive in the order in which they were sent. There
  is no order between two senders.
- **End.** A sender ends with its entity. `send` then returns the message in `SendError::Closed`, and
  messages that wait are dropped.

### Floods

| Question | Choice |
| --- | --- |
| Messages come faster than frames | A frame handles messages for at most 2 ms, and at least one. The rest waits for the next frame, and input comes between both |
| Memory | Each sender holds at most 65,536 messages. Then `send` returns the message in `SendError::Full`, and RXUI logs a warning once per flood. `cx.sender_with_limit` sets another number |
| One flood delays other senders | Each sender has its own queue, and they take turns. So the loss of a link does not wait behind samples if it has a sender of its own |
| The window is hidden and draws no frames | If no frame takes the messages for 50 ms, the host handles them without a frame |

Rejected:

- **An unbounded queue.** Memory grows without a sign, for example while a listener blocks the thread.
- **`send` that waits for room.** It blocks forever if the UI thread sends, or if the UI thread waits
  for the sending thread. A thread that wants to wait has its message back and can try again.
- **Dropping the oldest message.** Nobody learns of it. Data that permits it fits a writer.
- **A function that joins messages.** Values join already: a thousand messages that set one value run
  its bindings once. What is left is one call per message.
- **A number of messages per frame** instead of a time. The right number depends on the function.

## Reacting to values

`cx.on_change(&source, |this, new, cx| ...)` runs a function when a value changed. The source can be a
`Value`, a derived value, a list or a selection.

- **It lives in the entity,** not in a view. A handler in `build` would run once for each place where
  the view is shown, and never while it is not shown. The reset after a lost link has to work in both
  cases. So there is no `ui.on_change`.
- **It does not run for the first value.** The code that adds it has this value, and can call the same
  function.
- **Several changes before a frame count as one.** The handler gets the newest value. It also runs if
  the value is back at its start by then. If each change matters, use a sender.
- **It runs before the bindings** of the frame, after messages and derived values. What it sets shows in
  the same frame.
- **It gets its own copy of the value,** so it can set the same value, for example to limit it. If the
  copy is expensive, derive the part that matters and react to that.
- **Loops.** A handler runs at most 100 times in one frame. Then RXUI drops this run, and logs an error
  with the place of the handler in debug builds. Other handlers go on. The next change starts it again.

Rejected: going on with a loop in the next frame, because the window then never sleeps.

## Computed properties

There are three ways, each for one purpose:

| Way | For |
| --- | --- |
| `.width(&self.width)` | The property is a value |
| `.bind_width(\|this\| ...)` | It is computed from whatever the view has, for this element |
| `value.derive(f)`, `(&a, &b).derive(f)`, `derive(f)` | A computed value that has a name, is shared, or runs its followers only if it differs |

- Every property that can follow a value has a `bind_` method. In a row it gets the row too.
- `ui.when(|this| ..., |this, ui| ...)` takes a function like in rows, and no longer a value.
- `value.map(f)` and the type `Map` go away. A `Map` was a closure for one element, which `bind_`
  does without a clone.
- `derive(f)` stays for sources that are not a fixed number, such as all rows of a list.
- `value.modify(f)` changes a value in place and compares it with a copy of the old one. `update` always
  counts as a change and needs no copy.

Rejected: one method that takes a value or a closure. Rust then cannot infer the type of `this`.

## Warnings in debug builds

- A part with 32 or more elements ran three times in a row, and nothing differed.
- A derived value reads an entity while this entity is updated. It keeps its last result and runs again
  later.
