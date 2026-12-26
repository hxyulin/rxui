//! Applies code changes that `rxui dev` sends to the running application. See
//! docs/hot-reload.md.
//!
//! Nothing here runs unless `rxui dev` started the process and passed on one end of a private
//! connection. A thread waits for patches. The UI thread applies them between events, when no view
//! is being built, and builds all views again.
use super::{Contents, Message};
use crate::{app, hot};
use std::{
    collections::{HashMap, HashSet},
    hash::BuildHasher,
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::{BorrowedFd, FromRawFd, OwnedFd, RawFd},
        unix::{net::UnixStream, process::parent_id},
    },
};
use subsecond::JumpTable;
use winit::event_loop::EventLoopProxy;

/// The number of the open connection, and the process that opened it: `<number>:<pid>`.
const VARIABLE: &str = "RXUI_DEV";

/// What `rxui dev` wants.
pub(super) enum Change {
    /// Loads changed code. The connection takes the answer.
    Patch(JumpTable, UnixStream),
    /// `rxui dev` ended, or starts the application again.
    Quit,
}

/// Remembers the functions of the earlier patches.
#[derive(Default)]
pub(super) struct Patches {
    /// Address of a function in the executable, and in a patch since, as loaded.
    earlier: Vec<(u64, u64)>,
}
impl Patches {
    /// Does what `rxui dev` wants.
    pub(super) fn apply(&mut self, change: Change, contents: &mut Contents) {
        let Change::Patch(table, mut answer) = change else {
            return app::request(app::Request::Quit);
        };
        let text = match self.load(table) {
            Ok(first) => format!("ok {first} {}", hot::reload(&mut contents.0)),
            Err(error) => error.replace('\n', " "),
        };
        // If nobody listens any more, the application is about to quit.
        let _ = writeln!(answer, "{text}");
    }
    /// Directs later calls to the changed code. Returns the address of the first new function, which
    /// tells `rxui dev` where the library is.
    fn load(&mut self, mut table: JumpTable) -> Result<u64, String> {
        let main = subsecond::aslr_reference() as u64;
        redirect(
            &mut table.map,
            &self.earlier,
            main.wrapping_sub(table.aslr_reference),
        );
        let (library, before) = (table.lib.clone(), current());
        replace(table)?;
        let mut functions = current();
        let known: HashSet<u64> = self.earlier.iter().map(|(_, patched)| *patched).collect();
        let new = functions.iter().map(|(from, to)| (*from, *to));
        self.earlier
            .extend(new.filter(|(from, _)| !known.contains(from)));
        let first = functions.values().min().copied();
        let (Some(first), Some(&patch)) = (first, functions.get(&main)) else {
            return Err("the patch does not say where its `main` is".into());
        };
        // Functions that this patch does not replace keep what they had, and not their first code.
        let count = functions.len();
        for (from, to) in before {
            functions.entry(from).or_insert(to);
        }
        if functions.len() > count {
            // Both `main`s are where they are in memory, so all addresses count from zero.
            replace(JumpTable {
                lib: library,
                map: functions.into_iter().collect(),
                aslr_reference: main,
                new_base_address: patch,
                ifunc_count: 0,
            })?;
        }
        Ok(first)
    }
}
/// Loads a library and makes this table the current one.
#[allow(unsafe_code)]
fn replace(table: JumpTable) -> Result<(), String> {
    // SAFETY: `rxui dev` built the library from the code of this process and for its addresses. It
    // compared the types that both know, and what each replaced function captured. The UI thread is
    // between events, so none of these functions is running.
    unsafe { subsecond::apply_patch(table) }.map_err(|error| error.to_string())
}
/// Addresses of old functions and of those that run instead.
#[allow(unsafe_code)]
fn current() -> HashMap<u64, u64> {
    // SAFETY: only this thread replaces the table, and the reference ends here.
    let table = unsafe { subsecond::get_jump_table() };
    let map = table.into_iter().flat_map(|table| &table.map);
    map.map(|(from, to)| (*from, *to)).collect()
}
/// The table of a patch has functions of the executable only. Code of an earlier patch asks for the
/// functions of that patch, so they lead to the new ones too. `slide` is the distance between
/// addresses in the executable's file and in memory.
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
pub(super) fn connect(proxy: EventLoopProxy<Message>) {
    let Ok(value) = std::env::var(VARIABLE) else {
        return;
    };
    let parent = parent_id();
    let Some(number) = connection(&value, parent) else {
        let own = pid(&value).and_then(|pid| connection(&value, pid));
        if parent == 1 && own.is_some_and(is_closed) {
            // `rxui dev` ended before this process could connect.
            let _ = proxy.send_event(Message::HotReload(Change::Quit));
        }
        return;
    };
    let result = open(number).and_then(|stream| {
        let deliver = move |change| proxy.send_event(Message::HotReload(change)).is_ok();
        let thread = std::thread::Builder::new().name("rxui-hot-reload".into());
        thread.spawn(move || receive(stream, deliver))
    });
    if let Err(error) = result {
        eprintln!("RXUI hot reload: {error}");
    }
}
/// The number of the connection. A process that the application starts inherits the variable, but
/// not the connection, and has another parent.
fn connection(value: &str, parent: u32) -> Option<RawFd> {
    let number = value.split_once(':')?.0;
    let number = number.parse().ok().filter(|number| *number > 2)?;
    (pid(value) == Some(parent)).then_some(number)
}
fn pid(value: &str) -> Option<u32> {
    value.split_once(':')?.1.parse().ok()
}
/// Another handle of a connection, which processes that the application starts do not get.
#[allow(unsafe_code)]
fn duplicate(number: RawFd) -> io::Result<UnixStream> {
    // SAFETY: the number is only borrowed for this call, which fails if it is not open.
    let borrowed = unsafe { BorrowedFd::borrow_raw(number) };
    Ok(borrowed.try_clone_to_owned()?.into())
}
/// Whether this is a connection whose other end has closed.
fn is_closed(number: RawFd) -> bool {
    duplicate(number).is_ok_and(|mut stream| {
        stream.set_nonblocking(true).is_ok() && matches!(stream.read(&mut [0]), Ok(0))
    })
}
#[allow(unsafe_code)]
fn open(number: RawFd) -> io::Result<UnixStream> {
    let stream = duplicate(number)?;
    // SAFETY: the parent process opened the connection for this one, and an application connects
    // once, so nothing else owns the number. `duplicate` has shown that it is open.
    drop(unsafe { OwnedFd::from_raw_fd(number) });
    Ok(stream)
}

