//! Windows on macOS and Linux, drawn with the GPU or the CPU, see [`Graphics`].
//!
//! All windows, events and frames belong to the main thread. It never waits for the GPU or the
//! screen: a frame starts when there is a free image and the backend has a free buffer. Otherwise
//! the changes wait for the next refresh. A window draws at most once per refresh.
//!
//! A window without changes draws nothing. Then the thread sleeps until an event, a
//! [`Writer`](crate::Writer), a [`Sender`](crate::Sender) or a [`VideoWriter`] wakes it. A window
//! that nobody can see draws nothing either. Messages and handlers of changes still run then.
//!
//! What all systems share is here: input, content, videos and reports. Each system has a module
//! with its `State`, which opens the windows and decides when a frame starts.
mod access;
mod capture;
mod drag;
mod graphics;
mod hardware;
mod input;
mod keyboard;
mod renderer;
mod surfaces;
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod system;
mod unseen;
mod video;

use crate::{
    Entity, FrameCounts, View, Window, WindowId as ContentId, Windows, scene::VideoId, set_waker,
};
use access::Accessibility;
pub use graphics::{Graphics, GraphicsError, Target};
pub use hardware::{Refusal, VideoBuffer};
use input::Input;
pub use input::TestInput;
pub use renderer::{Canvas, Renderer};
use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    rc::Rc,
    time::Duration,
};
use system::State;
#[cfg(target_os = "linux")]
pub use system::{Colors, Dmabuf, DmabufFormat, DmabufPlane, Matrix};
pub use system::{Source, now};
use unseen::Unseen;
pub use video::{Arrival, Picture, VideoStream, VideoWriter};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};

/// One call of the display, on the clock of [`now`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Refresh {
    /// When the UI thread got the call.
    pub call: f64,
    /// Until when the system wants the frame. On Linux, this is one refresh after the call.
    pub target: f64,
}

/// Why the host stopped.
#[derive(Debug)]
#[non_exhaustive]
pub enum HostError {
    /// The host needs macOS 14, or Linux with Wayland or X11. On macOS, it also needs the main
    /// thread.
    Unsupported,
    /// The event loop failed.
    EventLoop(winit::error::EventLoopError),
    /// The system could not create a window.
    Window(winit::error::OsError),
    /// Drawing failed, also with a new backend.
    Graphics(GraphicsError),
    /// The system has no memory for the content of a window.
    NoSurface,
}
impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("this system or thread cannot show windows"),
            Self::EventLoop(error) => write!(f, "the event loop failed: {error}"),
            Self::Window(error) => write!(f, "no window: {error}"),
            Self::Graphics(error) => write!(f, "drawing failed: {error}"),
            Self::NoSurface => f.write_str("no memory for the content of a window"),
        }
    }
}
impl std::error::Error for HostError {}
impl From<GraphicsError> for HostError {
    fn from(error: GraphicsError) -> Self {
        Self::Graphics(error)
    }
}

/// How a window looks.
#[derive(Clone, Debug)]
pub struct WindowOptions {
    /// The text in the title bar.
    pub title: String,
    /// The window covers the whole screen.
    pub is_fullscreen: bool,
    /// Width and height of the content in logical pixels.
    pub size: [f32; 2],
    /// Straight sRGB color behind everything. By default, it is that of the theme.
    pub background: Option<[f32; 4]>,
    /// Colors that replace the first ones of the theme, as straight sRGB.
    pub colors: Vec<[f32; 4]>,
    /// A video that fills the window below the elements.
    pub video: Option<Rc<VideoStream>>,
}
impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            is_fullscreen: false,
            size: [800., 600.],
            background: None,
            colors: Vec::new(),
            video: None,
        }
    }
}

