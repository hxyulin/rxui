//! Gives addresses and files to other programs.
#![allow(unsafe_code)]
use super::Message;
use crate::open::{OpenReply, Opened};
use block2::RcBlock;
use objc2::{
    MainThreadMarker,
    ffi::class_addMethod,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::NSApplication;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};
use std::{cell::RefCell, path::PathBuf};
use winit::event_loop::EventLoopProxy;

/// Asks the system, and does not wait for the other program. This is on the main thread.
pub(in crate::host) fn open(what: Opened, reply: OpenReply) {
    let workspace = NSWorkspace::sharedWorkspace();
    let url = match &what {
        Opened::Url(url) => NSURL::URLWithString(&NSString::from_str(url)),
        Opened::File(path) | Opened::Reveal(path) => NSURL::from_file_path(path),
    };
    let Some(url) = url else {
        return reply.finish(Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "an address or a path to open is not valid",
        )));
    };
    if let Opened::Reveal(_) = what {
        workspace.activateFileViewerSelectingURLs(&NSArray::from_retained_slice(&[url]));
        return reply.finish(Ok(()));
    }
    // AppKit can call this block on a background queue.
    let reply = std::sync::Mutex::new(Some(reply));
    let done = RcBlock::new(move |_: *mut NSRunningApplication, error: *mut NSError| {
        let reply = reply.lock().expect("lock poisoned").take();
        if let Some(reply) = reply {
            reply.finish(if error.is_null() {
                Ok(())
            } else {
                Err(std::io::Error::other(
                    "macOS could not open the address or file",
                ))
            });
        }
    });
    workspace.openURL_configuration_completionHandler(
        &url,
        &NSWorkspaceOpenConfiguration::configuration(),
        Some(&done),
    );
}

thread_local! {
    static DOCUMENTS: RefCell<Option<EventLoopProxy<Message>>> = const { RefCell::new(None) };
}

/// Register before AppKit delivers the launch event. Never call user code from AppKit.
pub(super) fn install(mtm: MainThreadMarker, proxy: EventLoopProxy<Message>) -> bool {
    let app = NSApplication::sharedApplication(mtm);
    let Some(delegate) = app.delegate() else {
        return false;
    };
    let class = AsRef::<AnyObject>::as_ref(&*delegate).class();
    if !install_handler(class) {
        return false;
    }
    DOCUMENTS.set(Some(proxy));
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
    true
}

fn install_handler(class: &AnyClass) -> bool {
    let selector = sel!(application:openURLs:);
    type Method = extern "C-unwind" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>);
    // SAFETY: Imp erases the delegate method's two object arguments and void return type.
    let method = unsafe { std::mem::transmute::<Method, Imp>(open_urls) };
    // Removing the proxy leaves the method on the class. Only reuse RXUI's handler.
    if let Some(existing) = class.instance_method(selector) {
        return std::ptr::fn_addr_eq(existing.implementation(), method);
    }
    // SAFETY: The method has the AppKit signature encoded below. The class is registered.
    let added = unsafe {
        class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            selector,
            method,
            c"v@:@@".as_ptr(),
        )
    };
    added.as_bool()
}
pub(super) fn remove() {
    DOCUMENTS.set(None);
}

fn paths(urls: &NSArray<NSURL>) -> Vec<PathBuf> {
    (0..urls.count())
        .map(|i| urls.objectAtIndex(i))
        .filter(|url| url.isFileURL())
        .filter_map(|url| url.to_file_path())
        .collect()
}
extern "C-unwind" fn open_urls(_: &AnyObject, _: Sel, _: &AnyObject, urls: &NSArray<NSURL>) {
    let files = paths(urls);
    if !files.is_empty() {
        DOCUMENTS.with_borrow(|proxy| {
            if let Some(proxy) = proxy {
                let _ = proxy.send_event(Message::OpenFiles(files));
            }
        });
    }
}

#[test]
fn only_our_own_document_handler_can_be_reused() {
    use objc2::runtime::ClassBuilder;
    let root = objc2::class!(NSObject);
    let own = ClassBuilder::new(c"RxuiTestDocumentDelegate", root)
        .unwrap()
        .register();
    assert!(install_handler(own));
    assert!(install_handler(own));

    extern "C-unwind" fn other(_: &AnyObject, _: Sel, _: &AnyObject, _: &NSArray<NSURL>) {}
    let mut foreign = ClassBuilder::new(c"RxuiTestOtherDelegate", root).unwrap();
    // SAFETY: This test delegate implements the two-object AppKit method with a void return.
    unsafe {
        foreign.add_method(
            sel!(application:openURLs:),
            other as unsafe extern "C-unwind" fn(_, _, _, _),
        );
    }
    assert!(!install_handler(foreign.register()));
}

#[test]
fn finder_preserves_document_order_and_ignores_other_urls() {
    let files = [PathBuf::from("/tmp/a #1"), PathBuf::from("/tmp/文件")];
    let urls = NSArray::from_retained_slice(&[
        NSURL::from_file_path(&files[0]).unwrap(),
        NSURL::URLWithString(&NSString::from_str("https://example.org/file")).unwrap(),
        NSURL::from_file_path(&files[1]).unwrap(),
    ]);
    assert_eq!(paths(&urls), files);
}
