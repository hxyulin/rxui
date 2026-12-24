use crate::{
    Callback, CloseResponse, ErrorAction, Handler, PrepareAction, RedrawMode, RunError,
    SurfaceSettings, UnknownWindow, WindowContext, WindowError,
    display_link::DisplayLink,
    scheduler::{Messages, Schedule},
};
use rxui_draw::{FrameError, GpuEvent, GraphicsContext, wgpu};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};
use winit::{
    application::ApplicationHandler,
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    window::{WindowAttributes, WindowId},
};

/// Exit and retry settings of a [`Runner`].
///
/// By default the runner exits with its last window and retries a frame after 16 ms. After
/// 3 lost surfaces in a row, the delay grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunnerOptions {
    /// Exit when the last window closes. Default `true`. Nothing happens before a first window.
    pub exit_on_last_window: bool,
    /// Time before a frame is tried again. Default 16 ms; must not be zero.
    pub retry_delay: Duration,
    /// Surface losses in a row that are retried after `retry_delay`. Default 3; must not be zero.
    ///
    /// Further losses wait longer each time, up to one second or `retry_delay`, whichever is
    /// longer. The runner never stops retrying.
    pub maximum_consecutive_surface_recoveries: u32,
}
impl Default for RunnerOptions {
    fn default() -> Self {
        Self {
            exit_on_last_window: true,
            retry_delay: Duration::from_millis(16),
            maximum_consecutive_surface_recoveries: 3,
        }
    }
}
impl RunnerOptions {
    /// Checks the retry delay and recovery count. [`Runner::run`] calls it.
    ///
    /// # Errors
    ///
    /// Returns [`RunError::InvalidOptions`] if either is zero or the delay is too long for the
    /// system clock.
    pub fn validate(&self) -> Result<(), RunError> {
        if self.retry_delay.is_zero()
            || Instant::now().checked_add(self.retry_delay).is_none()
            || self.maximum_consecutive_surface_recoveries == 0
        {
            Err(RunError::InvalidOptions)
        } else {
            Ok(())
        }
    }
}

struct ManagedWindow {
    /// Paces frames that follow each other, where the platform needs it.
    /// Declared first so that it stops before the window closes.
    display: Option<DisplayLink>,
    fullscreen: crate::fullscreen::Requests,
    context: WindowContext,
    schedule: Schedule,
    closing: bool,
    was_eligible: bool,
    recovering: bool,
    /// The surface shows the last submitted frame.
    presented: bool,
    trace: Option<crate::trace::FrameTrace>,
}
enum Operation {
    Created(WindowId),
    Show(WindowId),
    Close(WindowId),
}
struct State {
    windows: HashMap<WindowId, ManagedWindow>,
    operations: VecDeque<Operation>,
    graphics: Option<GraphicsContext>,
    /// Device being created on another thread for the first window.
    pending_graphics: Option<PendingGraphics>,
    graphics_invalidated: bool,
    active: bool,
    had_window: bool,
    options: RunnerOptions,
}
impl State {
    fn register(&mut self, context: WindowContext) -> Result<WindowId, WindowError> {
        let id = context.window().id();
        if self.windows.contains_key(&id) {
            return Err(WindowError::AlreadyManaged(id));
        }
        // Only vsync has a queue to keep short.
        let display = matches!(
            context
                .settings()
                .surface_options(Default::default())
                .present_mode,
            wgpu::PresentMode::Fifo | wgpu::PresentMode::AutoVsync
        )
        .then(|| DisplayLink::new(context.window()))
        .flatten();
        self.windows.insert(
            id,
            ManagedWindow {
                display,
                fullscreen: crate::fullscreen::Requests::new(context.window()),
                was_eligible: context.can_present(),
                recovering: false,
                presented: false,
                trace: crate::trace::FrameTrace::from_env(),
                context,
                schedule: Schedule::default(),
                closing: false,
            },
        );
        self.had_window = true;
        self.operations.push_back(Operation::Created(id));
        Ok(id)
    }
    /// The device of new windows, unless its thread is still running.
    fn available_graphics(&mut self) -> Option<&GraphicsContext> {
        if matches!(&self.pending_graphics, Some(PendingGraphics::Starting(t)) if t.is_finished()) {
            let pending = self.pending_graphics.take();
            self.pending_graphics = pending
                .and_then(PendingGraphics::finish)
                .map(PendingGraphics::Ready);
        }
        self.graphics.as_ref().or(match &self.pending_graphics {
            Some(PendingGraphics::Ready(graphics)) => Some(graphics),
            _ => None,
        })
    }
    fn get_mut(&mut self, id: WindowId) -> Result<&mut ManagedWindow, UnknownWindow> {
        self.windows
            .get_mut(&id)
            .filter(|w| !w.closing)
            .ok_or(UnknownWindow(id))
    }
}

