//! The `rxui` command: runs an RXUI application for development, and
//! inspects, drives and measures a running one.

#[cfg(unix)]
mod arguments;
#[cfg(unix)]
mod client;
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
))]
mod dev;
#[cfg(unix)]
mod mcp;
#[cfg(unix)]
mod run;
#[cfg(unix)]
mod text;

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    if let Some(code) = dev::wrapper::run() {
        return code;
    }
    run::main()
}
#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
    eprintln!("rxui: this system is not supported yet, only macOS and Linux are");
    std::process::ExitCode::from(2)
}
