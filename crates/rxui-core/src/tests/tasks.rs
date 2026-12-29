//! Work beside the UI thread.
use super::*;
use crate::{Cx, Task, TaskError, TestUi, Ui, Value};
use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    task::Poll,
    time::Duration,
};

#[derive(Default)]
struct Page {
    text: Value<String>,
    task: Option<Task>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(&self.text);
    }
}
fn page() -> TestUi<Page> {
    TestUi::new(Page::default(), [200., 100.])
}
/// Tells when it is dropped.
struct Flag(Arc<AtomicBool>);
impl Drop for Flag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
fn wait_for(f: impl Fn() -> bool) {
    for _ in 0..10_000 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("it did not happen");
}

#[test]
fn setup_starts_work_once_before_the_first_window() {
    let page = Entity::<Page>::new_with(|cx| {
        cx.spawn(async { "a" }, |this, result, _| {
            this.text.update(|s| s.push_str(result.unwrap()))
        })
        .detach();
        cx.spawn_blocking(
            || "b",
            |this, result, _| this.text.update(|s| s.push_str(result.unwrap())),
        )
        .detach();
        let local = Rc::new("c");
        cx.spawn_local(async move { local }, |this, result, _| {
            this.text.update(|s| s.push_str(*result.unwrap()))
        })
        .detach();
        let task = cx.after(Duration::from_secs(1), |this, _| {
            this.text.update(|s| s.push('!'))
        });
        Page {
            task: Some(task),
            ..Page::default()
        }
    });
    let mut t = TestUi::of(&page, [240., 100.]);
    t.finish_tasks();
    let mut letters = page.read(|page| page.text.get().into_bytes());
    letters.sort();
    assert_eq!(letters, b"abc");
    t.advance(Duration::from_secs(1));
    assert!(page.read(|page| page.text.get().ends_with('!')));
    let mut another = TestUi::of(&page, [240., 100.]);
    another.advance(Duration::from_secs(2));
    assert_eq!(page.read(|page| page.text.get().len()), 4);
}

#[test]
fn setup_work_ends_with_the_entity() {
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Flag(dropped.clone());
    let page = Entity::<Page>::new_with(|cx| {
        cx.after(Duration::from_secs(1), |_, _| unreachable!())
            .detach();
        cx.spawn_local(
            async move {
                let _flag = flag;
                std::future::pending::<()>().await;
            },
            |_, _, _| unreachable!(),
        )
        .detach();
        Page::default()
    });
    drop(page);
    let mut t = TestUi::new(Page::default(), [240., 100.]);
    t.advance(Duration::from_secs(2));
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn a_result_arrives_like_a_message() {
    let mut t = page();
    let ui = std::thread::current().id();
    t.update(|this, cx| {
        let work = move || {
            assert_ne!(std::thread::current().id(), ui);
            "read".to_owned()
        };
        this.task = Some(cx.spawn_blocking(work, |this, result, _| {
            this.text.set(result.unwrap());
        }));
    });
    t.finish_tasks();
    assert!(t.has("read"));
    assert!(!t.window().needs_frame());
}
#[test]
fn sleep_wakes_both_kinds_of_future() {
    let mut t = page();
    for local in [false, true] {
        t.update(|this, cx| {
            this.text.set(String::new());
            let delay = crate::sleep(Duration::from_millis(5));
            let done = |this: &mut Page, result: crate::TaskResult<()>, _: &mut Cx<'_, Page>| {
                result.unwrap();
                this.text.set("awake".into());
            };
            this.task = Some(if local {
                cx.spawn_local(delay, done)
            } else {
                cx.spawn(delay, done)
            });
        });
        t.finish_tasks();
        assert!(t.has("awake"));
    }
}

#[test]
fn zero_sleep_is_immediate_and_a_long_wait_can_be_cancelled() {
    use std::task::{Context, Waker};
    let mut zero = std::pin::pin!(crate::sleep(Duration::ZERO));
    assert!(
        zero.as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_ready()
    );
    let mut t = page();
    for local in [false, true] {
        let dropped = Arc::new(AtomicBool::new(false));
        let flag = Flag(dropped.clone());
        let (send, receive) = mpsc::channel();
        t.update(|this, cx| {
            let work = async move {
                let _flag = flag;
                let mut delay = std::pin::pin!(crate::sleep(Duration::MAX));
                let mut first = Some(send);
                std::future::poll_fn(move |cx| {
                    let poll = delay.as_mut().poll(cx);
                    if let Some(send) = first.take() {
                        send.send(poll).unwrap();
                    }
                    poll
                })
                .await;
            };
            this.task = Some(if local {
                cx.spawn_local(work, |_, _, _| unreachable!())
            } else {
                cx.spawn(work, |_, _, _| unreachable!())
            });
        });
        assert!(
            receive
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .is_pending()
        );
        t.update(|this, _| this.task = None);
        wait_for(|| dropped.load(Ordering::SeqCst));
        t.finish_tasks();
    }
}

