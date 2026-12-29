//! Windows on macOS, Linux and Windows, drawn with the GPU or the CPU, see [`Rendering`].
//!
//! All windows, events and frames belong to the main thread. For presentation it does not wait for the GPU or the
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

#[cfg(feature = "wgpu")]
impl Rendering {
    /// The desktop host's current wgpu device and queue, on the UI thread.
    /// Returns `None` on CPU or native Metal, where applications use their
    /// own device. Check again when rendering changes or a device is lost.
    /// Keeping a clone keeps its device alive across switches.
    ///
    /// Pass both to [`crate::Image::from_wgpu`] to avoid a readback when the
    /// window is rendered by wgpu on Linux or Windows.
    pub fn wgpu_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        #[cfg(any(target_os = "linux", windows))]
        {
            system::gpu::active()
        }
        #[cfg(target_os = "macos")]
        {
            None
        }
    }
}

mod app;
mod capture;
mod clipboard;
#[cfg(feature = "devtools")]
mod devtools;
mod drag;
mod files;
mod graphics;
mod hardware;
#[cfg(all(feature = "hot-reload", unix))]
mod hot_reload;
mod input;
mod instance;
mod keyboard;
mod life;
mod places;
mod renderer;
mod surfaces;
mod switch;
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod system;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod system;
mod unseen;
pub mod video;
#[cfg(any(windows, test))]
#[path = "windows/rules.rs"]
#[cfg_attr(not(windows), allow(dead_code, reason = "only tests use it"))]
mod windows_rules;

use crate::{
    Cx, Entity, FrameCounts, Rendering, Window, WindowId as ContentId, Windows, app::Life,
    settings, value::set_waker,
};
use access::Accessibility;
pub use app::App;
pub use graphics::{GraphicsError, Target};
pub use hardware::{VideoBuffer, VideoError};
use input::Input;
pub use input::TestInput;
pub use instance::Launch;
pub use renderer::{Renderer, WindowCanvas};
use std::{
    fmt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    time::Duration,
};
use system::State;
#[cfg(target_os = "linux")]
pub use system::{Colors, Dmabuf, DmabufFormat, DmabufPlane, Matrix};
pub use system::{HardwarePicture, now};
use unseen::Unseen;
use video::Arrival;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};

/// One call of the display, on the clock of [`now`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Refresh {
    /// When the UI thread got the call.
    pub call: f64,
    /// Until when the system wants the frame. On Linux and Windows, this is one refresh after the
    /// call.
    pub target: f64,
}

