//! Windows on macOS, drawn with Metal or the CPU.
//!
//! A frame starts as late in a refresh as is safe, see `pacing.rs`. After a window has nothing to
//! draw for some refreshes, the display stops asking. It also stops for a window that nobody can
//! see.
//!
//! The CPU draws into surfaces, which the window server shows without a copy. A video is then a
//! layer of its own below the content, so a new picture draws nothing.
mod drag;
mod fullscreen;
mod hardware;
mod layer;
pub(super) mod notices;
mod pacing;
mod pasteboard;
mod stage;
mod surface;
#[cfg(test)]
mod tests;

use super::{
    Accessibility, Canvas, ContentId, Create, Graphics, GraphicsError, HostError, Input, Message,
    Refresh, Renderer, Report, Shell, WindowOptions,
    capture::{Lock, Native},
    drag::is_drop,
    guarded, sleep, time,
    video::{VideoStream, VideoWriter},
    waker,
};
use crate::{MotionEvent, Window, scene::VideoId};
use fullscreen::{Step, Watch};
pub use hardware::Source;
pub(super) use hardware::{Buffer, Importer};
pub use layer::now;
use layer::{Image, Layer};
use pacing::{Pace, Start};
use pasteboard::Pasteboard;
use std::sync::{Arc, Mutex};
pub(super) use surface::Surface;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{CursorGrabMode, Fullscreen, WindowId},
};

/// Refreshes without a change before the display stops asking. Starting again costs the wait for
/// a refresh, and a video often has a picture only for every second one.
const IDLE_REFRESHES: u32 = 8;

/// Creates what the first frame would create otherwise.
fn prepare(renderer: &mut Renderer) -> Result<(), GraphicsError> {
    if let Some(metal) = renderer.metal() {
        metal.prepare(layer::FORMAT)?;
    }
    Ok(())
}

/// The window for the state of focus, pointer and fullscreen.
struct System<'a>(&'a winit::window::Window);
impl Native for System<'_> {
    fn lock(&mut self, is_inside: bool) -> Result<Lock, String> {
        let failed = |error: winit::error::ExternalError| error.to_string();
        if !is_inside {
            // It would stay there, visible, and clicks would go to another window.
            let size = self.0.inner_size();
            let middle = PhysicalPosition::new(size.width / 2, size.height / 2);
            self.0.set_cursor_position(middle).map_err(failed)?;
        }
        let result = self.0.set_cursor_grab(CursorGrabMode::Locked);
        result.map_err(failed)?;
        Ok(Lock::Locked)
    }
    fn unlock(&mut self) {
        if let Err(error) = self.0.set_cursor_grab(CursorGrabMode::None) {
            log::error!("the pointer stays locked: {error}");
        }
    }
    fn set_cursor_visible(&mut self, is_visible: bool) {
        self.0.set_cursor_visible(is_visible);
    }
    fn set_fullscreen(&mut self, is_fullscreen: bool) {
        (self.0).set_fullscreen(is_fullscreen.then_some(Fullscreen::Borderless(None)));
    }
}

