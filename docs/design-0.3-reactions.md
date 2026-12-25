# RXUI 0.3 reactions

Part of the [0.3 design](design-0.3.md). Status: built and tested in `crates/rxui-slice`.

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

`Entity::build` does the same in one step, if a field needs something that belongs to the entity:

```rust,ignore
let page = Entity::build(|cx| {
    let connected = Value::new(false);
    cx.on_change(&connected, |this: &mut Page, connected, _cx| this.show(connected));
    Page { connected, link: cx.sender(Page::receive) }
});
```

`cx.handler(|this, event, cx| ...)` makes a listener for another view, such as a dialog that a listener
opens. `ui.handler` makes one for a control. Neither keeps its view, so the view can hold the dialog or the control.

## What ends when

**What an entity adds belongs to it.** A handler of `cx.on_change`, a sender and a timer end with their entity.
Nothing that calls back keeps the entity. To end something earlier:

| Call | Returns | Ends earlier |
| --- | --- | --- |
| `cx.on_change(..)` | `Reaction`, a name. Dropping it changes nothing | `into_task()` gives a `Task` |
| `cx.sender(..)` | `Sender` | With its last clone, or `close()` |
| `cx.after(..)` | `Task`. Dropping it ends the timer | `detach()` leaves it to the entity |

Most handlers are added once in the constructor, so `cx.on_change(..);` is complete. A handler keeps its source. So an
entity that watches documents which close before it keeps a task with each: `open: Vec<(Document, Task)>`.
Removing the entry ends the handler.

Rejected: a guard from `on_change` that ends the handler when it is dropped. All ten uses in the tests and the two
in the ported screens would need `.detach()`, and forgetting it would end the handler at once. A timer is
different. It is often replaced by a new one, and then the old one must not run.

Rejected: a handler that does not keep its source. `cx.on_change(&value.derive(f), ..)` has the only handle to its
derived value.

## Messages from other threads

`cx.sender(|this, message, cx| ...)` returns a `Sender<M>`, which is `Send` and `Clone`. Each message
runs the function on the UI thread, before the bindings of a frame. A message wakes a sleeping window.

`Value::writer` stays. It is for data of which only the newest value counts.

- **Order.** Messages of one sender and its clones arrive in the order in which they were sent. There
  is no order between two senders.
- **End.** A sender ends with its entity, with its last clone, or after `sender.close()`. After the first and
  the last, `send` returns the message in `SendError::Closed`, and messages that wait are dropped. After the last
  clone is gone, messages that wait still arrive.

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

### A hidden panel

A panel can be hidden while its view stays built. Two rules hold for it:

- **What belongs to the view waits** until the panel is shown again: bindings, parts, conditions of
  `when`, and the content of `switch`, `popup` and `dialog`.
- **What belongs to the entity never waits:** `cx.sender`, `cx.on_change` and derived values that a
  handler follows.

So a lost link resets the state also if the panel with the link is hidden. A `ui.on_change` would
have to wait, because it would belong to the view. This is one more reason why it does not exist.

Rejected: going on with a loop in the next frame, because the window then never sleeps.

## Computed properties

There are three ways, each for one purpose:

| Way | For |
| --- | --- |
| `.width(&self.width)` | The property is a value |
| `.bind_width(\|this\| ...)` | It is computed from whatever the view has, for this element |
| `value.derive(f)`, `(&a, &b).derive(f)`, `derive(f)` | A computed value that has a name, is shared, or runs its followers only if it differs |

- Every property that can follow a value has a `bind_` method. In a row it gets the row too. The text
  of a button has `bind_text`, a label is `ui.text(f)`, and an input is `ui.text_input_with(f)`.
- `ui.when(|this| ..., |this, ui| ...)` takes a function like in rows, and no longer a value. The
  content runs again only if the result differs. The condition runs before the content, so content for
  a value that is gone does not run.
- `value.map(f)` and the type `Map` go away. A `Map` was a closure for one element, which `bind_`
  does without a clone.
- The sources of `(&a, &b).derive(f)` can also be lists, derived values and selections, up to four.
- `switch`, `popup`, `dialog` and `cx.on_change` take a reference to a source, like `each` and `list`.
  A computed one is `&value.derive(f)`. They need no `bind_` form, because they have to know the value
  itself: its variant, its key or how to close it.
- `derive(f)` stays for sources that are not a fixed number, such as all rows of a list.
- `value.modify(f)` changes a value in place and compares it with a copy of the old one. `update` always
  counts as a change and needs no copy.

Rejected: one method that takes a value or a closure. Rust then cannot infer the type of `this`.

## Followers of a row

A binding of a row went on to follow values that it no longer read. All bindings of a row shared one
birth number, so none could drop its old followers alone.

