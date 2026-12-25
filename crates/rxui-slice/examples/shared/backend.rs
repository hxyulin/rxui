//! The options that all examples with windows have.
#![allow(
    dead_code,
    unused_imports,
    reason = "not every example needs all of it"
)]
use rxui_slice::{App, FontFamily, Rendering, ThemeMode};

/// The word after an option.
pub fn value(name: &str) -> Option<String> {
    let mut args = std::env::args().skip_while(|a| a != name);
    args.nth(1)
}
pub fn has(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}
/// An application with a font of this computer, drawn as [`rendering`] says.
pub fn app(id: &str) -> Result<App, String> {
    let (font, family) = super::usage::font();
    Ok(App::new(id)
        .font_file(font)
        .font_family(FontFamily::SANS_SERIF, [family])
        // The examples have dark colors of their own.
        .theme_mode(ThemeMode::Dark)
        .rendering(rendering()?))
}
/// From `--backend cpu|gpu`.
pub fn rendering() -> Result<Rendering, String> {
    match value("--backend").as_deref() {
        None => Ok(Rendering::Auto),
        Some("gpu" | "metal" | "wgpu") => Ok(Rendering::Gpu),
        Some("cpu") => Ok(Rendering::Cpu),
        _ => Err("--backend needs cpu or gpu".into()),
    }
}
