//! Browser file handles never expose a local path.
use crate::Cx;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/dom/files.js")]
extern "C" {
    fn pick(accept: &str, done: JsValue);
    fn download(name: &str, text: &str);
}

/// A selected UTF-8 file. Line endings are preserved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFile {
    /// File name without the containing directory.
    pub name: String,
    /// Decoded contents without a leading UTF-8 byte order mark.
    pub text: String,
}

/// A browser could not read the selected file or decode it as UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadTextError;

impl std::fmt::Display for ReadTextError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Could not read the file as UTF-8.")
    }
}

impl std::error::Error for ReadTextError {}

impl<V: 'static> Cx<'_, V> {
    /// Ask the browser for a UTF-8 file during a user gesture. `accept` is an
    /// HTML file filter such as `"text/*,.rs"` or an empty string for all files.
    /// Cancellation returns `Ok(None)`. The callback runs only if the entity
    /// still exists. The browser reads the entire selected file into memory.
    pub fn pick_text_file(
        &mut self,
        accept: &str,
        done: impl FnOnce(&mut V, Result<Option<TextFile>, ReadTextError>, &mut Cx<'_, V>) + 'static,
    ) {
        let entity = self.entity().downgrade();
        pick(
            accept,
            Closure::once_into_js(move |name: String, text: String, failed: bool| {
                let Some(entity) = entity.upgrade() else {
                    return;
                };
                let result = if failed {
                    Err(ReadTextError)
                } else {
                    Ok((!name.is_empty()).then_some(TextFile { name, text }))
                };
                entity.update(|view, cx| done(view, result, cx));
            }),
        );
    }
}

/// Start a UTF-8 download during a user gesture. The browser owns the destination
/// and does not report whether the user completed the download.
pub fn download_text(name: &str, text: &str) {
    download(name, text);
}