/// A device created on its own thread while the platform launches the application.
enum PendingGraphics {
    Starting(std::thread::JoinHandle<Option<GraphicsContext>>),
    /// [`AppContext::graphics`] took it from the thread; no window uses it yet.
    Ready(GraphicsContext),
}
impl PendingGraphics {
    /// Only macOS starts early: every Metal device can present to any window, so
    /// choosing one needs no surface. Elsewhere the first surface selects the adapter.
    fn start() -> Option<Self> {
        if !cfg!(target_os = "macos") {
            return None;
        }
        std::thread::Builder::new()
            .name("rxui-graphics".into())
            .spawn(|| pollster::block_on(GraphicsContext::headless()).ok())
            .ok()
            .map(Self::Starting)
    }
    fn finish(self) -> Option<GraphicsContext> {
        match self {
            Self::Starting(thread) => thread.join().ok().flatten(),
            Self::Ready(graphics) => Some(graphics),
        }
    }
}

/// Operations on windows and the event loop, passed to [`Handler`] methods.
///
/// New windows and closed windows are reported after the current method returns, so a
/// handler is never called from within itself. A window queued for closing disappears from
/// lookups at once and draws no more frames.
pub struct AppContext<'a, Message: 'static> {
    event_loop: &'a ActiveEventLoop,
    proxy: &'a EventLoopProxy<Message>,
    state: &'a mut State,
}
impl<Message: 'static> AppContext<'_, Message> {
    /// The device of new windows, if it exists by now. Does not wait for it.
    ///
    /// On macOS the runner creates the device while the application launches, so it is
    /// usually there before the first window. Work that needs only the device can then start
    /// while the window opens. Compare it with the window's own device in
    /// [`Handler::window_created`]: a window that cannot use this one gets another. The device
    /// may be lost; see [`GraphicsContext::is_device_lost`].
    pub fn graphics(&mut self) -> Option<&GraphicsContext> {
        self.state.available_graphics()
    }
    /// Creates a window, shown when it is ready if `attributes` make it visible.
    ///
    /// [`Handler::window_created`] runs after the current method returns, while the window is
    /// still hidden. On macOS and Windows the first frame is drawn before the window appears.
    ///
    /// The first window waits for the GPU device; later windows share it. To control how the
    /// device is created, build a [`WindowContext`] and pass it to [`Self::adopt_window`].
    ///
    /// # Errors
    ///
    /// Returns [`WindowError::Inactive`] outside of an active application,
    /// [`WindowError::DeviceUnavailable`] after the device was lost, or the window system's or
    /// GPU's error.
    pub fn create_window(
        &mut self,
        mut attributes: WindowAttributes,
        settings: SurfaceSettings,
    ) -> Result<WindowId, WindowError> {
        if !self.state.active || self.event_loop.exiting() {
            return Err(WindowError::Inactive);
        }
        if self.state.graphics_invalidated
            || self
                .state
                .graphics
                .as_ref()
                .is_some_and(GraphicsContext::is_device_lost)
        {
            return Err(WindowError::DeviceUnavailable);
        }
        let visible = attributes.visible;
        attributes.visible = false;
        let window = Arc::new(self.event_loop.create_window(attributes)?);
        let mut context = if let Some(graphics) = &self.state.graphics {
            WindowContext::with_graphics(graphics, window, settings)?
        } else if let Some(context) = (self.state.pending_graphics.take())
            .and_then(PendingGraphics::finish)
            // A device that cannot present here falls through to surface-first selection.
            .and_then(|g| WindowContext::with_graphics(&g, window.clone(), settings).ok())
        {
            self.state.graphics = Some(context.graphics().clone());
            context
        } else {
            let context = pollster::block_on(WindowContext::with_display(
                window,
                settings,
                self.event_loop.owned_display_handle(),
            ))?;
            self.state.graphics = Some(context.graphics().clone());
            context
        };
        context.defer_show = true;
        context.set_visible(visible);
        self.state.register(context)
    }
    /// Manages a window the application created, keeping its device and visibility.
    ///
    /// # Errors
    ///
    /// Returns [`WindowError::Inactive`] outside of an active application and
    /// [`WindowError::AlreadyManaged`] for a window that is already registered.
    pub fn adopt_window(&mut self, mut window: WindowContext) -> Result<WindowId, WindowError> {
        if !self.state.active || self.event_loop.exiting() {
            return Err(WindowError::Inactive);
        }
        if self.state.windows.contains_key(&window.window().id()) {
            return Err(WindowError::AlreadyManaged(window.window().id()));
        }
        window.resume()?;
        let graphics = window.graphics().clone();
        let id = self.state.register(window)?;
        if self.state.graphics.is_none() {
            self.state.graphics = Some(graphics);
        }
        Ok(id)
    }
    /// Looks up a registered window not queued for close.
    pub fn window(&self, id: WindowId) -> Option<&WindowContext> {
        self.state
            .windows
            .get(&id)
            .filter(|w| !w.closing)
            .map(|w| &w.context)
    }
    /// Changes managed settings/visibility/lifecycle between frames.
    pub fn window_mut(&mut self, id: WindowId) -> Option<&mut WindowContext> {
        self.state
            .windows
            .get_mut(&id)
            .filter(|w| !w.closing)
            .map(|w| &mut w.context)
    }
    /// Shows or hides a window. On macOS and Windows a window is drawn before it
    /// appears, after the current callback returns, like a new window.
    pub fn set_visible(&mut self, id: WindowId, visible: bool) -> Result<(), UnknownWindow> {
        let context = &mut self.state.get_mut(id)?.context;
        let appears = visible && !context.is_shown();
        context.defer_show |= appears;
        context.set_visible(visible);
        if appears {
            self.state.operations.push_back(Operation::Show(id));
        }
        Ok(())
    }
    /// Covers the window's monitor, or returns to the state before.
    ///
    /// Prefer this to winit's own method. While macOS animates a window into or out of
    /// fullscreen, it waits with the last request until the animation has ended.
    pub fn set_fullscreen(&mut self, id: WindowId, fullscreen: bool) -> Result<(), UnknownWindow> {
        let window = self.state.get_mut(id)?;
        window.fullscreen.set(window.context.window(), fullscreen);
        Ok(())
    }
    /// Stops drawing in every window that uses `graphics`, after its device was lost.
    ///
    /// Call it on the event-loop thread, for example from a message your device-loss callback
    /// sends. The windows keep their pending redraws but neither draw nor retry until
    /// [`Self::replace_graphics`].
    pub fn invalidate_graphics(&mut self, graphics: &GraphicsContext) {
        if self
            .state
            .graphics
            .as_ref()
            .is_some_and(|g| g.same_device(graphics))
        {
            self.state.graphics_invalidated = true;
        }
        for window in self.state.windows.values_mut() {
            if window.context.graphics().same_device(graphics) {
                window.context.invalidate_device();
            }
        }
    }

