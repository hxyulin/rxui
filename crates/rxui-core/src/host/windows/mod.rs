//! Windows on Windows, drawn with the CPU or with wgpu.
//!
//! The CPU draws into memory, and GDI copies what changed to the window, see `surface.rs`. A frame
//! starts at once if the last one is a refresh ago, and otherwise with the next refresh, see
//! `clock.rs`. A new size draws at once, before the system shows it.
//!
//! The system runs loops of its own for moves, resizes and menus. See `hook.rs` for what the host
//! does meanwhile.
mod clock;
mod drag;
#[cfg(feature = "wgpu")]
#[path = "../gpu.rs"]
pub(super) mod gpu;
mod hardware;
mod hook;
mod native;
mod open;
#[path = "../linux/pacing.rs"]
mod pacing;
mod settings;
mod surface;

use super::{
    Accessibility, AppError, ContentId, GraphicsError, Input, Message, Report, Shell, WindowCanvas,
    capture::{Lock, Native},
    drag::is_drop,
    graphics::AnyBackend,
    guarded,
    life::{self, Screens},
    sleep,
    surfaces::{NoSurface, Surfaces},
    time,
    video::{Maker, VideoStream},
    windows_rules as rules,
};
use crate::{MotionEvent, Window as Content, app, app::Opening, clipboard as board};
use clock::Clock;
use hook::Hook;
use native::Handle;
pub use native::now;
pub(super) use open::open;
use pacing::{Pace, Start};
use std::{cell::Cell, sync::Arc, time::Instant};
pub(super) use surface::Surface;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, DeviceEvents, EventLoop, EventLoopBuilder},
    monitor::MonitorHandle,
    platform::windows::{IconExtWindows, WindowAttributesExtWindows},
    window::{CursorGrabMode, Fullscreen, Icon, Window, WindowId},
};

pub use hardware::HardwarePicture;
pub(super) use hardware::{Buffer, Importer};

/// Seconds until the next try if the GPU has no room for a frame.
const RETRY: f64 = 0.002;
/// Seconds until the next look whether the user can see a window again.
const LOOK: f64 = 0.1;

thread_local! {
    /// Logical pixels per notch of a wheel, to the side and down.
    static NOTCH: Cell<[f32; 2]> = const { Cell::new([60.; 2]) };
}
/// How far a notch of a wheel moves the content, to the side and down.
pub(super) fn notch() -> [f32; 2] {
    NOTCH.get()
}
fn read_wheel() {
    NOTCH.set(native::wheel().map(rules::notch));
}

/// Where the frames of a window go.
enum Output {
    Cpu(Surfaces),
    #[cfg(feature = "wgpu")]
    Gpu(Box<gpu::Screen>),
}

/// The window for the state of focus, pointer and fullscreen.
struct System {
    /// Dropped before the window that it belongs to.
    hook: Hook,
}
impl System {
    fn window(&self) -> &Window {
        self.hook.handle().window()
    }
    fn is_fullscreen(&self) -> bool {
        self.window().fullscreen().is_some()
    }
}
impl Native for System {
    fn lock(&mut self, is_inside: bool) -> Result<Lock, String> {
        if native::is_remote() {
            // It tells places, and winit takes them for steps.
            return Err("a remote session tells no motion".into());
        }
        let window = self.window();
        let failed = |error: winit::error::ExternalError| error.to_string();
        if !is_inside {
            // Otherwise it would stay outside, and clicks would go to another window.
            let size = window.inner_size();
            let middle = PhysicalPosition::new(size.width / 2, size.height / 2);
            window.set_cursor_position(middle).map_err(failed)?;
        }
        (window.set_cursor_grab(CursorGrabMode::Locked)).map_err(failed)?;
        Ok(Lock::Locked)
    }
    fn unlock(&mut self) {
        if let Err(error) = self.window().set_cursor_grab(CursorGrabMode::None) {
            log::error!("the pointer stays locked: {error}");
        }
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.window().set_cursor_visible(is_visible);
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        (self.window()).set_fullscreen(is_fullscreen.then_some(Fullscreen::Borderless(None)));
    }
    fn drag(&mut self) -> Result<(), String> {
        (self.window().drag_window()).map_err(|error| error.to_string())
    }
}

