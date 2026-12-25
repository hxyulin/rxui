//! Gives addresses and files to other programs, through the portal of the session.
//!
//! Without a portal, `xdg-open` and the file manager get them.
use crate::open::Opened;
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::File,
    path::{Path, absolute},
    process::{Command, Stdio},
    thread,
};
use zbus::{
    blocking::Connection,
    zvariant::{Fd, StructureBuilder, Value},
};

type Error = Box<dyn std::error::Error>;

/// Asks in a thread, because the first use of a portal starts it.
pub(in crate::host) fn open(what: Opened) {
    let thread = thread::Builder::new().name("rxui open".into());
    let result = thread.spawn(move || {
        if let Err(error) = open_now(&what) {
            log::error!("no program opened an address or a file: {error}");
        }
    });
    if let Err(error) = result {
        log::error!("no thread opens an address or a file: {error}");
    }
}
fn open_now(what: &Opened) -> Result<(), Error> {
    if let Opened::File(path) | Opened::Reveal(path) = what {
        // The portal does not say what is wrong with a path.
        path.metadata()?;
    }
    let Err(error) = ask_portal(what) else {
        return Ok(());
    };
    log::debug!("no portal opens addresses and files: {error}");
    match what {
        Opened::Url(url) => run(OsStr::new(url)),
        Opened::File(path) => run(absolute(path)?.as_os_str()),
        Opened::Reveal(path) => {
            let path = absolute(path)?;
            let folder = path.parent().unwrap_or(&path);
            select_in_file_manager(&path).or_else(|_| run(folder.as_os_str()))
        }
    }
}
/// The answer is only that the portal took it. The portal tells the user the rest itself.
fn ask_portal(what: &Opened) -> Result<(), Error> {
    let file;
    let (method, target) = match what {
        Opened::Url(url) => ("OpenURI", Value::from(url.as_str())),
        Opened::File(path) => {
            file = File::open(path)?;
            ("OpenFile", Value::from(Fd::from(&file)))
        }
        Opened::Reveal(path) => {
            file = File::open(path)?;
            ("OpenDirectory", Value::from(Fd::from(&file)))
        }
    };
    // No window above which it asks, and no options.
    let body = StructureBuilder::new()
        .add_field("")
        .append_field(target)
        .add_field(HashMap::<&str, Value<'_>>::new())
        .build()?;
    Connection::session()?.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.OpenURI"),
        method,
        &body,
    )?;
    Ok(())
}
fn select_in_file_manager(path: &Path) -> Result<(), Error> {
    Connection::session()?.call_method(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        Some("org.freedesktop.FileManager1"),
        "ShowItems",
        &([file_url(path)].as_slice(), ""),
    )?;
    Ok(())
}
/// The address of a file, with all bytes that have a meaning in addresses as numbers.
fn file_url(path: &Path) -> String {
    use std::{fmt::Write, os::unix::ffi::OsStrExt};
    let mut url = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            url.push(byte.into());
        } else {
            write!(url, "%{byte:02X}").expect("writing into a `String` works");
        }
    }
    url
}
/// Runs the program that knows the desktop. It gets the target as one argument, without a shell.
fn run(target: &OsStr) -> Result<(), Error> {
    let mut command = Command::new("xdg-open");
    command.arg(target).stdin(Stdio::null());
    let status = command.stdout(Stdio::null()).status()?;
    match status.success() {
        true => Ok(()),
        false => Err(format!("`xdg-open` ended with {status}").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::file_url;
    use std::path::Path;

    #[test]
    fn a_path_becomes_an_address() {
        let url = file_url(Path::new("/tmp/a b#ü.txt"));
        assert_eq!(url, "file:///tmp/a%20b%23%C3%BC.txt");
    }
}