/// What the host did, for measurements. All times are on the clock of [`now`].
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Report {
    /// The thread woke up.
    Wake,
    /// The thread is about to sleep.
    Sleep,
    /// A frame went to the GPU, or surfaces of the CPU went to the window server.
    Frame {
        /// Windows count from zero in the order in which they were opened.
        window: usize,
        /// Increases with each frame of the process. Some numbers are missing.
        frame: u64,
        /// Before the first work of the frame.
        start: f64,
        /// When the GPU or the window server got it.
        commit: f64,
        /// After the last work.
        end: f64,
        /// The last call of the display before the frame, if it was calling.
        refresh: Option<Refresh>,
        /// When the picture of the video arrived, if the frame has a new one.
        picture: Option<Arrival>,
        /// When the oldest input since the last frame of the window happened.
        input: Option<f64>,
        /// The work of the core.
        counts: FrameCounts,
    },
    /// The display had an image, but the GPU still used all buffers.
    Busy,
    /// A refresh got no frame although something changed, because all images were in use or
    /// frames waited behind each other.
    LeftOut,
    /// A frame was on the screen. This comes when the thread wakes for another reason. On
    /// macOS with [`Graphics::Cpu`] and on X11 it never comes, because the system does not tell
    /// the time.
    Presented {
        /// The number of the frame.
        frame: u64,
        /// When it appeared, or zero if the system did not show it.
        time: f64,
    },
    /// A frame failed and is drawn again.
    Failed,
}

type Reporter = Box<dyn FnMut(Report)>;
/// Opens the content of a window with a size and scale.
type Create = Box<dyn FnOnce(&mut Windows, [f32; 2], f32) -> ContentId>;

enum Message {
    Wake,
    Stop,
    /// For the window with a number, sent at a time.
    Input(usize, TestInput, f64),
    Accessibility(accesskit_winit::Event),
}
/// Ends the host from any thread.
#[derive(Clone, Debug)]
pub struct Stopper(EventLoopProxy<Message>);
impl Stopper {
    /// Closes all windows, and [`Host::run`] returns.
    pub fn stop(&self) {
        // Without an event loop, the host has ended already.
        self.0.send_event(Message::Stop).ok();
    }
}
/// Gives input to windows from any thread, for tests and measurements.
#[derive(Clone, Debug)]
pub struct Tester(EventLoopProxy<Message>);
impl Tester {
    /// Gives input to a window. Windows count from zero in the order in which they were opened.
    pub fn send(&self, window: usize, input: TestInput) {
        self.0.send_event(Message::Input(window, input, now())).ok();
    }
}

/// What the states of all systems have.
struct Shell {
    renderer: Renderer,
    /// The elements of all windows, so that a [`Movable`](crate::Movable) can go from one to
    /// another.
    contents: Contents,
    /// Windows to open when the host runs.
    waiting: Vec<(WindowOptions, Create)>,
    /// The number of the next window.
    opened: usize,
    /// The number of the last frame.
    frames: u64,
    unseen: Unseen,
    report: Option<Reporter>,
    failure: Option<HostError>,
    proxy: EventLoopProxy<Message>,
}
impl Shell {
    fn report(&mut self, report: Report) {
        if let Some(f) = &mut self.report {
            f(report);
        }
    }
    /// Ends the host after an error.
    fn check(&mut self, event_loop: &ActiveEventLoop, result: Result<(), HostError>) {
        if let Err(error) = result {
            self.failure = Some(error);
            event_loop.exit();
        }
    }
}
/// The content of each window of the system.
#[derive(Debug, Default)]
struct Contents(Windows);
impl Contents {
    /// The host closes the content together with the window that has its name.
    fn get(&mut self, id: ContentId) -> &mut Window {
        self.0.get(id).expect("the window is open")
    }
}
/// Wakes the UI thread from any thread.
fn waker(proxy: EventLoopProxy<Message>) -> impl Fn() + Send + Sync + 'static {
    move || {
        proxy.send_event(Message::Wake).ok();
    }
}

