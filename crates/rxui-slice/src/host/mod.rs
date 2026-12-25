//! Windows on macOS, drawn with Metal or the CPU, see [`Graphics`].
//!
//! All windows, events and frames belong to the main thread. It never waits for the GPU or the
//! screen: a frame starts when there is a free image and the backend has a free buffer. Otherwise
//! the changes wait for the next refresh. A window draws at most once per refresh, as late as is
//! safe, see `pacing.rs`.
//!
//! After a window has nothing to draw for some refreshes, the display stops asking. Then the
//! thread sleeps until an event, a [`Writer`](crate::Writer) or a [`VideoWriter`] wakes it. The
//! display also stops for a window that nobody can see.
//!
//! The CPU draws into surfaces, which the window server shows without a copy. A video is then a
//! layer of its own below the content, so a new picture draws nothing.
mod graphics;
mod keyboard;
mod layer;
mod pacing;
mod renderer;
mod stage;
mod surface;
#[cfg(test)]
mod tests;
mod video;

use crate::{Entity, FrameCounts, PointerButton, View, Window, scene::VideoId, set_waker};
pub use graphics::{Graphics, GraphicsError, Target};
use keyboard::{Keyboard, Pasteboard};
pub use layer::now;
use layer::{Image, Layer};
pub use pacing::Refresh;
use pacing::{Pace, Start};
pub use renderer::{Canvas, Renderer};
use std::{
    fmt,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};
use video::Follower;
pub use video::{Arrival, Picture, VideoStream, VideoWriter};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{ElementState, MouseButton, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::WindowId,
};

/// Refreshes without a change before the display stops asking. Starting again costs the wait for
/// a refresh, and a video often has a picture only for every second one.
const IDLE_REFRESHES: u32 = 8;
/// Logical pixels per step of a wheel, as in 0.2.
const WHEEL_STEP: f32 = 40.;

/// Why the host stopped.
#[derive(Debug)]
#[non_exhaustive]
pub enum HostError {
    /// The host needs the main thread and macOS 14.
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
            Self::Unsupported => f.write_str("windows need the main thread and macOS 14"),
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
    /// Width and height of the content in logical pixels.
    pub size: [f32; 2],
    /// Straight sRGB color behind everything.
    pub background: [f32; 4],
    /// The colors of the theme as straight sRGB.
    pub colors: Vec<[f32; 4]>,
    /// A video that fills the window below the elements.
    pub video: Option<Rc<VideoStream>>,
}
impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            size: [800., 600.],
            background: [0., 0., 0., 1.],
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
    /// A frame was on the screen. This comes when the thread wakes for another reason. With
    /// [`Graphics::Cpu`] it never comes, because the system does not tell the time.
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
type Create = Box<dyn FnOnce([f32; 2], f32) -> Window>;

enum Message {
    Wake,
    Stop,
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
    /// Fails if this is not the main thread, or if there is no Metal device.
    pub fn new(engine: crate::engine::Engine, graphics: Graphics) -> Result<Self, HostError> {
        let event_loop = (EventLoop::with_user_event().build()).map_err(HostError::EventLoop)?;
        let proxy = event_loop.create_proxy();
        set_waker(move || {
            proxy.send_event(Message::Wake).ok();
        });
        let mut renderer = Renderer::new(engine, graphics)?;
        prepare(&mut renderer)?;
        Ok(Self {
            state: State {
                renderer,
                waiting: Vec::new(),
                windows: Vec::new(),
                opened: 0,
                frames: 0,
                report: None,
                presented: Arc::default(),
                failure: None,
                proxy: event_loop.create_proxy(),
                next_start: None,
            },
            event_loop,
            videos: 0,
        })
    }
    /// Shows a view in a window when the host runs. The host ends with its last window.
    pub fn open<V: View>(&mut self, options: WindowOptions, view: &Entity<V>) {
        let view = view.clone();
        let create: Create = Box::new(move |size, scale| Window::new(&view, size, scale));
        self.state.waiting.push((options, create));
    }
    /// Makes a video for [`WindowOptions::video`].
    pub fn video(&mut self) -> (Rc<VideoStream>, VideoWriter) {
        self.videos += 1;
        let proxy = self.event_loop.create_proxy();
        let wake = move || {
            proxy.send_event(Message::Wake).ok();
        };
        let id = VideoId(self.videos);
        let (stream, writer) = match self.state.renderer.graphics() {
            Graphics::Metal => VideoStream::new(id, wake),
            Graphics::Cpu => VideoStream::for_layers(id, wake),
        };
        (Rc::new(stream), writer)
    }
    /// Sets what gets reports about each frame.
    pub fn on_report(&mut self, f: impl FnMut(Report) + 'static) {
        self.state.report = Some(Box::new(f));
    }
    /// Returns a handle that ends the host.
    pub fn stopper(&self) -> Stopper {
        Stopper(self.event_loop.create_proxy())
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
        match state.failure {
            Some(error) => Err(error),
            None => result.map_err(HostError::EventLoop),
        }
    }
}

