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
/// Returns whether the clipboard accepted the text.
pub(crate) fn write(text: &str) -> bool {
    CLIPBOARD.with_borrow_mut(|board| board.write(text))
}
pub(crate) fn write_then(text: &str, done: impl FnOnce(std::io::Result<()>) + 'static) {
    CLIPBOARD.with_borrow_mut(|board| board.write_with_result(text, Box::new(done)));
}
/// Reads now, or in a browser as soon as it permits that.
fn read_then(run: impl FnOnce(Option<String>) + 'static) {
    #[cfg(all(target_arch = "wasm32", feature = "web"))]
    crate::web::read_clipboard(run);
    #[cfg(not(all(target_arch = "wasm32", feature = "web")))]
    run(read());
}

impl<V: 'static> Cx<'_, V> {
    /// Read the desktop clipboard now. Large images can block the UI thread.
    pub fn read_clipboard_image(&mut self) -> Option<crate::Image> {
        CLIPBOARD.with_borrow_mut(|board| board.read_image())
    }
    /// Copies an image. Returns false if the host cannot accept it.
    pub fn write_clipboard_image(&mut self, image: &crate::Image) -> bool {
        CLIPBOARD.with_borrow_mut(|board| board.write_image(image))
    }
    /// Read file references from the desktop clipboard.
    pub fn read_clipboard_files(&mut self) -> Option<Vec<std::path::PathBuf>> {
        CLIPBOARD.with_borrow_mut(|board| board.read_files())
    }
    /// Copies one or more absolute paths. This never moves the files.
    pub fn write_clipboard_files(&mut self, files: &[std::path::PathBuf]) -> bool {
        !files.is_empty()
            && files
                .iter()
                .all(|p| p.is_absolute() && !p.as_os_str().as_encoded_bytes().contains(&0))
            && CLIPBOARD.with_borrow_mut(|board| board.write_files(files))
    }
    /// Copies a text. Returns whether the clipboard accepted it.
    ///
    /// In a browser, this only works in a listener for a click or a key. There, `true` means that
    /// the browser got the text. If it refuses the text later, RXUI logs that. Use [`Self::try_write_clipboard`] to handle that failure.
    pub fn write_clipboard(&mut self, text: &str) -> bool {
        write(text)
    }
    /// Copies text now and reports the result after the listener. In a browser call this
    /// during a click or key press. The callback waits for the browser's clipboard promise,
    /// so a success message can follow the actual write.
    ///
    /// For Cut, delete only on success and only if the editor, text and selection
    /// still match the original request.
    ///
    /// Keep the task or call [`crate::Task::detach`]. Dropping it stops the callback only.
    pub fn try_write_clipboard(
        &mut self,
        text: &str,
        done: impl FnOnce(&mut V, std::io::Result<()>, &mut Cx<'_, V>) + 'static,
    ) -> crate::Task {
        let (reply, task) = crate::tasks::Reply::new(self, done);
        write_then(text, move |result| reply.send(result));
        task
    }
    /// Gives the text of the clipboard to `f` after the current listener, or `None` if there is no
    /// text.
    ///
    /// On Linux, another program writes the text, and the UI thread waits for it. In a browser, `f`
    /// runs later, and the user may have to agree. It does not run if the view has ended.
    pub fn read_clipboard(
        &mut self,
        f: impl FnOnce(&mut V, Option<String>, &mut Cx<'_, V>) + 'static,
    ) {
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

#[test]
fn clipboard_replaces_formats_and_rejects_invalid_file_lists() {
    use crate::{Entity, Image};
    use std::path::PathBuf;
    use_own();
    Entity::new(()).update(|_, cx| {
        let image = Image::from_rgba([1, 1], vec![10, 20, 30, 255]).unwrap();
        assert!(cx.write_clipboard_image(&image));
        assert_eq!(cx.read_clipboard_image().unwrap().size(), [1, 1]);
        assert_eq!(read(), None);
        assert!(!cx.write_clipboard_files(&[]));
        assert!(!cx.write_clipboard_files(&[PathBuf::from("relative")]));
        assert!(cx.read_clipboard_image().is_some());
        let files = [
            std::env::temp_dir().join("a b"),
            std::env::temp_dir().join("中文"),
        ];
        assert!(cx.write_clipboard_files(&files));
        assert_eq!(cx.read_clipboard_files().unwrap(), files);
        assert!(cx.read_clipboard_image().is_none());
        assert!(cx.write_clipboard("text"));
        assert!(cx.read_clipboard_files().is_none());
        assert_eq!(read().as_deref(), Some("text"));
    });
}
