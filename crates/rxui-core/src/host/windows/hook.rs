//! Messages that winit does not tell, and the loops that the system runs itself.
//!
//! While the user moves or resizes a window, or has its menu open, Windows runs a loop of its own
//! inside of a message. winit still gives events there, but does not say when the thread is about to
//! wait, and no time to wake counts. So [`is_in_loop`] tells the host to do its work after each
//! event, and [`Hook::wake_after`] has a timer that the loop of the system serves.
//!
//! Nothing here touches the application. A message only leaves a note and wakes the thread.
#![allow(unsafe_code)]
use super::{
    native::Handle,
    rules::{self, Kind},
};
use crate::host::Message;
use std::{
    cell::Cell,
    ptr,
    rc::Rc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            DefWindowProcW, DispatchMessageW, GetQueueStatus, KillTimer, MSG, MWMO_INPUTAVAILABLE,
            MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, QS_PAINT, SetTimer,
            TranslateMessage, WM_NCDESTROY, WM_TIMER,
        },
    },
};
use winit::event_loop::{ControlFlow, EventLoopProxy};

/// Wine can keep QS_PAINT set when PeekMessage finds no message. winit waits
/// with MWMO_INPUTAVAILABLE, so that stale flag wakes it immediately. After
/// an empty turn, wait for new input only, without consuming it.
pub(super) fn wait_for_new_input(flow: ControlFlow) {
    let limit = Duration::from_millis(250);
    let delay = match flow {
        ControlFlow::WaitUntil(end) => end.saturating_duration_since(Instant::now()).min(limit),
        ControlFlow::Wait => limit,
        ControlFlow::Poll => return,
    };
    // SAFETY: Only inspect paint notifications on this thread. A fresh one
    // (low word) belongs to winit. Only an old one (high word alone) can spin.
    if !delay.is_zero() && unsafe { GetQueueStatus(QS_PAINT) } == QS_PAINT << 16 {
        // Wine can round the timeout down by a tick, making 1 ms a poll.
        let millis = rules::timer(delay).max(2);
        // SAFETY: No handles are supplied. This only waits on the current thread's queue.
        unsafe { MsgWaitForMultipleObjectsEx(0, ptr::null(), millis, QS_ALLINPUT, 0) };
    }
}

/// A number for the timer that nobody else in the process uses.
const TIMER: usize = 0x5258_5549;
/// The number of the subclass.
const SUBCLASS: usize = 0x5258_5549;
/// How long the end of a session waits for the answer of the application. The system itself gives
/// up after 5 seconds.
const PATIENCE: Duration = Duration::from_secs(4);

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static NEWS: Cell<News> = const { Cell::new(News { settings: false, displays: false }) };
    static ANSWER: Cell<Option<bool>> = const { Cell::new(None) };
}
/// What messages told since the last look.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct News {
    pub settings: bool,
    pub displays: bool,
}
pub(super) fn take_news() -> News {
    NEWS.take()
}
/// Whether the system runs a loop of its own now.
pub(super) fn is_in_loop() -> bool {
    DEPTH.get() > 0
}
/// Answers the end of the session. `agrees` says whether the application quits.
pub(super) fn answer_end(agrees: bool) {
    ANSWER.set(Some(agrees));
}

struct Shared {
    proxy: EventLoopProxy<Message>,
}
impl Shared {
    fn send(&self, message: Message) {
        // Without an event loop, nobody needs it.
        self.proxy.send_event(message).ok();
    }
}
/// Hears the messages of a window until it is dropped.
pub(super) struct Hook {
    handle: Handle,
    /// The subclass has another count of it.
    shared: Rc<Shared>,
}
impl Hook {
    /// Returns `None` if the system does not allow it. It never refuses a window of this thread.
    pub fn new(handle: Handle, proxy: EventLoopProxy<Message>) -> Option<Self> {
        let shared = Rc::new(Shared { proxy });
        let data = Rc::into_raw(shared.clone());
        // SAFETY: The window belongs to this thread. `data` is a count that `hear` or `drop` takes
        // back together with the subclass.
        let worked = unsafe { SetWindowSubclass(handle.raw(), Some(hear), SUBCLASS, data.addr()) };
        if worked == 0 {
            // SAFETY: Nobody else got this count.
            drop(unsafe { Rc::from_raw(data) });
            return None;
        }
        data.expose_provenance();
        Some(Self { handle, shared })
    }
    pub fn handle(&self) -> &Handle {
        &self.handle
    }
    /// Wakes the thread after a time, also inside of a loop of the system. `None` ends that.
    pub fn wake_after(&self, delay: Option<Duration>) {
        // SAFETY: The window lives and belongs to this thread. Without a function, the timer sends
        // `WM_TIMER` to it. The same number replaces the timer from before.
        unsafe {
            match delay {
                Some(delay) => SetTimer(self.handle.raw(), TIMER, rules::timer(delay), None),
                None => KillTimer(self.handle.raw(), TIMER) as usize,
            };
        }
    }
}
impl Drop for Hook {
    fn drop(&mut self) {
        self.wake_after(None);
        // SAFETY: The window belongs to this thread. If the subclass was still there, its count goes
        // with it. A running `hear` has a count of its own.
        unsafe {
            if RemoveWindowSubclass(self.handle.raw(), Some(hear), SUBCLASS) != 0 {
                Rc::decrement_strong_count(Rc::as_ptr(&self.shared));
            }
        }
    }
}
/// Counts the loops of the system, also if something unwinds.
struct Loop;
impl Loop {
    fn enter() -> Self {
        DEPTH.set(DEPTH.get() + 1);
        Self
    }
}
impl Drop for Loop {
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
    }
}

