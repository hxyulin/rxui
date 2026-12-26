//! What the adapter for assistive technology does not tell the system.
//!
//! The first question of a screen reader gets an empty tree, because the real one needs the event
//! loop. The adapter then replaces it without a word, and the screen reader can keep an element that
//! is gone, so the window looks empty. This happens above all to a window without the focus.
#![allow(unsafe_code)]
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSAccessibility as _, NSAccessibilityLayoutChangedNotification,
    NSAccessibilityNotificationName, NSAccessibilityPostNotification,
    NSAccessibilityUIElementDestroyedNotification, NSView,
};
use winit::{
    raw_window_handle::{HasWindowHandle as _, RawWindowHandle},
    window::Window,
};

fn view(window: &Window) -> Option<Retained<NSView>> {
    match window.window_handle().ok()?.as_raw() {
        // SAFETY: The window lives, and this is its view.
        RawWindowHandle::AppKit(handle) => unsafe {
            Retained::retain(handle.ns_view.as_ptr().cast())
        },
        _ => None,
    }
}
fn post(element: &AnyObject, name: &NSAccessibilityNotificationName) {
    // SAFETY: Only windows and accessibility elements come here.
    unsafe { NSAccessibilityPostNotification(element, name) };
}
/// Runs `replace`, which gives the adapter the first real tree, and tells the system that the
/// elements of the empty one are gone.
pub fn first_tree(window: &Window, replace: impl FnOnce()) {
    let view = view(window);
    let old = view.as_ref().and_then(|view| view.accessibilityChildren());
    for element in old.iter().flat_map(|old| old.iter()) {
        // SAFETY: AppKit defines the names, and they never change.
        post(&element, unsafe {
            NSAccessibilityUIElementDestroyedNotification
        });
    }
    replace();
    if let Some(window) = view.and_then(|view| view.window()) {
        // SAFETY: As above.
        post(&window, unsafe { NSAccessibilityLayoutChangedNotification });
    }
}
