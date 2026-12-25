//! Pictures from another thread. A small hook until the core has an element for video.
use super::now;
use crate::scene::{Nv12, VideoId};
use std::{
    cell::{Cell, RefCell},
    fmt,
    sync::{Arc, Mutex},
};

/// Brightness and color planes of one picture, as in [`Nv12`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    /// Width and height in pixels, both even.
    pub size: [u32; 2],
    /// `width * height` bytes.
    pub luma: Vec<u8>,
    /// `width * height / 2` bytes, blue and red difference in turn.
    pub chroma: Vec<u8>,
}
impl Picture {
    /// The planes for a backend.
    pub fn planes(&self) -> Nv12<'_> {
        Nv12 {
            size: self.size,
            luma: &self.luma,
            chroma: &self.chroma,
        }
    }
}

/// When a picture arrived that a frame shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Arrival {
    /// The time of [`VideoWriter::send`], on the clock of [`now`].
    pub time: f64,
    /// Pictures since the last one that no frame took, because a newer one replaced them.
    pub skipped: u32,
}

#[derive(Default)]
struct Queue {
    newest: Option<(Picture, Arrival)>,
    /// An old picture, whose memory the writer can use again.
    spare: Option<Picture>,
}
struct Shared {
    queue: Mutex<Queue>,
    wake: Box<dyn Fn() + Send + Sync>,
}

/// Gives pictures to a [`VideoStream`] from any thread. Only the newest one counts.
#[derive(Clone)]
pub struct VideoWriter(Arc<Shared>);
impl fmt::Debug for VideoWriter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VideoWriter")
    }
}
impl VideoWriter {
    /// Replaces the picture. Returns an old one, so that the caller can use its memory again.
    pub fn send(&self, picture: Picture) -> Option<Picture> {
        let mut queue = self.0.queue.lock().expect("lock poisoned");
        let old = queue.newest.take();
        let is_first = old.is_none();
        let arrival = Arrival {
            time: now(),
            skipped: old.as_ref().map_or(0, |(_, old)| old.skipped + 1),
        };
        queue.newest = Some((picture, arrival));
        let old = old.map(|(old, _)| old).or_else(|| queue.spare.take());
        drop(queue);
        // The UI thread already knows about a picture that it has not taken.
        if is_first {
            (self.0.wake)();
        }
        old
    }
}

/// The end of a video on the UI thread. Several windows can show it.
pub struct VideoStream {
    id: VideoId,
    shared: Arc<Shared>,
    /// Kept for a new backend.
    current: RefCell<Option<Picture>>,
    arrival: Cell<Arrival>,
    version: Cell<u64>,
}
impl fmt::Debug for VideoStream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VideoStream").field(&self.id).finish()
    }
}
impl VideoStream {
    /// Makes a stream. `wake` runs on the thread of the writer when a picture waits.
    pub fn new(id: VideoId, wake: impl Fn() + Send + Sync + 'static) -> (Self, VideoWriter) {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            wake: Box::new(wake),
        });
        let stream = Self {
            id,
            shared: shared.clone(),
            current: RefCell::new(None),
            arrival: Cell::default(),
            version: Cell::new(0),
        };
        (stream, VideoWriter(shared))
    }
    /// The number of the stream in the backend.
    pub fn id(&self) -> VideoId {
        self.id
    }
    /// Increases with each picture that was taken.
    pub(super) fn version(&self) -> u64 {
        self.version.get()
    }
    /// About the last picture that was taken.
    pub(super) fn arrival(&self) -> Arrival {
        self.arrival.get()
    }
    pub(super) fn is_waiting(&self) -> bool {
        let queue = self.shared.queue.lock().expect("lock poisoned");
        queue.newest.is_some()
    }
    /// Takes the newest picture, if there is one, and gives it to `f`.
    pub(super) fn take<E>(&self, f: impl FnOnce(&Nv12<'_>) -> Result<(), E>) -> Result<(), E> {
        let mut queue = self.shared.queue.lock().expect("lock poisoned");
        let Some((new, arrival)) = queue.newest.take() else {
            return Ok(());
        };
        let mut current = self.current.borrow_mut();
        queue.spare = current.replace(new);
        // The writer does not wait while the backend copies.
        drop(queue);
        self.arrival.set(arrival);
        self.version.set(self.version.get() + 1);
        current.as_ref().map_or(Ok(()), |p| f(&p.planes()))
    }
    /// Gives the last picture to `f` again.
    pub(super) fn again<E>(&self, f: impl FnOnce(&Nv12<'_>) -> Result<(), E>) -> Result<(), E> {
        let current = self.current.borrow();
        current.as_ref().map_or(Ok(()), |p| f(&p.planes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn picture(luma: u8) -> Picture {
        Picture {
            size: [2, 2],
            luma: vec![luma; 4],
            chroma: vec![128; 2],
        }
    }
    #[test]
    fn only_the_newest_picture_counts_and_memory_returns() {
        let wakes = Arc::new(AtomicU32::new(0));
        let (stream, writer) = VideoStream::new(VideoId(1), {
            let wakes = wakes.clone();
            move || {
                wakes.fetch_add(1, Ordering::Relaxed);
            }
        });
        let take = || {
            let mut luma = None;
            stream
                .take(|p| {
                    luma = Some(p.luma[0]);
                    Ok::<_, ()>(())
                })
                .unwrap();
            luma
        };
        assert_eq!(take(), None);
        assert_eq!(writer.send(picture(1)), None);
        assert_eq!(writer.send(picture(2)), Some(picture(1)));
        assert_eq!(wakes.load(Ordering::Relaxed), 1);
        assert_eq!((take(), take(), stream.version()), (Some(2), None, 1));
        assert_eq!(stream.arrival().skipped, 1);
        assert_eq!(writer.send(picture(3)), None);
        assert_eq!(wakes.load(Ordering::Relaxed), 2);
        assert_eq!(take(), Some(3));
        assert_eq!(stream.arrival().skipped, 0);
        // The picture before the current one is free.
        assert_eq!(writer.send(picture(4)), Some(picture(2)));
    }
}
