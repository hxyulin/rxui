//! Dialogs of the system for files.
use crate::{
    Cx, Entity, Sender,
    app::{self, Request},
    native::Shared,
};
use std::{cell::RefCell, fmt, path::PathBuf, rc::Weak};

/// What a dialog for files shows. See [`Cx::pick_file`].
///
/// ```
/// use rxui_core::*;
///
/// struct Page;
///
/// impl Page {
///     fn open(&mut self, cx: &mut Cx<'_, Self>) {
///         let dialog = FileDialog::new().title("Open a picture").filter("Pictures", ["png", "jpg"]);
///         cx.pick_file(dialog, |_, path, _| println!("{path:?}"));
///     }
/// }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDialog {
    pub(crate) title: Option<String>,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) file_name: Option<String>,
    pub(crate) filters: Vec<(String, Vec<String>)>,
}
impl FileDialog {
    /// A dialog as the system shows it by default.
    pub fn new() -> Self {
        Self::default()
    }
    /// Sets the title. macOS shows none for a dialog that belongs to a window.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }
    /// Starts in this directory. By default, the system starts in the last one.
    pub fn folder(mut self, path: impl Into<PathBuf>) -> Self {
        self.directory = Some(path.into());
        self
    }
    /// Proposes a name for [`Cx::save_file`].
    pub fn file_name(mut self, name: impl Into<String>) -> Self {
        self.file_name = Some(name.into());
        self
    }
    /// Offers only files with one of these extensions, such as `["png", "jpg"]`. The user can
    /// choose between several filters by their names, which macOS does not show.
    pub fn filter(
        mut self,
        name: impl Into<String>,
        extensions: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        let extensions = extensions.into_iter().map(Into::into).collect();
        self.filters.push((name.into(), extensions));
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    One,
    Many,
    Folder,
    Save,
}
/// What an application asked for, until the host shows it.
pub(crate) struct FileRequest {
    pub dialog: FileDialog,
    #[cfg_attr(
        not(all(
            any(target_os = "macos", target_os = "linux", windows),
            feature = "native"
        )),
        allow(dead_code, reason = "a test answers all kinds in the same way")
    )]
    pub kind: FileKind,
    pub window: Option<Weak<Shared>>,
    pub answer: Answer,
}
impl fmt::Debug for FileRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FileRequest").field(&self.dialog).finish()
    }
}
/// Takes the paths from any thread. Without any, the user chose nothing.
pub(crate) struct Answer(Option<Sender<Vec<PathBuf>>>);
impl Answer {
    pub fn send(mut self, paths: Vec<PathBuf>) {
        if let Some(sender) = self.0.take() {
            // The application can have quit.
            sender.send(paths).ok();
        }
    }
}
impl Drop for Answer {
    /// The dialog did not open or failed. The application still gets an answer.
    fn drop(&mut self) {
        if let Some(sender) = self.0.take() {
            sender.send(Vec::new()).ok();
        }
    }
}
thread_local! {
    /// What gets the answers of the open dialogs.
    static OPEN: RefCell<Vec<Entity<()>>> = const { RefCell::new(Vec::new()) };
}

impl<V: 'static> Cx<'_, V> {
    /// Lets the user choose a file, in the dialog of the system. `f` gets its path later, or `None`
    /// if the user chose nothing, if the system has no such dialog, or if the window is gone.
    ///
    /// The dialog belongs to the [window](Self::window) of the listener, which takes no input until
    /// the answer. RXUI does not read the file. `f` runs on the UI thread, so a large file needs a
    /// thread. If the entity ends, `f` does not run.
    ///
    /// In a browser and in an [`Embedded`](crate::embed::Embedded) view, the answer is `None`.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{FileDialog, TestUi, Ui, Value, View};
    ///
    /// struct Editor(Value<String>);
    /// impl View for Editor {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.label(&self.0);
    ///         ui.button("Open").on_click(|_, cx| {
    ///             let dialog = FileDialog::new().filter("Text", ["txt", "md"]);
    ///             cx.pick_file(dialog, |this, path, _| {
    ///                 if let Some(path) = path {
    ///                     this.0.set(path.display().to_string());
    ///                 }
    ///             });
    ///         });
    ///     }
    /// }
    /// let mut t = TestUi::new(Editor(Value::new("Nothing".into())), [400., 300.]);
    /// t.click("Open");
    /// t.choose_files(["notes.txt"]);
    /// assert!(t.has("notes.txt"));
    /// ```
    pub fn pick_file(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Option<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.ask_for_files(dialog, FileKind::One, |v, paths, cx| {
            f(v, paths.into_iter().next(), cx);
        });
    }
    /// Lets the user choose several files, see [`Self::pick_file`]. The list is empty if the user
    /// chose nothing.
    pub fn pick_files(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Vec<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.ask_for_files(dialog, FileKind::Many, f);
    }
    /// Lets the user choose a directory, see [`Self::pick_file`].
    pub fn pick_folder(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Option<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.ask_for_files(dialog, FileKind::Folder, |v, paths, cx| {
            f(v, paths.into_iter().next(), cx);
        });
    }
    /// Lets the user choose where to save a file, see [`Self::pick_file`]. The system asks before
    /// the user chooses a file that exists. RXUI writes nothing. The path has the extension that
    /// the user or the system gave it, which can be none.
    pub fn save_file(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Option<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.ask_for_files(dialog, FileKind::Save, |v, paths, cx| {
            f(v, paths.into_iter().next(), cx);
        });
    }
    fn ask_for_files(
        &mut self,
        dialog: FileDialog,
        kind: FileKind,
        f: impl FnOnce(&mut V, Vec<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        let asker = self.entity().downgrade();
        let window = self.window().map(|window| window.target());
        let origin = window.clone();
        let f = RefCell::new(Some(f));
        // It ends with the answer, and a sender of the asker would stay.
        let inbox = Entity::new(());
        let own = inbox.downgrade();
        let sender = inbox.update(|(), cx| {
            cx.sender(move |(), paths, _| {
                if let Some(own) = own.upgrade() {
                    OPEN.with_borrow_mut(|all| all.retain(|one| *one != own));
                }
                if let (Some(f), Some(asker)) = (f.take(), asker.upgrade()) {
                    // A shared view can outlive the window that opened the dialog.
                    let paths = if origin.as_ref().is_some_and(|w| w.strong_count() == 0) {
                        Vec::new()
                    } else {
                        paths
                    };
                    asker.update(|v, cx| f(v, paths, cx));
                }
            })
        });
        OPEN.with_borrow_mut(|all| all.push(inbox));
        app::request(Request::Files(Box::new(FileRequest {
            dialog,
            kind,
            window,
            answer: Answer(Some(sender)),
        })));
    }
}
