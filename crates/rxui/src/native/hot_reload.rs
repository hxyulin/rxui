//! Applies code changes that `rxui dev` sends to the running application. See
//! docs/hot-reload.md.
//!
//! Nothing here runs unless `rxui dev` started the process and passed on one end of a
//! private connection. A thread waits for patches, and the UI thread applies them between
//! events, when no view is being evaluated.
use super::Wake;
use rustix::{
    io::{FdFlags, fcntl_getfd, fcntl_setfd},
    net::{RecvFlags, recv},
    process::getppid,
};
use rxui_host::winit::event_loop::EventLoopProxy;
use std::{
    collections::{HashMap, HashSet},
    hash::BuildHasher,
    io::{self, BufRead, BufReader, Write},
    os::{
        fd::{BorrowedFd, FromRawFd, RawFd},
        unix::net::UnixStream,
    },
};
use subsecond::JumpTable;

/// The number of the open connection, and the process that opened it: `<number>:<pid>`.
const VARIABLE: &str = "RXUI_DEV";

/// What `rxui dev` wants.
pub(super) enum Change {
    /// Loads changed code. The connection takes the answer.
    Patch(JumpTable, UnixStream),
    /// `rxui dev` ended, or starts the application again.
    Exit,
}

/// Applies patches and remembers the functions of the earlier ones.
#[derive(Default)]
pub(super) struct Patches {
    /// Address of a function in the executable, and in a patch since, as loaded.
    earlier: Vec<(u64, u64)>,
}
impl Patches {
    /// Directs later view evaluations to the changed code. Returns whether it loaded.
    #[allow(unsafe_code)]
    pub(super) fn apply(&mut self, mut table: JumpTable, mut answer: UnixStream) -> bool {
        let slide = (subsecond::aslr_reference() as u64).wrapping_sub(table.aslr_reference);
        redirect(&mut table.map, &self.earlier, slide);
        // SAFETY: `rxui dev` built the library from the code of this process and for its
        // addresses, and compared the types that both know. The UI thread is between
        // events, so it is not evaluating a view.
        let result = unsafe { subsecond::apply_patch(table) };
        if let Err(error) = result {
            // If nobody listens any more, the application is about to exit.
            let _ = writeln!(answer, "{}", error.to_string().replace('\n', " "));
            return false;
        }
        // SAFETY: only this thread replaces the table, and the reference ends here.
        let loaded = unsafe { subsecond::get_jump_table() };
        // The first new function tells `rxui dev` where the library is.
        let first = loaded.and_then(|table| table.map.values().min());
        let _ = writeln!(answer, "ok {}", first.copied().unwrap_or_default());
        let known: HashSet<u64> = self.earlier.iter().map(|(_, patched)| *patched).collect();
        self.earlier.extend(
            loaded
                .into_iter()
                .flat_map(|table| &table.map)
                .map(|(from, to)| (*from, *to))
                .filter(|(from, _)| !known.contains(from)),
        );
        true
    }
}
/// The table of a patch has functions of the executable only. Code of an earlier patch asks
/// for the functions of that patch, so they lead to the new ones too. `slide` is the
/// distance between addresses in the executable's file and in memory.
fn redirect<S: BuildHasher>(map: &mut HashMap<u64, u64, S>, earlier: &[(u64, u64)], slide: u64) {
    for (original, patched) in earlier {
        if let Some(new) = map.get(&original.wrapping_sub(slide)).copied()
            // An address below the slide has no place in the table.
            && let Some(patched) = patched.checked_sub(slide)
        {
            map.insert(patched, new);
        }
    }
}

