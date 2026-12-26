//! An editor for code that keeps its text itself, with 100,000 lines. `editor.rs` has all of it.
use rxui::*;

pub(crate) mod editor;

fn main() -> Result<(), AppError> {
    App::new("org.example.code-editor").run(|cx| {
        let editor = Entity::new(editor::Editor::new(editor::sample(100_000)));
        cx.open_window(WindowOptions::new("Code").size([900., 600.]), &editor);
    })
}
