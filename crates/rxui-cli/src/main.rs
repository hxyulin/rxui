//! The `rxui` command: inspects, drives and measures a running RXUI application.

#[cfg(unix)]
mod arguments;
#[cfg(unix)]
mod client;
#[cfg(unix)]
mod mcp;
#[cfg(unix)]
mod run;
#[cfg(unix)]
mod text;

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    run::main()
}
#[cfg(not(unix))]
fn main() -> std::process::ExitCode {
    eprintln!("rxui: this system is not supported yet, only macOS and Linux are");
    std::process::ExitCode::from(2)
}
