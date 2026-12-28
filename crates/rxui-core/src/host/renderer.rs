//! What all windows share: fonts, glyph textures, videos and the backend. No window system is
//! here, so tests can draw the same frames to a texture or to memory.
#[cfg(all(
    any(target_os = "linux", windows, target_arch = "wasm32"),
    feature = "wgpu"
))]
use super::system::gpu::Gpu;
use super::{
    graphics::{AnyBackend, AnyScene, GraphicsError, Target},
    video::{Arrival, Follower, VideoStream},
};
#[cfg(target_os = "macos")]
use crate::metal::Metal;
use crate::{
    FrameCounts, Window,
    app::Rendering,
    cpu::Area,
    engine::Engine,
    scene::{Backend, Draw, Frame, VideoId},
    text::TextEngine,
};
use std::rc::{Rc, Weak};

/// Good frames after which earlier errors no longer count.
const GOOD_FRAMES: u32 = 60;
/// Errors in a row that a new backend did not end.
const MOST_ERRORS: u32 = 5;

/// What the backend and the host keep of the frames of one window.
#[derive(Debug, Default)]
pub struct WindowCanvas {
    scene: AnyScene,
    /// Something shows through where no element is.
    is_above: bool,
    /// Fills the window, below the elements.
    video: Option<Rc<VideoStream>>,
    /// The streams that the backend drew in the last frame, with their pictures.
    drawn: Vec<(Rc<VideoStream>, u64)>,
    /// The stream that a layer below the content shows.
    pub(super) follower: Option<Follower>,
    /// The second video for the layer was reported.
    has_complained: bool,
    /// About the picture that was new in the last frame.
    arrival: Option<Arrival>,
    /// The last frame, to notice one that would be the same.
    draws: Vec<Draw>,
    new_draws: Vec<Draw>,
    /// The version of the round clips there, or 0.
    rounds: u64,
    size: [u32; 2],
    background: [f32; 4],
    /// The window had a frame that was not drawn, so its scene lacks changes.
    is_ahead: bool,
}
impl WindowCanvas {
    /// For a window above a video that fills it, if there is one.
    pub fn new(video: Option<Rc<VideoStream>>) -> Self {
        Self {
            video,
            ..Self::default()
        }
    }
    /// For a window without a background, in a layer above something else. Only
    /// [`Rendering::Cpu`] draws this so that the system can mix it with what is below.
    pub fn above() -> Self {
        Self {
            is_above: true,
            ..Self::default()
        }
    }
    /// For a window with a video that fills it, in a layer of its own if the stream needs that.
    pub(super) fn with_video(video: Option<Rc<VideoStream>>) -> Self {
        match video {
            Some(video) if video.is_for_layers() => Self {
                follower: Some(Follower::new(video)),
                ..Self::above()
            },
            video => Self::new(video),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn has_rounds(&self) -> bool {
        self.rounds != 0
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn has_video(&self) -> bool {
        self.video.is_some() || self.follower.is_some() || !self.drawn.is_empty()
    }
    /// Where the last frame changed pixels. Only the CPU backend knows it.
    pub(super) fn damage(&self) -> &[Area] {
        self.scene.damage()
    }
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn scene_area(&self, video: VideoId) -> Option<Area> {
        self.scene.video_area(video)
    }
    /// Whether the next frame can differ from the last one.
    pub fn needs_frame(&self, window: &Window) -> bool {
        self.needs_content(window) || self.follower.as_ref().is_some_and(Follower::is_behind)
    }
    /// Whether more than the picture in a layer can differ.
    pub(super) fn needs_content(&self, window: &Window) -> bool {
        self.size == [0; 2]
            || self.is_ahead
            || window.needs_frame()
            || (self.drawn.iter()).any(|(v, version)| v.version() != *version || v.is_waiting())
            || self.follower.as_ref().is_some_and(Follower::needs_hole)
    }
    /// When the picture arrived, if the last frame had a new one.
    pub fn arrival(&self) -> Option<Arrival> {
        self.arrival
    }
    /// The next frame contains everything.
    pub(super) fn start_again(&mut self) {
        self.scene = AnyScene::default();
        self.is_ahead = true;
        self.size = [0; 2];
    }
    /// The size of the last frame in pixels, or zeros before the first one.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    /// The color behind everything in the last frame.
    pub fn background(&self) -> [f32; 4] {
        self.background
    }
}

/// Fonts and backend for all windows of the thread.
#[derive(Debug)]
pub struct Renderer {
    pub(super) backend: AnyBackend,
    engine: Engine,
    /// The streams that [`Ui::video`](crate::Ui::video) can show.
    videos: Vec<Weak<VideoStream>>,
    /// The streams whose pictures the backend has.
    given: Vec<(VideoId, Weak<VideoStream>)>,
    /// Streams that an element showed, but that are not here. Each is reported once.
    unknown: Vec<VideoId>,
    errors: u32,
    good: u32,
}
impl Renderer {
    /// Creates the backend. A GPU backend uses the default device.
    ///
    /// # Errors
    ///
    /// Fails if there is no GPU for [`Rendering::Gpu`] or if it cannot run the shaders.
    pub fn new(engine: Engine, rendering: Rendering) -> Result<Self, GraphicsError> {
        Ok(Self {
            backend: AnyBackend::new(rendering)?,
            engine,
            videos: Vec::new(),
            given: Vec::new(),
            unknown: Vec::new(),
            errors: 0,
            good: 0,
        })
    }
    /// Draws with the GPU, or with the CPU if there is none that helps.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn with_gpu_or_cpu(engine: Engine) -> Self {
        Self {
            backend: AnyBackend::gpu_or_cpu(),
            engine,
            videos: Vec::new(),
            given: Vec::new(),
            unknown: Vec::new(),
            errors: 0,
            good: 0,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn has_videos(&mut self) -> bool {
        super::video::take_new(&mut self.videos);
        self.videos.iter().any(|stream| stream.strong_count() > 0)
    }
    /// All outputs have been prepared. Keep text, images and views, but upload the atlas to
    /// the new device. Each output starts with an empty scene.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn replace(&mut self, backend: AnyBackend) {
        let previous = std::mem::replace(&mut self.backend, backend);
        #[cfg(all(any(target_os = "linux", windows), feature = "wgpu"))]
        if let AnyBackend::Wgpu(gpu) = previous {
            gpu.retire();
        }
        #[cfg(not(all(any(target_os = "linux", windows), feature = "wgpu")))]
        drop(previous);
        self.engine.upload_again();
        self.given.clear();
        self.good = 0;
        self.errors = 0;
    }
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    pub(super) fn publish(&self) {
        #[cfg(all(feature = "wgpu", any(target_os = "linux", windows)))]
        if let AnyBackend::Wgpu(gpu) = &self.backend {
            gpu.publish();
        }
        crate::app::set_rendering(self.rendering());
    }
    /// What draws.
    pub fn rendering(&self) -> Rendering {
        self.backend.rendering()
    }
    /// Lets elements show a stream, see [`Ui::video`](crate::Ui::video). This does not keep the
    /// stream.
    pub fn add_video(&mut self, video: &Rc<VideoStream>) {
        self.videos.retain(|v| v.strong_count() > 0);
        self.videos.push(Rc::downgrade(video));
    }
    /// Notes that the backend has pictures of a stream.
    fn note_given(&mut self, video: &Rc<VideoStream>) {
        let id = video.id();
        match self.given.iter_mut().find(|(v, _)| *v == id) {
            Some((_, stream)) if stream.as_ptr() == Rc::as_ptr(video) => {}
            // A new stream has the name of an old one.
            Some((_, stream)) => *stream = Rc::downgrade(video),
            None => self.given.push((id, Rc::downgrade(video))),
        }
    }
    /// Frees the pictures of streams that nobody has any more. A window that shows one has it.
    fn forget_ended(&mut self) {
        let backend = &mut self.backend;
        self.given.retain(|(id, video)| {
            let lives = video.strong_count() > 0;
            if !lives {
                backend.remove_video(*id);
            }
            lives
        });
    }
    /// The backend, if it is Metal.
    #[cfg(target_os = "macos")]
    pub fn metal(&mut self) -> Option<&mut Metal> {
        match &mut self.backend {
            AnyBackend::Metal(metal) => Some(metal),
            AnyBackend::Cpu(_) => None,
        }
    }
    /// The device of wgpu, if that is the backend.
    #[cfg(all(
        any(target_os = "linux", windows, target_arch = "wasm32"),
        feature = "wgpu"
    ))]
    pub(super) fn gpu(&mut self) -> Option<&mut Gpu> {
        match &mut self.backend {
            AnyBackend::Wgpu(gpu) => Some(gpu),
            AnyBackend::Cpu(_) => None,
        }
    }
    /// Uses a device that is ready. A browser gives one only later, so [`Self::new`] cannot.
    #[cfg(all(target_arch = "wasm32", feature = "wgpu"))]
    pub(super) fn with_gpu(engine: Engine, gpu: Gpu) -> Self {
        Self {
            backend: AnyBackend::Wgpu(Box::new(gpu)),
            engine,
            videos: Vec::new(),
            given: Vec::new(),
            unknown: Vec::new(),
            errors: 0,
            good: 0,
        }
    }
    /// Goes on with a new device after the last one was lost.
    #[cfg(all(target_arch = "wasm32", feature = "wgpu"))]
    pub(super) fn set_gpu(&mut self, gpu: Gpu, canvas: &mut WindowCanvas) {
        self.backend = AnyBackend::Wgpu(Box::new(gpu));
        self.engine.upload_again();
        canvas.start_again();
    }
    /// Whether [`Self::draw`] can start now without waiting for the GPU.
    pub fn ready(&mut self, canvas: &mut WindowCanvas) -> bool {
        self.backend.ready(&mut canvas.scene)
    }
    /// Draws all changes of a window into a target of a size in pixels. Returns `None` if the
    /// last frame already shows everything; nothing is drawn then.
    ///
    /// # Errors
    ///
    /// Fails if this frame or an earlier one failed. Call [`Self::recover`] then.
    pub fn draw<'a>(
        &mut self,
        canvas: &mut WindowCanvas,
        window: &mut Window,
        size: [u32; 2],
        scale: f32,
        target: impl Into<Target<'a>>,
    ) -> Result<Option<FrameCounts>, GraphicsError> {
        self.draw_into(canvas, window, size, scale, |_| Ok(target.into()))
    }
    /// Like [`Self::draw`], with a target that is made only for a frame with something new. A
    /// canvas of a page shows the image that it gave last, also if nothing was drawn to it.
    pub(super) fn draw_into<'a>(
        &mut self,
        canvas: &mut WindowCanvas,
        window: &mut Window,
        size: [u32; 2],
        scale: f32,
        target: impl FnOnce(&mut Self) -> Result<Target<'a>, GraphicsError>,
    ) -> Result<Option<FrameCounts>, GraphicsError> {
        // A layer gives the size of an image, which can be older than the size of the window.
        let logical = size.map(|v| v as f32 / scale);
        window.resize(logical, scale);
        if std::mem::take(&mut canvas.is_ahead) {
            window.invalidate_scene();
        }
        let counts = window.frame(&mut self.engine);
        // Before the next window, which can empty the textures.
        let glyphs = self.engine.take_uploads();
        self.backend
            .set_glyphs(self.engine.texture_size(), &glyphs)
            .inspect_err(|_| self.engine.upload_again())?;
        let frame = window.scene();
        let has_picture = self.take_videos(canvas, frame.draws, logical)?;
        self.forget_ended();
        let rounds = frame.rounds.map_or(0, |r| r.version());
        let is_same = !has_picture
            && frame.writes.is_empty()
            && frame.changed_spaces.is_empty()
            && frame.colors.is_none()
            && frame.background == canvas.background
            && size == canvas.size
            && rounds == canvas.rounds
            && canvas.new_draws == canvas.draws;
        if is_same {
            return Ok(None);
        }
        let mut target = target(self)?;
        (canvas.size, canvas.background, canvas.rounds) = (size, frame.background, rounds);
        std::mem::swap(&mut canvas.draws, &mut canvas.new_draws);
        let frame = Frame {
            draws: &canvas.draws,
            background: match canvas.is_above {
                true => [0.; 4],
                false => frame.background,
            },
            ..frame
        };
        #[allow(
            irrefutable_let_patterns,
            reason = "some builds have only the CPU backend"
        )]
        if let Target::Cpu(target) = &mut target {
            target.is_layer = canvas.is_above || canvas.follower.is_some();
        }
        self.backend.draw(&mut canvas.scene, &frame, target)?;
        if let Some(follower) = &mut canvas.follower {
            follower.place_at(canvas.scene.video_area(follower.id()));
        }
        self.good += 1;
        if self.good >= GOOD_FRAMES {
            self.errors = 0;
        }
        Ok(Some(counts))
    }
    /// Gives the newest pictures of a frame to the backend, and collects what it draws. Returns
    /// whether one is new for this window.
    fn take_videos(
        &mut self,
        canvas: &mut WindowCanvas,
        draws: &[Draw],
        [width, height]: [f32; 2],
    ) -> Result<bool, GraphicsError> {
        canvas.arrival = None;
        canvas.new_draws.clear();
        let mut has_picture = false;
        let before = std::mem::take(&mut canvas.drawn);
        // One that fills the window is not in the draw list, and stays.
        let mut layer = canvas.follower.take_if(|f| !f.fills());
        let below = canvas.video.clone().map(|video| Draw::Video {
            video: video.id(),
            rect: [0., 0., width, height],
            space: 0,
        });
        for draw in below.iter().chain(draws) {
            let &Draw::Video { video: id, .. } = draw else {
                canvas.new_draws.push(draw.clone());
                continue;
            };
            let own = canvas.video.iter().find(|v| v.id() == id).cloned();
            let Some(video) = own.or_else(|| self.video(id)) else {
                continue;
            };
            if video.is_for_layers() {
                if canvas.follower.is_some() {
                    if !std::mem::replace(&mut canvas.has_complained, true) {
                        log::error!(
                            "a window shows one video with this backend, so {id:?} is left out"
                        );
                    }
                    continue;
                }
                self.note_given(&video);
                let old = layer.take().filter(|f| f.shows(&video));
                let follower =
                    (canvas.follower).insert(old.unwrap_or_else(|| Follower::inside(video)));
                let (size, is_new) = follower.make_hole();
                has_picture |= is_new;
                if let Some(size) = size {
                    self.backend.set_video_below(id, size);
                    canvas.new_draws.push(draw.clone());
                }
                continue;
            }
            self.note_given(&video);
            video.take(|picture| self.backend.show(id, picture))?;
            canvas.new_draws.push(draw.clone());
            if canvas.drawn.iter().any(|(v, _)| v.id() == id) {
                continue;
            }
            let version = video.version();
            let last = before.iter().find(|(v, _)| Rc::ptr_eq(v, &video));
            if version != last.map_or(0, |(_, version)| *version) {
                has_picture = true;
                canvas.arrival = Some(video.arrival());
            }
            canvas.drawn.push((video, version));
        }
        Ok(has_picture)
    }
    fn video(&mut self, id: VideoId) -> Option<Rc<VideoStream>> {
        let known = |videos: &[Weak<VideoStream>]| {
            (videos.iter().filter_map(Weak::upgrade)).find(|v| v.id() == id)
        };
        let mut video = known(&self.videos);
        if video.is_none() {
            // The application can make one at any time.
            super::video::take_new(&mut self.videos);
            video = known(&self.videos);
        }
        if video.is_none() && !self.unknown.contains(&id) {
            self.unknown.push(id);
            log::error!(
                "an element shows {id:?}, but that stream was dropped or is not from this host"
            );
        }
        video
    }
    /// Brings the elements of a window up to date without drawing them.
    pub(super) fn frame_without_drawing(&mut self, canvas: &mut WindowCanvas, window: &mut Window) {
        window.frame(&mut self.engine);
        canvas.is_ahead = true;
    }
    /// All pixels of a window, for the tools.
    #[cfg(feature = "devtools")]
    pub(super) fn picture(&mut self, window: &mut Window) -> Vec<u8> {
        crate::devtools::picture(window, &mut self.engine)
    }
    /// Gives buffers of a decoder back that only ended frames read. The host calls this when its
    /// thread wakes, because the GPU does not say when it has finished.
    #[cfg(any(target_os = "macos", feature = "wgpu"))]
    pub(super) fn free_finished(&mut self) {
        self.forget_ended();
        self.backend.free_finished();
    }
    /// Prepares all windows for another try after an error. The first error only writes all
    /// scenes again. A further one soon after it also creates a new backend. Returns whether
    /// there is one, because layers then need its device.
    ///
    /// # Errors
    ///
    /// Gives the error back if errors go on, or fails if there is no new backend.
    pub fn recover<'a>(
        &mut self,
        error: GraphicsError,
        canvases: impl IntoIterator<Item = &'a mut WindowCanvas>,
    ) -> Result<bool, GraphicsError> {
        self.good = 0;
        self.errors += 1;
        if self.errors > MOST_ERRORS {
            return Err(error);
        }
        log::warn!("a frame failed and is drawn again: {error}");
        let is_new = self.errors > 1;
        if is_new {
            self.backend = self.backend.again()?;
            self.engine.upload_again();
        }
        if is_new {
            for video in self.videos.iter().filter_map(Weak::upgrade) {
                video.again(|picture| self.backend.show(video.id(), picture))?;
            }
        }
        for canvas in canvases {
            canvas.start_again();
            if let Some(video) = canvas.video.as_ref().filter(|_| is_new) {
                video.again(|picture| self.backend.show(video.id(), picture))?;
            }
        }
        Ok(is_new)
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux", windows)))]
#[path = "renderer_tests.rs"]
mod tests;
