# Scoped tasks

Tasks need the `tasks` feature, which `native` and `web` include. The native `Application`
and the [browser canvas host](web.md#tasks) supply an executor and wake the event loop.
Without a host, the runtime creates no workers until a host
configures execution. Futures and results that are not `Send` run on the UI thread; see
[thread-local tasks](#thread-local-tasks).

## Work and completion

A handler launches owned, Send + 'static work and receives the result in a fresh,
synchronous UI update. It cannot carry `&mut T`, a read guard or a context across
an await. Capture an owned snapshot of the inputs the job needs. Completion has
access to the current model, rather than the model at launch.

```rust
// Inside a Context<Model> update; Model owns task: Option<Task>.
let request = this.request;
this.task = Some(cx.spawn(async move {
    rxui::sleep(std::time::Duration::from_millis(100)).await;
    request * 100
}, move |this, result, _cx| {
    if this.request == request {
        match result {
            Ok(value) => this.value = value,
            Err(error) => this.error = Some(error.to_string()),
        }
    }
}));
```

A timer can fire late. On macOS 27.2 an 8 ms wait took 12 ms and a 16 ms wait 24 ms, at
every thread priority. A display fed by a 16 ms timer therefore updates about 40 times a
second. To keep up with a 120 Hz display, wait 4 ms or less, or wake when data arrives,
and take all data that is due at each wake. For motion that depends only on time, use
[`request_animation_frame`](animation.md) instead of a timer.

`Context<T>::spawn` binds completion weakly to the current entity. Its callback
is `FnOnce(&mut T, TaskResult<R>, &mut Context<T>)`. `AppContext::spawn` is scoped
to the runtime instead; its callback receives `TaskResult<R>` and AppContext.
The corresponding `spawn_blocking` methods take an owned closure and run it on
the executor's blocking adapter. Both paths have `try_spawn`/`try_spawn_blocking`
variants returning `SpawnError`. Convenience methods panic on setup failure.

`TaskResult<R> = Result<R, TaskError>` distinguishes execution panics from the
future's ordinary output. Domain errors remain in that output: a future returning
`Result<Data, ApiError>` delivers `TaskResult<Result<Data, ApiError>>`. This keeps
successful outputs unrestricted and avoids requiring one framework error type.
Panic capture depends on unwinding; panic=abort cannot recover a process abort.
UI completion callback panics retain normal Rust unwind behavior.

## Ownership and cancellation

Keep the returned Task, usually in a component field. Dropping it cancels delivery
and aborts future polling. `cancel()` is explicit and idempotent; `detach(self)`
releases handle ownership while preserving the original entity/runtime scope.
`is_finished()` means cancellation or UI completion has been claimed; an output
still queued for delivery is not yet finished.

Cancellation suppresses a result even if it was already queued. Replacing a
stored Task cancels the previous job. Disposing the owner cancels even detached
owner-scoped work. Completion bindings do not themselves keep owners alive;
caller captures can still intentionally retain strong entities.

Running blocking work cannot be forcibly interrupted. Cancellation suppresses its
result and skips a job that has not started, but already running work may finish.
Runtime shutdown cancels registrations and releases UI callback captures without
joining arbitrary blocking jobs. External services need their own cooperative
cancellation if they must stop underlying side effects.

Task ownership follows the entity, not the initiating window. Two windows can
share one entity and its pending job. Closing one window leaves that job alive
while another placement or external strong handle retains the entity. For work
that belongs to one placement, capture `cx.task_scope()` in `View::view` (or
`mount.task_scope()` in a custom host), then start it from a listener:

```rust,ignore
let scope = cx.task_scope();
let owner = cx.listener(move |this, _, cx| {
    this.task = Some(scope.spawn(cx, async { 42 }, |result, cx| {
        // Update weak application entities or explicit placement handles here.
        println!("{:?}", result);
    }).unwrap());
});
```

`TaskScope::spawn` and `spawn_blocking` return `Result<Task, SpawnError>`.
The capability is weak and independent for each mount, even when two windows
share an entity. Removing the last strong Mount cancels its jobs during runtime
synchronization; delivery checks mount liveness too, so queued results cannot
escape disposal. Detaching preserves this scope. A replacement mount gets a fresh
scope; old capabilities return `Disposed`. Foreign runtime contexts return
`WrongRuntime`. Completions receive AppContext and have no implicit mount;
use weak entity captures to update shared data, or explicit placement handles.
Closing one window cancels only its mount jobs. Hidden but retained components
keep their scopes; removing an element within a component does not dispose the
component mount. Use a child view for a narrower lifetime.

Task completions have no implicit `cx.window()`; capture a WindowHandle explicitly
when an operation needs one and check its lifecycle.

Request generations remain useful for overlapping operations, detached jobs and
application-level stale-result policy. Cancelling delivery does not undo work
already applied by the external service.

## Executor and host boundary

`TaskExecutor` defines `spawn(BackgroundFuture)` and optional
`spawn_blocking(BlockingJob)`. Adapters must reject work without starting it and
schedule without blocking the UI thread. `Application::executor(Arc<dyn
TaskExecutor>)` accepts an application's service-runtime adapter. Futures needing
a particular reactor must run on a compatible executor; RXUI does not implicitly
install Tokio or a network runtime.

The default desktop host creates two async workers and two separate blocking
workers when run begins. It uses async-executor to poll futures; `rxui::sleep`
uses futures-timer's shared timer thread. In the browser host the same function uses
`setTimeout`, so application code calls it without a platform split. Blocking jobs do not occupy async polling threads. The
headless runtime can call `configure_tasks(executor, wake)` once and deliver ready
results using `poll_tasks()` on the UI thread, followed by its normal `flush()`.

Completion wakes the native event loop through its proxy. Wake notifications
coalesce; the host does not periodically poll or redraw to discover jobs.
`poll_tasks` consumes up to 1,024 queue records per call and reschedules if its
budget is exhausted. The native host also ends a batch after 4 ms, so a burst of
results never holds back frames or input for longer than that plus one callback.
Callbacks run without the task registry or model metadata
borrowed, so they can update entities, schedule other jobs or cancel handles.
Observers remain deferred until flush after those update scopes end.

Application/task progression is independent of frame acquisition. Completions
and close/exit commands can run while presentation is suspended; new native
window creation waits for resume. Frame preparation processes pending work before
acquisition, and queued closes prevent that window from acquiring another frame.

## Streaming updates from external runtimes

A long-lived service does not need one RXUI task per sample. Send owned values over
a channel, then call an `ApplicationWakeHandle` obtained from `cx.wake_handle()`.
`Application::woken` drains the receiver inside a fresh UI update, even while
presentation is suspended. Keep RXUI entities and window handles on the UI thread;
only the channel sender, owned values and wake handle cross threads.

For example, an application with an existing Tokio runtime can publish at 50 Hz.
This sketch assumes `Model` implements `View` and has a `sample: u64` field;
`tokio_handle` is the application's `tokio::runtime::Handle`:

```rust
use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Duration};
use rxui::prelude::*;

let (sender, receiver) = mpsc::sync_channel(1);
let model = Rc::new(RefCell::new(None::<Entity<Model>>));
let target = model.clone();
Application::new()
    .woken(move |cx| {
        // Keep only the latest sample when several arrive before delivery.
        let latest = receiver.try_iter().last();
        if let (Some(sample), Some(model)) = (latest, target.borrow().as_ref()) {
            model.update(cx, |this, _| this.sample = sample);
        }
    })
    .run(move |cx| {
        let entity = cx.new(|_| Model { sample: 0 });
        *model.borrow_mut() = Some(entity.clone());
        cx.open_window(WindowOptions::new(), entity)?;
        let wake = cx.wake_handle()?;
        tokio_handle.spawn(async move {
            let mut ticks = tokio::time::interval(Duration::from_millis(20));
            let mut sample = 0;
            loop {
                ticks.tick().await;
                sample += 1;
                match sender.try_send(sample) {
                    Ok(()) => if wake.wake().is_err() { break; },
                    Err(mpsc::TrySendError::Full(_)) => {},
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                }
            }
        });
        Ok(())
    })?;
```

The bounded channel drops a new sample while one is pending. A shared latest-value
mailbox can instead replace pending data; choose the stream's overflow policy
explicitly. Wake messages carry no data and each successful call schedules a
`woken` callback. For higher rates, coalesce notifications with a pending flag or
send one batch per wake. The service owns its timer, cancellation and shutdown;
RXUI supplies UI-thread delivery and event-loop wakeup, without installing Tokio.

## Thread-local tasks

`cx.spawn_local` runs a future that is not `Send` on the UI thread, with the same signature
on the desktop and in a browser. Both hosts install an executor for it. The future shares
the thread with input and frames, so it must not block or compute for long. Use `cx.spawn`
or `cx.spawn_blocking` for that.

The native `Application` polls a future only after something wakes it, from any thread. The
wake goes through the event loop, so an idle application stays asleep. Each turn of the event
loop polls a woken future at most once and starts no further one after 4 ms. When the
application ends, it drops the unfinished futures on the UI thread, after the `exiting` hook.
The [browser canvas host](web.md#tasks) uses the page's own event loop.

A custom host supplies the executor. `LocalFuture` is a boxed `'static` future without
`Send`. Implement `LocalTaskExecutor::spawn_local(LocalFuture)` and install it once with
`Runtime::configure_local_tasks(Rc<dyn LocalTaskExecutor>, wake)`. The wake closure may
capture `Rc` and must schedule a later host turn, never call `poll_tasks` inline. Local-only
runtimes need no background executor.

`AppContext::spawn_local` / `try_spawn_local` and the corresponding `Context<T>`
methods accept non-Send futures **and** non-Send results. They mirror the
application/owner completion signatures above and return `LocalTask`.
`TaskScope::spawn_local(cx, future, completion)` returns
`Result<LocalTask, SpawnError>` and preserves mount and runtime validation.
`LocalTask` stays on the UI thread; `Task` retains its existing Send/Sync traits
and background spawn retains its Send requirements on all platforms.

```rust,ignore
let value = Rc::new(String::from("owned local snapshot"));
this.task = Some(cx.spawn_local(async move {
    wait_for_service().await;
    value // Rc survives a pending await and is also the result.
}, |this, result, _cx| this.value = Some(result.unwrap())));
```

There are two distinct responsibilities: the local executor polls futures and
arranges wakeups when pending futures become runnable; `poll_tasks` only delivers
completed results in fresh UI updates. A completion wake cannot make a pending
future progress. In particular, calling `LocalExecutor::try_tick` once per event
without retaining an executor ticker/waker leaves an idle host asleep. The runnable
[`local_tasks` example](../crates/rxui/examples/local_tasks.rs) uses
`LocalExecutor::run` around a sleeping event receiver, so a timer resumes an
`Rc` future without frame polling, then a completion event triggers UI delivery:

```sh
cargo run -p rxui --example local_tasks --no-default-features --features tasks
```

Local delivery uses its own `Rc`/`RefCell` mailbox and untyped non-Send output;
it never crosses the background channel. Futures and handles weakly reference
the mailbox and do not retain the runtime. Dropping/cancelling `LocalTask`
suppresses queued success and error alike. Detached work still ends with its
owner, mount or runtime. Aborting wakes pollable work; capture cleanup inside a
pending future requires the host to drive the executor once more (or drop it).
Rejecting adapters must drop work without polling or retaining it. Rejection or
executor unwind removes the registration and releases callback captures.

`poll_tasks` alternates both queues under a shared 1,024-packet budget, including
cancelled packets, and rearms notifications when the budget is reached. It invokes
callbacks after registry borrows end. If a completion callback unwinds on native,
later results remain queued, a replacement wake is requested, and the original
panic is resumed. Future panics become `TaskError` only where unwinding is
supported; no recovery is promised for aborting wasm panics. Application request
generations still need explicit checks for latest-request policy; local execution
does not infer request ordering or undo external side effects.