/// Gets each message of a window before winit.
unsafe extern "system" fn hear(
    window: HWND,
    message: u32,
    first: WPARAM,
    second: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let data = ptr::with_exposed_provenance::<Shared>(data);
    // SAFETY: The subclass holds a count of `data`, and it is still there when it gets a message.
    // The count that this adds keeps it if the window ends meanwhile.
    let shared = unsafe {
        Rc::increment_strong_count(data);
        Rc::from_raw(data)
    };
    // SAFETY: These are the arguments of this message, on the thread of the window.
    let next = || unsafe { DefSubclassProc(window, message, first, second) };
    match message {
        WM_TIMER if first == TIMER => {
            // SAFETY: As above. It is for one time.
            unsafe { KillTimer(window, TIMER) };
            shared.send(Message::Wake);
            return 0;
        }
        WM_NCDESTROY => {
            // SAFETY: The window ends, so nothing hears it any more. The count of the subclass goes
            // with it, unless `drop` was first.
            unsafe {
                if RemoveWindowSubclass(window, Some(hear), SUBCLASS) != 0 {
                    Rc::decrement_strong_count(data);
                }
            }
            return next();
        }
        _ => {}
    }
    match rules::kind(message, first) {
        Kind::Loop => {
            let _loop = Loop::enter();
            // The first look inside of the loop sets the timer.
            shared.send(Message::Wake);
            next()
        }
        Kind::Settings => {
            let news = NEWS.get();
            NEWS.set(News {
                settings: true,
                ..news
            });
            shared.send(Message::Wake);
            next()
        }
        Kind::Displays => {
            let news = NEWS.get();
            NEWS.set(News {
                displays: true,
                ..news
            });
            shared.send(Message::Wake);
            next()
        }
        Kind::SystemMenu => {
            // winit waits for this message after the one of the key, but gives it to nobody.
            next();
            let _loop = Loop::enter();
            // SAFETY: As for `next`. It opens the menu of the window.
            unsafe { DefWindowProcW(window, message, first, second) }
        }
        Kind::EndOfSession => LRESULT::from(ask(&shared)),
        Kind::Other => next(),
    }
}
/// Asks the application whether the session can end, and serves its messages until it answers.
fn ask(shared: &Shared) -> bool {
    if ANSWER.get() == Some(true) {
        // Another window asked already.
        return true;
    }
    ANSWER.set(None);
    let _loop = Loop::enter();
    shared.send(Message::EndOfSession);
    let end = Instant::now() + PATIENCE;
    loop {
        if let Some(answer) = ANSWER.get() {
            return answer;
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // It hangs, or a view thinks for long. The system then asks the user.
            return false;
        }
        let mut message = MSG::default();
        // SAFETY: This is the usual loop of a thread with windows. `message` lives through it, and
        // no list of objects is there to wait for.
        unsafe {
            MsgWaitForMultipleObjectsEx(
                0,
                ptr::null(),
                rules::timer(left),
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            while ANSWER.get().is_none()
                && PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_REMOVE) != 0
            {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

/// The numbers in `rules.rs` are those of the system.
const _: () = {
    use windows_sys::Win32::UI::WindowsAndMessaging as system;
    assert!(rules::QUERY_END_SESSION == system::WM_QUERYENDSESSION);
    assert!(rules::SYS_COLOR_CHANGE == system::WM_SYSCOLORCHANGE);
    assert!(rules::SETTING_CHANGE == system::WM_SETTINGCHANGE);
    assert!(rules::CONTEXT_MENU == system::WM_CONTEXTMENU);
    assert!(rules::DISPLAY_CHANGE == system::WM_DISPLAYCHANGE);
    assert!(rules::NC_LEFT_DOWN == system::WM_NCLBUTTONDOWN);
    assert!(rules::NC_LEFT_DOUBLE == system::WM_NCLBUTTONDBLCLK);
    assert!(rules::NC_RIGHT_DOWN == system::WM_NCRBUTTONDOWN);
    assert!(rules::NC_RIGHT_UP == system::WM_NCRBUTTONUP);
    assert!(rules::SYS_CHAR == system::WM_SYSCHAR);
    assert!(rules::SYS_COMMAND == system::WM_SYSCOMMAND);
    assert!(rules::THEME_CHANGED == system::WM_THEMECHANGED);
    assert!(rules::COLOR_CHANGED == system::WM_DWMCOLORIZATIONCOLORCHANGED);
};