    /// Moves all windows that use one device to another.
    ///
    /// New windows use the new device too. Surfaces are created for every affected window
    /// before any of them switches. If that fails, all of them stay blocked on the old device,
    /// and you can retry later or exit. Suspended windows get their surface on resume. Windows
    /// adopted with another device are not affected.
    ///
    /// Rebuild renderers and other GPU resources before the current handler method returns.
    /// [`Handler::window_created`] is not called again.
    pub fn replace_graphics(
        &mut self,
        old: &GraphicsContext,
        replacement: &GraphicsContext,
    ) -> Result<(), WindowError> {
        self.invalidate_graphics(old);
        if old.same_device(replacement) || replacement.is_device_lost() {
            return Err(WindowError::InvalidReplacementDevice);
        }
        let staged = self
            .state
            .windows
            .iter()
            .filter(|(_, w)| w.context.graphics().same_device(old))
            .map(|(id, w)| Ok((*id, w.context.prepare_graphics(replacement)?)))
            .collect::<Result<Vec<_>, WindowError>>()?;
        for (id, target) in staged {
            let window = self.state.windows.get_mut(&id).expect("staged window");
            window.context.install_graphics(replacement, target);
            window.recovering = false;
            window.presented = false;
            window.schedule.recoveries = 0;
            window.schedule.availability_changed();
        }
        if self
            .state
            .graphics
            .as_ref()
            .is_some_and(|g| g.same_device(old))
        {
            self.state.graphics = Some(replacement.clone());
            self.state.graphics_invalidated = false;
        }
        Ok(())
    }

    /// Draws the window again.
    pub fn request_redraw(&mut self, id: WindowId) -> Result<(), UnknownWindow> {
        self.state.get_mut(id)?.schedule.invalidate();
        Ok(())
    }
    /// Draws the window again at `at`. The earliest pending time wins.
    ///
    /// An immediate redraw does not cancel it. Each request draws once.
    pub fn request_redraw_at(&mut self, id: WindowId, at: Instant) -> Result<(), UnknownWindow> {
        self.state.get_mut(id)?.schedule.at(at);
        Ok(())
    }
    /// Cancels the redraw set with [`Self::request_redraw_at`].
    pub fn cancel_redraw_at(&mut self, id: WindowId) -> Result<(), UnknownWindow> {
        self.state.get_mut(id)?.schedule.cancel_deadline();
        Ok(())
    }
    /// Selects whether the window draws on request or continuously.
    pub fn set_redraw_mode(&mut self, id: WindowId, mode: RedrawMode) -> Result<(), UnknownWindow> {
        self.state.get_mut(id)?.schedule.mode(mode);
        Ok(())
    }
    /// Closes a window without calling [`Handler::close_requested`].
    ///
    /// A clone of its `Arc<Window>` can keep the native window alive.
    pub fn close_window(&mut self, id: WindowId) -> Result<(), UnknownWindow> {
        self.state.get_mut(id)?.closing = true;
        self.state.operations.push_back(Operation::Close(id));
        Ok(())
    }
    /// Ends the event loop after closing all windows and calling [`Handler::exiting`].
    pub fn exit(&mut self) {
        self.event_loop.exit();
    }
    /// The winit event loop.
    pub fn event_loop(&self) -> &ActiveEventLoop {
        self.event_loop
    }
    /// A proxy that sends messages to [`Handler::user_event`] from any thread.
    pub fn proxy(&self) -> EventLoopProxy<Message> {
        self.proxy.clone()
    }
}

