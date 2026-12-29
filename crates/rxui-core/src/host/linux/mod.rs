//! Windows on Linux, drawn with wgpu or the CPU.
//!
//! On Wayland, the CPU draws into shared memory, and the compositor copies what changed. A video
//! is then a surface of its own below the content, so a new picture draws nothing. A frame
//! callback says when the next frame can start, for wgpu too. See `pacing.rs`.
//!
//! On X11, the CPU draws the video as a part of the content, and a timer paces the frames.
mod card;
mod clipboard;
mod desktop;
mod display;
mod dmabuf;
mod drag;
#[cfg(feature = "wgpu")]
#[path = "../gpu.rs"]
pub(super) mod gpu;
#[cfg(feature = "wgpu")]
mod gpu_import;
mod open;
mod pacing;
mod planes;
mod pointer;
mod settings;
mod shm;
mod stage;
mod text_input;
mod x11;

use super::{
    Accessibility, AppError, ContentId, GraphicsError, Input, Message, Report, Shell, WindowCanvas,
    capture::{Lock, Native},
    drag::is_drop,
    graphics::AnyBackend,
    guarded,
    life::{self, Screens},
    sleep,
    surfaces::{NoSurface, Surfaces},
    time, video,
    video::{Maker, VideoStream},
};
use crate::{PointerLock, Rendering, Window as Content, app::Opening, clipboard as board};
use clipboard::Seats;
use desktop::{Desktop, X11Window};
use display::Display;
pub(super) use dmabuf::{Buffer, Importer};
pub use dmabuf::{Colors, Dmabuf, DmabufFormat, DmabufPlane, HardwarePicture, Matrix};
use drag::Router;
pub(super) use open::open;
use pacing::{Pace, Start};
use pointer::{News, WaylandWindow};
pub(super) use shm::Surface;
use stage::{Change, Stage};
use std::{cell::Cell, rc::Rc, sync::Arc};
use text_input::InputMethod;
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{DeviceEvent, DeviceId, Ime, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopBuilder},
    platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11},
    window::{Icon, Window, WindowId},
};

/// Seconds until the next try if the GPU or the compositor has no room for a frame.
const RETRY: f64 = 0.002;
/// Seconds until the next look for a motion that has to be there.
const MOTION_RETRY: f64 = 0.0005;

/// Seconds on the clock of the compositor.
pub fn now() -> f64 {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
}

/// Where the frames of a window go.
enum Output {
    Wayland {
        stage: Box<Stage>,
        surfaces: Surfaces,
    },
    X11(Box<x11::Sheet>),
    #[cfg(feature = "wgpu")]
    Gpu {
        screen: Box<gpu::Screen>,
        /// On Wayland.
        surface: Option<wayland_client::protocol::wl_surface::WlSurface>,
    },
}

/// The window for the state of focus, pointer and fullscreen.
enum System {
    Wayland(WaylandWindow),
    X11(X11Window),
}
impl System {
    fn is_fullscreen(&self) -> bool {
        match self {
            Self::Wayland(window) => window.native.fullscreen().is_some(),
            Self::X11(window) => window.is_fullscreen(),
        }
    }
    fn any(&mut self) -> &mut dyn Native {
        match self {
            Self::Wayland(window) => window,
            Self::X11(window) => window,
        }
    }
}
impl Native for System {
    fn lock(&mut self, is_inside: bool) -> Result<Lock, String> {
        self.any().lock(is_inside)
    }
    fn unlock(&mut self) {
        self.any().unlock();
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.any().set_cursor_visible(is_visible);
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        self.any().set_fullscreen(is_fullscreen);
    }
    fn drag(&mut self) -> Result<(), String> {
        self.any().drag()
    }
}

