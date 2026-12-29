//! A file offer uses the same data device as an application drag. A second
//! device on the seat could negotiate a different action for the same offer.
use super::{Offer, WaylandAdapter, WindowId};
use rustix::event::{PollFd, PollFlags, poll};
use std::{
    ffi::OsString,
    io::{self, Read},
    os::{fd::AsFd, unix::ffi::OsStringExt},
    path::PathBuf,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use wayland_client::{
    Connection,
    protocol::{wl_data_device_manager::DndAction, wl_data_offer::WlDataOffer},
};

pub(super) const MIME: &str = "text/uri-list";
const MAX_BYTES: usize = 1024 * 1024;

/// A file drag from another application. Positions are surface-local logical units.
#[derive(Debug)]
pub enum FileEvent {
    /// The local paths are available at the latest pointer position.
    Entered {
        /// Registered destination.
        window: WindowId,
        /// Pointer in this window.
        position: [f64; 2],
        /// Absolute local paths in source order.
        paths: Vec<PathBuf>,
    },
    /// The pointer moved after entry.
    Moved(WindowId, [f64; 2]),
    /// The drag left or was cancelled.
    Left(WindowId),
    /// The user released the files at the last reported position.
    Dropped(WindowId),
}

impl WaylandAdapter {
    /// Receive local file offers. `wake` should wake the application event loop
    /// from another thread. Call [`Self::dispatch_files`] after each [`Self::pump`].
    pub fn enable_file_drops(&mut self, wake: impl Fn() + Send + 'static) -> io::Result<()> {
        self.watcher = Some(Watcher::new(self.connection.clone(), wake)?);
        self.state.files.enabled = true;
        Ok(())
    }

    /// Deliver file events. Return whether the target accepts the files on `Entered`
    /// and `Moved`, and whether it took them on `Dropped`. The result for `Left`
    /// is ignored. While this method returns true, the sender
    /// is still writing. Schedule another pump even if the pointer stays still.
    pub fn dispatch_files(&mut self, handle: impl FnMut(FileEvent) -> bool) -> bool {
        self.state.files.dispatch(handle)
    }
}

// The read end alone is nonblocking. File managers can write a list larger than
// a pipe buffer. Never wait for them on the event thread.
struct Transfer {
    reader: io::PipeReader,
    bytes: Vec<u8>,
    deadline: Instant,
}
impl Transfer {
    fn new() -> io::Result<(Self, io::PipeWriter)> {
        let (reader, writer) = io::pipe()?;
        rustix::io::ioctl_fionbio(&reader, true)?;
        Ok((
            Self {
                reader,
                bytes: Vec::new(),
                deadline: Instant::now() + Duration::from_secs(5),
            },
            writer,
        ))
    }
    fn read(&mut self) -> io::Result<Option<Vec<PathBuf>>> {
        if Instant::now() >= self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut block = [0; 8192];
        loop {
            match self.reader.read(&mut block) {
                Ok(0) => return Ok(Some(paths(&self.bytes))),
                Ok(n) if self.bytes.len() + n <= MAX_BYTES => {
                    self.bytes.extend_from_slice(&block[..n])
                }
                Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }
}

fn paths(bytes: &[u8]) -> Vec<PathBuf> {
    bytes
        .split(|&b| b == b'\n')
        .filter_map(|line| {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if !line.get(..5)?.eq_ignore_ascii_case(b"file:") {
                return None;
            }
            let path = &line[5..];
            let path = if let Some(rest) = path.strip_prefix(b"//") {
                let split = rest.iter().position(|&b| b == b'/')?;
                if split != 0 && !rest[..split].eq_ignore_ascii_case(b"localhost") {
                    return None;
                }
                &rest[split..]
            } else {
                path
            };
            if !path.starts_with(b"/")
                || path
                    .iter()
                    .any(|b| b.is_ascii_control() || matches!(b, b'#' | b'?'))
            {
                return None;
            }
            // A malformed escape must not silently name a different file.
            if path
                .split(|&b| b == b'%')
                .skip(1)
                .any(|s| s.len() < 2 || !s[..2].iter().all(u8::is_ascii_hexdigit))
            {
                return None;
            }
            let decoded: Vec<_> = percent_encoding::percent_decode(path).collect();
            (!decoded.contains(&0)).then(|| PathBuf::from(OsString::from_vec(decoded)))
        })
        .collect()
}

struct Incoming {
    seat: u32,
    window: WindowId,
    proxy: WlDataOffer,
    position: [f64; 2],
    moved: bool,
    serial: u32,
    accepted: bool,
    copy: bool,
    dropped: bool,
    // None once the application has received Entered.
    transfer: Option<Transfer>,
}
impl Drop for Incoming {
    fn drop(&mut self) {
        self.proxy.destroy();
    }
}

#[derive(Default)]
pub(super) struct Files {
    enabled: bool,
    incoming: Option<Incoming>,
    left: Option<WindowId>,
}
impl Files {
    pub(super) fn active(&self) -> bool {
        self.incoming.is_some()
    }
    pub(super) fn on_seat(&self, seat: u32) -> bool {
        self.incoming.as_ref().is_some_and(|f| f.seat == seat)
    }
    pub(super) fn unregister(&mut self, window: WindowId) {
        if self.incoming.as_ref().is_some_and(|f| f.window == window) {
            self.incoming = None;
        }
        if self.left == Some(window) {
            self.left = None;
        }
    }
    pub(super) fn cancel(&mut self) {
        if let Some(f) = self.incoming.take()
            && f.transfer.is_none()
        {
            self.left = Some(f.window);
        }
    }
    pub(super) fn enter(
        &mut self,
        seat: u32,
        window: WindowId,
        position: [f64; 2],
        serial: u32,
        offer: &Offer,
    ) -> bool {
        if !self.enabled || self.active() {
            return false;
        }
        let Ok((transfer, writer)) = Transfer::new() else {
            return false;
        };
        let proxy = &offer.proxy;
        proxy.accept(serial, Some(MIME.into()));
        proxy.set_actions(DndAction::Copy, DndAction::Copy);
        proxy.receive(MIME.into(), writer.as_fd());
        self.incoming = Some(Incoming {
            seat,
            window,
            proxy: proxy.clone(),
            position,
            moved: false,
            serial,
            accepted: true,
            // The compositor can announce the chosen action before Enter.
            copy: offer.action == Some(DndAction::Copy),
            dropped: false,
            transfer: Some(transfer),
        });
        true
    }
    pub(super) fn action(&mut self, proxy: &WlDataOffer, action: DndAction) {
        if let Some(f) = &mut self.incoming
            && &f.proxy == proxy
        {
            f.copy = action == DndAction::Copy;
        }
    }
    pub(super) fn motion(&mut self, seat: u32, position: [f64; 2]) {
        if let Some(f) = &mut self.incoming
            && f.seat == seat
            && !f.dropped
        {
            f.position = position;
            f.moved = true;
        }
    }
    pub(super) fn leave(&mut self, seat: u32) {
        // A leave can immediately follow a successful drop, before EOF.
        if self
            .incoming
            .as_ref()
            .is_some_and(|f| f.seat == seat && !f.dropped)
        {
            self.cancel();
        }
    }
    pub(super) fn drop_received(&mut self) {
        if let Some(f) = &mut self.incoming {
            if f.copy && f.accepted {
                f.dropped = true;
            } else {
                self.cancel();
            }
        }
    }
    fn dispatch(&mut self, mut handle: impl FnMut(FileEvent) -> bool) -> bool {
        if let Some(window) = self.left.take() {
            handle(FileEvent::Left(window));
        }
        let Some(f) = &mut self.incoming else {
            return false;
        };
        let window = f.window;
        let accepted = if let Some(transfer) = &mut f.transfer {
            let paths = match transfer.read() {
                Ok(None) => return true,
                Ok(Some(paths)) if !paths.is_empty() => paths,
                _ => {
                    if !f.dropped {
                        f.proxy.accept(f.serial, None);
                    }
                    self.cancel();
                    return false;
                }
            };
            f.transfer = None;
            handle(FileEvent::Entered {
                window,
                position: f.position,
                paths,
            })
        } else if f.moved {
            handle(FileEvent::Moved(window, f.position))
        } else {
            f.accepted
        };
        if !f.dropped && accepted != f.accepted {
            f.proxy.accept(f.serial, accepted.then(|| MIME.into()));
            f.accepted = accepted;
        }
        f.moved = false;
        if f.dropped {
            // Drop can arrive before EOF or in the same batch as the final motion.
            // The target has only just had a chance to refuse that position.
            if !accepted {
                handle(FileEvent::Left(window));
            } else if handle(FileEvent::Dropped(window)) {
                f.proxy.finish();
            }
            self.incoming = None;
        }
        false
    }
}

/// winit can go back to sleep after reading events for another libwayland queue.
/// Watch that queue without a timer. The adapter joins this thread before the
/// borrowed display can go away.
pub(super) struct Watcher {
    stop: Option<io::PipeWriter>,
    thread: Option<JoinHandle<()>>,
}
impl Watcher {
    fn new(connection: Connection, wake: impl Fn() + Send + 'static) -> io::Result<Self> {
        let (stopped, stop) = io::pipe()?;
        let thread = thread::Builder::new()
            .name("draglet Wayland".into())
            .spawn(move || {
                loop {
                    let result = if let Some(reading) = connection.prepare_read() {
                        let mut fds = [reading.connection_fd(), stopped.as_fd()]
                            .map(|fd| PollFd::from_borrowed_fd(fd, PollFlags::IN));
                        match poll(&mut fds, None) {
                            Err(rustix::io::Errno::INTR) => continue,
                            Err(_) => break,
                            Ok(_)
                                if !fds[1].revents().is_empty()
                                    || !fds[0].revents().contains(PollFlags::IN) =>
                            {
                                break;
                            }
                            Ok(_) => reading.read(),
                        }
                    } else {
                        connection.backend().dispatch_inner_queue()
                    };
                    match result {
                        Ok(0) => {}
                        Ok(_) => wake(),
                        Err(wayland_backend::client::WaylandError::Io(error))
                            if matches!(
                                error.kind(),
                                io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    }
                }
            })?;
        Ok(Self {
            stop: Some(stop),
            thread: Some(thread),
        })
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, os::unix::ffi::OsStrExt};

    fn file_offer(action: Option<DndAction>) -> (Files, io::PipeWriter) {
        use std::os::unix::net::UnixStream;
        use wayland_client::Proxy;
        // Use an inert proxy and supply the transfer pipe ourselves. No compositor is needed.
        let (socket, _peer) = UnixStream::pair().unwrap();
        let connection = Connection::from_socket(socket).unwrap();
        let offer = Offer {
            proxy: WlDataOffer::inert(connection.backend().downgrade()),
            has_files: true,
            accepted: false,
            action,
        };
        drop(connection);
        let mut files = Files {
            enabled: true,
            ..Files::default()
        };
        assert!(files.enter(1, WindowId::from(1_u64), [2., 3.], 4, &offer));
        let (transfer, mut writer) = Transfer::new().unwrap();
        files.incoming.as_mut().unwrap().transfer = Some(transfer);
        writer.write_all(b"file:///test.txt\n").unwrap();
        (files, writer)
    }

    #[test]
    fn a_copy_negotiated_before_enter_is_still_valid_at_drop() {
        let (mut files, writer) = file_offer(Some(DndAction::Copy));
        files.drop_received();
        drop(writer);
        let mut events = Vec::new();
        assert!(!files.dispatch(|event| {
            events.push(event);
            true
        }));
        assert!(matches!(
            events.as_slice(),
            [FileEvent::Entered { .. }, FileEvent::Dropped(_)]
        ));
        assert!(!files.active());
    }

    #[test]
    fn refusal_at_entry_or_on_the_last_motion_cancels_a_pending_drop() {
        for moved in [false, true] {
            let (mut files, writer) = file_offer(None);
            let proxy = files.incoming.as_ref().unwrap().proxy.clone();
            files.action(&proxy, DndAction::Copy);
            if moved {
                drop(writer);
                assert!(!files.dispatch(|event| matches!(event, FileEvent::Entered { .. })));
                files.motion(1, [4., 5.]);
                files.drop_received();
            } else {
                files.drop_received();
                assert!(files.dispatch(|_| panic!("still waiting for EOF")));
                drop(writer);
            }
            let mut events = Vec::new();
            assert!(!files.dispatch(|event| {
                events.push(event);
                false
            }));
            assert!(matches!(
                events.as_slice(),
                [
                    FileEvent::Entered { .. } | FileEvent::Moved(..),
                    FileEvent::Left(_)
                ]
            ));
            assert!(!files.active());
        }
    }

    #[test]
    fn uri_list_preserves_order_and_unix_bytes() {
        let found =
            paths(b"# comment\r\n\r\nfile:///a%20b%23c\nFILE://LOCALHOST/%E6%96%87+2\r\nfile:/%FF");
        assert_eq!(found[0], PathBuf::from("/a b#c"));
        assert_eq!(found[1], PathBuf::from("/文+2"));
        assert_eq!(found[2].as_os_str().as_bytes(), b"/\xff");
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn skips_foreign_and_malformed_entries_without_opening_paths() {
        assert_eq!(
            paths(b"file://server/share\nfile://localhost:80/path\nhttps://host/a\nfile:relative\nfile:///x?query\nfile:///x#part\nfile:///%00\nfile:///a\0b\nfile:///bad%0\nfile:///%xx\nfile:///ok\n"),
            [PathBuf::from("/ok")]
        );
    }

    #[test]
    fn reads_split_escapes_without_blocking_or_publishing_partial_paths() {
        let (mut transfer, mut writer) = Transfer::new().unwrap();
        assert_eq!(transfer.read().unwrap(), None);
        writer.write_all(b"file:///a%2").unwrap();
        assert_eq!(transfer.read().unwrap(), None);
        writer.write_all(b"0b\r\nfile:///c").unwrap();
        drop(writer);
        assert_eq!(
            transfer.read().unwrap().unwrap(),
            [PathBuf::from("/a b"), PathBuf::from("/c")]
        );
    }

    #[test]
    fn stalled_and_oversize_transfers_are_discarded() {
        let (mut transfer, mut writer) = Transfer::new().unwrap();
        transfer.bytes.resize(MAX_BYTES, b'x');
        writer.write_all(b"x").unwrap();
        assert_eq!(
            transfer.read().unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        transfer.deadline = Instant::now();
        assert_eq!(transfer.read().unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
