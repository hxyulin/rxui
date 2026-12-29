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
pub(super) mod layer;
mod menu;
pub(super) mod notices;
mod open;
mod pacing;
mod pasteboard;
mod quit;
mod settings;
mod stage;
mod surface;
#[cfg(test)]
mod tests;
mod text_view;
mod wheel;

use super::{
    Accessibility, AppError, ContentId, GraphicsError, Input, Message, Refresh, Renderer, Report,
    Shell, WindowCanvas,
    capture::{Lock, Native},
    drag::is_drop,
    guarded,
    keyboard::SystemEdit,
    life::{self, Screens},
    places, sleep, time,
    video::{Maker, VideoStream},
    waker,
};
use crate::{
    MenuBar, MotionEvent, Rendering, Window,
    app::{self, Opening},
    clipboard,
    text_target::SystemText,
};
use fullscreen::{Step, Watch};
pub use hardware::HardwarePicture;
pub(super) use hardware::{Buffer, Importer};
pub use layer::now;
use layer::{Image, Layer};
use menu::{Choice, Menus};
use objc2::MainThreadMarker;
pub(super) use open::open;
use pacing::{Pace, Start};
use pasteboard::Pasteboard;
use std::sync::{Arc, Mutex};
pub(super) use surface::Surface;
use text_view::{Answers, Edit, TextView};
pub(super) use wheel::wheel_phase;
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopBuilder},
    platform::macos::EventLoopBuilderExtMacOS as _,
    window::{CursorGrabMode, Fullscreen, WindowId},
};

/// Keep a burst paced across short gaps. A video often has a picture only every second refresh.
const IDLE_REFRESHES: u32 = 8;

/// Ends what the system could still call.
pub(super) fn forget() {
    quit::remove();
    open::remove();
}
/// Creates what the first frame would create otherwise.
fn prepare(renderer: &mut Renderer) -> Result<(), GraphicsError> {
    if let Some(metal) = renderer.metal() {
        metal.prepare(layer::FORMAT)?;
    }
    Ok(())
}

impl Answers for SystemText {
    fn selection(&self) -> std::ops::Range<usize> {
        let (anchor, caret) = (self.state.anchor, self.state.caret);
        self.to_units(anchor.min(caret))..self.to_units(anchor.max(caret))
    }
    fn composition(&self) -> Option<std::ops::Range<usize>> {
        let range = self.state.composition.clone()?;
        Some(self.to_units(range.start)..self.to_units(range.end))
    }
    fn text(&self, range: std::ops::Range<usize>) -> Option<(String, std::ops::Range<usize>)> {
        let bytes = self.bytes(range);
        let start = self.state.start;
        let text = &self.state.text[bytes.start - start..bytes.end - start];
        let units = self.to_units(bytes.start)..self.to_units(bytes.end);
        (!text.is_empty()).then(|| (text.to_owned(), units))
    }
    fn rect(&self, range: std::ops::Range<usize>) -> [f64; 4] {
        self.rect(self.bytes(range)).map(f64::from)
    }
    fn position(&self, at: [f64; 2]) -> Option<usize> {
        let at = self.position(at.map(|v| v as f32))?;
        Some(self.to_units(at))
    }
    fn bytes(&self, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
        let start = self.position_of(range.start);
        start..self.position_of(range.end).max(start)
    }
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
    fn drag(&mut self) -> Result<(), String> {
        self.0.drag_window().map_err(|error| error.to_string())
    }
}

/// Of the frame, in the units of the desktop.
fn position(native: &winit::window::Window) -> Option<[f64; 2]> {
    let position = native.outer_position().ok()?;
    Some([position.x, position.y].map(|v| f64::from(v) / native.scale_factor()))
}

