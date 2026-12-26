//! Pictures from another thread.
//!
//! A picture goes into the content of a window, or into a layer of its own below the content. For
//! a layer, the thread of the writer copies it into a surface, and the UI thread only shows that. A
//! picture in the memory of a decoder needs no copy, see `hardware.rs`.
use super::{
    hardware::{Image, Lent, VideoBuffer, VideoError},
    now,
    system::{HardwarePicture, Importer, Surface},
};
use crate::{
    cpu::Area,
    scene::{Nv12, VideoId, VideoSource},
    valid::picture_is_valid,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::{Rc, Weak},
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
    Image(Image),
}
/// A picture for a backend.
pub(super) enum Shot<'a> {
    Planes(Nv12<'a>),
    Lent(&'a Arc<Lent>),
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
    importer: Option<Importer>,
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
                self.replace(Content::Image(Image::Copy(surface)), lost);
            }
            None => pool.lost += 1,
        }
        Some(picture)
    }
    /// Makes a buffer of a decoder known to the window system or the GPU, so that
    /// [`Self::show`] can show it without a copy. Do this once for each buffer.
    ///
    /// On Linux, the source is a `Dmabuf`. On macOS, it is a `CVPixelBuffer`. Windows has none yet, so
    /// there a stream only shows copies.
    /// Import that for each picture, because its pool gets it back only when nobody keeps it.
    ///
    /// This can wait for the window system for some milliseconds, so it belongs to the thread of
    /// the decoder.
    ///
    /// # Errors
    ///
    /// Fails if the picture cannot be shown as it is. The [`VideoError`] says why. It is the same
    /// for all buffers with the same description from the same decoder.
    pub fn import(&self, source: HardwarePicture<'_>) -> Result<VideoBuffer, VideoError> {
        let importer = self.0.importer.as_ref().ok_or(VideoError::NoPlace)?;
        let buffer = importer.import(source)?;
        Ok(VideoBuffer(Arc::new(buffer)))
    }
    /// The formats that [`Self::import`] takes. A decoder that can choose should write one of
    /// these. It is empty if there are none.
    #[cfg(target_os = "linux")]
    pub fn formats(&self) -> &[super::DmabufFormat] {
        self.0.importer.as_ref().map_or(&[], Importer::formats)
    }
    /// Replaces the picture by one in a buffer of a decoder, without a copy.
    ///
    /// `keep` is what stops the decoder from using the buffer again, such as its frame. It is
    /// dropped when nobody reads the buffer any more. This happens on the UI thread or on a
    /// thread that calls this function, so its `Drop` has to be short. Until then, nobody may
    /// write to the buffer, and it must not be shown again.
    ///
    /// Each window keeps up to three pictures: one that waits, one on the screen, and the one
    /// before it. A decoder needs so many buffers more than it uses itself. With fewer, it has to
    /// wait for the next `keep` to be dropped.
    ///
    /// # Errors
    ///
    /// If a decoder fence fails or times out, drops `keep` and leaves the previous picture queued.
    pub fn show(&self, buffer: &VideoBuffer, keep: impl Send + 'static) -> Result<(), VideoError> {
        #[cfg(target_os = "linux")]
        buffer.0.wait_until_written()?;
        let lent = Arc::new(Lent::new(buffer, keep));
        self.replace(Content::Image(Image::Lent(lent)), 0);
        Ok(())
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
    /// Makes a stream for a [`Renderer`](super::Renderer) of the application. `wake` runs on the
    /// thread of the writer when a picture waits.
    ///
    /// `id` is a number that no other stream has. Those from 2³¹ on belong to [`stream`].
    pub fn new(id: VideoId, wake: impl Fn() + Send + Sync + 'static) -> (Self, VideoWriter) {
        Self::with(id, None, None, Box::new(wake))
    }
    /// Makes a stream for the content, for a backend that takes buffers of a decoder.
    #[cfg(any(target_os = "macos", all(feature = "wgpu", not(windows))))]
    pub(super) fn for_content(
        id: VideoId,
        importer: Importer,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> (Self, VideoWriter) {
        Self::with(id, None, Some(importer), Box::new(wake))
    }
    /// Makes a stream for layers below the content.
    #[cfg_attr(windows, allow(dead_code, reason = "videos are in the content there"))]
    pub(super) fn for_layers(
        id: VideoId,
        create: Create,
        importer: Importer,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> (Self, VideoWriter) {
        let pool = Pool {
            create,
            surfaces: Vec::new(),
            lost: 0,
        };
        Self::with(id, Some(pool), Some(importer), Box::new(wake))
    }
    fn with(
        id: VideoId,
        pool: Option<Pool>,
        importer: Option<Importer>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> (Self, VideoWriter) {
        let shared = Arc::new(Shared {
            queue: Mutex::default(),
            pool: pool.map(Mutex::new),
            importer,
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
    /// The size of the picture that [`Self::take`] would give, or of the current one.
    fn newest_size(&self) -> Option<[u32; 2]> {
        let size = |content: &Content| match content {
            Content::Planes(picture) => picture.size,
            Content::Image(image) => image.size(),
        };
        let queue = self.shared.queue.lock().expect("lock poisoned");
        match &queue.newest {
            Some((content, _)) => Some(size(content)),
            None => self.current.borrow().as_ref().map(size),
        }
    }
    /// Makes the newest picture the current one. Returns whether there was one.
    fn advance(&self) -> bool {
        let mut queue = self.shared.queue.lock().expect("lock poisoned");
        let Some((new, arrival)) = queue.newest.take() else {
            return false;
        };
        let old = self.current.replace(Some(new));
        if let Some(Content::Planes(old)) = old {
            queue.spare = Some(old);
        } else {
            // A decoder that gets its buffer back can send the next picture at once.
            drop(queue);
            drop(old);
        }
        self.arrival.set(arrival);
        self.version.set(self.version.get() + 1);
        true
    }
    /// Takes the newest picture, if there is one, and gives it to `f`.
    pub(super) fn take<E>(&self, f: impl FnOnce(Shot<'_>) -> Result<(), E>) -> Result<(), E> {
        // The writer does not wait while the backend copies.
        if self.advance() {
            self.again(f)
        } else {
            Ok(())
        }
    }
    /// Gives the last picture to `f` again.
    pub(super) fn again<E>(&self, f: impl FnOnce(Shot<'_>) -> Result<(), E>) -> Result<(), E> {
        match &*self.current.borrow() {
            Some(Content::Planes(picture)) => f(Shot::Planes(picture.planes())),
            Some(Content::Image(Image::Lent(lent))) => f(Shot::Lent(lent)),
            _ => Ok(()),
        }
    }
}

impl VideoSource for VideoStream {
    fn video_id(&self) -> VideoId {
        self.id
    }
}

/// Where a layer with a video is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Spot {
    /// In the middle of the window, as large as its aspect permits.
    Fill,
    /// At these pixels of the window. A part of them can be outside.
    At(Area),
}
/// A window that shows a stream in a layer.
///
/// An element of the window can show the stream too. The content then has a hole at its place.
#[derive(Debug)]
pub(super) struct Follower {
    stream: Rc<VideoStream>,
    /// The picture that the layer has.
    version: u64,
    spot: Spot,
    /// The size of the picture that the hole in the content is for.
    hole: Option<[u32; 2]>,
}
impl Follower {
    /// For a stream that fills the window.
    pub fn new(stream: Rc<VideoStream>) -> Self {
        Self {
            stream,
            version: 0,
            spot: Spot::Fill,
            hole: None,
        }
    }
    /// For a stream that an element shows.
    pub fn inside(stream: Rc<VideoStream>) -> Self {
        Self {
            spot: Spot::At(Area::default()),
            ..Self::new(stream)
        }
    }
    pub fn id(&self) -> VideoId {
        self.stream.id()
    }
    pub fn shows(&self, stream: &Rc<VideoStream>) -> bool {
        Rc::ptr_eq(&self.stream, stream)
    }
    pub fn fills(&self) -> bool {
        self.spot == Spot::Fill
    }
    #[cfg_attr(windows, allow(dead_code, reason = "videos are in the content there"))]
    pub fn spot(&self) -> Spot {
        self.spot
    }
    /// Tells where the hole is after a frame.
    pub fn place_at(&mut self, area: Option<Area>) {
        if let Spot::At(at) = &mut self.spot {
            *at = area.unwrap_or_default();
        }
    }
    /// Whether the newest picture needs another hole.
    pub fn needs_hole(&self) -> bool {
        !self.fills() && self.stream.newest_size() != self.hole
    }
    /// Makes the next frame have a hole for the newest picture. Returns its size, and whether
    /// the hole is another one.
    pub fn make_hole(&mut self) -> (Option<[u32; 2]>, bool) {
        let size = self.stream.newest_size();
        (size, std::mem::replace(&mut self.hole, size) != size)
    }
    /// Whether [`Self::take`] has a picture.
    pub fn is_behind(&self) -> bool {
        self.version != self.stream.version() || self.stream.is_waiting()
    }
    /// The newest picture, if the layer does not have it.
    #[cfg_attr(windows, allow(dead_code, reason = "videos are in the content there"))]
    pub fn take(&mut self) -> Option<(Image, Arrival)> {
        // One that arrived after the frame can need another hole. It waits for the next frame.
        if !self.needs_hole() {
            self.stream.advance();
        }
        match &*self.stream.current.borrow() {
            Some(Content::Image(image)) if self.fills() || Some(image.size()) == self.hole => {
                let version = self.stream.version();
                let is_new = std::mem::replace(&mut self.version, version) != version;
                is_new.then(|| (image.clone(), self.stream.arrival()))
            }
            _ => None,
        }
    }
}

/// Runs when a picture waits.
pub(super) type Wake = Box<dyn Fn() + Send + Sync>;
/// Makes a stream that suits the backend of the host.
pub(super) type Maker = Box<dyn Fn(VideoId, Wake) -> (VideoStream, VideoWriter)>;

/// The streams of this thread.
struct Studio {
    /// From the host, with what makes a [`Wake`].
    maker: Option<(Maker, Box<dyn Fn() -> Wake>)>,
    count: u32,
    /// Streams that no [`Renderer`](super::Renderer) knows yet.
    new: Vec<Weak<VideoStream>>,
}
thread_local! {
    static STUDIO: RefCell<Studio> = const {
        RefCell::new(Studio { maker: None, count: 0, new: Vec::new() })
    };
}
/// Lets [`stream`] make streams for a host, until the next call.
pub(super) fn set_maker(maker: Maker, wake: impl Fn() -> Wake + 'static) {
    STUDIO.with_borrow_mut(|studio| studio.maker = Some((maker, Box::new(wake))));
}
pub(super) fn forget_maker() {
    let old = STUDIO.with_borrow_mut(|studio| studio.maker.take());
    drop(old);
}
/// Moves the streams that are new.
pub(super) fn take_new(all: &mut Vec<Weak<VideoStream>>) {
    all.retain(|video| video.strong_count() > 0);
    STUDIO.with_borrow_mut(|studio| all.append(&mut studio.new));
}
/// Makes a video for [`Ui::video`](crate::Ui::video), which shows it as an element, or for
/// [`WindowOptions::video`](crate::WindowOptions::video). It is gone when nobody keeps the stream.
///
/// This works at any time on the UI thread, once [`App::run`](super::App::run) or
/// [`App::host`](super::App::host) has started. In a test without a host, the stream shows nothing.
pub fn stream() -> (Rc<VideoStream>, VideoWriter) {
    STUDIO.with_borrow_mut(|studio| {
        studio.count += 1;
        // An application that names streams itself starts at a small number.
        let id = VideoId(1 << 31 | studio.count);
        let (stream, writer) = match &studio.maker {
            Some((maker, wake)) => maker(id, wake()),
            None => VideoStream::new(id, || ()),
        };
        let stream = Rc::new(stream);
        studio.new.retain(|video| video.strong_count() > 0);
        studio.new.push(Rc::downgrade(&stream));
        (stream, writer)
    })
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
                .take(|shot| {
                    luma = match shot {
                        Shot::Planes(planes) => Some(planes.luma[0]),
                        Shot::Lent(_) => None,
                    };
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
        let (stream, writer) = VideoStream::for_layers(VideoId(1), create, Importer::Layer, || ());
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
        let (Image::Copy(a), Image::Copy(b)) = (&first.0, &second.0) else {
            panic!("the writer copies");
        };
        assert!(Arc::ptr_eq(a, b));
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