/// Creates what the first frame would create otherwise.
fn prepare(renderer: &mut Renderer) -> Result<(), GraphicsError> {
    if let Some(metal) = renderer.metal() {
        metal.prepare(layer::FORMAT)?;
    }
    Ok(())
}

/// The time for the caret and for double clicks.
fn time() -> Duration {
    Duration::from_secs_f64(now())
}

struct Shown {
    canvas: Canvas,
    /// The video, if it has a layer of its own.
    video: Option<Follower>,
    /// Dropped before the window that it belongs to.
    layer: Layer,
    native: winit::window::Window,
    /// Windows count from zero.
    number: usize,
    size: [u32; 2],
    scale: f32,
    pace: Pace,
    /// The last call of the display, while it calls.
    refresh: Option<Refresh>,
    /// Refreshes without a change.
    idle: u32,
    /// Buttons that are down. The pointer stays in the window until all are up.
    buttons: u32,
    has_left: bool,
    keyboard: Keyboard,
    input: Option<f64>,
}
impl Shown {
    fn needs_frame(&self) -> bool {
        self.needs_content() || self.video.as_ref().is_some_and(Follower::is_behind)
    }
    /// Whether more than a video in its own layer can have changed.
    fn needs_content(&self) -> bool {
        self.canvas.needs_frame() || self.canvas.size() != self.size
    }
    fn is_visible(&self) -> bool {
        self.layer.is_visible() && !self.size.contains(&0)
    }
    fn resize(&mut self, size: PhysicalSize<u32>, scale: f64) {
        (self.size, self.scale) = (size.into(), scale as f32);
        if !self.size.contains(&0) {
            self.layer.resize(self.size, self.scale);
        }
    }
    /// Gives an event of a pointer to the window.
    fn pointer(&mut self, event: &WindowEvent) {
        let window = &mut self.canvas.window;
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.has_left = false;
                window.pointer_moved([position.x, position.y].map(|v| v as f32 / self.scale));
            }
            WindowEvent::CursorEntered { .. } => self.has_left = false,
            WindowEvent::CursorLeft { .. } => {
                self.has_left = true;
                if self.buttons == 0 {
                    window.pointer_left();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Right => PointerButton::Secondary,
                    MouseButton::Middle => PointerButton::Middle,
                    _ => return,
                };
                if *state == ElementState::Pressed {
                    self.buttons += 1;
                    window.pointer_pressed(button);
                    return;
                }
                self.buttons = self.buttons.saturating_sub(1);
                window.pointer_released(button);
                if self.has_left && self.buttons == 0 {
                    window.pointer_left();
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                window.wheel(match delta {
                    MouseScrollDelta::LineDelta(x, y) => [-x * WHEEL_STEP, -y * WHEEL_STEP],
                    MouseScrollDelta::PixelDelta(by) => {
                        [by.x, by.y].map(|v| -v as f32 / self.scale)
                    }
                });
            }
            _ => {}
        }
    }
}