struct Shown {
    content: ContentId,
    canvas: WindowCanvas,
    /// Dropped before the window that it belongs to.
    access: Accessibility,
    /// The compositor mixes the content with what is below.
    is_transparent: bool,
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
    /// Only X11 tells it. On Wayland, callbacks stay away.
    is_hidden: bool,
    /// The last try had no room, and the next one has a time.
    is_retrying: bool,
    /// The window has a new state, which the compositor only shows after a commit.
    needs_commit: bool,
    input: Input,
    /// What the title bar was told, see [`life::color_title`].
    title_scheme: Option<crate::ColorScheme>,
}
impl Shown {
    fn can_draw(&self, window: &Content) -> bool {
        self.needs_frame(window) && !self.is_hidden && !self.size.contains(&0)
    }
    fn needs_frame(&self, window: &Content) -> bool {
        self.canvas.needs_frame(window) || self.canvas.size() != self.size
    }
    /// Whether more than a video in its own surface can have changed.
    fn needs_content(&self, window: &Content) -> bool {
        self.canvas.needs_content(window) || self.canvas.size() != self.size
    }
    /// X11 forgets the pixels of a window that it does not show, which includes the first frame.
    fn show_again(&mut self, window: &Content) {
        match &mut self.output {
            Output::Wayland { .. } => {}
            Output::X11(sheet) if !self.canvas.needs_frame(window) => {
                if let Err(error) = sheet.show_again() {
                    log::warn!("a window was not shown again: {error}");
                }
            }
            _ => self.canvas.start_again(),
        }
    }
    /// Does what the application asked for. Returns whether it asked for anything.
    fn fulfill(&mut self, window: &mut Content) -> bool {
        self.input.show_cursor(window, &self.native);
        if let Some(title) = window.take_title() {
            self.native.set_title(&title);
        }
        life::color_title(window, &self.native, &mut self.title_scheme);
        self.input.fulfill(window, &mut self.system, now())
    }
    /// Looks whether the window became fullscreen, or no longer is.
    fn check_fullscreen(&mut self, window: &mut Content) {
        let is_on = self.system.is_fullscreen();
        if window.known().is_fullscreen != is_on {
            (self.input).fullscreen_ended(is_on, window, &mut self.system, now());
        }
    }
    fn resize(&mut self, size: PhysicalSize<u32>, scale: f64) {
        (self.size, self.scale) = (size.into(), scale as f32);
        self.needs_commit = true;
    }
}

/// What a frame did.
enum Drawn {
    /// It went to the window system. The picture is one that did not go into the content.
    Shown(crate::FrameCounts, Option<video::Arrival>),
    Nothing,
    /// There was no memory or image for it.
    NoRoom,
}

/// Ends what the system could still call, which is nothing here.
pub(super) fn forget() {}

