//! Pictures from another thread. A small hook until the core has an element for video.
//!
//! A picture goes into the content of a window, or into a layer of its own below the content. For
//! a layer, the thread of the writer copies it into a surface, and the UI thread only shows that.
use super::{now, system::Surface};
use crate::{
    scene::{Nv12, VideoId},
    valid::picture_is_valid,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// The largest side of a picture for a layer.
const LIMIT: u32 = 16384;
/// The most surfaces for one stream. One is on the screen, one on its way there, one waits, and
/// the writer fills one. Each window that nobody can see can keep one more.
const MOST: usize = 8;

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

enum Content {
    Planes(Picture),
    Surface(Arc<Surface>),
}
#[derive(Default)]
struct Queue {
    newest: Option<(Content, Arrival)>,
    /// An old picture, whose memory the writer can use again.
    spare: Option<Picture>,
}
/// Creates a surface for pictures of a size.
pub(super) type Create = Box<dyn Fn([u32; 2]) -> Option<Surface> + Send>;
/// The surfaces of a stream for layers. Only writers use it.
struct Pool {
    create: Create,
    surfaces: Vec<Arc<Surface>>,
    /// Pictures in a row that found no surface.
    lost: u32,
}
impl Pool {
    /// Copies a picture into a surface that nobody uses.
    fn fill(&mut self, picture: &Nv12<'_>) -> Option<Arc<Surface>> {
        self.surfaces.retain(|s| s.size() == picture.size);
        let is_free = |s: &Arc<Surface>| Arc::strong_count(s) == 1 && !s.is_in_use();
        let at = match self.surfaces.iter().position(is_free) {
            Some(at) => at,
            None if self.surfaces.len() == MOST => return None,
            None => {
                self.surfaces.push(Arc::new((self.create)(picture.size)?));
                self.surfaces.len() - 1
            }
        };
        let surface = &mut self.surfaces[at];
        let is_filled = Arc::get_mut(surface)?.set_planes(picture);
        is_filled.then(|| surface.clone())
    }
}
struct Shared {
    queue: Mutex<Queue>,
    /// For a stream that layers show.
    pool: Option<Mutex<Pool>>,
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
        let Some(pool) = &self.0.pool else {
            let old = self.replace(Content::Planes(picture), 0);
            let spare = || self.0.queue.lock().expect("lock poisoned").spare.take();
            return old.or_else(spare);
        };
        let planes = picture.planes();
        if !picture_is_valid(&planes, LIMIT) {
            log::warn!("a video picture has an invalid size: {:?}", picture.size);
            return Some(picture);
        }
        let mut pool = pool.lock().expect("lock poisoned");
        match pool.fill(&planes) {
            Some(surface) => {
                let lost = std::mem::take(&mut pool.lost);
                self.replace(Content::Surface(surface), lost);
            }
            None => pool.lost += 1,
        }
        Some(picture)
    }
    /// Puts a picture into the queue, after some that were lost. Returns the one that it
    /// replaces.
    fn replace(&self, content: Content, lost: u32) -> Option<Picture> {
        let mut queue = self.0.queue.lock().expect("lock poisoned");
        let old = queue.newest.take();
        let is_first = old.is_none();
        let arrival = Arrival {
            time: now(),
            skipped: lost + old.as_ref().map_or(0, |(_, old)| old.skipped + 1),
        };
        queue.newest = Some((content, arrival));
        drop(queue);
        // The UI thread already knows about a picture that it has not taken.
        if is_first {
            (self.0.wake)();
        }
        match old {
            Some((Content::Planes(old), _)) => Some(old),
            _ => None,
        }
    }
}