struct State {
    renderer: Renderer,
    waiting: Vec<(WindowOptions, Create)>,
    windows: Vec<Shown>,
    opened: usize,
    frames: u64,
    report: Option<Reporter>,
    /// Frame and time, from the thread of the system.
    presented: Arc<Mutex<Vec<(u64, f64)>>>,
    failure: Option<HostError>,
    proxy: EventLoopProxy<Message>,
    /// When a waiting change can be drawn, if the display does not call before.
    next_start: Option<f64>,
}
impl State {
    fn report(&mut self, report: Report) {
        if let Some(f) = &mut self.report {
            f(report);
        }
    }
    fn take_presented(&mut self) {
        let presented = std::mem::take(&mut *self.presented.lock().expect("lock poisoned"));
        for (frame, time) in presented {
            // Each window only knows its own frames.
            for pace in self.windows.iter_mut().map(|w| &mut w.pace) {
                pace.presented(frame, time);
            }
            self.report(Report::Presented { frame, time });
        }
    }
    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        mut options: WindowOptions,
        create: Create,
    ) -> Result<(), HostError> {
        let attributes = winit::window::Window::default_attributes()
            .with_title(options.title)
            .with_inner_size(LogicalSize::new(options.size[0], options.size[1]))
            .with_visible(false);
        let native = (event_loop.create_window(attributes)).map_err(HostError::Window)?;
        let proxy = self.proxy.clone();
        let wake = move || {
            proxy.send_event(Message::Wake).ok();
        };
        let own_layer = options.video.take_if(|video| video.is_for_layers());
        let layer = match self.renderer.metal() {
            Some(metal) => Layer::metal(&native, metal.device(), wake)?,
            None => Layer::cpu(&native, own_layer.is_some())?,
        };
        let (size, scale) = (native.inner_size(), native.scale_factor());
        let logical = size.to_logical::<f32>(scale);
        let mut window = create([logical.width, logical.height], scale as f32);
        window.set_colors(options.background, &options.colors);
        window.set_clipboard(Pasteboard);
        let mut shown = Shown {
            canvas: match own_layer {
                Some(_) => Canvas::above(window),
                None => Canvas::new(window, options.video),
            },
            video: own_layer.map(Follower::new),
            layer,
            native,
            number: self.opened,
            size: [0; 2],
            scale: 1.,
            pace: Pace::new(self.renderer.graphics() == Graphics::Metal),
            refresh: None,
            idle: 0,
            buttons: 0,
            has_left: false,
            keyboard: Keyboard::default(),
            input: None,
        };
        self.opened += 1;
        shown.resize(size, scale);
        self.windows.push(shown);
        // The window appears with its content.
        let at = self.windows.len() - 1;
        let size = self.windows[at].size;
        if let Some(image) = self.windows[at].layer.first_image(size)? {
            self.draw(at, Some(&image))?;
        }
        self.windows[at].layer.prepare_image();
        self.windows[at].native.set_visible(true);
        Ok(())
    }
    /// Draws the changes of a window into an image, if there is one, and shows them with a new
    /// picture of a video in its own layer. Returns whether something was new.
    fn draw(&mut self, at: usize, image: Option<&Image>) -> Result<bool, HostError> {
        let start = now();
        self.frames += 1;
        let frame = self.frames;
        if let Some(Image::Drawable(drawable)) = image {
            let presented = self.presented.clone();
            drawable.on_presented(move |time| {
                let mut presented = presented.lock().expect("lock poisoned");
                presented.push((frame, time));
            });
        }
        let shown = &mut self.windows[at];
        let (renderer, canvas, scale) = (&mut self.renderer, &mut shown.canvas, shown.scale);
        let result = image.map_or(Ok(None), |image| {
            let layer = &mut shown.layer;
            layer.draw(image, |size, target| {
                renderer.draw(canvas, size, scale, target)
            })
        });
        let counts = match result {
            Ok(counts) => counts,
            Err(error) => {
                self.recover(error)?;
                return Ok(true);
            }
        };
        if counts.is_some() {
            shown.layer.set_background(shown.canvas.background());
        }
        let is_metal = self.renderer.graphics() == Graphics::Metal;
        let is_new = counts.is_some() && (is_metal || !shown.canvas.is_unchanged());
        let video = shown.video.as_mut().and_then(Follower::take);
        if !is_new && video.is_none() {
            shown.pace.drew_nothing();
            shown.idle += 1;
            return Ok(false);
        }
        let (surface, arrival) = video.unzip();
        (shown.layer).show(image.filter(|_| is_new), surface, shown.scale);
        let commit = now();
        let gpu_seconds = (self.renderer.metal()).map_or(0., |metal| metal.gpu_seconds());
        shown.pace.drew(frame, start, commit, gpu_seconds);
        let (counts, picture) = (
            counts.unwrap_or_default(),
            arrival.or(shown.canvas.arrival()),
        );
        shown.idle = 0;
        let (window, input) = (shown.number, shown.input.take());
        let refresh = shown.refresh;
        self.report(Report::Frame {
            window,
            frame,
            start,
            commit,
            end: now(),
            refresh,
            picture,
            input,
            counts,
        });
        Ok(true)
    }
    fn recover(&mut self, error: GraphicsError) -> Result<(), HostError> {
        let canvases = self.windows.iter_mut().map(|shown| &mut shown.canvas);
        if self.renderer.recover(error, canvases)? {
            prepare(&mut self.renderer)?;
            if let Some(metal) = self.renderer.metal() {
                for shown in &mut self.windows {
                    shown.layer.set_device(metal.device());
                }
            }
        }
        self.report(Report::Failed);
        Ok(())
    }
    /// Draws a window if it has changes and its refresh has room for a frame.
    fn turn_window(&mut self, at: usize) -> Result<(), HostError> {
        let shown = &mut self.windows[at];
        let called = shown.layer.take_refresh();
        shown.refresh = called.or(shown.refresh);
        let left_out = called.is_some_and(|refresh| shown.pace.called(refresh));
        if !shown.needs_frame() {
            shown.idle += u32::from(called.is_some());
            return Ok(());
        }
        if left_out {
            self.report(Report::LeftOut);
            return Ok(());
        }
        if !shown.is_visible() {
            return Ok(());
        }
        if let Start::At(time) = shown.pace.start(now()) {
            self.next_start = Some(self.next_start.map_or(time, |t| t.min(time)));
            return Ok(());
        }
        if !self.renderer.ready(&mut shown.canvas) {
            // The next call tries again.
            self.report(Report::Busy);
            return Ok(());
        }
        let mut image = None;
        if shown.needs_content() {
            image = shown.layer.take_image(shown.size)?;
            if image.is_none() {
                if shown.pace.no_image(now()) {
                    self.report(Report::LeftOut);
                }
                return Ok(());
            }
        }
        let was_used = self.draw(at, image.as_ref())?;
        let layer = &mut self.windows[at].layer;
        if was_used {
            layer.prepare_image();
        } else if let Some(image) = image {
            layer.give_back(image);
        }
        Ok(())
    }
    /// Draws the windows that can have a frame now, and says which ones need further calls.
    fn turn(&mut self) -> Result<(), HostError> {
        self.next_start = None;
        for at in 0..self.windows.len() {
            self.turn_window(at)?;
        }
        // A frame of one window can change values that another one follows.
        for shown in &mut self.windows {
            (shown.keyboard).follow_caret(&shown.canvas.window, &shown.native);
            let visible = shown.is_visible();
            let needed = shown.needs_frame();
            if needed {
                shown.idle = 0;
            } else {
                // The input changed nothing.
                shown.input = None;
            }
            let running = visible && (needed || shown.idle < IDLE_REFRESHES);
            shown.layer.set_running(running);
            if !visible {
                shown.layer.free_unused();
            }
            if !running {
                shown.refresh = None;
                shown.pace.stop();
            }
        }
        Ok(())
    }
    fn check(&mut self, event_loop: &ActiveEventLoop, result: Result<(), HostError>) {
        if let Err(error) = result {
            self.failure = Some(error);
            event_loop.exit();
        }
    }
}
impl ApplicationHandler<Message> for State {
    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        self.report(Report::Wake);
        self.take_presented();
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        for (options, create) in std::mem::take(&mut self.waiting) {
            let result = self.open(event_loop, options, create);
            self.check(event_loop, result);
        }
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        // After `Wake`, `about_to_wait` looks what changed.
        if let Message::Stop = message {
            event_loop.exit();
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(at) = self.windows.iter().position(|w| w.native.id() == id) else {
            return;
        };
        let shown = &mut self.windows[at];
        shown.canvas.window.set_time(time());
        match &event {
            WindowEvent::CloseRequested => {
                self.windows.remove(at);
                if self.windows.is_empty() {
                    event_loop.exit();
                }
            }
            WindowEvent::Resized(size) => shown.resize(*size, shown.native.scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                shown.resize(shown.native.inner_size(), *scale_factor);
            }
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::ModifiersChanged(_)
            | WindowEvent::Ime(_)
            | WindowEvent::Focused(_) => {
                shown.input = shown.input.or_else(layer::event_time);
                shown.keyboard.event(&mut shown.canvas.window, &event);
            }
            WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorEntered { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. } => {
                shown.input = shown.input.or_else(layer::event_time);
                shown.pointer(&event);
            }
            // After `Occluded`, `about_to_wait` asks the system whether the window is visible.
            _ => {}
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        for shown in self.windows.iter_mut().filter(|w| w.keyboard.is_active) {
            shown.canvas.window.set_time(time());
        }
        let result = self.turn();
        self.check(event_loop, result);
        // Only the caret of the active window blinks.
        let active = self.windows.iter().filter(|w| w.keyboard.is_active);
        let next = active.filter_map(|w| w.canvas.window.wakes_at()).min();
        let start = self.next_start.map(Duration::from_secs_f64);
        let next = next.into_iter().chain(start).min();
        event_loop.set_control_flow(match next {
            Some(at) => ControlFlow::wait_duration(at.saturating_sub(time())),
            None => ControlFlow::Wait,
        });
        self.report(Report::Sleep);
    }
}