struct Shown {
    content: ContentId,
    canvas: WindowCanvas,
    /// Dropped before the window that it belongs to.
    access: Accessibility,
    /// Dropped before the window that it belongs to.
    text: TextView,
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
    /// Refreshes to wait for another frame before pausing the display link.
    remaining: u32,
    last_commit: f64,
    input: Input,
    /// What the title bar was told, see [`life::color_title`].
    title_scheme: Option<crate::ColorScheme>,
}
impl Shown {
    fn needs_frame(&self, window: &Window) -> bool {
        self.canvas.needs_frame(window) || self.canvas.size() != self.size
    }
    /// Whether more than a video in its own layer can have changed.
    fn needs_content(&self, window: &Window) -> bool {
        self.canvas.needs_content(window) || self.canvas.size() != self.size
    }
    /// Tells the system what the text with the focus is now.
    fn tell_text(&self, window: &Window) {
        let known = window.system_text();
        self.text
            .set(known.map(|known| Box::new(known) as Box<dyn Answers>));
    }
    /// Does what the system changes in the text with the focus.
    fn edit_text(&mut self, window: &mut Window) {
        for edit in self.text.take_edits() {
            let edit = match edit {
                Edit::Insert(range, text) => SystemEdit::Insert(range, text),
                Edit::ComposeAt(range) => SystemEdit::ComposeAt(range),
            };
            self.input.keyboard.edit(window, edit);
        }
    }
    fn is_visible(&self) -> bool {
        self.layer.is_visible() && !self.size.contains(&0)
    }
    /// Does what the application asked for. Returns whether it asked for anything.
    fn fulfill(&mut self, window: &mut Window) -> bool {
        self.input.show_cursor(window, &self.native);
        if let Some(title) = window.take_title() {
            self.native.set_title(&title);
        }
        life::color_title(window, &self.native, &mut self.title_scheme);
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
    mtm: MainThreadMarker,
    menus: Menus,
}
impl State {
    /// Changes what winit does by default.
    pub fn prepare(builder: &mut EventLoopBuilder<Message>) {
        // Its "Quit" ends the process without a question.
        builder.with_default_menu(false);
    }
    pub fn new(mut shell: Shell, _: &EventLoop<Message>) -> Result<Self, AppError> {
        prepare(&mut shell.renderer)?;
        clipboard::set_clipboard(super::clipboard::Desktop::new(Some(Box::new(
            Pasteboard::general(),
        ))));
        let mtm = MainThreadMarker::new().ok_or(AppError::Unsupported)?;
        crate::settings::on_first_use(settings::follow);
        let wake = waker(shell.proxy.clone());
        let ask = wake.clone();
        let can_ask = quit::install(mtm, move || {
            app::request(app::Request::AskToQuit);
            ask();
        });
        if !can_ask {
            log::warn!("the Dock and the end of a session quit without a question");
        }
        Ok(Self {
            mtm,
            menus: Menus::new(mtm, wake),
            shell,
            windows: Vec::new(),
            presented: Arc::default(),
            next_start: None,
        })
    }
    pub(super) fn has_rounds(&self) -> bool {
        self.windows.iter().any(|window| window.canvas.has_rounds())
    }
    pub(super) fn has_video(&self) -> bool {
        self.windows.iter().any(|window| window.canvas.has_video())
    }
    pub(super) fn replace_outputs(
        &mut self,
        _: &ActiveEventLoop,
        backend: &mut super::graphics::AnyBackend,
    ) -> Result<(), AppError> {
        use super::graphics::AnyBackend;
        let device = match backend {
            AnyBackend::Metal(metal) => Some(&**metal.device()),
            AnyBackend::Cpu(_) => None,
        };
        for shown in &mut self.windows {
            shown.layer.replace(device, waker(self.shell.proxy.clone()));
            if !shown.size.contains(&0) {
                shown.layer.resize(shown.size, shown.scale);
            }
            shown.canvas.start_again();
            shown.pace = Pace::new(device.is_some());
            shown.refresh = None;
            shown.remaining = 0;
        }
        Ok(())
    }
    /// Makes videos, which have a layer of their own if the CPU draws.
    pub fn video_maker(&mut self) -> Maker {
        let rendering = self.shell.renderer.rendering();
        Box::new(move |id, wake| match rendering {
            Rendering::Gpu => VideoStream::for_content(id, Importer::Metal, wake),
            _ => VideoStream::for_layers(id, Box::new(Surface::nv12), Importer::Layer, wake),
        })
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
    fn open(&mut self, event_loop: &ActiveEventLoop, opening: Opening) -> Result<(), AppError> {
        let attributes = life::attributes(&self.shell, event_loop, &opening);
        let options = opening.options.clone();
        let chosen = attributes.position;
        let is_free = !options.is_fullscreen && !attributes.maximized;
        let native =
            (event_loop.create_window(attributes)).map_err(|e| AppError::Window(e.into()))?;
        if is_free {
            // winit opens the content there, and not the frame. Without a place, it takes the middle.
            let place = chosen.or_else(|| {
                let others = (self.windows.iter()).filter_map(|shown| position(&shown.native));
                let others: Vec<_> = others.collect();
                Some(places::desktop(places::beside(position(&native)?, &others)))
            });
            if let Some(place) = place {
                native.set_outer_position(place);
            }
        }
        // The class of the adapter comes below this one.
        let text = TextView::new(layer::view(&native)?, waker(self.shell.proxy.clone()));
        let access = Accessibility::new(event_loop, &native, self.shell.proxy.clone());
        let wake = waker(self.shell.proxy.clone());
        let layer = match self.shell.renderer.metal() {
            Some(metal) => Layer::metal(&native, metal.device(), wake)?,
            None => Layer::cpu(&native)?,
        };
        let (size, scale) = (native.inner_size(), native.scale_factor());
        let logical = size.to_logical::<f32>(scale);
        let contents = &mut self.shell.contents;
        let logical = [logical.width, logical.height];
        let content = opening.open(&mut contents.0, logical, scale as f32);
        let window = contents.get(content);
        window.set_time(time());
        window.set_shortcuts(self.shell.has_shortcuts);
        let mut input = Input::new(true);
        if options.is_fullscreen {
            input.capture.fullscreen_started(now());
        }
        let mut shown = Shown {
            fullscreen: Watch::new(layer.window(), waker(self.shell.proxy.clone())),
            content,
            canvas: WindowCanvas::with_video(options.video),
            access,
            text,
            layer,
            native,
            number: self.shell.opened,
            size: [0; 2],
            scale: 1.,
            pace: Pace::new(self.shell.renderer.rendering() == Rendering::Gpu),
            refresh: None,
            remaining: 0,
            last_commit: f64::NEG_INFINITY,
            input,
            title_scheme: None,
        };
        life::color_title(window, &shown.native, &mut shown.title_scheme);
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
    fn draw(&mut self, at: usize, image: Option<&Image>) -> Result<bool, AppError> {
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
        #[cfg(feature = "devtools")]
        if counts.is_some() {
            let interval = shown.pace.interval();
            crate::trace::drawn(window.identity, interval);
        }
        if counts.is_some() {
            shown.layer.set_background(shown.canvas.background());
        }
        let is_metal = self.shell.renderer.rendering() == Rendering::Gpu;
        let is_new = counts.is_some() && (is_metal || !shown.canvas.damage().is_empty());
        let follower = shown.canvas.follower.as_mut();
        let spot = follower.as_ref().map(|f| f.spot());
        let video = follower.and_then(|f| f.take());
        if !is_new && video.is_none() {
            shown.pace.drew_nothing();
            shown.remaining = shown.remaining.saturating_sub(1);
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
        // Keep pacing continuous updates and video across short gaps. An isolated
        // change (such as a caret blink) needs no further display callbacks.
        shown.remaining = if commit - shown.last_commit < 0.125 || shown.canvas.has_video() {
            IDLE_REFRESHES
        } else {
            0
        };
        shown.last_commit = commit;
        let (window, input) = (shown.number, shown.input.since.take());
        let refresh = shown.refresh;
        if let Some(policy) = &mut self.shell.adaptive {
            policy.frame(commit, shown.canvas.damage());
        }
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
    fn recover(&mut self, error: GraphicsError) -> Result<(), AppError> {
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
    fn turn_window(&mut self, at: usize) -> Result<(), AppError> {
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        let called = shown.layer.take_refresh();
        shown.refresh = called.or(shown.refresh);
        let left_out = called.is_some_and(|refresh| shown.pace.called(refresh));
        if !shown.needs_frame(window) {
            if called.is_some() {
                shown.remaining = shown.remaining.saturating_sub(1);
            }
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
    fn turn(&mut self) -> Result<(), AppError> {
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
                shown.text.forget_composition();
            }
            shown.tell_text(window);
            let visible = shown.is_visible();
            let needed = shown.needs_frame(window);
            if !needed {
                // The input changed nothing.
                shown.input.since = None;
            }
            let running = visible && (needed || shown.remaining > 0);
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
        let system = &mut System(&shown.native);
        let window = self.shell.contents.get(shown.content);
        (shown.input).focus(false, window, system);
        let shown = self.windows.remove(at);
        // The application can send its movables to another window here.
        self.shell.contents.0.close(shown.content);
    }
    fn native(&self, at: usize) -> &winit::window::Window {
        &self.windows[at].native
    }
    fn position(&self, at: usize) -> Option<[f64; 2]> {
        position(&self.windows[at].native)
    }
    #[cfg(feature = "devtools")]
    fn is_hidden(&self, at: usize) -> bool {
        !self.windows[at].is_visible()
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
    fn end(&mut self, event_loop: &ActiveEventLoop) {
        if quit::is_waiting() {
            quit::answer(self.mtm, true);
        } else {
            event_loop.exit();
        }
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
    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        guarded(self, Self::let_go, |state| {
            state.event(id, &event);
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
    /// Does what the user chose in the menus, and shows new ones.
    fn serve_menus(&mut self) {
        for choice in self.menus.take_chosen() {
            let mut windows = self.windows.iter().filter(|w| w.input.keyboard.is_active);
            let window = windows.next().map(|w| w.content);
            let window = window.map(|id| self.shell.contents.get(id));
            match (choice, window) {
                (Choice::Quit, _) => app::request(app::Request::AskToQuit),
                (Choice::Role(role), Some(window)) => window.choose_role(role),
                (Choice::Role(_), None) => {}
                (Choice::Item(item), Some(window)) => {
                    window.set_time(time());
                    window.choose_item(&item);
                }
                (Choice::Item(item), None) => item.run(),
            }
        }
        if let Some(menus) = crate::menu::take_new() {
            self.menus.show(&menus, self.shell.has_shortcuts);
        }
    }
    pub(super) fn listen_for_documents(&self) -> Result<(), AppError> {
        open::install(self.mtm, self.shell.proxy.clone())
            .then_some(())
            .ok_or_else(|| {
                AppError::EventLoop("could not install the Finder document handler".into())
            })
    }
    fn documents(&mut self, files: Vec<std::path::PathBuf>) {
        if self.shell.life.is_over {
            return;
        }
        if self.shell.start.is_some() {
            self.shell.pending_files.push(files);
        } else if let Some(open) = &mut self.shell.open_files {
            self.shell.root.update(|(), cx| open(files, cx));
        }
    }
    fn start(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
        crate::menu::show_natively();
        self.menus
            .show(&MenuBar::standard(), self.shell.has_shortcuts);
        life::start(self, event_loop);
        for files in std::mem::take(&mut self.shell.pending_files) {
            self.documents(files);
        }
    }
    fn message(&mut self, event_loop: &ActiveEventLoop, message: Message) {
        match message {
            // `about_to_wait` looks what changed.
            Message::Wake => {}
            Message::OpenFiles(files) => self.documents(files),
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
        let Some(at) = self.windows.iter().position(|w| w.native.id() == id) else {
            return;
        };
        self.shell.places.is_changed |=
            matches!(event, WindowEvent::Moved(_) | WindowEvent::Resized(_));
        let shown = &mut self.windows[at];
        let window = self.shell.contents.get(shown.content);
        window.set_time(time());
        shown.edit_text(window);
        if let WindowEvent::KeyboardInput { event: key, .. } = event
            && key.state.is_pressed()
            && shown.text.keeps_key(key.repeat)
        {
            return;
        }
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
            // The colors of the system change with it.
            WindowEvent::ThemeChanged(_) => crate::settings::set_system(settings::read()),
            // After `Occluded`, `about_to_wait` asks the system whether the window is visible.
            _ => (shown.input).event(
                window,
                &mut System(&shown.native),
                event,
                shown.scale,
                layer::event_time,
            ),
        }
        if let WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) = event {
            // The system can ask before the next frame.
            shown.tell_text(window);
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
            let window = self.shell.contents.get(shown.content);
            shown.edit_text(window);
            shown.turn_files(window);
        }
        self.serve_menus();
        self.fulfill();
        life::serve(self, event_loop);
        if quit::is_waiting() && !self.shell.life.is_over && !app::has_requests() {
            // A view refused.
            quit::answer(self.mtm, false);
        }
        let mut result = self.turn();
        // A binding or a mounted view can ask for something too, and the answer can change values.
        if result.is_ok() && (self.fulfill() | life::serve(self, event_loop)) {
            result = self.turn();
        }
        self.shell.check(event_loop, result);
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
        self.serve_menus();
        life::wake_again(&self.shell);
        self.shell.report(Report::Sleep);
    }
}
