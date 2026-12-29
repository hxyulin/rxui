# Tasks and threads

Listeners and `build` run on the thread of the windows. While one runs, no window can draw or react. So reading
files and long computations belong into a task.

## Tasks

```rust
use rxui::*;
use std::{path::PathBuf, time::Duration};

struct Viewer {
    text: Value<String>,
    note: Value<Option<String>>,
    load: Option<Task>,
    hide: Option<Task>,
}

impl Viewer {
    fn open(&mut self, path: PathBuf, cx: &mut Cx<'_, Self>) {
        self.load = Some(cx.spawn_blocking(
            move || std::fs::read_to_string(path),
            |this, result, cx| match result {
                Ok(Ok(text)) => this.text.set(text),
                Ok(Err(error)) => this.show(error.to_string(), cx),
                Err(panic) => this.show(panic.to_string(), cx),
            },
        ));
    }
    fn show(&mut self, note: String, cx: &mut Cx<'_, Self>) {
        self.note.set(Some(note));
        self.hide = Some(cx.after(Duration::from_secs(5), |this, _| this.note.set(None)));
    }
}
```

| Call | For |
| --- | --- |
| `cx.spawn_blocking(work, done)` | Files and long computations, on another thread |
| `cx.spawn(future, done)` | A future, on another thread |
| `cx.spawn_local(future, done)` | A future that is not `Send`, on the thread of the windows. For promises of a page |
| `cx.after(time, f)` | One call later |

All four calls also work on the `Setup` passed to `Entity::new_with`. Start work there when it belongs
to the entity, even if several windows show it. Use `ui.on_mount` for work that needs a window.

- **`done` runs on the thread of the windows** and gets the view. Its result is an `Err` if the work panicked. A
  file therefore gives `Ok(Ok(text))`.
- **Dropping a `Task` cancels it.** `done` then does not run. So a new task in the same field replaces the old one.
  A blocking job that already runs goes on, but nobody gets its result.
- **`task.detach()`** leaves the task to the entity. It ends with the entity.
- **To repeat a timer,** call `cx.after` again in its function. For a simulation or replay,
  subtract successive `cx.now()` readings to find how much time actually passed.
  The same clock drives timers on desktop, in a browser and in `TestUi::advance`.
- **Futures of a runtime** such as Tokio need that runtime for sockets and timers. Start them there, and wait for
  the handle: `cx.spawn(runtime.spawn(future), ..)`.

In a browser, all tasks run on the thread of the page. A blocking job stops the page.

## Waiting inside a future

Use `rxui::sleep` between attempts in a `cx.spawn` or `cx.spawn_local` future.
The delay leaves the worker or UI thread free to run other work. Dropping the
task cancels the wait. This API is available after 0.3.0-rc.1 on desktop and
with the `web` or `dom` feature in browsers.

```rust
use rxui::sleep;
use std::time::Duration;

async fn retry<T>(mut attempt: impl AsyncFnMut() -> Option<T>) -> Option<T> {
    if let Some(value) = attempt().await {
        return Some(value);
    }
    sleep(Duration::from_millis(250)).await;
    attempt().await
}
```

The wait starts when the future is first polled. A zero duration completes
immediately. Browser timers round positive delays up to whole milliseconds and
can take longer in background tabs. `sleep` uses real time. For a UI callback
you want to trigger with `TestUi::advance`, use `cx.after`.

## Messages

A thread that lives long, such as one that reads a device, gets a `Sender`:

```rust
use rxui::*;
use std::{thread, time::Duration};

struct Device {
    volts: Value<f32>,
}

impl Device {
    fn new(cx: &mut Setup<Self>) -> Self {
        let sender = cx.sender(|this, volts: f32, _cx| this.volts.set(volts));
        thread::spawn(move || {
            // `send` fails when the view is gone. This ends the thread.
            while sender.send(4.2).is_ok() {
                thread::sleep(Duration::from_millis(100));
            }
        });
        Self { volts: Value::new(0.) }
    }
}

let device = Entity::new_with(Device::new);
```

- Each message arrives, in the order in which it was sent. It wakes a window that sleeps.
- RXUI handles messages for at most 2 ms in a frame. The others wait for the next one, so the window stays usable.
- A sender holds at most 65,536 messages. Then `send` returns the message in `SendError::Full`.

## Only the newest value

If only the newest value counts, use a `Writer`. It replaces a value that no frame has shown yet.

```rust
use rxui::*;

let level = Value::new(0.);
let writer = level.writer();
std::thread::spawn(move || writer.set(0.5)).join().unwrap();
```

`Value`, `Entity` and the other handles stay on the thread of the windows. `Writer`, `Sender`, `Image` and the
writer of a [video](images.md#video) can go to others.
