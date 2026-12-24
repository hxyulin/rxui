//! Task execution in a browser, where everything shares the page's one thread.
use super::{
    BackgroundFuture, BlockingJob, LocalFuture, LocalTaskExecutor, SpawnError, TaskExecutor,
};
use std::{cell::RefCell, collections::HashMap, time::Duration};
use wasm_bindgen::{JsCast, closure::Closure};

/// Polls futures between browser events.
pub(crate) struct PageExecutor;
impl TaskExecutor for PageExecutor {
    fn spawn(&self, future: BackgroundFuture) -> Result<(), SpawnError> {
        wasm_bindgen_futures::spawn_local(future);
        Ok(())
    }
    /// There is no other thread, so the page stands still while the job runs. The timer
    /// lets the event that started it finish first.
    fn spawn_blocking(&self, job: BlockingJob) -> Result<(), SpawnError> {
        wasm_bindgen_futures::spawn_local(async move {
            sleep(Duration::ZERO).await;
            job();
        });
        Ok(())
    }
}
impl LocalTaskExecutor for PageExecutor {
    fn spawn_local(&self, future: LocalFuture) -> Result<(), SpawnError> {
        wasm_bindgen_futures::spawn_local(future);
        Ok(())
    }
}

thread_local! {
    /// Callbacks of pending timers by handle. A timer that is cleared never calls its
    /// callback, so [`Timeout`] frees it here.
    static CALLBACKS: RefCell<HashMap<i32, Closure<dyn FnMut()>>> = RefCell::default();
}

/// A pending `setTimeout`. It holds no JavaScript value, so a future that waits for it
/// stays `Send`.
struct Timeout {
    handle: i32,
    fired: async_channel::Receiver<()>,
}
impl Timeout {
    fn new(ms: i32) -> Self {
        let (sender, fired) = async_channel::bounded::<()>(1);
        // Closing the channel ends the wait.
        let callback = Closure::<dyn FnMut()>::new(move || {
            sender.close();
        });
        let handle = web_sys::window()
            .expect("rxui::sleep needs a browser window")
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callback.as_ref().unchecked_ref(),
                ms,
            )
            .expect("setTimeout accepts a function");
        CALLBACKS.with_borrow_mut(|callbacks| callbacks.insert(handle, callback));
        Self { handle, fired }
    }
}
impl Drop for Timeout {
    fn drop(&mut self) {
        if let Some(window) = web_sys::window() {
            window.clear_timeout_with_handle(self.handle);
        }
        let callback = CALLBACKS.with_borrow_mut(|callbacks| callbacks.remove(&self.handle));
        drop(callback);
    }
}

/// Waits for `duration` without blocking the page.
///
/// It works on the desktop and in the browser host, and the future is `Send` in both. A
/// shared timer thread drives it on the desktop, and `setTimeout` in a browser, which delays
/// timers of hidden pages to about one a second.
///
/// # Panics
///
/// In a browser worker, because the browser host runs on a page.
pub async fn sleep(duration: Duration) {
    // Round up, so the wait is never shorter than asked. `setTimeout` takes an `i32`.
    let mut left = duration.as_nanos().div_ceil(1_000_000);
    loop {
        let step = i32::try_from(left).unwrap_or(i32::MAX);
        let timeout = Timeout::new(step);
        let _ = timeout.fired.recv().await;
        left -= step as u128;
        if left == 0 {
            return;
        }
    }
}
