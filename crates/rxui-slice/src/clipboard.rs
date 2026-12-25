//! The clipboard of all windows of a thread.
use crate::{
    edit::{Clipboard, OwnClipboard},
    entity::{Cx, defer},
};
use std::{cell::RefCell, rc::Rc};

thread_local! {
    static CLIPBOARD: RefCell<Box<dyn Clipboard>> = RefCell::new(Box::<OwnClipboard>::default());
}
/// Sets the clipboard of this thread, for text inputs, [`Cx::write_clipboard`] and
/// [`Cx::read_clipboard`]. The host sets the one of the system.
///
/// Without a host, copied text stays inside of the process. A program that shows an
/// [`Embedded`](crate::embed::Embedded) view can set its own clipboard here.
pub fn set_clipboard(clipboard: impl Clipboard + 'static) {
    let old = CLIPBOARD.replace(Box::new(clipboard));
    drop(old);
}
/// Forgets what an earlier test copied.
pub(crate) fn use_own() {
    set_clipboard(OwnClipboard::default());
}
pub(crate) fn read() -> Option<String> {
    CLIPBOARD.with_borrow_mut(|board| board.read())
}
pub(crate) fn write(text: &str) {
    CLIPBOARD.with_borrow_mut(|board| board.write(text));
}
/// Reads now, or in a browser as soon as it permits that.
fn read_then(run: impl FnOnce(Option<String>) + 'static) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    crate::web::read_clipboard(run);
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    run(read());
}

impl<V: 'static> Cx<'_, V> {
    /// Copies a text. In a browser, this only works in a listener for a click or a key.
    pub fn write_clipboard(&mut self, text: &str) {
        write(text);
    }
    /// Gives the text of the clipboard to `f` after the current listener, or `None` if there is no
    /// text.
    ///
    /// On Linux, another program writes the text, and the UI thread waits for it. In a browser, `f`
    /// runs later, and the user may have to agree. It does not run if the view has ended.
    pub fn read_clipboard(&mut self, f: impl FnOnce(&mut V, Option<String>, &mut Cx<'_, V>) + 'static) {
        let entity = self.entity().downgrade();
        let f = RefCell::new(Some(f));
        let read = move || {
            let (entity, f) = (entity.clone(), f.take());
            read_then(move |text| {
                if let (Some(entity), Some(f)) = (entity.upgrade(), f) {
                    entity.update(|view, cx| f(view, text, cx));
                }
            });
        };
        defer(vec![Rc::new(read)]);
    }
}