struct Shown {
    content: ContentId,
    canvas: WindowCanvas,
    /// Dropped before `system`, whose procedure it calls, and before the window.
    access: Accessibility,
    /// Dropped before the window that it belongs to.
    output: Output,
    /// Also dropped before it.
    system: System,
    native: Arc<Window>,
    /// Windows count from zero.
    number: usize,
    size: [u32; 2],
    scale: f32,
    pace: Pace,
    /// The screen that the interval of `pace` is from.
    monitor: Option<MonitorHandle>,
    /// The system does not show the window, although it is not minimized.
    is_cloaked: bool,
    /// The last try had no room, and the next one has a time.
    is_retrying: bool,
    /// The window has another size, and the system is about to show it.
    is_urgent: bool,
    /// The system forgot what the window shows.
    is_lost: bool,
    input: Input,
    /// What the title bar was told, see [`life::color_title`].
    title_scheme: Option<crate::ColorScheme>,
}
impl Shown {
    fn can_draw(&self, window: &Content) -> bool {
        self.needs_frame(window) && !self.size.contains(&0)
    }
    fn needs_frame(&self, window: &Content) -> bool {
        self.canvas.needs_frame(window) || self.canvas.size() != self.size
    }
    /// Shows the last frame again, if nothing newer comes.
    fn show_again(&mut self) {
        if let Output::Cpu(surfaces) = &self.output
            && let Some(newest) = surfaces.newest()
            && newest.size() == self.size
        {
            self.is_lost = !newest.show_all(self.system.hook.handle());
        }
    }
    /// Does what the application asked for. Returns whether it asked for anything.
    fn fulfill(&mut self, window: &mut Content) -> bool {
        self.input.show_cursor(window, &self.native);
        if let Some(title) = window.take_title() {
            self.native.set_title(&title);
        }
        life::color_title(window, &self.native, &mut self.title_scheme);
        let any = self.input.fulfill(window, &mut self.system, now());
        // A change of fullscreen can keep the size, and then no event tells it.
        any && {
            self.check_fullscreen(window);
            true
        }
    }
    /// Looks whether the window became fullscreen, or no longer is.
    fn check_fullscreen(&mut self, window: &mut Content) {
        let is_on = self.system.is_fullscreen();
        if window.known().is_fullscreen != is_on {
            (self.input).fullscreen_ended(is_on, window, &mut self.system, now());
        }
    }
    fn resize(&mut self, size: PhysicalSize<u32>, scale: f64) {
        self.is_urgent |= self.size != <[u32; 2]>::from(size);
        (self.size, self.scale) = (size.into(), scale as f32);
    }
    /// Follows the rate of the screen that has most of the window.
    fn follow_monitor(&mut self) {
        let monitor = self.native.current_monitor();
        if monitor != self.monitor {
            self.pace.set_interval(interval(monitor.as_ref()));
            self.monitor = monitor;
        }
    }
}
/// Seconds between two refreshes of a screen.
fn interval(monitor: Option<&MonitorHandle>) -> f64 {
    let rate = monitor.and_then(MonitorHandle::refresh_rate_millihertz);
    // Some drivers say 0 or 1 for "the default".
    1e3 / f64::from(rate.filter(|rate| *rate > 1_000).unwrap_or(60_000))
}

/// What a frame did.
enum Drawn {
    /// It went to the window manager.
    Shown(crate::FrameCounts),
    Nothing,
    /// There was no memory or image for it.
    NoRoom,
}

/// Ends what the system could still call, which is nothing here.
pub(super) fn forget() {
    settings::forget();
}