struct Shown {
    content: ContentId,
    canvas: Canvas,
    /// Dropped before the window that it belongs to.
    access: Accessibility,
    /// Dropped before the window that it belongs to.
    layer: Layer,
    /// Also dropped before it.
    fullscreen: Watch,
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
    input: Input,
}
impl Shown {
    fn needs_frame(&self, window: &Window) -> bool {
        self.canvas.needs_frame(window) || self.canvas.size() != self.size
    }
    /// Whether more than a video in its own layer can have changed.
    fn needs_content(&self, window: &Window) -> bool {
        self.canvas.needs_content(window) || self.canvas.size() != self.size
    }
    fn is_visible(&self) -> bool {
        self.layer.is_visible() && !self.size.contains(&0)
    }
    /// Does what the application asked for. Returns whether it asked for anything.
    fn fulfill(&mut self, window: &mut Window) -> bool {
        self.input.show_cursor(window, &self.native);
        let system = &mut System(&self.native);
        self.input.fulfill(window, system, now())
    }
    /// Follows changes of fullscreen, from the application or from the user.
    fn check_fullscreen(&mut self, window: &mut Window) {
        let now = now();
        let mut steps = self.fullscreen.take();
        if steps.is_empty() && self.input.capture.is_overdue(now) {
            log::warn!("the system did not tell the end of a change of fullscreen");
            steps.push(Step::Ended(self.native.fullscreen().is_some()));
        }
        for step in steps {
            match step {
                Step::Started => self.input.capture.fullscreen_started(now),
                Step::Ended(is_on) => {
                    let system = &mut System(&self.native);
                    self.input.fullscreen_ended(is_on, window, system, now);
                }
            }
        }
    }
    fn resize(&mut self, size: PhysicalSize<u32>, scale: f64) {
        (self.size, self.scale) = (size.into(), scale as f32);
        if !self.size.contains(&0) {
            self.layer.resize(self.size, self.scale);
        }
    }
}

