//! Quitting from outside of the application: the Dock, another program, and the end of a session.
//!
//! winit ends the process there without a question, because its delegate does not know the question
//! of the system. So this adds the method for it to the class of that delegate.
//!
//! The end of a session waits for the answer. Everything else is refused at once, and then the
//! application ends by itself if its views agree, so [`App::run`](crate::App::run) returns.
#![allow(unsafe_code)]
use block2::RcBlock;
use objc2::{
    MainThreadMarker,
    ffi::class_addMethod,
    msg_send,
    rc::Retained,
    runtime::{AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSApplication, NSApplicationTerminateReply as Reply, NSModalPanelRunLoopMode};
use objc2_foundation::{
    NSAppleEventDescriptor, NSAppleEventManager, NSArray, NSRunLoop, NSRunLoopCommonModes,
};
use std::cell::{Cell, RefCell};

thread_local! {
    static ASK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
    static WAITS: Cell<bool> = const { Cell::new(false) };
}
/// Calls `ask` when the system wants the application to quit. Then [`answer`] has to follow. It
/// needs the delegate of the event loop. Returns whether it worked.
pub(super) fn install(mtm: MainThreadMarker, ask: impl Fn() + 'static) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        return false;
    };
    ASK.set(Some(Box::new(ask)));
    let class = AsRef::<AnyObject>::as_ref(&*delegate).class();
    let question = sel!(applicationShouldTerminate:);
    if class.responds_to_own(question) {
        return true;
    }
    type Method = extern "C-unwind" fn(&AnyObject, Sel, &AnyObject) -> Reply;
    let method: Method = should_terminate;
    // SAFETY: An `Imp` is a function pointer of any type, and AppKit calls it with the type above.
    let method = unsafe { std::mem::transmute::<Method, Imp>(method) };
    // SAFETY: The class is registered and lives forever. The method has the types that the protocol
    // of the delegate gives it: `NSUInteger` from the delegate, the selector and the application.
    let was_added = unsafe {
        class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            question,
            method,
            c"Q@:@".as_ptr(),
        )
    };
    // AppKit looks what a delegate can do when it gets it.
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
    was_added.as_bool()
}
/// Forgets the application.
pub(super) fn remove() {
    let old = ASK.take();
    drop(old);
}
trait HasMethod {
    fn responds_to_own(&self, method: Sel) -> bool;
}
impl HasMethod for objc2::runtime::AnyClass {
    fn responds_to_own(&self, method: Sel) -> bool {
        self.instance_method(method).is_some()
    }
}
extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: &AnyObject) -> Reply {
    let has_application = ASK.with_borrow(|ask| ask.as_ref().map(|ask| ask()).is_some());
    if !has_application {
        return Reply::TerminateNow;
    }
    if is_end_of_session() {
        WAITS.set(true);
        return Reply::TerminateLater;
    }
    Reply::TerminateCancel
}
/// Whether the user logs out, restarts or shuts down.
fn is_end_of_session() -> bool {
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent();
    let reason = event.and_then(|event| {
        let name = u32::from_be_bytes(*b"why?");
        // SAFETY: The method takes a code of four bytes and returns a descriptor or nothing.
        let reason: Option<Retained<NSAppleEventDescriptor>> =
            unsafe { msg_send![&event, attributeDescriptorForKeyword: name] };
        reason
    });
    reason.is_some_and(|reason| reason.typeCodeValue() != 0 || reason.enumCodeValue() != 0)
}
/// Whether the end of the session waits for [`answer`].
pub(super) fn is_waiting() -> bool {
    WAITS.get()
}
/// Answers the end of the session. With `true`, the process ends soon, without a return from the
/// event loop.
pub(super) fn answer(mtm: MainThreadMarker, agrees: bool) {
    if !WAITS.take() {
        return;
    }
    // The answer runs handlers of winit, and winit allows none inside of another one.
    let block = RcBlock::new(move || {
        NSApplication::sharedApplication(mtm).replyToApplicationShouldTerminate(agrees);
    });
    // SAFETY: AppKit and Foundation define the names, and they never change.
    let modes = unsafe { [NSModalPanelRunLoopMode, NSRunLoopCommonModes] };
    let modes = NSArray::from_slice(&modes);
    // SAFETY: The block runs on this thread, because this is its run loop.
    unsafe { NSRunLoop::currentRunLoop().performInModes_block(&modes, &block) };
}