/// Shows windows.
pub struct Host {
    event_loop: EventLoop<Message>,
    state: State,
    videos: u32,
}
impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Host")
    }
}
impl Host {
    /// Creates a host on the main thread, which draws all its windows in one way.
    ///
    /// # Errors
    ///
    /// Fails if this is not the main thread, or if there is no window system or no GPU for
    /// `graphics`.
    pub fn new(engine: crate::engine::Engine, graphics: Graphics) -> Result<Self, HostError> {
        let event_loop = (EventLoop::with_user_event().build()).map_err(HostError::EventLoop)?;
        set_waker(waker(event_loop.create_proxy()));
        let shell = Shell {
            renderer: Renderer::new(engine, graphics)?,
            contents: Contents::default(),
            waiting: Vec::new(),
            opened: 0,
            frames: 0,
            unseen: Unseen::default(),
            report: None,
            failure: None,
            proxy: event_loop.create_proxy(),
        };
        Ok(Self {
            state: State::new(shell, &event_loop)?,
            event_loop,
            videos: 0,
        })
    }
    /// Shows a view in a window when the host runs. The host ends with its last window.
    ///
    /// A [`Movable`](crate::Movable) can go from any window to any other one.
    pub fn open<V: View>(&mut self, options: WindowOptions, view: &Entity<V>) {
        let view = view.clone();
        let create: Create = Box::new(move |all, size, scale| all.open(&view, size, scale));
        self.state.shell.waiting.push((options, create));
    }
    /// Makes a video for [`Ui::video`](crate::Ui::video), which shows it as an element, or for
    /// [`WindowOptions::video`]. It is gone when nobody keeps the stream.
    pub fn video(&mut self) -> (Rc<VideoStream>, VideoWriter) {
        self.videos += 1;
        let id = VideoId(self.videos);
        let wake = waker(self.event_loop.create_proxy());
        let (stream, writer) = self.state.video(id, wake);
        let stream = Rc::new(stream);
        self.state.shell.renderer.add_video(&stream);
        (stream, writer)
    }
    /// Sets what gets reports about each frame.
    pub fn on_report(&mut self, f: impl FnMut(Report) + 'static) {
        self.state.shell.report = Some(Box::new(f));
    }
    /// Returns a handle that ends the host.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.event_loop.create_proxy())
    }
    /// Returns a handle that gives input to the windows.
    pub fn tester(&self) -> Tester {
        Tester(self.event_loop.create_proxy())
    }
    /// Runs until all windows are closed.
    ///
    /// # Errors
    ///
    /// Fails if a window cannot be created, or if drawing fails again and again.
    pub fn run(self) -> Result<(), HostError> {
        let mut state = self.state;
        let result = self.event_loop.run_app(&mut state);
        state.take_presented();
        match state.shell.failure {
            Some(error) => Err(error),
            None => result.map_err(HostError::EventLoop),
        }
    }
}

/// The time for the caret and for double clicks.
fn time() -> Duration {
    Duration::from_secs_f64(now())
}
/// Runs `f`. If a listener in it panics, `let_go` releases all keys and the pointer, and then the
/// panic goes on.
fn guarded<S>(state: &mut S, let_go: impl FnOnce(&mut S), f: impl FnOnce(&mut S)) {
    if let Err(panic) = catch_unwind(AssertUnwindSafe(|| f(state))) {
        let_go(state);
        resume_unwind(panic);
    }
}
/// Lets the thread sleep until the caret of an active window blinks, a window needs a look, a timer
/// is due, or until `start`.
fn sleep<'a>(
    event_loop: &ActiveEventLoop,
    contents: &mut Contents,
    windows: impl Iterator<Item = (&'a Input, ContentId)>,
    start: Option<f64>,
) {
    let now = now();
    // One that is due waits for a frame, or for `Unseen`. Waking for it again would only spin.
    let timer = crate::timer::next().filter(|_| !crate::timer::is_due());
    let start = start.map(Duration::from_secs_f64);
    let values = crate::animation::next();
    let mut next = [start, timer, values].into_iter().flatten().min();
    for (input, id) in windows {
        let window = contents.get(id);
        let bars = window.bars_hide_at();
        let caret = window.wakes_at().filter(|_| input.keyboard.is_active);
        let capture = input.capture.wakes_at(now).map(Duration::from_secs_f64);
        let files = input.files.wakes_at().map(Duration::from_secs_f64);
        let motion = window.moves_at();
        next = [next, caret, bars, capture, files, motion]
            .into_iter()
            .flatten()
            .min();
    }
    event_loop.set_control_flow(match next {
        Some(at) => ControlFlow::wait_duration(at.saturating_sub(time())),
        None => ControlFlow::Wait,
    });
}
