//! Desktop integration test: `Application` runs `cx.spawn_local` futures. Another thread's
//! wake reaches an idle event loop, and unfinished futures are dropped on the UI thread when
//! the application ends. Opens no window; run with `RXUI_TEST_NATIVE_WINDOW=1`.
use rxui::prelude::*;
use std::{
    cell::{Cell, RefCell},
    future::{pending, poll_fn},
    rc::Rc,
    task::Poll,
    thread::{self, ThreadId},
    time::Duration,
};

/// Records the thread that drops it.
struct Guard(Rc<Cell<Option<ThreadId>>>);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.set(Some(thread::current().id()));
    }
}

fn main() -> Result<(), ApplicationError> {
    // Winit requires the process main thread on macOS, so this test owns main.
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    thread::spawn(|| {
        thread::sleep(Duration::from_secs(30));
        eprintln!("timed out waiting for the tasks to finish");
        std::process::exit(1);
    });
    let log = Rc::new(RefCell::new(Vec::new()));
    let polls = Rc::new(Cell::new(0));
    let dropped = Rc::new(Cell::new(None));
    let (steps, counted, guard) = (log.clone(), polls.clone(), Guard(dropped.clone()));
    Application::new().run(move |cx| {
        // Ends only with the application.
        cx.spawn_local(
            async move {
                let _guard = guard;
                pending::<()>().await;
            },
            |_, _| panic!("the pending task ended"),
        )
        .detach();
        // Nothing but the other thread's wake can continue this one.
        let mut started = false;
        let woken = poll_fn(move |cx| {
            counted.set(counted.get() + 1);
            if started {
                return Poll::Ready(Rc::new("woken"));
            }
            started = true;
            let waker = cx.waker().clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(500));
                waker.wake();
            });
            Poll::Pending
        });
        cx.spawn_local(woken, move |text, cx| {
            steps.borrow_mut().push(*text.unwrap());
            // A task started by a result runs too, and a shared timer wakes it.
            let steps = steps.clone();
            cx.spawn_local(rxui::sleep(Duration::from_millis(50)), move |_, cx| {
                steps.borrow_mut().push("slept");
                cx.exit().unwrap();
            })
            .detach();
        })
        .detach();
        Ok(())
    })?;
    assert_eq!(*log.borrow(), ["woken", "slept"]);
    assert_eq!(polls.get(), 2, "polled without a wake");
    assert_eq!(dropped.get(), Some(thread::current().id()));
    println!("local tasks ran, woke the event loop and were dropped");
    Ok(())
}
