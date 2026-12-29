//! The clipboard of the browser.
//!
//! An event for `copy`, `cut` or `paste` carries the text and needs no permission. Everything else
//! goes through `navigator.clipboard`, which only works in a secure page, answers later, and can ask
//! the user.
use crate::edit::Clipboard;
use std::{cell::RefCell, io};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::DataTransfer;

/// What the running event allows.
#[derive(Debug, Default)]
pub(super) enum Transfer {
    #[default]
    None,
    Out(DataTransfer),
    In(String),
}
thread_local! {
    static TRANSFER: RefCell<Transfer> = const { RefCell::new(Transfer::None) };
}
/// Runs `f`, which does what the event asks for.
pub(super) fn during(transfer: Transfer, f: impl FnOnce()) {
    TRANSFER.set(transfer);
    f();
    TRANSFER.take();
}
/// Nothing in a page that is not secure.
fn navigator() -> Option<web_sys::Clipboard> {
    let clipboard = web_sys::window()?.navigator().clipboard();
    let value: &JsValue = clipboard.as_ref();
    (!value.is_undefined()).then_some(clipboard)
}

pub(super) struct PageClipboard;
impl Clipboard for PageClipboard {
    fn read(&mut self) -> Option<String> {
        TRANSFER.with_borrow(|transfer| match transfer {
            Transfer::In(text) => Some(text.clone()),
            _ => None,
        })
    }
    fn write(&mut self, text: &str) -> bool {
        copy(text, |result| {
            if let Err(error) = result {
                log::warn!("{error}");
            }
        })
    }
    fn write_with_result(&mut self, text: &str, done: Box<dyn FnOnce(io::Result<()>)>) {
        copy(text, done);
    }
}

fn copy(text: &str, done: impl FnOnce(io::Result<()>) + 'static) -> bool {
    let transfer = TRANSFER.with_borrow(|transfer| match transfer {
        Transfer::Out(data) => Some(data.set_data("text/plain", text)),
        _ => None,
    });
    let refused =
        |error: JsValue| io::Error::other(format!("the browser did not copy a text: {error:?}"));
    if let Some(result) = transfer {
        let accepted = result.is_ok();
        done(result.map_err(refused));
        return accepted;
    }
    let Some(clipboard) = navigator() else {
        done(Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "only a secure page can copy without an event for it",
        )));
        return false;
    };
    let promise = clipboard.write_text(text);
    spawn_local(async move {
        done(JsFuture::from(promise).await.map(|_| ()).map_err(refused));
    });
    true
}
/// Opens an address in a new tab, which gets no access to this page.
pub(crate) fn open_url(url: &str) -> io::Result<()> {
    let window = web_sys::window().ok_or(io::ErrorKind::Unsupported)?;
    // With noopener a successful call can also return null.
    window
        .open_with_url_and_target_and_features(url, "_blank", "noopener")
        .map(|_| ())
        .map_err(|error| {
            io::Error::other(format!("the browser did not open an address: {error:?}"))
        })
}
/// Gives the text to `run` now or later.
pub(crate) fn read_clipboard(run: impl FnOnce(Option<String>) + 'static) {
    if let Some(text) = PageClipboard.read() {
        return run(Some(text));
    }
    let Some(clipboard) = navigator() else {
        log::warn!("only a secure page can read the clipboard");
        return run(None);
    };
    let promise = clipboard.read_text();
    spawn_local(async move {
        let text = JsFuture::from(promise).await;
        if let Err(error) = &text {
            log::warn!("the browser did not give the text: {error:?}");
        }
        run(text.ok().and_then(|text| text.as_string()));
    });
}
