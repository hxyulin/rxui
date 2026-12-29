//! Dialogs of the system for files.
use crate::{
    Cx, Task,
    app::{self, Request},
    native::Shared,
    tasks::Reply,
};
use std::{fmt, io, path::PathBuf, rc::Weak};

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
    pub answer: Reply<Vec<PathBuf>>,
}
impl fmt::Debug for FileRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FileRequest").field(&self.dialog).finish()
    }
}
impl<V: 'static> Cx<'_, V> {
    /// Lets the user choose a file, in the dialog of the system. `f` gets its path later, or `None`
    /// if the user chose nothing, if the system has no such dialog, or if the window is gone.
    ///
    /// Use [`Self::try_pick_file`] to handle host errors or cancel the callback.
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
        self.try_pick_file(dialog, |v, result, cx| f(v, result.unwrap_or_default(), cx))
            .detach();
    }
    /// Lets the user choose several files, see [`Self::pick_file`]. The list is empty if the user
    /// chose nothing.
    pub fn pick_files(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Vec<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.try_pick_files(dialog, |v, result, cx| f(v, result.unwrap_or_default(), cx))
            .detach();
    }
    /// Lets the user choose a directory, see [`Self::pick_file`].
    pub fn pick_folder(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Option<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.try_pick_folder(dialog, |v, result, cx| f(v, result.unwrap_or_default(), cx))
            .detach();
    }
    /// Lets the user choose where to save a file, see [`Self::pick_file`]. The system asks before
    /// the user chooses a file that exists. RXUI writes nothing. The path has the extension that
    /// the user or the system gave it, which can be none.
    pub fn save_file(
        &mut self,
        dialog: FileDialog,
        f: impl FnOnce(&mut V, Option<PathBuf>, &mut Cx<'_, V>) + 'static,
    ) {
        self.try_save_file(dialog, |v, result, cx| f(v, result.unwrap_or_default(), cx))
            .detach();
    }

    /// Like [`Self::pick_file`], with a reply that can report host errors.
    ///
    /// `Ok(None)` means no selection. This includes cancellation and failures the native
    /// dialog library reports as no selection. A host without dialogs returns
    /// [`io::ErrorKind::Unsupported`]. Closing the originating window returns
    /// [`io::ErrorKind::Interrupted`] if the entity still exists.
    ///
    /// Keep the task or call [`Task::detach`]. Dropping it cancels the callback, even if
    /// the system keeps the dialog open. Ending the entity also cancels the callback.
    pub fn try_pick_file(
        &mut self,
        dialog: FileDialog,
        done: impl FnOnce(&mut V, io::Result<Option<PathBuf>>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        self.ask_for_file(dialog, FileKind::One, done)
    }
    /// Like [`Self::try_pick_file`], with an empty list for no selection.
    pub fn try_pick_files(
        &mut self,
        dialog: FileDialog,
        done: impl FnOnce(&mut V, io::Result<Vec<PathBuf>>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        self.ask_for_files(dialog, FileKind::Many, done)
    }
    /// Like [`Self::try_pick_file`], for a directory.
    pub fn try_pick_folder(
        &mut self,
        dialog: FileDialog,
        done: impl FnOnce(&mut V, io::Result<Option<PathBuf>>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        self.ask_for_file(dialog, FileKind::Folder, done)
    }
    /// Like [`Self::try_pick_file`], for a save destination. RXUI writes nothing.
    pub fn try_save_file(
        &mut self,
        dialog: FileDialog,
        done: impl FnOnce(&mut V, io::Result<Option<PathBuf>>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        self.ask_for_file(dialog, FileKind::Save, done)
    }
    fn ask_for_file(
        &mut self,
        dialog: FileDialog,
        kind: FileKind,
        done: impl FnOnce(&mut V, io::Result<Option<PathBuf>>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        self.ask_for_files(dialog, kind, move |v, paths, cx| {
            done(v, paths.map(|paths| paths.into_iter().next()), cx);
        })
    }
    fn ask_for_files(
        &mut self,
        dialog: FileDialog,
        kind: FileKind,
        done: impl FnOnce(&mut V, io::Result<Vec<PathBuf>>, &mut Cx<'_, V>) + 'static,
    ) -> Task {
        let window = self.window().map(|window| window.target());
        let origin = window.clone();
        let (answer, task) = Reply::new(self, move |view, result, cx| {
            // A shared view can outlive the window that opened the dialog.
            let result = if origin.as_ref().is_some_and(|w| w.strong_count() == 0) {
                Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "the dialog window closed",
                ))
            } else {
                result
            };
            done(view, result, cx);
        });
        app::request(Request::Files(Box::new(FileRequest {
            dialog,
            kind,
            window,
            answer,
        })));
        task
    }
}