/// Reads a line of `rxui dev`: the address of `main` in the executable and in the patch, the
/// functions as `old:new` with commas, and the path of the patch.
fn parse(line: &str) -> Option<JumpTable> {
    let mut parts = line.splitn(4, ' ');
    let mut number = || parts.next()?.parse().ok();
    let (aslr_reference, new_base_address) = (number()?, number()?);
    let pairs = parts.next()?.split(',').filter(|pair| !pair.is_empty());
    let map = pairs.map(|pair| {
        let (old, new) = pair.split_once(':')?;
        Some((old.parse().ok()?, new.parse().ok()?))
    });
    Some(JumpTable {
        map: map.collect::<Option<_>>()?,
        lib: parts.next()?.into(),
        aslr_reference,
        new_base_address,
        ifunc_count: 0,
    })
}
/// Says where the executable is, and passes changes on until the connection ends.
fn receive(mut stream: UnixStream, deliver: impl Fn(Change) -> bool) {
    let mut wait = || -> io::Result<()> {
        writeln!(stream, "{}", subsecond::aslr_reference())?;
        for line in BufReader::new(stream.try_clone()?).lines() {
            let table = parse(&line?).ok_or(io::ErrorKind::InvalidData)?;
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
    deliver(Change::Quit);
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
        assert_eq!(connection("5:70", 70), Some(5));
        for (value, parent) in [
            ("5:70", 71),
            ("5", 70),
            // Standard output is not a connection.
            ("1:70", 70),
            ("-1:70", 70),
            ("", 70),
        ] {
            assert_eq!(connection(value, parent), None, "{value} {parent}");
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
        writeln!(dev, "4294967296 0 4294971392:8192,5:6 /an app/patch.dylib").unwrap();
        dev.shutdown(std::net::Shutdown::Write).unwrap();
        let changes = RefCell::new(Vec::new());
        receive(application, |change| {
            changes.borrow_mut().push(match change {
                Change::Patch(table, _) => Some((table.map[&4294971392], table.lib)),
                Change::Quit => None,
            });
            true
        });
        let patch = (8192, "/an app/patch.dylib".into());
        assert_eq!(changes.into_inner(), [Some(patch), None]);
        assert!(parse("1 2 : /patch").is_none() && parse("1 2 3:4").is_none());
        assert!(parse("1 2  /patch").unwrap().map.is_empty());
        let mut first = String::new();
        BufReader::new(dev).read_line(&mut first).unwrap();
        assert_eq!(first.trim().parse(), Ok(subsecond::aslr_reference()));
    }
}