pub(super) struct State {
    pub shell: Shell,
    windows: Vec<Shown>,
    /// Frame and time, from the thread of the system.
    presented: Arc<Mutex<Vec<(u64, f64)>>>,
    /// When a waiting change can be drawn, if the display does not call before.
    next_start: Option<f64>,
}
impl State {
    pub fn new(mut shell: Shell, _: &EventLoop<Message>) -> Result<Self, HostError> {
        prepare(&mut shell.renderer)?;
        Ok(Self {
            shell,
            windows: Vec::new(),
            presented: Arc::default(),
            next_start: None,
        })
    }
    /// Makes a video, which has a layer of its own if the CPU draws.
    pub fn video(
        &self,
        id: VideoId,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> (VideoStream, VideoWriter) {
        match self.shell.renderer.graphics() {
            Graphics::Metal => VideoStream::for_content(id, Importer::Metal, wake),
            Graphics::Cpu => {
                VideoStream::for_layers(id, Box::new(Surface::nv12), Importer::Layer, wake)
            }
        }
    }
    pub fn take_presented(&mut self) {
        let presented = std::mem::take(&mut *self.presented.lock().expect("lock poisoned"));
        for (frame, time) in presented {
            // Each window only knows its own frames.
            for pace in self.windows.iter_mut().map(|w| &mut w.pace) {
                pace.presented(frame, time);
            }
            self.shell.report(Report::Presented { frame, time });
        }
    }
    fn open(
        &mut self,
        event_loop: &ActiveEventLoop,
        options: WindowOptions,
        create: Create,
    ) -> Result<(), HostError> {
        let attributes = winit::window::Window::default_attributes()
            .with_title(options.title)
            .with_inner_size(LogicalSize::new(options.size[0], options.size[1]))
            .with_fullscreen((options.is_fullscreen).then_some(Fullscreen::Borderless(None)))
            .with_visible(false);
        let native = (event_loop.create_window(attributes)).map_err(HostError::Window)?;
        let access = Accessibility::new(event_loop, &native, self.shell.proxy.clone());
        let wake = waker(self.shell.proxy.clone());
        let layer = match self.shell.renderer.metal() {
            Some(metal) => Layer::metal(&native, metal.device(), wake)?,
            None => Layer::cpu(&native)?,
        };
        let (size, scale) = (native.inner_size(), native.scale_factor());
        let logical = size.to_logical::<f32>(scale);
        let contents = &mut self.shell.contents;
        let content = create(
            &mut contents.0,
            [logical.width, logical.height],
            scale as f32,
        );
        let window = contents.get(content);
        window.set_colors(options.background, &options.colors);
        window.set_clipboard(Pasteboard::general());
        let mut input = Input::new(true);
        if options.is_fullscreen {
            input.capture.fullscreen_started(now());
        }
        let mut shown = Shown {
            fullscreen: Watch::new(layer.window(), waker(self.shell.proxy.clone())),
            content,
            canvas: Canvas::with_video(options.video),
            access,
            layer,
            native,
            number: self.shell.opened,
            size: [0; 2],
            scale: 1.,
            pace: Pace::new(self.shell.renderer.graphics() == Graphics::Metal),
            refresh: None,
            idle: 0,
            input,
        };
        self.shell.opened += 1;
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
        self.shell.frames += 1;
        let frame = self.shell.frames;
        if let Some(Image::Drawable(drawable)) = image {
            let presented = self.presented.clone();
            drawable.on_presented(move |time| {
                let mut presented = presented.lock().expect("lock poisoned");
                presented.push((frame, time));
            });
        }
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        let (renderer, canvas, scale) = (&mut self.shell.renderer, &mut shown.canvas, shown.scale);
        let result = image.map_or(Ok(None), |image| {
            let layer = &mut shown.layer;
            layer.draw(image, |size, target| {
                renderer.draw(canvas, window, size, scale, target)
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
        let is_metal = self.shell.renderer.graphics() == Graphics::Metal;
        let is_new = counts.is_some() && (is_metal || !shown.canvas.damage().is_empty());
        let follower = shown.canvas.follower.as_mut();
        let spot = follower.as_ref().map(|f| f.spot());
        let video = follower.and_then(|f| f.take());
        if !is_new && video.is_none() {
            shown.pace.drew_nothing();
            shown.idle += 1;
            return Ok(false);
        }
        let (picture, arrival) = video.unzip();
        (shown.layer).show(image.filter(|_| is_new), spot, picture, shown.scale);
        let commit = now();
        let gpu_seconds = (self.shell.renderer.metal()).map_or(0., |metal| metal.gpu_seconds());
        shown.pace.drew(frame, start, commit, gpu_seconds);
        let (counts, picture) = (
            counts.unwrap_or_default(),
            arrival.or(shown.canvas.arrival()),
        );
        shown.idle = 0;
        let (window, input) = (shown.number, shown.input.since.take());
        let refresh = shown.refresh;
        self.shell.report(Report::Frame {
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
        if self.shell.renderer.recover(error, canvases)? {
            prepare(&mut self.shell.renderer)?;
            if let Some(metal) = self.shell.renderer.metal() {
                for shown in &mut self.windows {
                    shown.layer.set_device(metal.device());
                }
            }
        }
        self.shell.report(Report::Failed);
        Ok(())
    }
    /// Draws a window if it has changes and its refresh has room for a frame.
    fn turn_window(&mut self, at: usize) -> Result<(), HostError> {
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        let called = shown.layer.take_refresh();
        shown.refresh = called.or(shown.refresh);
        let left_out = called.is_some_and(|refresh| shown.pace.called(refresh));
        if !shown.needs_frame(window) {
            shown.idle += u32::from(called.is_some());
            return Ok(());
        }
        if left_out {
            self.shell.report(Report::LeftOut);
            return Ok(());
        }
        if !shown.is_visible() {
            return Ok(());
        }
        if let Start::At(time) = shown.pace.start(now()) {
            self.next_start = Some(self.next_start.map_or(time, |t| t.min(time)));
            return Ok(());
        }
        if !self.shell.renderer.ready(&mut shown.canvas) {
            // The next call tries again.
            self.shell.report(Report::Busy);
            return Ok(());
        }
        let mut image = None;
        if shown.needs_content(window) {
            image = shown.layer.take_image(shown.size)?;
            if image.is_none() {
                if shown.pace.no_image(now()) {
                    self.shell.report(Report::LeftOut);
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
            let shown = &mut self.windows[at];
            let is_visible = shown.is_visible();
            let window = self.shell.contents.get(shown.content);
            let renderer = &mut self.shell.renderer;
            (shown.access).update(&mut shown.canvas, window, renderer, is_visible);
        }
        self.shell.renderer.free_finished();
        // A frame of one window can change values that another one follows, or take a movable from
        // it.
        for shown in &mut self.windows {
            let window = self.shell.contents.get(shown.content);
            if (shown.input.keyboard).follow_caret(window, &shown.native) {
                shown.layer.discard_marked_text();
            }
            let visible = shown.is_visible();
            let needed = shown.needs_frame(window);
            if needed {
                shown.idle = 0;
            } else {
                // The input changed nothing.
                shown.input.since = None;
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
}
impl State {
    /// Releases all keys and the pointer after a panic of a listener.
    fn let_go(&mut self) {
        for shown in &mut self.windows {
            let system = &mut System(&shown.native);
            let window = self.shell.contents.get(shown.content);
            (shown.input).let_go_after_panic(window, system);
        }
    }
    fn close(&mut self, at: usize) {
        let shown = &mut self.windows[at];
        let system = &mut System(&shown.native);
        let window = self.shell.contents.get(shown.content);
        (shown.input).focus(false, window, system);
        let shown = self.windows.remove(at);
        // The application can send its movables to another window here.
        self.shell.contents.0.close(shown.content);
    }
    fn fulfill(&mut self) -> bool {
        let mut any = false;
        for shown in &mut self.windows {
            let window = self.shell.contents.get(shown.content);
            shown.check_fullscreen(window);
            any |= shown.fulfill(window);
        }
        any
    }
}
impl ApplicationHandler<Message> for State {
    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        crate::timer::set_now(time());
        self.shell.report(Report::Wake);
        self.take_presented();
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        guarded(self, Self::let_go, |state| state.start(event_loop));
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        guarded(self, Self::let_go, |state| {
            state.message(event_loop, message)
        });
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        guarded(self, Self::let_go, |state| {
            state.event(event_loop, id, &event);
        });
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            let motion = MotionEvent {
                delta: delta.into(),
                time: layer::event_time().unwrap_or_else(now),
            };
            guarded(self, Self::let_go, |state| {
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
        for (options, create) in std::mem::take(&mut self.shell.waiting) {
            let result = self.open(event_loop, options, create);
            self.shell.check(event_loop, result);
        }
    }
    fn message(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        match message {
            // `about_to_wait` looks what changed.
            Message::Wake => {}
            Message::Stop => event_loop.exit(),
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
    fn event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: &WindowEvent) {
        let Some(at) = self.windows.iter().position(|w| w.native.id() == id) else {
            return;
        };
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        window.set_time(time());
        shown.access.event(&shown.native, event);
        if is_drop(event, window) {
            self.shell.contents.0.drop_drag();
        }
        let window = self.shell.contents.get(shown.content);
        match event {
            WindowEvent::CloseRequested => {
                self.close(at);
                if self.windows.is_empty() {
                    event_loop.exit();
                }
                return;
            }
            WindowEvent::Resized(size) => shown.resize(*size, shown.native.scale_factor()),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                shown.resize(shown.native.inner_size(), *scale_factor);
            }
            // After `Occluded`, `about_to_wait` asks the system whether the window is visible.
            _ => (shown.input).event(
                window,
                &mut System(&shown.native),
                event,
                shown.scale,
                layer::event_time,
            ),
        }
        shown.fulfill(window);
        let content = shown.content;
        if let WindowEvent::CursorMoved { .. } = event {
            self.follow_drag(content);
        }
    }
    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        for shown in self
            .windows
            .iter_mut()
            .filter(|w| w.input.keyboard.is_active)
        {
            self.shell.contents.get(shown.content).set_time(time());
        }
        for shown in &mut self.windows {
            shown.turn_files(self.shell.contents.get(shown.content));
        }
        self.fulfill();
        let mut result = self.turn();
        // A binding or a mounted view can ask for something too, and the answer can change values.
        if result.is_ok() && self.fulfill() {
            result = self.turn();
        }
        self.shell.check(event_loop, result);
        // In a hidden window, no frame does it.
        let unseen = self.shell.unseen.turn(now());
        let start = [self.next_start, unseen].into_iter().flatten();
        let windows = self.windows.iter().map(|w| (&w.input, w.content));
        let contents = &mut self.shell.contents;
        sleep(event_loop, contents, windows, start.min_by(f64::total_cmp));
        self.shell.report(Report::Sleep);
    }
}