pub(super) struct State {
    pub shell: Shell,
    windows: Vec<Shown>,
    drags: Option<draglet::Adapter>,
    /// `None` if there is no thread for it. A timer paces the frames then.
    clock: Option<Clock>,
    /// winit gives the motion of the mouse.
    hears_motion: bool,
    /// The end of the session waits for an answer.
    is_asked: bool,
    /// When a waiting change can be drawn, if nothing wakes the thread before.
    next_start: Option<f64>,
    /// The wait was interrupted without a window, user or device event.
    empty_wake: bool,
}
impl State {
    /// Changes what winit does by default.
    pub fn prepare(_: &mut EventLoopBuilder<Message>) {}
    pub fn new(shell: Shell, event_loop: &EventLoop<Message>) -> Result<Self, AppError> {
        // Otherwise each step of the mouse wakes the thread twice.
        event_loop.listen_device_events(DeviceEvents::Never);
        crate::settings::on_first_use(settings::follow);
        board::set_clipboard(super::clipboard::Desktop::new(None));
        read_wheel();
        Ok(Self {
            clock: Clock::new(shell.proxy.clone()),
            drags: drag::adapter(),
            shell,
            windows: Vec::new(),
            hears_motion: false,
            is_asked: false,
            next_start: None,
            empty_wake: false,
        })
    }
    /// Makes videos, which are a part of the content.
    pub fn video_maker(&mut self) -> Maker {
        Box::new(VideoStream::new)
    }
    /// The system does not tell when a frame was on the screen.
    pub fn take_presented(&mut self) {}
    fn open(&mut self, event_loop: &ActiveEventLoop, opening: Opening) -> Result<(), AppError> {
        let options = opening.options.clone();
        let icon = match &self.shell.icon {
            Some(icon) => Icon::from_rgba(icon.straight_pixels(), icon.size()[0], icon.size()[1])
                .inspect_err(|error| log::warn!("the icon cannot be used: {error}"))
                .ok(),
            // The first icon of the program, which the file manager shows too.
            None => Icon::from_resource(1, None).ok(),
        };
        let attributes = life::attributes(&self.shell, event_loop, &opening)
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon);
        let native =
            (event_loop.create_window(attributes)).map_err(|e| AppError::Window(e.into()))?;
        let native = Arc::new(native);
        let hook = Handle::new(&native)
            .and_then(|handle| Hook::new(handle, self.shell.proxy.clone()))
            .ok_or(AppError::Unsupported)?;
        // It puts its own procedure around the one of the hook, and has to take it away first. In the
        // other order, the hook would bring back the procedure of an adapter that is gone.
        let access = Accessibility::new(event_loop, &native, self.shell.proxy.clone());
        if let Some(drags) = &mut self.drags
            && let Err(error) = drags.register(&native)
        {
            log::warn!("a window takes no drags from others: {error}");
        }
        let output = Self::output(&mut self.shell.renderer.backend, &native)?;
        let (size, scale) = (native.inner_size(), native.scale_factor());
        let logical = size.to_logical::<f32>(scale);
        let contents = &mut self.shell.contents;
        let logical = [logical.width, logical.height];
        let content = opening.open(&mut contents.0, logical, scale as f32);
        let window = contents.get(content);
        window.set_time(time());
        window.set_shortcuts(self.shell.has_shortcuts);
        let monitor = native.current_monitor();
        let interval = interval(monitor.as_ref());
        let mut shown = Shown {
            content,
            canvas: WindowCanvas::with_video(options.video),
            access,
            output,
            system: System { hook },
            native,
            number: self.shell.opened,
            size: [0; 2],
            scale: 1.,
            pace: match self.clock {
                Some(_) => Pace::with_callbacks(interval),
                None => Pace::with_timer(interval),
            },
            monitor,
            is_cloaked: false,
            is_retrying: false,
            is_urgent: false,
            is_lost: false,
            input: Input::new(false),
            title_scheme: None,
        };
        life::color_title(window, &shown.native, &mut shown.title_scheme);
        self.shell.opened += 1;
        shown.resize(size, scale);
        self.windows.push(shown);
        // The window appears with its content.
        let at = self.windows.len() - 1;
        self.turn_window(at)?;
        self.windows[at].native.set_visible(true);
        // The system kept nothing of the frame while the window was hidden.
        self.windows[at].show_again();
        Ok(())
    }
    pub(super) fn has_rounds(&self) -> bool {
        self.windows.iter().any(|window| window.canvas.has_rounds())
    }
    pub(super) fn has_video(&self) -> bool {
        self.windows.iter().any(|window| window.canvas.has_video())
    }
    pub(super) fn replace_outputs(
        &mut self,
        _event_loop: &ActiveEventLoop,
        backend: &mut AnyBackend,
    ) -> Result<(), AppError> {
        // Every window must be drawable before we release any current surface.
        let mut outputs = Vec::with_capacity(self.windows.len());
        for shown in &self.windows {
            let output = Self::output(backend, &shown.native)?;
            #[cfg(feature = "wgpu")]
            let output = {
                let mut output = output;
                if let (AnyBackend::Wgpu(gpu), Output::Gpu(screen)) = (&mut *backend, &mut output)
                    && !shown.size.contains(&0)
                {
                    screen
                        .configure(gpu, shown.size)
                        .map_err(GraphicsError::from)?;
                }
                output
            };
            outputs.push(output);
        }
        for (shown, output) in self.windows.iter_mut().zip(outputs) {
            shown.output = output;
            shown.canvas.start_again();
        }
        Ok(())
    }
    fn output(_backend: &mut AnyBackend, _native: &Arc<Window>) -> Result<Output, AppError> {
        #[cfg(feature = "wgpu")]
        if let AnyBackend::Wgpu(gpu) = _backend {
            let screen = gpu::Screen::new(gpu, _native.clone()).map_err(GraphicsError::from)?;
            return Ok(Output::Gpu(Box::new(screen)));
        }
        Ok(Output::Cpu(Surfaces::default()))
    }
    /// Draws the changes of a window and shows them.
    fn draw(&mut self, at: usize) -> Result<Result<Drawn, GraphicsError>, AppError> {
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        let (renderer, canvas) = (&mut self.shell.renderer, &mut shown.canvas);
        let (size, scale) = (shown.size, shown.scale);
        let drawn = match &mut shown.output {
            Output::Cpu(surfaces) => {
                let Some(image) =
                    (surfaces.take(size, Surface::new)).map_err(|NoSurface| AppError::NoSurface)?
                else {
                    return Ok(Ok(Drawn::NoRoom));
                };
                let result = surfaces.draw(image, |target| {
                    renderer.draw(canvas, window, size, scale, target)
                });
                let counts = match result {
                    Ok(counts) => counts,
                    Err(error) => return Ok(Err(error)),
                };
                let Some(counts) = counts else {
                    return Ok(Ok(Drawn::Nothing));
                };
                let surface = surfaces.share(image);
                let handle = shown.system.hook.handle();
                let worked = match shown.is_lost {
                    true => surface.show_all(handle),
                    false if canvas.damage().is_empty() => return Ok(Ok(Drawn::Nothing)),
                    false => surface.show(handle, canvas.damage()),
                };
                // Then all of it goes with the next frame.
                shown.is_lost = !worked;
                Drawn::Shown(counts)
            }
            #[cfg(feature = "wgpu")]
            Output::Gpu(screen) => {
                let gpu = renderer.gpu().expect("it made the images");
                let image = match screen.take(gpu, size) {
                    Ok(Some(image)) => image,
                    Ok(None) => return Ok(Ok(Drawn::NoRoom)),
                    Err(error) => return Ok(Err(error)),
                };
                let view = image.texture.create_view(&Default::default());
                match renderer.draw(canvas, window, size, scale, &view) {
                    Ok(Some(counts)) => {
                        shown.native.pre_present_notify();
                        screen.present(renderer.gpu().expect("as above"), image);
                        Drawn::Shown(counts)
                    }
                    Ok(None) => {
                        screen.give_back(image);
                        Drawn::Nothing
                    }
                    Err(error) => return Ok(Err(error)),
                }
            }
        };
        Ok(Ok(drawn))
    }
    fn recover(&mut self, error: GraphicsError) -> Result<(), AppError> {
        let canvases = self.windows.iter_mut().map(|shown| &mut shown.canvas);
        let _is_new = self.shell.renderer.recover(error, canvases)?;
        #[cfg(feature = "wgpu")]
        if _is_new {
            for shown in &mut self.windows {
                if let Output::Gpu(screen) = &mut shown.output {
                    screen.reset();
                }
            }
        }
        self.shell.report(Report::Failed);
        Ok(())
    }
    fn start_at(&mut self, time: f64) {
        self.next_start = Some(self.next_start.map_or(time, |t| t.min(time)));
    }
    fn retry(&mut self, at: usize, time: f64) {
        self.windows[at].is_retrying = true;
        self.start_at(time);
    }
    /// Draws a window if it has changes and can have a frame now.
    fn turn_window(&mut self, at: usize) -> Result<(), AppError> {
        let shown = &mut self.windows[at];
        shown.is_retrying = false;
        if !shown.can_draw(self.shell.contents.get(shown.content)) {
            if shown.is_lost && !shown.size.contains(&0) {
                shown.show_again();
            }
            return Ok(());
        }
        let start = now();
        let is_urgent = std::mem::take(&mut shown.is_urgent);
        match shown.pace.start(start) {
            Start::Now => {}
            // The system is about to show the new size, with whatever is there.
            _ if is_urgent => {}
            Start::At(time) => {
                self.start_at(time);
                return Ok(());
            }
            Start::Later => return Ok(()),
        }
        shown.is_cloaked = shown.system.hook.handle().is_cloaked();
        if shown.is_cloaked {
            self.retry(at, start + LOOK);
            return Ok(());
        }
        if !self.shell.renderer.ready(&mut shown.canvas) {
            self.shell.report(Report::Busy);
            self.retry(at, start + RETRY);
            return Ok(());
        }
        self.shell.frames += 1;
        let frame = self.shell.frames;
        let counts = match self.draw(at)? {
            Ok(Drawn::Shown(counts)) => counts,
            Ok(Drawn::Nothing) => return Ok(()),
            Ok(Drawn::NoRoom) => {
                self.shell.report(Report::LeftOut);
                self.retry(at, start + RETRY);
                return Ok(());
            }
            Err(error) => {
                self.recover(error)?;
                self.retry(at, start + RETRY);
                return Ok(());
            }
        };
        let commit = now();
        let shown = &mut self.windows[at];
        #[cfg(feature = "devtools")]
        crate::trace::drawn(shown.content, shown.pace.interval());
        let refresh = shown.pace.refresh(start);
        shown.pace.drew(start);
        if let Some(clock) = &self.clock {
            clock.ask(interval(shown.monitor.as_ref()));
        }
        if let Some(policy) = &mut self.shell.adaptive {
            policy.frame(commit, shown.canvas.damage());
        }
        self.shell.report(Report::Frame {
            window: shown.number,
            frame,
            start,
            commit,
            end: now(),
            refresh,
            picture: shown.canvas.arrival(),
            input: shown.input.since.take(),
            counts,
        });
        Ok(())
    }
    fn turn(&mut self) -> Result<(), AppError> {
        self.next_start = None;
        for at in 0..self.windows.len() {
            self.turn_window(at)?;
            let shown = &mut self.windows[at];
            let is_hidden = shown.is_cloaked || shown.pace.is_unseen(now());
            let is_visible = !is_hidden && !shown.size.contains(&0);
            let window = self.shell.contents.get(shown.content);
            let renderer = &mut self.shell.renderer;
            (shown.access).update(&mut shown.canvas, window, renderer, is_visible);
        }
        #[cfg(feature = "wgpu")]
        self.shell.renderer.free_finished();
        let now = now();
        let mut next: Option<f64> = None;
        for shown in &mut self.windows {
            let window = self.shell.contents.get(shown.content);
            shown.input.keyboard.follow_caret(window, &shown.native);
            // A report or a frame of another window can have changed a value after the turn of
            // this one, or taken a movable from it.
            if shown.can_draw(window) && !shown.is_retrying {
                let start = match shown.pace.start(now) {
                    Start::Now => Some(now),
                    Start::At(time) => Some(time),
                    Start::Later => None,
                };
                next = [next, start].into_iter().flatten().min_by(f64::total_cmp);
            }
            if !shown.needs_frame(window) {
                // The input changed nothing.
                shown.input.since = None;
            }
        }
        if let Some(next) = next {
            self.start_at(next);
        }
        Ok(())
    }
    /// Releases all keys and the pointer after a panic of a listener.
    fn let_go(&mut self) {
        for shown in &mut self.windows {
            let window = self.shell.contents.get(shown.content);
            (shown.input).let_go_after_panic(window, &mut shown.system);
        }
    }
    fn fulfill(&mut self) -> bool {
        let mut any = false;
        for shown in &mut self.windows {
            any |= shown.fulfill(self.shell.contents.get(shown.content));
        }
        any
    }
}
impl Screens for State {
    fn shell(&mut self) -> &mut Shell {
        &mut self.shell
    }
    fn open(&mut self, event_loop: &ActiveEventLoop, opening: Opening) -> Result<(), AppError> {
        self.open(event_loop, opening)
    }
    fn place(&self, content: ContentId) -> Option<usize> {
        self.windows.iter().position(|w| w.content == content)
    }
    fn close(&mut self, at: usize) {
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        shown.input.focus(false, window, &mut shown.system);
        let shown = self.windows.remove(at);
        if let Some(drags) = &mut self.drags {
            // It only fails for a window that it does not know.
            drags.unregister(shown.native.id()).ok();
        }
        // The application can send its movables to another window here.
        self.shell.contents.0.close(shown.content);
    }
    fn native(&self, at: usize) -> &Window {
        &self.windows[at].native
    }
    fn position(&self, at: usize) -> Option<[f64; 2]> {
        let position = self.windows[at].native.outer_position().ok()?;
        Some([position.x, position.y].map(f64::from))
    }
    #[cfg(feature = "devtools")]
    fn is_hidden(&self, at: usize) -> bool {
        let shown = &self.windows[at];
        shown.is_cloaked || shown.size.contains(&0) || shown.pace.is_unseen(now())
    }
    #[cfg(feature = "devtools")]
    fn interval(&self, at: usize) -> f64 {
        self.windows[at].pace.interval()
    }
    #[cfg(feature = "devtools")]
    fn advance(&mut self, at: usize) {
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        (self.shell.renderer).frame_without_drawing(&mut shown.canvas, window);
    }
    #[cfg(feature = "devtools")]
    fn resized(&mut self, at: usize, size: PhysicalSize<u32>) {
        let id = self.windows[at].native.id();
        self.event(id, &WindowEvent::Resized(size));
    }
}
impl ApplicationHandler<Message> for State {
    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        self.empty_wake = matches!(cause, StartCause::WaitCancelled { .. });
        guarded(self, Self::let_go, |state| {
            crate::timer::set_now(time());
            state.shell.report(Report::Wake);
        });
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        guarded(self, Self::let_go, |state| state.start(event_loop));
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        self.empty_wake = false;
        guarded(self, Self::let_go, |state| {
            state.begin_in_loop();
            state.message(event_loop, message);
            state.finish_in_loop(event_loop);
        });
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        self.empty_wake = false;
        guarded(self, Self::let_go, |state| {
            state.begin_in_loop();
            state.event(id, &event);
            state.finish_in_loop(event_loop);
        });
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        self.empty_wake = false;
        if let DeviceEvent::MouseMotion { delta } = event {
            guarded(self, Self::let_go, |state| {
                let motion = MotionEvent {
                    delta: delta.into(),
                    time: now(),
                };
                for shown in &mut state.windows {
                    let window = state.shell.contents.get(shown.content);
                    shown.input.motion(window, motion);
                    shown.fulfill(window);
                }
            });
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        guarded(self, Self::let_go, |state| state.finish(event_loop));
        if self.empty_wake && !event_loop.exiting() {
            hook::wait_for_new_input(event_loop.control_flow());
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        guarded(self, Self::let_go, |state| {
            while !state.windows.is_empty() {
                state.close(0);
            }
        });
    }
}
impl State {
    fn start(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        life::start(self, event_loop);
    }
    /// winit does not tell the start of a turn while the system runs a loop of its own.
    fn begin_in_loop(&mut self) {
        if hook::is_in_loop() {
            crate::timer::set_now(time());
            self.shell.report(Report::Wake);
        }
    }
    /// It does not tell the end either, and forgets when to wake.
    fn finish_in_loop(&mut self, event_loop: &ActiveEventLoop) {
        if !hook::is_in_loop() {
            return;
        }
        self.finish(event_loop);
        let delay = match event_loop.control_flow() {
            ControlFlow::WaitUntil(end) => Some(end.saturating_duration_since(Instant::now())),
            _ => None,
        };
        // Any window can have the timer.
        if let Some(shown) = self.windows.first() {
            shown.system.hook.wake_after(delay);
        }
    }
    fn message(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        match message {
            // `about_to_wait` looks what changed.
            Message::Wake => {}
            Message::Gpu(result) => self.gpu_ready(event_loop, result),
            Message::Stop => event_loop.exit(),
            Message::Refresh(time) => {
                for shown in &mut self.windows {
                    shown.pace.called(time);
                }
            }
            Message::EndOfSession => {
                self.is_asked = true;
                app::request(app::Request::AskToQuit);
            }
            Message::Input(number, input, time) => {
                if let Some(shown) = self.windows.iter_mut().find(|w| w.number == number) {
                    let window = self.shell.contents.get(shown.content);
                    shown.input.test(window, input, time);
                }
            }
            Message::Accessibility(event) => {
                let mut windows = self.windows.iter_mut();
                if let Some(shown) = windows.find(|w| w.native.id() == event.window_id) {
                    let window = self.shell.contents.get(shown.content);
                    window.set_time(time());
                    (shown.access).request(window, &shown.native, &event.window_event);
                }
            }
        }
    }
    fn event(&mut self, id: WindowId, event: &WindowEvent) {
        let Some(at) = self.windows.iter().position(|w| w.native.id() == id) else {
            return;
        };
        self.shell.places.is_changed |=
            matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_));
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        window.set_time(time());
        shown.access.event(&shown.native, event);
        if is_drop(event, window) {
            self.shell.contents.0.drop_drag();
        }
        let window = self.shell.contents.get(shown.content);
        match event {
            // `finish` serves it.
            WindowEvent::CloseRequested => window.handle().request_close(),
            WindowEvent::Resized(size) => shown.resize(*size, shown.native.scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                shown.resize(shown.native.inner_size(), *scale_factor);
            }
            WindowEvent::RedrawRequested => shown.is_lost = true,
            _ => {}
        }
        if matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_)) {
            shown.follow_monitor();
        }
        // winit does not give the time of an event.
        (shown.input).event(
            window,
            &mut shown.system,
            event,
            shown.scale,
            || Some(now()),
        );
        if matches!(event, WindowEvent::Resized(_) | WindowEvent::Focused(_)) {
            shown.check_fullscreen(window);
        }
        shown.fulfill(window);
        let content = shown.content;
        self.follow_drag(content, event);
    }
    /// Does what the messages of `hook.rs` told.
    fn take_news(&mut self) {
        let news = hook::take_news();
        if news.settings {
            settings::changed();
            read_wheel();
        }
        if news.displays {
            for shown in &mut self.windows {
                // The rate can be another one for the same screen.
                shown.monitor = None;
                shown.follow_monitor();
            }
        }
    }
    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        self.take_news();
        for shown in (self.windows.iter_mut()).filter(|w| w.input.keyboard.is_active) {
            self.shell.contents.get(shown.content).set_time(time());
        }
        for shown in &mut self.windows {
            shown.turn_files(self.shell.contents.get(shown.content));
        }
        self.fulfill();
        life::serve(self, event_loop);
        let mut result = self.turn();
        // A binding or a mounted view can ask for something too, and the answer can change values.
        if result.is_ok() && (self.fulfill() | life::serve(self, event_loop)) {
            result = self.turn();
        }
        self.shell.check(event_loop, result);
        if std::mem::take(&mut self.is_asked) {
            hook::answer_end(event_loop.exiting());
        }
        let is_locked = |w: &Shown| w.input.capture.lock().is_active();
        let needs_motion = self.windows.iter().any(is_locked);
        if std::mem::replace(&mut self.hears_motion, needs_motion) != needs_motion {
            event_loop.listen_device_events(match needs_motion {
                true => DeviceEvents::WhenFocused,
                false => DeviceEvents::Never,
            });
        }
        // In a hidden window, no frame does it.
        let unseen = self.shell.unseen.turn(now());
        let idle = self
            .shell
            .adaptive
            .as_ref()
            .and_then(|policy| policy.deadline());
        let start = [self.next_start, unseen, idle].into_iter().flatten();
        let windows = self.windows.iter().map(|w| (&w.input, w.content));
        let contents = &mut self.shell.contents;
        sleep(event_loop, contents, windows, start.min_by(f64::total_cmp));
        life::wake_again(&self.shell);
        self.shell.report(Report::Sleep);
    }
}
