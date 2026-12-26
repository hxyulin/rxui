//! An editor for code that keeps its text itself, with 100,000 lines. `editor.rs` has all of it.
use rxui::*;

pub(crate) mod editor;

pub(crate) fn sample(lines: usize) -> String {
    let line = |n| format!("    let value_{n} = compute(\"line\", {n}); // the comment of {n}");
    (1..=lines).map(line).collect::<Vec<_>>().join("\n")
}
fn main() -> Result<(), AppError> {
    App::new("org.example.code-editor").run(|cx| {
        let editor = Entity::new(editor::Editor::new(sample(100_000)));
        cx.open_window(WindowOptions::new("Code").size([900., 600.]), &editor);
    })
}
