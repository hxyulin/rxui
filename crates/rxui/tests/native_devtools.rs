//! Another process drives a window through the connection of the feature `devtools`, which exists
//! only on Unix.
#[cfg(unix)]
#[path = "native_devtools/unix.rs"]
mod unix;

#[cfg(unix)]
fn main() -> unix::Outcome<()> {
    unix::main()
}
#[cfg(not(unix))]
fn main() {}