/// Starts waiting for patches if `rxui dev` started this process.
pub(super) fn connect(proxy: EventLoopProxy<Wake>) {
    let parent = getppid().map(|pid| pid.as_raw_nonzero().get());
    let Ok(value) = std::env::var(VARIABLE) else {
        return;
    };
    let Some(number) = connection(&value, parent) else {
        if parent == Some(1) && connection(&value, pid(&value)).is_some_and(is_closed) {
            // `rxui dev` ended before this process could connect.
            let _ = proxy.send_event(Wake::HotReload(Change::Exit));
        }
        return;
    };
    let result = open(number).and_then(|stream| {
        let deliver = move |change| proxy.send_event(Wake::HotReload(change)).is_ok();
        let thread = std::thread::Builder::new().name("rxui-hot-reload".into());
        thread.spawn(move || receive(stream, deliver))
    });
    if let Err(error) = result {
        eprintln!("RXUI hot reload: {error}");
    }
}
/// The number of the connection. A process that the application starts inherits the
/// variable, but not the connection, and has another parent.
fn connection(value: &str, parent: Option<i32>) -> Option<RawFd> {
    let number = value.split_once(':')?.0;
    let number = number.parse().ok().filter(|number| *number > 2)?;
    (parent.is_some() && parent == pid(value)).then_some(number)
}
fn pid(value: &str) -> Option<i32> {
    value.split_once(':')?.1.parse().ok()
}
/// Whether this is a connection whose other end has closed.
#[allow(unsafe_code)]
fn is_closed(number: RawFd) -> bool {
    // SAFETY: the number is only borrowed to ask about it.
    let borrowed = unsafe { BorrowedFd::borrow_raw(number) };
    let mut byte = [0_u8];
    let flags = RecvFlags::PEEK | RecvFlags::DONTWAIT;
    recv(borrowed, &mut byte, flags).is_ok_and(|(count, _)| count == 0)
}
#[allow(unsafe_code)]
fn open(number: RawFd) -> io::Result<UnixStream> {
    // SAFETY: the number is only borrowed to ask whether it is open.
    let borrowed = unsafe { BorrowedFd::borrow_raw(number) };
    fcntl_getfd(borrowed)?;
    // Not for processes that the application starts.
    fcntl_setfd(borrowed, FdFlags::CLOEXEC)?;
    // SAFETY: the parent process opened the connection for this one, and an application
    // connects once, so nothing else owns it.
    Ok(unsafe { UnixStream::from_raw_fd(number) })
}

/// Says where the executable is, and passes changes on until the connection ends.
fn receive(mut stream: UnixStream, deliver: impl Fn(Change) -> bool) {
    let mut wait = || -> io::Result<()> {
        writeln!(stream, "{}", subsecond::aslr_reference())?;
        for line in BufReader::new(stream.try_clone()?).lines() {
            let table = serde_json::from_str(&line?)?;
            if !deliver(Change::Patch(table, stream.try_clone()?)) {
                break;
            }
        }
        Ok(())
    };
    if let Err(error) = wait()
        // Linux says so when `rxui dev` ends without reading the first line.
        && error.kind() != io::ErrorKind::ConnectionReset
    {
        eprintln!("RXUI hot reload: {error}");
    }
    deliver(Change::Exit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, os::fd::AsRawFd};

    #[test]
    fn functions_of_earlier_patches_lead_to_the_newest_one() {
        let slide = 1000;
        // Loaded at 1010 in the executable, then at 5010 and 6010 in two patches.
        let earlier = [(1010, 5010), (1010, 6010), (1020, 5020), (1010, 900)];
        let mut map = HashMap::from([(10, 77)]);
        redirect(&mut map, &earlier, slide);
        assert_eq!(map, HashMap::from([(10, 77), (4010, 77), (5010, 77)]));
    }

    #[test]
    fn only_the_process_that_opened_the_connection_is_trusted() {
        assert_eq!(connection("5:70", Some(70)), Some(5));
        for (value, parent) in [
            ("5:70", Some(71)),
            ("5:70", None),
            ("5", Some(70)),
            // Standard output is not a connection.
            ("1:70", Some(70)),
            ("-1:70", Some(70)),
            ("", Some(70)),
        ] {
            assert_eq!(connection(value, parent), None, "{value} {parent:?}");
        }
    }

    #[test]
    fn an_application_that_starts_too_late_sees_the_closed_connection() {
        let (dev, application) = UnixStream::pair().unwrap();
        let number = application.as_raw_fd();
        assert!(!is_closed(number));
        drop(dev);
        assert!(is_closed(number));
        drop(application);
    }

    #[test]
    fn patches_arrive_until_the_other_end_closes() {
        let (mut dev, application) = UnixStream::pair().unwrap();
        let table = r#"{"lib":"/app/patch.dylib","map":{"4294971392":8192},
            "aslr_reference":4294967296,"new_base_address":0,"ifunc_count":0}"#;
        writeln!(dev, "{}", table.replace('\n', " ")).unwrap();
        dev.shutdown(std::net::Shutdown::Write).unwrap();
        let changes = RefCell::new(Vec::new());
        receive(application, |change| {
            changes.borrow_mut().push(match change {
                Change::Patch(table, _) => table.map.get(&4294971392).copied(),
                Change::Exit => None,
            });
            true
        });
        assert_eq!(changes.into_inner(), [Some(8192), None]);
        let mut first = String::new();
        BufReader::new(dev).read_line(&mut first).unwrap();
        assert_eq!(first.trim().parse(), Ok(subsecond::aslr_reference()));
    }
}
