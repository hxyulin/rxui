//! The option `--backend cpu|metal` of the examples with windows.
use rxui_slice::host::Graphics;

/// The backend that the user wants. Metal is the default.
pub fn graphics() -> Result<Graphics, String> {
    let args: Vec<String> = std::env::args().collect();
    let Some(at) = args.iter().position(|a| a == "--backend") else {
        return Ok(Graphics::Metal);
    };
    match args.get(at + 1).map(String::as_str) {
        Some("metal") => Ok(Graphics::Metal),
        Some("cpu") => Ok(Graphics::Cpu),
        _ => Err("--backend needs cpu or metal".into()),
    }
}