#[test]
fn a_future_sleeps_until_something_wakes_it() {
    let mut t = page();
    let polls = Arc::new(AtomicU32::new(0));
    for is_local in [false, true] {
        polls.store(0, Ordering::SeqCst);
        let (send, receive) = mpsc::channel();
        let (send, receive) = (send, std::sync::Mutex::new(receive));
        let count = polls.clone();
        // Gives its waker away, and ends at the second call.
        let future = std::future::poll_fn(move |cx| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                send.send(cx.waker().clone()).unwrap();
                return Poll::Pending;
            }
            Poll::Ready(is_local)
        });
        t.update(|this, cx| {
            let done = |this: &mut Page, result: crate::TaskResult<bool>, _: &mut Cx<'_, Page>| {
                this.text.set(format!("{result:?}"));
            };
            this.task = Some(match is_local {
                true => cx.spawn_local(future, done),
                false => cx.spawn(future, done),
            });
        });
        let waker = receive.lock().unwrap().recv().unwrap();
        for _ in 0..5 {
            t.settle();
        }
        assert_eq!(polls.load(Ordering::SeqCst), 1);
        std::thread::spawn(move || waker.wake()).join().unwrap();
        t.finish_tasks();
        assert!(t.has(format!("Ok({is_local})").as_str()));
        assert_eq!(polls.load(Ordering::SeqCst), 2);
    }
}
#[test]
fn a_panic_is_an_error() {
    let mut t = page();
    let expected = Err(TaskError::Panicked("no 7".into()));
    for kind in 0..3 {
        let expected = expected.clone();
        t.update(|this, cx| {
            let done = move |this: &mut Page, r: crate::TaskResult<u32>, _: &mut Cx<'_, Page>| {
                assert_eq!(r, expected);
                this.text.set(format!("{kind}"));
            };
            let fail = || -> u32 { panic!("no {}", 7) };
            this.task = Some(match kind {
                0 => cx.spawn_blocking(fail, done),
                1 => cx.spawn(async move { fail() }, done),
                _ => cx.spawn_local(async move { fail() }, done),
            });
        });
        t.finish_tasks();
        assert!(t.has(format!("{kind}").as_str()));
    }
}
#[test]
fn dropping_a_task_cancels_it() {
    let mut t = page();
    let dropped = Arc::new(AtomicBool::new(false));
    let flag = Flag(dropped.clone());
    t.update(|this, cx| {
        let future = async move {
            let _flag = flag;
            std::future::pending::<()>().await;
        };
        this.task = Some(cx.spawn(future, |_, _, _| unreachable!()));
    });
    // Another task takes its place, and the future goes.
    let (go, wait) = mpsc::channel::<()>();
    t.update(|this, cx| {
        this.task = Some(cx.spawn_blocking(move || wait.recv().unwrap(), |_, _, _| unreachable!()));
    });
    wait_for(|| dropped.load(Ordering::SeqCst));
    // Its result is on the way while the task goes.
    let done = Arc::new(AtomicBool::new(false));
    let flag = Flag(done.clone());
    // Without this, the work can end while `update` still shows its result.
    let (start, wait) = mpsc::channel::<()>();
    t.update(|this, cx| {
        let work = move || {
            wait.recv().unwrap();
            drop(flag);
        };
        this.task = Some(cx.spawn_blocking(work, |_, _, _| unreachable!()));
    });
    // Nobody listens if the work was cancelled before a thread took it.
    let _ = go.send(());
    start.send(()).unwrap();
    wait_for(|| done.load(Ordering::SeqCst));
    t.view().update(|this, _| this.task = None);
    std::thread::sleep(Duration::from_millis(5));
    t.settle();
    assert_eq!(crate::tasks::running(), 0);
}
#[test]
fn a_task_ends_with_its_entity() {
    let entity = Entity::new(Page::default());
    let dropped = Arc::new(AtomicBool::new(false));
    let (flag, local) = (Flag(dropped.clone()), Rc::new(()));
    let held = local.clone();
    entity.update(|_, cx| {
        let future = async move {
            let _flag = flag;
            std::future::pending::<()>().await;
        };
        cx.spawn(future, |_, _, _| unreachable!()).detach();
        let future = async move {
            let _held = held;
            std::future::pending::<()>().await;
        };
        cx.spawn_local(future, |_, _, _| unreachable!()).detach();
    });
    assert_eq!(crate::tasks::running(), 2);
    drop(entity);
    assert_eq!(crate::tasks::running(), 0);
    assert_eq!(Rc::strong_count(&local), 1);
    wait_for(|| dropped.load(Ordering::SeqCst));
}
#[test]
fn a_detached_task_can_start_the_next() {
    let mut t = page();
    t.update(|_, cx| {
        cx.spawn_blocking(
            || 1,
            |_, first, cx| {
                let first = first.unwrap();
                cx.spawn(async move { first + 1 }, |this, second, _| {
                    this.text.set(format!("{}", second.unwrap()));
                })
                .detach();
            },
        )
        .detach();
    });
    t.finish_tasks();
    assert!(t.has("2"));
}
#[test]
fn many_futures_share_few_threads() {
    let mut t = page();
    let sum = Rc::new(std::cell::Cell::new(0));
    t.update(|_, cx| {
        for n in 0..500_u32 {
            let mut left = 3;
            let future = std::future::poll_fn(move |cx| {
                left -= 1;
                if left == 0 {
                    return Poll::Ready(n);
                }
                cx.waker().wake_by_ref();
                Poll::Pending
            });
            let sum = sum.clone();
            cx.spawn(future, move |_, n, _| sum.set(sum.get() + n.unwrap()))
                .detach();
        }
    });
    t.finish_tasks();
    assert_eq!(sum.get(), 499 * 500 / 2);
}
