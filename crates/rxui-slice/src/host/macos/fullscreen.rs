//! When a window starts to change fullscreen, and when the animation of that is over.
//!
//! winit calls a window fullscreen when the animation starts, and does not tell its end. So the
//! host listens to the notifications of the window.
#![allow(unsafe_code)]
use block2::RcBlock;
use objc2::{
    rc::Retained,
    runtime::{AnyObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
    NSWindowWillEnterFullScreenNotification, NSWindowWillExitFullScreenNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};
use std::{
    ptr::NonNull,
    sync::{Arc, Mutex},
};

/// A step of a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Started,
    /// The window covers the screen now, or does not.
    Ended(bool),
}
/// Follows one window until it is dropped.
pub(super) struct Watch {
    steps: Arc<Mutex<Vec<Step>>>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}
impl Watch {
    /// `wake` runs after each step.
    pub fn new(window: &AnyObject, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let steps = Arc::<Mutex<Vec<Step>>>::default();
        let wake = Arc::new(wake);
        // SAFETY: The constants are valid strings for the whole life of the process.
        let names: [(&NSNotificationName, Step); 4] = unsafe {
            [
                (NSWindowWillEnterFullScreenNotification, Step::Started),
                (NSWindowWillExitFullScreenNotification, Step::Started),
                (NSWindowDidEnterFullScreenNotification, Step::Ended(true)),
                (NSWindowDidExitFullScreenNotification, Step::Ended(false)),
            ]
        };
        let observers = names.map(|(name, step)| {
            let (steps, wake) = (steps.clone(), wake.clone());
            let block = RcBlock::new(move |_: NonNull<NSNotification>| {
                steps.lock().expect("lock poisoned").push(step);
                wake();
            });
            // SAFETY: The center only compares the object. It copies the block, whose content is
            // `Send` and `Sync`. Without a queue, it calls the block on the thread that posts.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(name),
                    Some(window),
                    None,
                    &block,
                )
            }
        });
        Self {
            steps,
            observers: observers.into(),
        }
    }
    pub fn take(&self) -> Vec<Step> {
        std::mem::take(&mut *self.steps.lock().expect("lock poisoned"))
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        for observer in &self.observers {
            let observer: &AnyObject = (**observer).as_ref();
            // SAFETY: The object came from the center.
            unsafe { NSNotificationCenter::defaultCenter().removeObserver(observer) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::NSObject;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn only_the_own_window_counts_and_only_while_it_is_watched() {
        let (own, other) = (NSObject::new(), NSObject::new());
        let wakes = Arc::new(AtomicU32::new(0));
        let count = wakes.clone();
        let watch = Watch::new(&own, move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        let post = |name, window: &NSObject| {
            // SAFETY: Observers of this process only compare the object.
            unsafe {
                NSNotificationCenter::defaultCenter()
                    .postNotificationName_object(name, Some(window));
            }
        };
        // SAFETY: As above.
        let (will, did) = unsafe {
            (
                NSWindowWillEnterFullScreenNotification,
                NSWindowDidEnterFullScreenNotification,
            )
        };
        post(will, &own);
        post(did, &other);
        assert_eq!(watch.take(), [Step::Started]);
        post(did, &own);
        assert_eq!(watch.take(), [Step::Ended(true)]);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
        drop(watch);
        post(will, &own);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
    }
}
