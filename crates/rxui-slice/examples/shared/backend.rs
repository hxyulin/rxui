//! The options that all examples with windows have.
#![allow(
    dead_code,
    unused_imports,
    reason = "not every example needs all of it"
)]
use rxui_slice::host::Graphics;

/// The word after an option.
pub fn value(name: &str) -> Option<String> {
    let mut args = std::env::args().skip_while(|a| a != name);
    args.nth(1)
}
pub fn has(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}
/// The backend of `--backend cpu|gpu`. The GPU is the default if it can be used.
pub fn graphics() -> Result<Graphics, String> {
    let gpu = GPU.ok_or("this build has no GPU backend");
    match value("--backend").as_deref() {
        None => Ok(GPU.unwrap_or(Graphics::Cpu)),
        Some("gpu" | "metal" | "wgpu") => Ok(gpu?),
        Some("cpu") => Ok(Graphics::Cpu),
        _ => Err("--backend needs cpu or gpu".into()),
    }
}
#[cfg(target_os = "macos")]
const GPU: Option<Graphics> = Some(Graphics::Metal);
#[cfg(all(target_os = "linux", feature = "wgpu"))]
const GPU: Option<Graphics> = Some(Graphics::Wgpu);
#[cfg(not(any(target_os = "macos", all(target_os = "linux", feature = "wgpu"))))]
const GPU: Option<Graphics> = None;
