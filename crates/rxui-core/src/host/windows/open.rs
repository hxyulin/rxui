//! Gives addresses and files to other programs.
#![allow(unsafe_code)]
use crate::open::Opened;
use std::{
    ffi::OsStr,
    io,
    os::windows::ffi::OsStrExt,
    path::{Path, absolute},
    ptr, thread,
};
use windows_sys::Win32::{
    System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
    },
    UI::{
        Shell::{
            ILFree, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHOpenFolderAndSelectItems,
            SHParseDisplayName, ShellExecuteExW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

/// Asks in a thread, because the start of the other program can take long.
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
fn open_now(what: &Opened) -> io::Result<()> {
    let _com = Com::new();
    match what {
        // This would be the path of a program.
        Opened::Url(url) if url.as_bytes().get(1) == Some(&b':') => {
            Err(io::ErrorKind::InvalidInput.into())
        }
        Opened::Url(url) => run(OsStr::new(url)),
        Opened::File(path) => {
            path.metadata()?;
            run(absolute(path)?.as_os_str())
        }
        Opened::Reveal(path) => {
            path.metadata()?;
            select(&absolute(path)?)
        }
    }
}
/// Programs that open files can be objects of the thread.
struct Com(bool);
impl Com {
    fn new() -> Self {
        let flags = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        // SAFETY: The thread is new, and `drop` ends this on the same thread.
        Self(unsafe { CoInitializeEx(ptr::null(), flags as u32) } >= 0)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: `new` began it on this thread.
            unsafe { CoUninitialize() };
        }
    }
}
fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<_> = text.encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    wide.push(0);
    Ok(wide)
}
/// Lets the program of the user open a target. It is one argument, and no shell reads it.
fn run(target: &OsStr) -> io::Result<()> {
    let target = wide(target)?;
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // The thread ends soon, so nothing may go on in it later.
        fMask: SEE_MASK_NOASYNC,
        lpFile: target.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..SHELLEXECUTEINFOW::default()
    };
    // SAFETY: The structure has the size that it says. The text ends with a zero, and both live
    // through the call. Everything else can be missing.
    match unsafe { ShellExecuteExW(&mut info) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}
fn select(path: &Path) -> io::Result<()> {
    let path = wide(path.as_os_str())?;
    let check = |result| match result {
        0.. => Ok(()),
        _ => Err(io::Error::from_raw_os_error(result)),
    };
    let mut item = ptr::null_mut();
    // SAFETY: The text ends with a zero and lives through the call. After it, `item` is ours, or
    // null. Without a list, the folder of the item opens with the item selected.
    unsafe {
        let parsed = SHParseDisplayName(
            path.as_ptr(),
            ptr::null_mut(),
            &mut item,
            0,
            ptr::null_mut(),
        );
        let result =
            check(parsed).and_then(|()| check(SHOpenFolderAndSelectItems(item, 0, ptr::null(), 0)));
        ILFree(item);
        result
    }
}
