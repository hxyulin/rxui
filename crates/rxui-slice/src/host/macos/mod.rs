//! Windows on macOS, drawn with Metal or the CPU.
//!
//! A frame starts as late in a refresh as is safe, see `pacing.rs`. After a window has nothing to
//! draw for some refreshes, the display stops asking. It also stops for a window that nobody can
//! see.
//!
//! The CPU draws into surfaces, which the window server shows without a copy. A video is then a
//! layer of its own below the content, so a new picture draws nothing.
mod layer;
mod pacing;
mod pasteboard;
mod stage;
mod surface;
#[cfg(test)]
mod tests;

use super::{
    Accessibility, Canvas, Create, Graphics, GraphicsError, HostError, Input, Message, Refresh,
    Renderer, Report, Shell, WindowOptions, sleep, time, video, video::Follower, waker,
};
pub use layer::now;
use layer::{Image, Layer};
use pacing::{Pace, Start};
use pasteboard::Pasteboard;
use std::sync::{Arc, Mutex};
pub(super) use surface::Surface;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Fullscreen, WindowId},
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

struct Shown {
    canvas: Canvas,
    /// Dropped before the window that it belongs to.
    access: Accessibility,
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
    input: Input,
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
    /// Creates the surfaces of a video, if it has a layer of its own.
    pub fn video_surfaces(&self) -> Option<video::Create> {
        match self.shell.renderer.graphics() {
            Graphics::Metal => None,
            Graphics::Cpu => Some(Box::new(Surface::nv12)),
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
        mut options: WindowOptions,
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
        let own_layer = options.video.take_if(|video| video.is_for_layers());
        let layer = match self.shell.renderer.metal() {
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
            access,
            video: own_layer.map(Follower::new),
            layer,
            native,
            number: self.shell.opened,
            size: [0; 2],
            scale: 1.,
            pace: Pace::new(self.shell.renderer.graphics() == Graphics::Metal),
            refresh: None,
            idle: 0,
            input: Input::default(),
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
        let (renderer, canvas, scale) = (&mut self.shell.renderer, &mut shown.canvas, shown.scale);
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
        let is_metal = self.shell.renderer.graphics() == Graphics::Metal;
        let is_new = counts.is_some() && (is_metal || !shown.canvas.damage().is_empty());
        let video = shown.video.as_mut().and_then(Follower::take);
        if !is_new && video.is_none() {
            shown.pace.drew_nothing();
            shown.idle += 1;
            return Ok(false);
        }
        let (surface, arrival) = video.unzip();
        (shown.layer).show(image.filter(|_| is_new), surface, shown.scale);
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
        let called = shown.layer.take_refresh();
        shown.refresh = called.or(shown.refresh);
        let left_out = called.is_some_and(|refresh| shown.pace.called(refresh));
        if !shown.needs_frame() {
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
        if shown.needs_content() {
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
            let renderer = &mut self.shell.renderer;
            (shown.access).update(&mut shown.canvas, renderer, is_visible);
        }
        // A frame of one window can change values that another one follows.
        for shown in &mut self.windows {
            (shown.input.keyboard).follow_caret(&shown.canvas.window, &shown.native);
            let visible = shown.is_visible();
            let needed = shown.needs_frame();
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
impl ApplicationHandler<Message> for State {
    fn new_events(&mut self, _: &ActiveEventLoop, _: StartCause) {
        self.shell.report(Report::Wake);
        self.take_presented();
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        for (options, create) in std::mem::take(&mut self.shell.waiting) {
            let result = self.open(event_loop, options, create);
            self.shell.check(event_loop, result);
        }
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        match message {
            // `about_to_wait` looks what changed.
            Message::Wake => {}
            Message::Stop => event_loop.exit(),
            Message::Input(number, input, time) => {
                if let Some(shown) = self.windows.iter_mut().find(|w| w.number == number) {
                    shown.input.test(&mut shown.canvas.window, input, time);
                }
            }
            Message::Accessibility(event) => {
                let mut windows = self.windows.iter_mut();
                if let Some(shown) = windows.find(|w| w.native.id() == event.window_id) {
                    shown.canvas.window.set_time(time());
                    let access = &mut shown.access;
                    access.request(&mut shown.canvas, &shown.native, &event.window_event);
                }
            }
        }
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(at) = self.windows.iter().position(|w| w.native.id() == id) else {
            return;
        };
        let shown = &mut self.windows[at];
        shown.canvas.window.set_time(time());
        shown.access.event(&shown.native, &event);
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
            // After `Occluded`, `about_to_wait` asks the system whether the window is visible.
            _ => (shown.input).event(
                &mut shown.canvas.window,
                &event,
                shown.scale,
                layer::event_time,
            ),
        }
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        for shown in self
            .windows
            .iter_mut()
            .filter(|w| w.input.keyboard.is_active)
        {
            shown.canvas.window.set_time(time());
        }
        let result = self.turn();
        self.shell.check(event_loop, result);
        let windows = self.windows.iter().map(|w| (&w.input, &w.canvas.window));
        sleep(event_loop, windows, self.next_start);
        self.shell.report(Report::Sleep);
    }
}