Now a binding gets a number of its own when it reads other values than before. The list keeps these
numbers in a map. Most bindings never need one, so a row still takes 454 bytes. Giving each binding a
number from the start would add 4 bytes for each binding and row.

## Panics

- A derived value that panics keeps its last result, and an error is logged. This has to be so because
  `map` is gone: a panic in it only affected one binding.
- A panic in a function of a sender or of `on_change` goes on like one in a listener. The other messages
  are not lost.

## Plain fields

"Changed a plain field, call `cx.notify()`" is the whole rule. In the next frame, everything runs again that gets
the view as `this`: bindings, parts, conditions of `when`, canvases, the functions of rows, and those for assistive
technology. Only what differs changes the elements. Several calls before a frame count once. A hidden panel
runs them when it is shown again.

Two things stay old, and debug builds warn about both:

- What `build` read directly, because `build` runs once.
- What a function captured. In `let unit = self.unit;` before `ui.each(..)`, all rows keep the first unit.

Nothing is noted in advance. Each function knows its entity, and an entity knows the windows and panels that showed
it. The frame after a call looks at all elements there. So a program that never calls it pays nothing.

| Thousands of instructions, call and frame | 400 elements | 10,000 elements |
| --- | ---: | ---: |
| Each label is a function of the view | 256 | 6,142 |
| Each label follows its own value | 45 | 880 |
| Rows with two functions each | 708 | 17,502 |
| A view with one label, beside those labels | 47 | 891 |

About 90 instructions go to each element, and about 600 to each function. For something that changes in each
frame, a `Value` is better. `cargo run --release -p rxui-slice --example notify_cost` repeats this.

Rejected: a follower for each binding. Each function would cost memory and time when it is created, also in
views that never call `notify`.

## Warnings in debug builds

- A part with 32 or more elements ran three times in a row after a change, and nothing differed. A
  changed listener is not visible to this check, so a part that only changes listeners can be reported
  too.
- A derived value was read while an entity that it reads is updated. It keeps its last result and runs
  again after the update. Before, this was a panic. If the application is built with `panic = "abort"`,
  it still ends.
- Something would show another result than it does, because `cx.notify()` is missing. This is also found after an
  update outside of a listener.
- `build` read something that changed, or a function of a row captured it.
- Handlers of `on_change` run each other in a circle. The message has the places of all of them.

If an entity changes a plain field without `cx.notify()` and then reads the derived value, nobody
notices the old result.

## Measurements

Instructions on an M5 Max. Sending a message costs about 160, and handling one that sets a value about
490. 10,000 small messages fit into one frame.

A page of a dashboard was ported. It had 45 calls of `clone()` for its functions and data, and has 9
now. Five of them copy data. Its tests pass without a change.

| Millions of instructions, whole frame | Before | After |
| --- | ---: | ---: |
| 29 live values change | 0.45 to 0.46 | 0.45 to 0.46 |
| 400 values change, no row reads them any more | 0.40 | 0.35 |
| Another row opens its editor | 0.61 | 0.56 |
| Chart with four lines, all boxes change | 6.19 | 4.66 |
| Open the page | 2.8 | 3.1 |

Side by side with the version before, creating 25,600 rows costs 0.1 % more instructions, and 100 rows
0.6 % less. A row with one new value costs the same. New texts for all labels cost 1 to 3 % less.

The chart is cheaper because the boxes of a line are now bindings of a row and need no derived values.
Opening costs more because the row with its 160 boxes is recorded before there is a line.

## Limits

- `Instant` measures the time for messages. It does not exist on `wasm32-unknown-unknown`, so the web
  host needs another clock before it uses senders.
- `cx.blur()` needs a window. In a message or a timer it does nothing, and a warning is logged.
- A handler of a control made with `ui.control` ends when the part around the control runs again.
- `ui.control` does not give its value to its closure. To read it there without a clone, the content has
  to be in a `ui.part`. `ui.control(value, |this, ui| ...)` would be better.
- A hidden window handles messages after 50 ms. This was tested without real windows.

### Changes of dependencies

A single read normally compares the source ID directly. For a sequence of reads,
RXUI checks that each source still has the follower. The signature helps discard
obsolete subscriptions. A collision can cause an extra run but cannot hide a new source.

### Nested reads

A nested read during a derived value or list's `with` sees the outer result.
The next read or settlement after the borrow ends retries the computation.
RXUI stops a derived node after 100 runs in one settlement and logs its source location.
Each node has its own limit, so longer chains can finish.
A busy result requests a frame. If that frame still finds it borrowed, the window can sleep.
After the outer read ends, `needs_frame` reports the pending retry again.
A panic consumes that attempt. Another source change can schedule a new one.
