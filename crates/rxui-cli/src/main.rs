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
mod project;
#[cfg(unix)]
mod run;
#[cfg(unix)]
mod text;

fn main() -> std::process::ExitCode {
    #[cfg(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
    ))]
    if let Some(code) = dev::wrapper::run() {
        return code;
    }
    if let Some(code) = project::run() {
        return code;
    }
    #[cfg(unix)]
    return run::main();
    #[cfg(not(unix))]
    {
        println!("{}", project::HELP);
        match std::env::args_os()
            .nth(1)
            .and_then(|s| s.into_string().ok())
            .as_deref()
        {
            None | Some("-h" | "--help" | "help") => std::process::ExitCode::SUCCESS,
            _ => std::process::ExitCode::from(2),
        }
    }
}
