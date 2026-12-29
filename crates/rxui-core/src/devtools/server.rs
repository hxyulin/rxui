//! The socket. Only the user who runs the application can reach it: it is in a directory
//! that nobody else can enter.
use super::protocol::{Failure, MAX_REQUEST, Reply};
pub(super) use crate::socket_dir::private_directory;
use serde_json::Value;
use std::{
    fs::{self, Permissions},
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Connections served at a time.
const CONNECTIONS: usize = 8;
/// A client that sends or takes nothing for this long is dropped.
const TIMEOUT: Duration = Duration::from_secs(30);

type Handler = dyn Fn(&[u8]) -> Result<(Value, Vec<u8>), Failure> + Send + Sync;

/// Accepts connections until it is dropped.
pub(super) struct Server {
    path: PathBuf,
    closed: Arc<AtomicBool>,
}
impl Server {
    /// Listens in `directory`, which must be private; see [`private_directory`].
    pub(super) fn start(directory: &Path, handler: Arc<Handler>) -> io::Result<Self> {
        // One that was just made may not listen yet.
        remove_dead(directory, Duration::from_secs(10));
        let path = directory.join(format!("{}.sock", std::process::id()));
        // Left by an earlier process with the same number.
        match fs::remove_file(&path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let listener = UnixListener::bind(&path)?;
        let closed = Arc::new(AtomicBool::new(false));
        let server = Self {
            path,
            closed: closed.clone(),
        };
        fs::set_permissions(&server.path, Permissions::from_mode(0o600))?;
        std::thread::Builder::new()
            .name("rxui-devtools".into())
            .spawn(move || accept(&listener, &closed, &handler))?;
        Ok(server)
    }
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Release);
        // Wakes the listener so that it sees the flag.
        drop(UnixStream::connect(&self.path));
        let _ = fs::remove_file(&self.path);
    }
}
/// Removes sockets of applications that crashed, once they are older than `age`.
fn remove_dead(directory: &Path, age: Duration) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let socket = path
            .extension()
            .is_some_and(|extension| extension == "sock");
        let made = fs::symlink_metadata(&path).and_then(|data| data.modified());
        let old = made.is_ok_and(|at| at.elapsed().is_ok_and(|since| since >= age));
        if socket
            && old
            && UnixStream::connect(&path)
                .is_err_and(|error| error.kind() == io::ErrorKind::ConnectionRefused)
        {
            let _ = fs::remove_file(&path);
        }
    }
}

fn accept(listener: &UnixListener, closed: &AtomicBool, handler: &Arc<Handler>) {
    let open = Arc::new(AtomicUsize::new(0));
    loop {
        let connection = listener.accept();
        if closed.load(Ordering::Acquire) {
            return;
        }
        let Ok((stream, _)) = connection else {
            // Such as too many open files, which may pass.
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let slot = Slot(open.clone());
        if open.fetch_add(1, Ordering::AcqRel) >= CONNECTIONS {
            let busy = Failure::new("busy", format!("{CONNECTIONS} clients are connected"));
            let _ = stream.set_write_timeout(Some(Duration::from_millis(100)));
            let _ = send(&stream, &Err(busy));
            continue;
        }
        let handler = handler.clone();
        let _ = std::thread::Builder::new()
            .name("rxui-devtools-client".into())
            .spawn(move || {
                let _slot = slot;
                // An error means that the client is gone or too slow.
                let _ = serve(&stream, &*handler, TIMEOUT);
            });
    }
}
/// Counts one connection.
struct Slot(Arc<AtomicUsize>);
impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}
fn serve(stream: &UnixStream, handler: &Handler, timeout: Duration) -> io::Result<()> {
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    loop {
        line.clear();
        let limit = MAX_REQUEST as u64 + 1;
        let read = reader.by_ref().take(limit).read_until(b'\n', &mut line)?;
        if read == 0 {
            return Ok(());
        }
        if line.last() != Some(&b'\n') {
            if line.len() > MAX_REQUEST {
                let message = format!("a request is at most {MAX_REQUEST} bytes");
                send(stream, &Err(Failure::invalid(message)))?;
            }
            return Ok(());
        }
        send(stream, &handler(&line))?;
    }
}
fn send(mut stream: &UnixStream, answer: &Result<(Value, Vec<u8>), Failure>) -> io::Result<()> {
    let (reply, bytes) = match answer {
        Ok((value, bytes)) => (Reply::Ok(value), bytes.as_slice()),
        Err(failure) => (Reply::Error(failure), [].as_slice()),
    };
    let mut line = serde_json::to_vec(&reply)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.write_all(bytes)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