pub(super) struct State {
    pub shell: Shell,
    windows: Vec<Shown>,
    /// On Wayland.
    display: Option<Arc<Display>>,
    /// On Wayland.
    router: Option<Router>,
    /// On Wayland, if the compositor has one. winit serves that of X11.
    input_method: Option<InputMethod>,
    /// For the CPU on X11.
    x11: Option<x11::Connection>,
    /// On X11.
    desktop: Option<Rc<Desktop>>,
    /// Whether a window can get a video in a surface of its own. [`super::video()`] sets it.
    has_layers: Rc<Cell<bool>>,
    /// The surfaces of the windows are made for that.
    knows_layers: bool,
    /// winit got a motion, but our connection did not yet.
    waits_for_motion: bool,
    /// When a waiting change can be drawn, if nothing wakes the thread before.
    next_start: Option<f64>,
}
impl State {
    /// Changes what winit does by default.
    pub fn prepare(_: &mut EventLoopBuilder<Message>) {}
    pub fn new(shell: Shell, event_loop: &EventLoop<Message>) -> Result<Self, AppError> {
        let owner = event_loop.owned_display_handle();
        let display = Display::new(owner.clone()).transpose().map_err(|error| {
            log::error!("cannot use the Wayland connection: {error}");
            AppError::Unsupported
        })?;
        let x11 = if display.is_none() && shell.renderer.rendering() == Rendering::Cpu {
            Some(x11::Connection::new(owner).map_err(|_| AppError::Unsupported)?)
        } else {
            None
        };
        let desktop = match &display {
            Some(_) => None,
            None => Desktop::new()
                .inspect_err(|error| log::warn!("no connection to the window manager: {error}"))
                .ok(),
        };
        let seats = display.as_ref().and_then(Seats::new);
        crate::settings::on_first_use(settings::follow);
        board::set_clipboard(super::clipboard::Desktop::new(
            seats.map(|s| Box::new(s) as Box<dyn crate::edit::Clipboard>),
        ));
        Ok(Self {
            router: None,
            desktop: desktop.map(Rc::new),
            shell,
            windows: Vec::new(),
            input_method: display.as_ref().and_then(InputMethod::new),
            display,
            x11,
            has_layers: Rc::default(),
            knows_layers: false,
            waits_for_motion: false,
            next_start: None,
        })
    }
    /// Makes videos, which have a surface of their own if the CPU draws and the compositor can do
    /// it.
    pub fn video_maker(&mut self) -> Maker {
        #[cfg(feature = "wgpu")]
        if let Some(gpu) = self.shell.renderer.gpu() {
            // It also knows a later device.
            let importer = gpu.importer().clone();
            return Box::new(move |id, wake| {
                VideoStream::for_content(id, Importer::Gpu(importer.clone()), wake)
            });
        }
        let Some(display) = (self.display.clone()).filter(|display| display.layers.is_some())
        else {
            return Box::new(VideoStream::new);
        };
        let has_layers = self.has_layers.clone();
        Box::new(move |id, wake| {
            has_layers.set(true);
            // This can wait, so it is not left to the thread of the video.
            display.pictures();
            let importer = Importer::Wayland(display.clone());
            let display = display.clone();
            let create = Box::new(move |size| Surface::picture(&display, size));
            VideoStream::for_layers(id, create, importer, wake)
        })
    }
    /// The first video for a layer came while windows are open. Their surfaces cannot be
    /// transparent, so they need new ones.
    fn check_layers(&mut self) {
        if self.knows_layers == self.has_layers.get() {
            return;
        }
        self.knows_layers = true;
        for shown in &mut self.windows {
            if let Output::Wayland { surfaces, .. } = &mut shown.output {
                *surfaces = Surfaces::default();
                shown.canvas.start_again();
            }
        }
    }
    pub fn take_presented(&mut self) {
        let Some(display) = &self.display else { return };
        let mut events = display.dispatch();
        let presented = std::mem::take(&mut events.1.presented);
        let interval = events.1.interval;
        drop(events);
        for pace in self.windows.iter_mut().map(|w| &mut w.pace) {
            if let Some(interval) = interval {
                pace.set_interval(interval);
            }
        }
        for (frame, time) in presented {
            self.shell.report(Report::Presented { frame, time });
        }
    }
    fn open(&mut self, event_loop: &ActiveEventLoop, opening: Opening) -> Result<(), AppError> {
        self.check_layers();
        let options = opening.options.clone();
        let is_transparent = options.video.as_ref().is_some_and(|v| v.is_for_layers());
        // Otherwise the compositor leaves out what is below.
        let mut attributes =
            life::attributes(&self.shell, event_loop, &opening).with_transparent(is_transparent);
        // Both systems have the same field for it.
        if !self.shell.id.is_empty() {
            let id = self.shell.id.as_str();
            attributes = match self.display {
                Some(_) => WindowAttributesExtWayland::with_name(attributes, id, ""),
                None => WindowAttributesExtX11::with_name(attributes, id, id),
            };
        }
        if let Some(icon) = self.shell.icon.as_ref().filter(|_| self.display.is_none()) {
            let [width, height] = icon.size();
            match Icon::from_rgba(icon.straight_pixels(), width, height) {
                Ok(icon) => attributes = attributes.with_window_icon(Some(icon)),
                Err(error) => log::warn!("the icon cannot be used: {error}"),
            }
        }
        let native =
            (event_loop.create_window(attributes)).map_err(|e| AppError::Window(e.into()))?;
        let access = Accessibility::new(event_loop, &native, self.shell.proxy.clone());
        let native = Arc::new(native);
        // Weston routes a drag to the last data device bound by the client.
        // Bind after the first native window and the clipboard worker's seat.
        if self.display.is_some() && self.router.is_none() {
            self.router = Router::new(
                event_loop.owned_display_handle(),
                super::waker(self.shell.proxy.clone()),
            );
        }
        if let Some(router) = &mut self.router {
            router.add(&native);
        }
        let output = Self::output(
            self.display.as_ref(),
            self.x11.as_ref(),
            &mut self.shell.renderer.backend,
            &native,
        )?;
        let surface = (self.display.as_ref())
            .and_then(|display| Some((display.clone(), display.surface(&native)?)));
        let system = match surface {
            Some((display, surface)) => {
                System::Wayland(WaylandWindow::new(display, surface, native.clone()))
            }
            None => System::X11(X11Window::new(native.clone(), self.desktop.clone())),
        };
        let (size, scale) = (native.inner_size(), native.scale_factor());
        let logical = size.to_logical::<f32>(scale);
        let contents = &mut self.shell.contents;
        let logical = [logical.width, logical.height];
        let content = opening.open(&mut contents.0, logical, scale as f32);
        let window = contents.get(content);
        window.set_time(time());
        window.set_shortcuts(self.shell.has_shortcuts);
        let monitor = (native.current_monitor()).or_else(|| event_loop.primary_monitor());
        let rate = monitor.and_then(|monitor| monitor.refresh_rate_millihertz());
        let interval = 1e3 / f64::from(rate.filter(|rate| *rate > 0).unwrap_or(60_000));
        let mut shown = Shown {
            content,
            canvas: WindowCanvas::with_video(options.video),
            access,
            is_transparent,
            output,
            system,
            native,
            number: self.shell.opened,
            size: [0; 2],
            scale: 1.,
            pace: match self.display {
                Some(_) => Pace::with_callbacks(interval),
                None => Pace::with_timer(interval),
            },
            is_hidden: false,
            is_retrying: false,
            needs_commit: false,
            input: Input::new(false),
            title_scheme: None,
        };
        life::color_title(window, &shown.native, &mut shown.title_scheme);
        self.shell.opened += 1;
        shown.resize(size, scale);
        self.windows.push(shown);
        // The window appears with its content.
        self.turn_window(self.windows.len() - 1)?;
        self.windows[self.windows.len() - 1]
            .native
            .set_visible(true);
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
        event_loop: &ActiveEventLoop,
        backend: &mut AnyBackend,
    ) -> Result<(), AppError> {
        if backend.rendering() == Rendering::Cpu && self.display.is_none() && self.x11.is_none() {
            self.x11 = Some(
                x11::Connection::new(event_loop.owned_display_handle())
                    .map_err(|_| AppError::Unsupported)?,
            );
        }
        // Every window must be drawable before we release any current surface.
        let mut outputs = Vec::with_capacity(self.windows.len());
        for shown in &self.windows {
            let output = Self::output(
                self.display.as_ref(),
                self.x11.as_ref(),
                backend,
                &shown.native,
            )?;
            #[cfg(feature = "wgpu")]
            let output = {
                let mut output = output;
                if let (AnyBackend::Wgpu(gpu), Output::Gpu { screen, .. }) =
                    (&mut *backend, &mut output)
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
            shown.pace.replaced_output();
            shown.canvas.start_again();
        }
        Ok(())
    }
    fn output(
        display: Option<&Arc<Display>>,
        x11: Option<&x11::Connection>,
        _backend: &mut AnyBackend,
        native: &Arc<Window>,
    ) -> Result<Output, AppError> {
        let surface = display.and_then(|display| display.surface(native));
        #[cfg(feature = "wgpu")]
        if let AnyBackend::Wgpu(gpu) = _backend {
            let screen = gpu::Screen::new(gpu, native.clone()).map_err(GraphicsError::from)?;
            return Ok(Output::Gpu {
                screen: Box::new(screen),
                surface,
            });
        }
        if let (Some(display), Some(surface)) = (display, surface) {
            return Ok(Output::Wayland {
                stage: Box::new(Stage::new(display, surface)),
                surfaces: Surfaces::default(),
            });
        }
        let connection = x11.ok_or(AppError::Unsupported)?;
        Ok(Output::X11(Box::new(x11::Sheet::new(
            connection,
            native.clone(),
        )?)))
    }
    /// Draws the changes of a window and shows them, with a new picture of a video in its own
    /// surface.
    fn draw(&mut self, at: usize, frame: u64) -> Result<Result<Drawn, GraphicsError>, AppError> {
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        let needs_content = shown.needs_content(window);
        let (renderer, canvas) = (&mut self.shell.renderer, &mut shown.canvas);
        let (size, scale) = (shown.size, shown.scale);
        let drawn = match &mut shown.output {
            Output::Wayland { stage, surfaces } => {
                let display = self.display.as_ref().expect("it made the stage");
                let mut content = None;
                let mut counts = None;
                stage.free_returned();
                if needs_content {
                    // With an opaque region, this costs the compositor nothing.
                    let is_opaque = !self.knows_layers;
                    let create = |size| Surface::bgra(display, size, is_opaque);
                    let Some(image) =
                        (surfaces.take(size, create)).map_err(|NoSurface| AppError::NoSurface)?
                    else {
                        return Ok(Ok(Drawn::NoRoom));
                    };
                    let result = surfaces.draw(image, |target| {
                        renderer.draw(canvas, window, size, scale, target)
                    });
                    counts = match result {
                        Ok(counts) => counts,
                        Err(error) => return Ok(Err(error)),
                    };
                    if counts.is_some() && !canvas.damage().is_empty() {
                        content = Some(surfaces.share(image));
                    }
                }
                let follower = canvas.follower.as_mut();
                let spot = follower.as_ref().map(|f| f.spot());
                let picture = follower.and_then(|f| f.take());
                if content.is_none() && picture.is_none() {
                    return Ok(Ok(Drawn::Nothing));
                }
                let (picture, arrival) = picture.unzip();
                shown.native.pre_present_notify();
                if shown.is_transparent != spot.is_some() {
                    shown.is_transparent = spot.is_some();
                    shown.native.set_transparent(shown.is_transparent);
                }
                let change = Change {
                    content: content.map(|surface| (surface, canvas.damage())),
                    picture,
                    spot,
                    scale,
                    size: size.map(|v| (v as f32 / scale).round() as i32),
                    background: canvas.background(),
                };
                stage.show(change, frame);
                Drawn::Shown(counts.unwrap_or_default(), arrival)
            }
            Output::X11(sheet) => {
                let result = sheet.draw(size, |target| {
                    let counts = renderer.draw(canvas, window, size, scale, target)?;
                    Ok(counts.map(|counts| (counts, canvas.damage().to_vec())))
                });
                match result {
                    Ok(Some(counts)) if !canvas.damage().is_empty() => Drawn::Shown(counts, None),
                    Ok(_) => Drawn::Nothing,
                    Err(error) => return Ok(Err(error)),
                }
            }
            #[cfg(feature = "wgpu")]
            Output::Gpu { screen, surface } => {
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
                        if let (Some(display), Some(surface)) = (&self.display, surface) {
                            display.watch(surface, frame);
                        }
                        screen.present(renderer.gpu().expect("as above"), image);
                        Drawn::Shown(counts, None)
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
                if let Output::Gpu { screen, .. } = &mut shown.output {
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
    fn retry(&mut self, at: usize, start: f64) {
        self.windows[at].is_retrying = true;
        self.start_at(start + RETRY);
    }
    /// Draws a window if it has changes and can have a frame now.
    fn turn_window(&mut self, at: usize) -> Result<(), AppError> {
        let shown = &mut self.windows[at];
        shown.is_retrying = false;
        if !shown.can_draw(self.shell.contents.get(shown.content)) {
            return Ok(());
        }
        let start = now();
        match shown.pace.start(start) {
            Start::Now => {}
            Start::At(time) => {
                self.start_at(time);
                return Ok(());
            }
            Start::Later => return Ok(()),
        }
        if !self.shell.renderer.ready(&mut shown.canvas) {
            self.shell.report(Report::Busy);
            self.retry(at, start);
            return Ok(());
        }
        self.shell.frames += 1;
        let frame = self.shell.frames;
        let (counts, arrival) = match self.draw(at, frame)? {
            Ok(Drawn::Shown(counts, arrival)) => (counts, arrival),
            Ok(Drawn::Nothing) => return Ok(()),
            Ok(Drawn::NoRoom) => {
                self.shell.report(Report::LeftOut);
                self.retry(at, start);
                return Ok(());
            }
            Err(error) => {
                self.recover(error)?;
                self.retry(at, start);
                return Ok(());
            }
        };
        let commit = now();
        let shown = &mut self.windows[at];
        // winit answers this together with the frame callback.
        if self.display.is_some() {
            shown.native.request_redraw();
        }
        shown.needs_commit = false;
        #[cfg(feature = "devtools")]
        crate::trace::drawn(shown.content, shown.pace.interval());
        let refresh = shown.pace.refresh(start);
        shown.pace.drew(start);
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
            picture: arrival.or(shown.canvas.arrival()),
            input: shown.input.since.take(),
            counts,
        });
        Ok(())
    }
    fn turn(&mut self) -> Result<(), AppError> {
        self.next_start = None;
        self.check_layers();
        for at in 0..self.windows.len() {
            self.turn_window(at)?;
            let shown = &mut self.windows[at];
            let is_hidden = shown.is_hidden || shown.pace.is_unseen(now());
            let is_visible = !is_hidden && !shown.size.contains(&0);
            let window = self.shell.contents.get(shown.content);
            let renderer = &mut self.shell.renderer;
            (shown.access).update(&mut shown.canvas, window, renderer, is_visible);
        }
        // A decoder without a free buffer waits for this and sends nothing before.
        for shown in &mut self.windows {
            if let Output::Wayland { stage, .. } = &mut shown.output {
                stage.free_returned();
            }
        }
        #[cfg(feature = "wgpu")]
        self.shell.renderer.free_finished();
        let now = now();
        let mut next: Option<f64> = None;
        for shown in &mut self.windows {
            let window = self.shell.contents.get(shown.content);
            let keyboard = &mut shown.input.keyboard;
            match &shown.system {
                System::X11(_) => {
                    keyboard.follow_caret(window, &shown.native);
                }
                System::Wayland(own) => match &mut self.input_method {
                    Some(method) if method.is_in(&own.surface) => {
                        let proxy = &self.shell.proxy;
                        method.follow(keyboard, window, || super::waker(proxy.clone()));
                    }
                    _ => {
                        keyboard.check_composition(window);
                    }
                },
            }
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
            if shown.needs_commit && !shown.needs_frame(window) && !shown.pace.is_waiting() {
                shown.needs_commit = false;
                match &shown.output {
                    Output::Wayland { stage, .. } => stage.commit(),
                    #[cfg(feature = "wgpu")]
                    Output::Gpu {
                        surface: Some(surface),
                        ..
                    } => surface.commit(),
                    _ => {}
                }
            }
        }
        if let Some(next) = next {
            self.start_at(next);
        }
        Ok(())
    }
    /// Gives what our own mouse did to the window with the lock.
    fn take_pointer(&mut self) {
        let Some(display) = &self.display else { return };
        let news = std::mem::take(&mut display.dispatch().1.mouse.news);
        for news in news {
            self.pointer_news(news);
        }
    }
    /// Gives what our own input method wrote to its window. `until_key` stops where the next key
    /// belongs.
    fn take_texts(&mut self, until_key: bool) {
        let Some(method) = &mut self.input_method else {
            return;
        };
        while let Some((surface, step)) = method.next(until_key) {
            let is_its = |shown: &&mut Shown| matches!(&shown.system, System::Wayland(own) if own.surface == surface);
            let Some(shown) = self.windows.iter_mut().find(is_its) else {
                continue;
            };
            let window = self.shell.contents.get(shown.content);
            window.set_time(time());
            shown.input.since.get_or_insert_with(now);
            let keyboard = &mut shown.input.keyboard;
            match step {
                Some(step) => keyboard.step(window, step),
                None => keyboard.input_method(window, &Ime::Disabled),
            }
            shown.fulfill(window);
        }
    }
    /// Does the same on X11.
    fn take_motion(&mut self) {
        let is_confined = |w: &Shown| w.input.capture.lock() == PointerLock::Confined;
        let Some(desktop) = self.desktop.clone() else {
            return;
        };
        let mut found = false;
        // A listener can end the lock.
        while self.windows.iter().any(is_confined)
            && let Some(motion) = desktop.motion()
        {
            found = true;
            self.pointer_news(News::Motion(motion));
        }
        // The two connections can get the same motion one after the other.
        self.waits_for_motion = !found && self.windows.iter().any(is_confined);
    }
    fn pointer_news(&mut self, news: News) {
        for shown in &mut self.windows {
            let window = self.shell.contents.get(shown.content);
            let has = |number| matches!(&shown.system, System::Wayland(w) if w.has_lock(number));
            match news {
                News::Motion(event) => shown.input.motion(window, event),
                News::Locked(number) if has(number) => {
                    shown.input.lock_started(window, &mut shown.system);
                }
                News::Unlocked(number) if has(number) => {
                    shown.input.let_go(window, &mut shown.system);
                }
                _ => continue,
            }
            shown.fulfill(window);
        }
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
    fn window(&mut self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.native.id() == id)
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
        if let Some(router) = &mut self.router {
            router.remove(shown.native.id());
        }
        // The application can send its movables to another window here.
        self.shell.contents.0.close(shown.content);
    }
    fn native(&self, at: usize) -> &Window {
        &self.windows[at].native
    }
    fn position(&self, at: usize) -> Option<[f64; 2]> {
        match &self.windows[at].system {
            System::X11(window) => window.position(),
            System::Wayland(_) => None,
        }
    }
    #[cfg(feature = "devtools")]
    fn is_hidden(&self, at: usize) -> bool {
        let shown = &self.windows[at];
        shown.is_hidden || shown.size.contains(&0) || shown.pace.is_unseen(now())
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
    fn kept(&self, at: usize) -> Arc<Window> {
        self.windows[at].native.clone()
    }
}
impl ApplicationHandler<Message> for State {
    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        guarded(self, Self::let_go, |state| {
            crate::timer::set_now(time());
            state.shell.report(Report::Wake);
            state.take_presented();
            state.take_pointer();
            state.take_drag();
            if state.waits_for_motion {
                state.take_motion();
                state.waits_for_motion = false;
            }
        });
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        guarded(self, Self::let_go, |state| state.start(event_loop));
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        guarded(self, Self::let_go, |state| {
            state.message(event_loop, message)
        });
    }
    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        guarded(self, Self::let_go, |state| {
            state.event(id, &event);
        });
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        // This only wakes the thread, see `desktop.rs`. On Wayland, `new_events` looks.
        if let DeviceEvent::MouseMotion { .. } = event {
            guarded(self, Self::let_go, Self::take_motion);
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        guarded(self, Self::let_go, |state| state.finish(event_loop));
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
    fn message(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        match message {
            // `about_to_wait` looks what changed.
            Message::Wake => {}
            Message::Gpu(result) => self.gpu_ready(event_loop, result),
            Message::Stop => event_loop.exit(),
            #[cfg(feature = "hot-reload")]
            Message::HotReload(change) => {
                let shell = &mut self.shell;
                shell.patches.apply(change, &mut shell.contents);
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
        match event {
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => self.take_texts(true),
            // This is from the object of winit.
            WindowEvent::Ime(_) if self.display.is_some() => return,
            _ => {}
        }
        let Some(at) = self.window(id) else { return };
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
            // The compositor answered the last frame, or winit has a new state of the window.
            WindowEvent::RedrawRequested if self.display.is_none() => shown.show_again(window),
            WindowEvent::RedrawRequested => shown.needs_commit |= !shown.pace.called(now()),
            WindowEvent::Occluded(is_hidden) => shown.is_hidden = *is_hidden,
            _ => {}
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
    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        self.take_texts(false);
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
        if self.waits_for_motion {
            self.start_at(now() + MOTION_RETRY);
        }
        self.shell.check(event_loop, result);
        // In a hidden window, no frame does it.
        let unseen = self.shell.unseen.turn(now());
        let drag = self.router.as_ref().and_then(Router::wakes_at);
        let idle = self
            .shell
            .adaptive
            .as_ref()
            .and_then(|policy| policy.deadline());
        let start = [self.next_start, unseen, idle, drag].into_iter().flatten();
        let windows = self.windows.iter().map(|w| (&w.input, w.content));
        let contents = &mut self.shell.contents;
        sleep(event_loop, contents, windows, start.min_by(f64::total_cmp));
        life::wake_again(&self.shell);
        self.shell.report(Report::Sleep);
    }
}
