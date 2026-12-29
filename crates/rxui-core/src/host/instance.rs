//! One application per user and ID. The OS releases the lock even after a crash.
//! A local socket wakes a blocked listener without polling the UI thread.
use super::{App, AppError};
use crate::Cx;
#[cfg(unix)]
use std::os::unix::{
    ffi::{OsStrExt, OsStringExt},
    fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
#[cfg(windows)]
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
#[cfg(windows)]
use uds_windows::{UnixListener, UnixStream};

/// One invocation of an application using [`App::run_single`].
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Launch {
    /// True only for the process that owns the windows.
    pub first: bool,
    /// Working directory of the caller. Resolve relative file arguments here.
    pub directory: PathBuf,
    /// Original arguments, excluding the executable name.
    pub arguments: Vec<OsString>,
}

impl App {
    /// Run one process per application ID and user. Calls `launch` at startup and for
    /// each additional invocation, on the UI thread. Secondary processes return once
    /// the running application has queued their arguments.
    ///
    /// # Errors
    ///
    /// As [`Self::run`]. Also fails if the state directory or local socket is
    /// unavailable or a launch cannot be delivered.
    pub fn run_single(
        self,
        launch: impl Fn(Launch, &mut Cx<'_, ()>) + 'static,
    ) -> Result<(), AppError> {
        let dir = self.state_dir().ok_or_else(|| {
            AppError::Instance(io::Error::other(
                "invalid application ID or state directory",
            ))
        })?;
        let initial = Launch {
            first: true,
            directory: std::env::current_dir().map_err(AppError::Instance)?,
            arguments: std::env::args_os().skip(1).collect(),
        };
        let Some(primary) = Primary::claim(&dir, &initial).map_err(AppError::Instance)? else {
            return Ok(());
        };
        let host = self.host()?;
        let launch = Rc::new(launch);
        let later = launch.clone();
        let sender = host
            .state
            .shell
            .root
            .update(|_, cx| cx.sender_with_limit(64, move |_, event, cx| later(event, cx)));
        let _server = primary
            .listen(move |event| sender.send(event).is_ok())
            .map_err(AppError::Instance)?;
        host.run(move |cx| launch(initial, cx))
    }
}

const LIMIT: usize = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(5);

impl Launch {
    // Preserve non-UTF-8 Unix paths and unpaired Windows surrogates.
    fn write(&self, stream: &mut UnixStream) -> io::Result<()> {
        let mut packet = Vec::new();
        for arg in std::iter::once(self.directory.as_os_str())
            .chain(self.arguments.iter().map(OsString::as_os_str))
        {
            #[cfg(unix)]
            let bytes = arg.as_bytes();
            #[cfg(windows)]
            let bytes: &[u8] = &arg
                .encode_wide()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>();
            if packet.len() + 4 + bytes.len() > LIMIT {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            packet.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            packet.extend_from_slice(bytes);
        }
        stream.write_all(&(packet.len() as u32).to_le_bytes())?;
        stream.write_all(&packet)?;
        let mut ack = [0];
        stream.read_exact(&mut ack)?;
        if ack != [1] {
            return Err(io::Error::other("launch was refused"));
        }
        Ok(())
    }
    fn read(stream: &mut impl Read) -> io::Result<Self> {
        let mut len = [0; 4];
        stream.read_exact(&mut len)?;
        let size = u32::from_le_bytes(len) as usize;
        if size > LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut packet = vec![0; size];
        stream.read_exact(&mut packet)?;
        let mut rest = packet.as_slice();
        let mut fields = Vec::new();
        while !rest.is_empty() {
            rest.read_exact(&mut len)?;
            let (bytes, next) = rest
                .split_at_checked(u32::from_le_bytes(len) as usize)
                .ok_or(io::ErrorKind::InvalidData)?;
            #[cfg(unix)]
            let arg = OsString::from_vec(bytes.to_vec());
            #[cfg(windows)]
            let arg = {
                let (words, tail) = bytes.as_chunks::<2>();
                if !tail.is_empty() {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                OsString::from_wide(
                    &words
                        .iter()
                        .copied()
                        .map(u16::from_le_bytes)
                        .collect::<Vec<_>>(),
                )
            };
            fields.push(arg);
            rest = next;
        }
        let mut fields = fields.into_iter();
        let directory = PathBuf::from(fields.next().ok_or(io::ErrorKind::InvalidData)?);
        if !directory.is_absolute() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            first: false,
            directory,
            arguments: fields.collect(),
        })
    }
}

struct Primary {
    path: PathBuf,
    listener: UnixListener,
    _lock: File,
}
fn timeout(stream: &UnixStream) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))
}
impl Primary {
    fn claim(base: &Path, launch: &Launch) -> io::Result<Option<Self>> {
        let dir = base.join("instance");
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        builder.mode(0o700);
        builder.recursive(true).create(&dir)?;
        let info = fs::symlink_metadata(&dir)?;
        if !info.is_dir() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        #[cfg(unix)]
        if info.permissions().mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let path = dir.join("open");
        // Unix socket addresses have a short byte limit. Both processes can identify
        // the same state directory without fitting its full path in the address.
        #[cfg(unix)]
        let path = if std::os::unix::net::SocketAddr::from_pathname(&path).is_err() {
            crate::socket_dir::private_directory()?.join(format!(
                "open-{:x}-{:x}",
                info.dev(),
                info.ino()
            ))
        } else {
            path
        };
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("lock"))?;
        let start = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => {
                    if let Err(e) = fs::remove_file(&path)
                        && e.kind() != io::ErrorKind::NotFound
                    {
                        return Err(e);
                    }
                    let listener = UnixListener::bind(&path)?;
                    return Ok(Some(Self {
                        path,
                        listener,
                        _lock: lock,
                    }));
                }
                Err(fs::TryLockError::WouldBlock) => {}
                Err(fs::TryLockError::Error(e)) => return Err(e),
            }
            match UnixStream::connect(&path) {
                Ok(mut stream) => {
                    timeout(&stream)?;
                    launch.write(&mut stream)?;
                    return Ok(None);
                }
                // The winner may still be binding its socket.
                Err(_) if start.elapsed() < TIMEOUT => thread::sleep(Duration::from_millis(10)),
                Err(e) => return Err(e),
            }
        }
    }
    fn listen(self, send: impl Fn(Launch) -> bool + Send + 'static) -> io::Result<Server> {
        let path = self.path.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let thread = thread::Builder::new()
            .name("rxui-launch".into())
            .spawn(move || {
                while let Ok((mut stream, _)) = self.listener.accept() {
                    if done.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(event) = timeout(&stream).and_then(|()| Launch::read(&mut stream)) {
                        let _ = stream.write_all(&[u8::from(send(event))]);
                    }
                }
                drop(self);
            })?;
        Ok(Server {
            path,
            stop,
            thread: Some(thread),
        })
    }
}
impl Drop for Primary {
    fn drop(&mut self) {
        // Also clean up if creating the host or starting the listener thread failed.
        // The lock is still held until the fields are dropped.
        let _ = fs::remove_file(&self.path);
    }
}
struct Server {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if UnixStream::connect(&self.path).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

#[test]
fn single_instance_forwards_arguments_and_releases_the_lock() {
    let base = std::env::temp_dir().join(format!("rxui-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let event = Launch {
        first: false,
        directory: std::env::current_dir().unwrap(),
        arguments: vec!["".into(), "a b".into(), "文件".into()],
    };
    let first = Primary::claim(&base, &event).unwrap().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let server = first.listen(move |item| tx.send(item).is_ok()).unwrap();
    assert!(Primary::claim(&base, &event).unwrap().is_none());
    assert_eq!(rx.recv_timeout(TIMEOUT).unwrap(), event);
    drop(server);
    let restarted = Primary::claim(&base, &event).unwrap().unwrap();
    drop(restarted);
    fs::remove_dir_all(base).unwrap();
}

#[cfg(unix)]
#[test]
fn single_instance_forwards_from_long_paths_and_keeps_apps_separate() {
    let root = std::env::temp_dir().join(format!("rxui-long-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let base = root.join("界".repeat(40));
    let event = Launch {
        first: false,
        directory: base.clone(),
        arguments: vec!["notes.txt".into()],
    };
    let first = Primary::claim(&base, &event).unwrap().unwrap();
    let path = first.path.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let server = first.listen(move |item| tx.send(item).is_ok()).unwrap();
    let other = Primary::claim(&base.join("second"), &event)
        .unwrap()
        .unwrap();
    assert_ne!(path, other.path);
    assert!(Primary::claim(&base, &event).unwrap().is_none());
    assert_eq!(rx.recv_timeout(TIMEOUT).unwrap(), event);
    drop(server);
    assert!(!path.exists());
    let restarted = Primary::claim(&base, &event).unwrap().unwrap();
    drop(restarted);
    assert!(!path.exists());
    let other_path = other.path.clone();
    drop(other);
    assert!(!other_path.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn single_instance_rejects_truncated_or_oversized_packets() {
    for packet in [
        vec![0; 4],
        ((LIMIT + 1) as u32).to_le_bytes().to_vec(),
        vec![4, 0, 0, 0, 1, 0, 0, 0],
    ] {
        assert!(Launch::read(&mut packet.as_slice()).is_err());
    }
}