/// Runs a [`Handler`] on a winit event loop.
///
/// `Message` is the event loop's user event type. Windows draw on request by default and
/// sleep while idle. [`Self::run`] supports macOS, Windows and Linux. Use
/// [`WindowContext`] directly to drive your own loop. See [`Handler`] for an example.
pub struct Runner<Message: 'static = ()> {
    event_loop: EventLoop<Message>,
    graphics: Option<GraphicsContext>,
    options: RunnerOptions,
}
impl<Message: 'static> Runner<Message> {
    /// Creates the event loop. Call it on the main thread.
    pub fn new() -> Result<Self, winit::error::EventLoopError> {
        EventLoop::<Message>::with_user_event()
            .build()
            .map(Self::from_event_loop)
    }
    /// Uses an event loop the application configured.
    pub fn from_event_loop(event_loop: EventLoop<Message>) -> Self {
        Self {
            event_loop,
            graphics: None,
            options: RunnerOptions::default(),
        }
    }
    /// Uses this device for new windows instead of creating one.
    #[must_use]
    pub fn with_graphics(mut self, graphics: GraphicsContext) -> Self {
        self.graphics = Some(graphics);
        self
    }
    /// Sets exit and retry behavior. [`Self::run`] rejects invalid values.
    #[must_use]
    pub fn with_options(mut self, options: RunnerOptions) -> Self {
        self.options = options;
        self
    }
    /// A proxy that sends messages to [`Handler::user_event`], also from other threads.
    pub fn proxy(&self) -> EventLoopProxy<Message> {
        self.event_loop.create_proxy()
    }
    /// Runs until the application exits and returns the first fatal error.
    ///
    /// An error during shutdown does not replace an earlier one.
    pub fn run<H: Handler<Message = Message>>(self, handler: &mut H) -> Result<(), RunError> {
        self.options.validate()?;
        let pending_graphics = if self.graphics.is_none() {
            PendingGraphics::start()
        } else {
            None
        };
        let mut driver = Driver {
            handler,
            proxy: self.event_loop.create_proxy(),
            state: State {
                windows: HashMap::new(),
                operations: VecDeque::new(),
                graphics: self.graphics,
                pending_graphics,
                graphics_invalidated: false,
                active: false,
                had_window: false,
                options: self.options,
            },
            failure: None,
            shut_down: false,
            messages: Messages::new(),
            gpu_busy: false,
        };
        let result = self.event_loop.run_app(&mut driver);
        // Without a window nothing took the device. Its thread must not outlive this call.
        if let Some(pending) = driver.state.pending_graphics.take() {
            pending.finish();
        }
        if let Some(error) = driver.failure {
            Err(error)
        } else {
            result.map_err(RunError::EventLoop)
        }
    }
}

// wgpu's submit index and present return value do not expose synchronous errors.
// Native wgpu resolves these thread-local scopes immediately, without a GPU wait.
fn check_frame_gpu_errors<T>(
    device: &wgpu::Device,
    window: WindowId,
    record_and_submit: impl FnOnce() -> Result<T, RunError>,
) -> Result<T, RunError> {
    let oom = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let outcome = record_and_submit();
    let validation = pollster::block_on(validation.pop());
    let internal = pollster::block_on(internal.pop());
    let oom = pollster::block_on(oom.pop());
    if let Some(error) = oom {
        return Err(RunError::Graphics {
            window,
            source: GpuEvent::OutOfMemory(error.to_string()),
        });
    }
    outcome.and_then(|submission| {
        if let Some(error) = internal {
            Err(RunError::Graphics {
                window,
                source: GpuEvent::Internal(error.to_string()),
            })
        } else if let Some(error) = validation {
            Err(RunError::Graphics {
                window,
                source: GpuEvent::Validation(error.to_string()),
            })
        } else {
            Ok(submission)
        }
    })
}

// Drive deferred loss callbacks on GPU failures, preserving application errors
// and fatal out-of-memory diagnostics.
fn reported_device_loss(graphics: &GraphicsContext, error: &RunError) -> bool {
    if matches!(
        error,
        RunError::Handler { .. }
            | RunError::Graphics {
                source: GpuEvent::OutOfMemory(_),
                ..
            }
    ) {
        return false;
    }
    if !graphics.is_device_lost() {
        let _ = graphics.device().poll(wgpu::PollType::Poll);
    }
    graphics.is_device_lost()
}

