//! Shows the dialogs of the system for files.
use crate::files::{FileKind, FileRequest};
use rfd::{AsyncFileDialog, FileHandle};
use std::{path::PathBuf, pin::Pin, thread};
use winit::{event_loop::ActiveEventLoop, window::Window};

type Paths = Pin<Box<dyn Future<Output = Vec<PathBuf>> + Send>>;

/// Shows a dialog, and answers from another thread. This is on the main thread, as macOS needs it.
/// `keep` stays until then: on Linux, the dialog uses the window and its connection meanwhile.
pub(super) fn show(
    request: FileRequest,
    window: Option<&Window>,
    event_loop: &ActiveEventLoop,
    keep: impl Send + 'static,
) {
    let FileRequest {
        dialog,
        kind,
        answer,
        ..
    } = request;
    let mut native = AsyncFileDialog::new();
    if let Some(window) = window {
        native = native.set_parent(window);
    }
    if let Some(title) = dialog.title {
        native = native.set_title(title);
    }
    if let Some(directory) = dialog.directory {
        native = native.set_directory(directory);
    }
    if let Some(name) = dialog.file_name {
        native = native.set_file_name(name);
    }
    for (name, extensions) in dialog.filters {
        native = native.add_filter(name, &extensions);
    }
    let path = |file: FileHandle| file.path().to_owned();
    let paths: Paths = match kind {
        FileKind::One => one(native.pick_file()),
        FileKind::Folder => one(native.pick_folder()),
        FileKind::Save => one(native.save_file()),
        FileKind::Many => {
            let files = native.pick_files();
            Box::pin(async move { files.await.into_iter().flatten().map(path).collect() })
        }
    };
    let display = event_loop.owned_display_handle();
    let waits = thread::Builder::new()
        .name("rxui file dialog".into())
        .spawn(move || {
            answer.send(Ok(pollster::block_on(paths)));
            drop((keep, display));
        });
    if let Err(error) = waits {
        log::error!("a dialog for files has no thread: {error}");
    }
}
fn one(file: impl Future<Output = Option<FileHandle>> + Send + 'static) -> Paths {
    Box::pin(async move {
        let file = file.await;
        file.map(|file| file.path().to_owned())
            .into_iter()
            .collect()
    })
}