/// Why an application could not start, or ended.
#[derive(Debug)]
#[non_exhaustive]
pub enum AppError {
    /// RXUI needs macOS 14, Windows 10, or Linux with Wayland or X11. On macOS, it also needs the main
    /// thread.
    Unsupported,
    /// Starting or contacting the single instance failed.
    Instance(std::io::Error),
    /// The startup callback of [`App::try_run`] returned this error.
    Startup(SystemError),
    /// The event loop failed.
    EventLoop(SystemError),
    /// The system could not create a window.
    Window(SystemError),
    /// Drawing failed, also with a new backend.
    Graphics(GraphicsError),
    /// The system has no memory for the content of a window.
    NoSurface,
    /// The font with this number has no face that can be used. The first call of [`App::font`]
    /// is 0.
    InvalidFont(usize),
}
impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported => f.write_str("this system or thread cannot show windows"),
            Self::Instance(error) => {
                write!(f, "could not start or contact the application: {error}")
            }
            Self::Startup(error) => write!(f, "application startup failed: {error}"),
            Self::EventLoop(error) => write!(f, "the event loop failed: {error}"),
            Self::Window(error) => write!(f, "no window: {error}"),
            Self::Graphics(error) => write!(f, "drawing failed: {error}"),
            Self::NoSurface => f.write_str("no memory for the content of a window"),
            Self::InvalidFont(at) => write!(f, "font number {at} has no usable face"),
        }
    }
}
impl std::error::Error for AppError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Startup(error) | Self::EventLoop(error) | Self::Window(error) => Some(&**error),
            Self::Instance(error) => Some(error),
            Self::Graphics(error) => Some(error),
            Self::Unsupported | Self::NoSurface | Self::InvalidFont(_) => None,
        }
    }
}
/// What the system says about a failure.
type SystemError = Box<dyn std::error::Error + Send + Sync>;
impl From<GraphicsError> for AppError {
    fn from(error: GraphicsError) -> Self {
        Self::Graphics(error)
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
    /// macOS with [`Rendering::Cpu`], on X11 and on Windows it never comes, because the system does not tell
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
type Start = Box<dyn FnOnce(&mut Cx<'_, ()>) -> Result<(), SystemError>>;

#[cfg(target_os = "macos")]
type OpenFiles = Box<dyn FnMut(Vec<std::path::PathBuf>, &mut Cx<'_, ()>)>;
enum Message {
    #[cfg(target_os = "macos")]
    OpenFiles(Vec<std::path::PathBuf>),
    Gpu(switch::Prepared),
    Wake,
    Stop,
    /// For the window with a number, sent at a time.
    Input(usize, TestInput, f64),
    Accessibility(accesskit_winit::Event),
    /// From `rxui dev`.
    #[cfg(all(feature = "hot-reload", unix))]
    HotReload(hot_reload::Change),
    /// A refresh of the display that a window waited for, with its time.
    #[cfg(windows)]
    Refresh(f64),
    /// The user logs out or shuts down.
    #[cfg(windows)]
    EndOfSession,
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
    switching: switch::Switch,
    adaptive: Option<switch::Adaptive>,
    renderer: Renderer,
    /// The elements of all windows, so that a [`Movable`](crate::Movable) can go from one to
    /// another.
    contents: Contents,
    /// Starts the application.
    start: Option<Start>,
    #[cfg(target_os = "macos")]
    open_files: Option<OpenFiles>,
    #[cfg(target_os = "macos")]
    pending_files: Vec<Vec<std::path::PathBuf>>,
    /// What `start` gets.
    root: Entity<()>,
    life: Life,
    places: places::Places,
    /// See [`App::closing_shortcuts`].
    has_shortcuts: bool,
    /// See [`App::new`].
    id: String,
    #[cfg_attr(target_os = "macos", allow(dead_code, reason = "the bundle has it"))]
    icon: Option<crate::Image>,
    /// The number of the next window.
    opened: usize,
    /// The number of the last frame.
    frames: u64,
    unseen: Unseen,
    report: Option<Reporter>,
    failure: Option<AppError>,
    proxy: EventLoopProxy<Message>,
    /// The connection for the `rxui` command.
    #[cfg(feature = "devtools")]
    devtools: Option<Box<crate::devtools::Devtools>>,
    #[cfg(all(feature = "hot-reload", unix))]
    patches: hot_reload::Patches,
}
impl Shell {
    fn report(&mut self, report: Report) {
        if let Some(f) = &mut self.report {
            f(report);
        }
    }
    /// Ends the host after an error.
    fn check(&mut self, event_loop: &ActiveEventLoop, result: Result<(), AppError>) {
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
fn waker(proxy: EventLoopProxy<Message>) -> impl Fn() + Clone + Send + Sync + 'static {
    move || {
        proxy.send_event(Message::Wake).ok();
    }
}

/// Shows windows.
pub struct Host {
    event_loop: EventLoop<Message>,
    state: State,
}
impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Host")
    }
}
impl Host {
    /// Creates a host on the main thread, which draws all its windows in one way. Usually
    /// [`App::host`] does this.
    ///
    /// # Errors
    ///
    /// Fails if this is not the main thread, or if there is no window system or no GPU for
    /// [`Rendering::Gpu`].
    pub fn new(engine: crate::engine::Engine, rendering: Rendering) -> Result<Self, AppError> {
        let mut host = Self::with(|| Ok(Renderer::new(engine, rendering)?))?;
        if rendering == Rendering::Adaptive {
            host.state.shell.adaptive = Some(switch::Adaptive::new(Rendering::Cpu, now()));
        }
        Ok(host)
    }
    /// Draws with the GPU, or with the CPU if there is none.
    fn with_gpu(engine: crate::engine::Engine) -> Result<Self, AppError> {
        Self::with(|| Ok(Renderer::with_gpu_or_cpu(engine)))
    }
    fn with(renderer: impl FnOnce() -> Result<Renderer, AppError>) -> Result<Self, AppError> {
        let mut builder = EventLoop::with_user_event();
        State::prepare(&mut builder);
        let event_loop = builder.build().map_err(|e| AppError::EventLoop(e.into()))?;
        set_waker(waker(event_loop.create_proxy()));
        #[cfg_attr(not(feature = "devtools"), allow(unused_mut))]
        let mut shell = Shell {
            switching: switch::Switch::default(),
            adaptive: None,
            renderer: renderer()?,
            contents: Contents::default(),
            start: None,
            #[cfg(target_os = "macos")]
            open_files: None,
            #[cfg(target_os = "macos")]
            pending_files: Vec::new(),
            root: Entity::new(()),
            life: Life::default(),
            places: places::Places::default(),
            has_shortcuts: true,
            id: String::new(),
            icon: None,
            opened: 0,
            frames: 0,
            unseen: Unseen::default(),
            report: None,
            failure: None,
            proxy: event_loop.create_proxy(),
            #[cfg(feature = "devtools")]
            devtools: None,
            #[cfg(all(feature = "hot-reload", unix))]
            patches: hot_reload::Patches::default(),
        };
        #[cfg(feature = "devtools")]
        devtools::listen(&mut shell);
        let mut state = State::new(shell, &event_loop)?;
        state.shell.renderer.publish();
        let proxy = event_loop.create_proxy();
        video::set_maker(state.video_maker(), move || Box::new(waker(proxy.clone())));
        Ok(Self { state, event_loop })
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
    /// See [`App::run`].
    ///
    /// # Errors
    ///
    /// Fails if the first window cannot open, or if drawing fails again and again.
    pub fn run(self, start: impl FnOnce(&mut Cx<'_, ()>) + 'static) -> Result<(), AppError> {
        self.run_boxed(Box::new(move |cx| {
            start(cx);
            Ok(())
        }))
    }
    /// Without a type of the application, this is compiled with the crate and not with each program.
    fn run_boxed(self, start: Start) -> Result<(), AppError> {
        let mut state = self.state;
        state.shell.start = Some(start);
        #[cfg(target_os = "macos")]
        if state.shell.open_files.is_some() {
            state.listen_for_documents()?;
        }
        #[cfg(all(feature = "hot-reload", unix))]
        hot_reload::connect(self.event_loop.create_proxy());
        let _desktop = crate::menu::Desktop::enter();
        let result = self.event_loop.run_app(&mut state);
        state.take_presented();
        // They hold connections of the system.
        video::forget_maker();
        crate::app::set_rendering(Rendering::Cpu);
        system::forget();
        crate::clipboard::use_own();
        settings::forget();
        // What still runs cannot open a window any more.
        crate::app::forget_requests();
        match state.shell.failure {
            Some(error) => Err(error),
            None => result.map_err(|e| AppError::EventLoop(e.into())),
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
    #[cfg(feature = "devtools")]
    if let Some(at) = crate::devtools::wakes_at() {
        let at = time() + at.saturating_duration_since(std::time::Instant::now());
        next = Some(next.map_or(at, |next| next.min(at)));
    }
    event_loop.set_control_flow(match next {
        Some(at) => ControlFlow::wait_duration(at.saturating_sub(time())),
        None => ControlFlow::Wait,
    });
}