struct Driver<'a, H: Handler> {
    handler: &'a mut H,
    proxy: EventLoopProxy<H::Message>,
    state: State,
    failure: Option<RunError>,
    shut_down: bool,
    messages: Messages<H::Message>,
    /// Whether a device still had submissions in flight when last polled.
    gpu_busy: bool,
}
impl<H: Handler> Driver<'_, H> {
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: RunError) {
        if matches!(
            error,
            RunError::Acquisition {
                source: FrameError::Retry,
                ..
            }
        ) {
            log::debug!("{error}");
        } else {
            log::warn!("{error}");
        }
        let action = self.handler.error(
            &mut AppContext {
                event_loop,
                proxy: &self.proxy,
                state: &mut self.state,
            },
            &error,
        );
        if error.can_continue() && action == ErrorAction::Continue {
            return;
        }
        if self.failure.is_none() {
            self.failure = Some(error);
        }
        event_loop.exit();
    }
    fn call<T>(
        &mut self,
        event_loop: &ActiveEventLoop,
        callback: Callback,
        window: Option<WindowId>,
        f: impl FnOnce(&mut H, &mut AppContext<'_, H::Message>) -> Result<T, H::Error>,
    ) -> Option<T> {
        let mut cx = AppContext {
            event_loop,
            proxy: &self.proxy,
            state: &mut self.state,
        };
        match f(self.handler, &mut cx) {
            Ok(value) => Some(value),
            Err(source) => {
                self.fail(
                    event_loop,
                    RunError::Handler {
                        callback,
                        window,
                        source: source.into(),
                    },
                );
                None
            }
        }
    }
    fn drain(&mut self, event_loop: &ActiveEventLoop) {
        while self.failure.is_none() && !event_loop.exiting() {
            let Some(operation) = self.state.operations.pop_front() else {
                break;
            };
            match operation {
                Operation::Created(id) => {
                    if self.state.windows.get(&id).is_some_and(|w| !w.closing) {
                        self.call(event_loop, Callback::WindowCreated, Some(id), |h, cx| {
                            h.window_created(cx, id)
                        });
                        self.show(event_loop, id);
                    }
                }
                Operation::Show(id) => self.show(event_loop, id),
                Operation::Close(id) => {
                    if self.state.windows.remove(&id).is_some() {
                        self.call(event_loop, Callback::WindowClosed, Some(id), |h, cx| {
                            h.window_closed(cx, id)
                        });
                    }
                }
            }
        }
        if self.state.options.exit_on_last_window
            && self.state.had_window
            && self.state.windows.is_empty()
        {
            event_loop.exit();
        }
    }
    /// Applies the visibility that creation or `AppContext::set_visible` deferred.
    fn show(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        self.draw_before_showing(event_loop, id);
        if self.failure.is_none()
            && !event_loop.exiting()
            && let Some(w) = self.state.windows.get_mut(&id).filter(|w| !w.closing)
        {
            w.context.finish_deferred_show();
        }
    }
    /// Presents a new window's first frame while it is still hidden, so it appears
    /// with its content. A failed frame retries as usual once the window is shown.
    fn draw_before_showing(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        // Wayland has no hidden windows, and X11 may discard a hidden window's frame.
        if !cfg!(any(target_os = "macos", target_os = "windows")) || !self.ready(id, event_loop) {
            return;
        }
        let w = self.state.windows.get_mut(&id).expect("ready window");
        if !w.context.defer_show {
            return;
        }
        // This frame covers creation's invalidations, not those its callbacks make.
        w.context.invalidated = false;
        w.context.availability_invalidated = false;
        w.was_eligible = true;
        w.presented = false;
        w.schedule.begin_redraw();
        self.redraw(event_loop, id);
        // The display does not tick for a hidden window.
        if let Some(w) = self.state.windows.get_mut(&id) {
            w.schedule.release();
        }
    }
    fn ready(&self, id: WindowId, event_loop: &ActiveEventLoop) -> bool {
        self.failure.is_none()
            && !event_loop.exiting()
            && self.state.active
            && self
                .state
                .windows
                .get(&id)
                .is_some_and(|w| !w.closing && w.context.can_present())
    }
    /// Whether the window still shows its last submitted frame.
    fn shows_last_frame(&self, id: WindowId, event_loop: &ActiveEventLoop) -> bool {
        #[cfg(target_os = "linux")]
        let keeps_contents = !winit::platform::x11::ActiveEventLoopExtX11::is_x11(event_loop);
        #[cfg(not(target_os = "linux"))]
        let keeps_contents = {
            let _ = event_loop;
            true
        };
        keeps_contents
            && self.state.windows.get(&id).is_some_and(|w| {
                w.presented
                    && w.schedule.mode == RedrawMode::OnDemand
                    && !w.context.invalidated
                    && !w.context.availability_invalidated
            })
    }
    fn retry_frame(&mut self, id: WindowId) {
        if let Some(w) = self.state.windows.get_mut(&id) {
            w.schedule
                .retry(Instant::now(), self.state.options.retry_delay);
        }
    }
    fn deliver(&mut self, event_loop: &ActiveEventLoop, message: H::Message) {
        let start = Instant::now();
        self.call(event_loop, Callback::UserEvent, None, |h, cx| {
            h.user_event(cx, message)
        });
        self.drain(event_loop);
        self.messages.spend(start.elapsed());
    }
    fn gpu_events(&mut self, event_loop: &ActiveEventLoop) {
        let mut busy = false;
        let events: Vec<_> = self
            .state
            .windows
            .iter()
            .flat_map(|(id, w)| {
                let graphics = w.context.graphics();
                // Poll is nonblocking and drives completion leases/callbacks while idle too.
                if !graphics.is_device_lost() {
                    match graphics.device().poll(wgpu::PollType::Poll) {
                        Ok(status) => busy |= !status.is_queue_empty(),
                        Err(error) => log::warn!("device poll failed: {error}"),
                    }
                }
                graphics.take_gpu_events().into_iter().map(|e| (*id, e))
            })
            .collect();
        self.gpu_busy = busy;
        for (window, source) in events {
            self.fail(event_loop, RunError::Graphics { window, source });
            if self.failure.is_some() || event_loop.exiting() {
                break;
            }
        }
        self.drain(event_loop);
    }
    fn redraw(&mut self, event_loop: &ActiveEventLoop, id: WindowId) {
        self.gpu_events(event_loop);
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        if let Some(w) = self
            .state
            .windows
            .get_mut(&id)
            .filter(|w| w.recovering && !w.closing)
        {
            if !self.state.active || !w.context.can_recover() {
                return;
            }
            if let Err(source) = w.context.recreate() {
                w.schedule
                    .lost(self.state.options.maximum_consecutive_surface_recoveries);
                let delay = w.schedule.recovery_delay(
                    self.state.options.retry_delay,
                    self.state.options.maximum_consecutive_surface_recoveries,
                );
                w.schedule.retry(Instant::now(), delay);
                self.fail(event_loop, RunError::SurfaceRecovery { window: id, source });
                return;
            }
            w.recovering = false;
            w.presented = false;
            // Successful recreation must not erase the consecutive-loss count.
            w.context.invalidated = false;
            w.context.availability_invalidated = false;
        }
        if !self.ready(id, event_loop) {
            if let Some(w) = self.state.windows.get_mut(&id) {
                w.schedule.unavailable();
            }
            return;
        }
        let started = Instant::now();
        let trace_start = self.state.windows[&id]
            .trace
            .as_ref()
            .map(|_| Instant::now());
        let action = {
            profiling::scope!("rxui_host::prepare");
            self.call(event_loop, Callback::Prepare, Some(id), |h, cx| {
                h.prepare(cx, id)
            })
        };
        self.drain(event_loop);
        let action = match action {
            Some(PrepareAction::Unchanged) if self.shows_last_frame(id, event_loop) => {
                let trace = (self.state.windows.get_mut(&id)).and_then(|w| w.trace.as_mut());
                if let Some(trace) = trace {
                    trace.unchanged();
                }
                return;
            }
            Some(PrepareAction::Unchanged) => Some(PrepareAction::Render),
            action => action,
        };
        if action != Some(PrepareAction::Render) {
            if action.is_none() {
                self.retry_frame(id);
            }
            return;
        }
        if !self.ready(id, event_loop) {
            if let Some(w) = self.state.windows.get_mut(&id) {
                w.schedule.unavailable();
            }
            return;
        }
        let prepared_at = trace_start.map(|_| Instant::now());
        let mut recorded_at = prepared_at;
        // These disjoint field borrows avoid cloning Arc/window-format metadata.
        let w = self.state.windows.get_mut(&id).expect("ready window");
        let device = w.context.graphics().device().clone();
        let mut acquired_at = None;
        let mut wait = Duration::ZERO;
        let acquiring = Instant::now();
        let outcome = check_frame_gpu_errors(&device, id, || match w.context.info_and_frame() {
            Ok((info, mut frame)) => {
                wait = acquiring.elapsed();
                acquired_at = trace_start.map(|_| Instant::now());
                let rendered = {
                    profiling::scope!("rxui_host::render");
                    self.handler.render(info, &mut frame)
                };
                match rendered {
                    Ok(()) => {
                        recorded_at = trace_start.map(|_| Instant::now());
                        info.window().pre_present_notify();
                        frame.finish().map_err(|source| match source {
                            // The surface was never cleared: a contract violation by
                            // render, not a GPU submission failure. Name the callback.
                            rxui_draw::Error::UninitializedFrame => RunError::Handler {
                                callback: Callback::Render,
                                window: Some(id),
                                source: source.into(),
                            },
                            source => RunError::Submission { window: id, source },
                        })
                    }
                    Err(source) => Err(RunError::Handler {
                        callback: Callback::Render,
                        window: Some(id),
                        source: source.into(),
                    }),
                }
            }
            Err(source) => Err(RunError::Acquisition { window: id, source }),
        });
        let graphics = self.state.windows[&id].context.graphics();
        let unavailable = match &outcome {
            Ok(submission) => {
                // Native wgpu returns no index when the device rejected the submit.
                submission.is_none() || graphics.is_device_lost()
            }
            Err(error) => reported_device_loss(graphics, error),
        };
        // Device loss leaves policy to the queued diagnostic or custom loss bridge.
        if unavailable {
            let graphics = graphics.clone();
            if self
                .state
                .graphics
                .as_ref()
                .is_some_and(|g| g.same_device(&graphics))
            {
                self.state.graphics_invalidated = true;
            }
            for window in self.state.windows.values_mut() {
                if window.context.graphics().same_device(&graphics) {
                    window.context.invalidate_device();
                    window.schedule.unavailable();
                }
            }
            return;
        }
        match outcome {
            Ok(submission) => {
                let submission = submission.expect("rejected submissions return above");
                if let Some(trace) = self
                    .state
                    .windows
                    .get_mut(&id)
                    .and_then(|w| w.trace.as_mut())
                {
                    trace.submitted(
                        id,
                        trace_start.unwrap(),
                        prepared_at.unwrap(),
                        acquired_at.unwrap(),
                        recorded_at.unwrap(),
                        Instant::now(),
                    );
                }
                profiling::finish_frame!();
                let window = self.state.windows.get_mut(&id).expect("recorded window");
                window.schedule.submitted();
                if let Some(display) = &window.display {
                    window.schedule.hold(started);
                    window.schedule.acquired(wait);
                    display.set_running(true);
                }
                window.presented = true;
                if self
                    .call(event_loop, Callback::Submitted, Some(id), |h, cx| {
                        h.submitted(cx, id, submission)
                    })
                    .is_none()
                {
                    self.retry_frame(id);
                }
                self.drain(event_loop);
            }
            Err(RunError::Acquisition { source, .. }) => {
                let w = self.state.windows.get_mut(&id).expect("acquisition window");
                if let Some(trace) = &mut w.trace {
                    trace.retry();
                }
                match source {
                    FrameError::Suspended => w.schedule.suspended(),
                    source => {
                        if matches!(source, FrameError::SurfaceLost) {
                            w.recovering = true;
                            w.schedule
                                .lost(self.state.options.maximum_consecutive_surface_recoveries);
                        }
                        let delay = w.schedule.recovery_delay(
                            self.state.options.retry_delay,
                            self.state.options.maximum_consecutive_surface_recoveries,
                        );
                        w.schedule.retry(Instant::now(), delay);
                        self.fail(event_loop, RunError::Acquisition { window: id, source });
                    }
                }
            }
            Err(error) => {
                self.retry_frame(id);
                self.fail(event_loop, error);
            }
        }
    }
}
impl<H: Handler> ApplicationHandler<H::Message> for Driver<'_, H> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        self.state.active = true;
        let mut failures = Vec::new();
        for (id, w) in &mut self.state.windows {
            w.schedule.availability_changed();
            if let Err(source) = w.context.resume() {
                w.recovering = true;
                w.schedule
                    .lost(self.state.options.maximum_consecutive_surface_recoveries);
                let delay = w.schedule.recovery_delay(
                    self.state.options.retry_delay,
                    self.state.options.maximum_consecutive_surface_recoveries,
                );
                w.schedule.retry(Instant::now(), delay);
                failures.push((*id, source));
            } else {
                w.recovering = false;
            }
        }
        for (window, source) in failures {
            self.fail(event_loop, RunError::SurfaceRecovery { window, source });
            if self.failure.is_some() || event_loop.exiting() {
                return;
            }
        }
        self.call(event_loop, Callback::Resumed, None, |h, cx| h.resumed(cx));
        self.drain(event_loop);
    }
    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        self.state.active = false;
        for w in self.state.windows.values_mut() {
            w.context.suspend();
            w.schedule.availability_changed();
        }
        self.call(event_loop, Callback::Suspended, None, |h, cx| {
            h.suspended(cx)
        });
        self.drain(event_loop);
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        let trace_input = self
            .state
            .windows
            .get(&id)
            .filter(|w| w.trace.is_some())
            .and_then(|w| {
                matches!(
                    &event,
                    WindowEvent::KeyboardInput { .. }
                        | WindowEvent::Ime(_)
                        | WindowEvent::MouseInput { .. }
                        | WindowEvent::MouseWheel { .. }
                        | WindowEvent::PinchGesture { .. }
                        | WindowEvent::CursorMoved { .. }
                )
                .then(|| (Instant::now(), w.schedule.invalidations))
            });
        let redraw = matches!(event, WindowEvent::RedrawRequested);
        let close = matches!(event, WindowEvent::CloseRequested);
        let destroyed = matches!(event, WindowEvent::Destroyed);
        let removed = if destroyed {
            self.state.windows.remove(&id).is_some()
        } else {
            false
        };
        if let Some(w) = self.state.windows.get_mut(&id).filter(|w| !w.closing) {
            if redraw {
                w.presented &= w.schedule.queued();
                if let Some(trace) = &mut w.trace {
                    trace.received(Instant::now());
                }
                w.schedule.begin_redraw();
            }
            if let Err(source) = w.context.process_event(&event) {
                self.fail(event_loop, RunError::Window { window: id, source });
                return;
            }
        }
        let forwarded = self.call(event_loop, Callback::WindowEvent, Some(id), |h, cx| {
            h.window_event(cx, id, event)
        });
        // A forced destruction notification is delivered even if raw-event handling fails.
        if removed {
            self.call(event_loop, Callback::WindowClosed, Some(id), |h, cx| {
                h.window_closed(cx, id)
            });
        }
        self.drain(event_loop);
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        if let Some((start, serial)) = trace_input
            && let Some(w) = self.state.windows.get_mut(&id)
            && w.schedule.invalidations != serial
            && let Some(trace) = &mut w.trace
        {
            trace.input(start, Instant::now());
        }
        if close && self.state.windows.get(&id).is_some_and(|w| !w.closing) {
            let decision = self.call(event_loop, Callback::CloseRequested, Some(id), |h, cx| {
                h.close_requested(cx, id)
            });
            if decision == Some(CloseResponse::Close)
                && self.state.windows.get(&id).is_some_and(|w| !w.closing)
            {
                self.state
                    .windows
                    .get_mut(&id)
                    .expect("close window")
                    .closing = true;
                self.state.operations.push_back(Operation::Close(id));
            }
            self.drain(event_loop);
        }
        if redraw && forwarded.is_some() {
            self.redraw(event_loop, id);
        } else if redraw {
            self.retry_frame(id);
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, message: H::Message) {
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        if let Some(message) = self.messages.receive(message) {
            self.deliver(event_loop, message);
        }
    }
    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        self.call(event_loop, Callback::DeviceEvent, None, |h, cx| {
            h.device_event(cx, id, event)
        });
        self.drain(event_loop);
    }
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        self.drain(event_loop);
        self.messages.begin_turn();
        while self.failure.is_none()
            && !event_loop.exiting()
            && let Some(message) = self.messages.next()
        {
            self.deliver(event_loop, message);
        }
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        self.gpu_events(event_loop);
        if self.failure.is_some() || event_loop.exiting() {
            return;
        }
        let now = Instant::now();
        // Submitted GPU work completes without a native event; poll until it has.
        let mut wake = self.gpu_busy.then(|| now + Duration::from_millis(100));
        if !self.messages.is_empty() {
            wake = Some(now);
        }
        for w in self.state.windows.values_mut().filter(|w| !w.closing) {
            w.fullscreen.apply(w.context.window());
            let eligible = self.state.active
                && (w.context.can_present() || (w.recovering && w.context.can_recover()));
            if std::mem::take(&mut w.context.availability_invalidated) || w.was_eligible != eligible
            {
                w.was_eligible = eligible;
                w.presented = false;
                if let Some(trace) = &mut w.trace {
                    trace.availability_changed();
                }
                w.schedule.availability_changed();
            }
            if std::mem::take(&mut w.context.invalidated) {
                w.presented = false;
                w.schedule.invalidate();
            }
            w.schedule.advance(now);
            if let Some(display) = &w.display
                && let Some(interval) = display.take_tick()
                && !w.schedule.tick(now, interval)
            {
                display.set_running(false);
            }
            if w.schedule.request_native(now, eligible) {
                if let Some(trace) = &mut w.trace {
                    trace.requested(now);
                }
                w.context.window().request_redraw();
            }
            if let Some(at) = w.schedule.wake(eligible) {
                wake = Some(wake.map_or(at, |old: Instant| old.min(at)));
            }
        }
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        if self.shut_down {
            return;
        }
        self.shut_down = true;
        self.state.active = false;
        self.state.operations.clear();
        // Remove before notification, including windows queued during a failed hook.
        while let Some(id) = self.state.windows.keys().next().copied() {
            self.state.windows.remove(&id);
            self.call(event_loop, Callback::WindowClosed, Some(id), |h, cx| {
                h.window_closed(cx, id)
            });
        }
        self.call(event_loop, Callback::Exiting, None, |h, cx| h.exiting(cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(pending: std::thread::JoinHandle<Option<GraphicsContext>>) -> State {
        State {
            windows: HashMap::new(),
            operations: VecDeque::new(),
            graphics: None,
            pending_graphics: Some(PendingGraphics::Starting(pending)),
            graphics_invalidated: false,
            active: true,
            had_window: false,
            options: RunnerOptions::default(),
        }
    }
    fn wait(state: &State) {
        while matches!(&state.pending_graphics, Some(PendingGraphics::Starting(t)) if !t.is_finished())
        {
            std::thread::yield_now();
        }
    }

    #[test]
    #[ignore = "requires a GPU; run with -- --ignored"]
    fn an_early_device_is_available_without_waiting_and_stays_for_the_first_window() {
        let (go, wait_for_go) = std::sync::mpsc::channel::<()>();
        let mut state = state(std::thread::spawn(move || {
            wait_for_go.recv().unwrap();
            pollster::block_on(GraphicsContext::headless()).ok()
        }));
        assert!(state.available_graphics().is_none());
        go.send(()).unwrap();
        wait(&state);
        let early = state.available_graphics().unwrap().clone();
        assert!(state.available_graphics().unwrap().same_device(&early));
        // No window has presented with it, so it is still only a candidate.
        assert!(state.graphics.is_none());
        let candidate = state.pending_graphics.take().unwrap().finish().unwrap();
        assert!(candidate.same_device(&early));
    }
    #[test]
    fn without_an_early_device_the_first_window_selects_one() {
        let mut state = state(std::thread::spawn(|| None));
        wait(&state);
        assert!(state.available_graphics().is_none());
        assert!(state.pending_graphics.is_none());
    }

    #[test]
    #[ignore = "requires a GPU; run with -- --ignored"]
    fn deferred_loss_is_drained_before_classifying_acquisition_but_never_masks_handler_errors() {
        let graphics = pollster::block_on(GraphicsContext::headless()).unwrap();
        let (send, receive) = std::sync::mpsc::channel();
        graphics.set_device_lost_callback(move |reason, _| {
            send.send(reason).unwrap();
        });
        graphics.device().destroy();
        let rejected = graphics.queue().submit([]);
        assert!(rejected.is_none());
        let acquisition = RunError::Acquisition {
            window: WindowId::dummy(),
            source: FrameError::Validation,
        };
        assert!(reported_device_loss(&graphics, &acquisition));
        assert_eq!(
            receive.try_recv().unwrap(),
            rxui_draw::wgpu::DeviceLostReason::Destroyed
        );
        let handler = RunError::Handler {
            callback: Callback::Render,
            window: Some(WindowId::dummy()),
            source: std::io::Error::other("application failure during loss").into(),
        };
        assert!(!reported_device_loss(&graphics, &handler));
    }

    #[test]
    fn reject_unpaced_retries_and_unbounded_recovery_configuration() {
        assert!(RunnerOptions::default().validate().is_ok());
        assert!(
            RunnerOptions {
                retry_delay: Duration::ZERO,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            RunnerOptions {
                retry_delay: Duration::MAX,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            RunnerOptions {
                maximum_consecutive_surface_recoveries: 0,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
    }
}