/// The end of a video on the UI thread. Several windows can show it.
pub struct VideoStream {
    id: VideoId,
    shared: Arc<Shared>,
    /// Kept for a new backend, or for another window.
    current: RefCell<Option<Content>>,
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
        Self::with_pool(id, None, Box::new(wake))
    }
    /// Makes a stream for layers below the content.
    pub(super) fn for_layers(
        id: VideoId,
        create: Create,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> (Self, VideoWriter) {
        let pool = Pool {
            create,
            surfaces: Vec::new(),
            lost: 0,
        };
        Self::with_pool(id, Some(pool), Box::new(wake))
    }
    fn with_pool(
        id: VideoId,
        pool: Option<Pool>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> (Self, VideoWriter) {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            pool: pool.map(Mutex::new),
            wake,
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
    /// Whether layers show this stream. Otherwise it belongs into the content.
    pub(super) fn is_for_layers(&self) -> bool {
        self.shared.pool.is_some()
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
    /// Makes the newest picture the current one. Returns whether there was one.
    fn advance(&self) -> bool {
        let mut queue = self.shared.queue.lock().expect("lock poisoned");
        let Some((new, arrival)) = queue.newest.take() else {
            return false;
        };
        if let Some(Content::Planes(old)) = self.current.replace(Some(new)) {
            queue.spare = Some(old);
        }
        self.arrival.set(arrival);
        self.version.set(self.version.get() + 1);
        true
    }
    /// Takes the newest picture, if there is one, and gives it to `f`.
    pub(super) fn take<E>(&self, f: impl FnOnce(&Nv12<'_>) -> Result<(), E>) -> Result<(), E> {
        // The writer does not wait while the backend copies.
        if self.advance() {
            self.again(f)
        } else {
            Ok(())
        }
    }
    /// Gives the last picture to `f` again.
    pub(super) fn again<E>(&self, f: impl FnOnce(&Nv12<'_>) -> Result<(), E>) -> Result<(), E> {
        match &*self.current.borrow() {
            Some(Content::Planes(picture)) => f(&picture.planes()),
            _ => Ok(()),
        }
    }
}

/// A window that shows a stream in a layer.
#[derive(Debug)]
pub(super) struct Follower {
    stream: Rc<VideoStream>,
    /// The picture that the layer has.
    version: u64,
}
impl Follower {
    pub fn new(stream: Rc<VideoStream>) -> Self {
        Self { stream, version: 0 }
    }
    /// Whether [`Self::take`] has a picture.
    pub fn is_behind(&self) -> bool {
        self.version != self.stream.version() || self.stream.is_waiting()
    }
    /// The newest picture, if the layer does not have it.
    pub fn take(&mut self) -> Option<(Arc<Surface>, Arrival)> {
        self.stream.advance();
        if std::mem::replace(&mut self.version, self.stream.version()) == self.version {
            return None;
        }
        match &*self.stream.current.borrow() {
            Some(Content::Surface(surface)) => Some((surface.clone(), self.stream.arrival())),
            _ => None,
        }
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
    #[cfg(target_os = "macos")]
    #[test]
    fn a_surface_returns_when_no_window_shows_it() {
        let create = Box::new(Surface::nv12);
        let (stream, writer) = VideoStream::for_layers(VideoId(1), create, || ());
        let stream = Rc::new(stream);
        let mut windows = [(); 2].map(|()| Follower::new(stream.clone()));
        let count = || {
            let pool = writer.0.pool.as_ref().unwrap().lock().unwrap();
            (pool.surfaces.len(), pool.lost)
        };
        assert!(!windows[0].is_behind() && windows[0].take().is_none());
        // The writer gets its memory back at once.
        assert_eq!(writer.send(picture(1)), Some(picture(1)));
        for luma in 2..20 {
            writer.send(picture(luma));
        }
        // One waits, and one was replaced.
        assert_eq!(count(), (2, 0));
        let [first, second] = windows.each_mut().map(|w| {
            assert!(w.is_behind());
            w.take().unwrap()
        });
        assert!(Arc::ptr_eq(&first.0, &second.0));
        assert_eq!((first.1.skipped, second.1.skipped), (18, 18));
        assert!(!windows[0].is_behind() && windows[0].take().is_none());
        // Many windows that nobody can see keep old pictures.
        let mut kept = vec![first.0];
        for luma in 0..9 {
            writer.send(picture(luma));
            kept.extend(windows[0].take().map(|(surface, _)| surface));
        }
        assert_eq!((kept.len(), count()), (MOST, (MOST, 2)));
        kept.truncate(1);
        writer.send(picture(1));
        // The lost ones count with the next picture.
        assert_eq!(windows[0].take().unwrap().1.skipped, 2);
        // A picture that is not valid changes nothing.
        let mut bad = picture(1);
        bad.luma.pop();
        assert!(writer.send(bad).is_some() && !windows[0].is_behind());
    }
}
