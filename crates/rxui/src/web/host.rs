//! The `wasm32` canvas host: WebGPU surface, DOM listeners and frame scheduling.
use super::{
    Recovery, buffer_size, command_edit, composing, css_cursor,
    field::{Field, Holder, Mode, TextFocus},
    logical_key,
    mirror::{Mirror, MirrorError},
    needs_geometry, next_wake, physical_key, pinch_delta, pointer_button, route_key,
    services::{Services, read_text},
    theme::Themes,
    wheel_delta,
};
use crate::tasks::{sleep, web::PageExecutor};
use crate::{
    AppContext, ApplicationError, ColorScheme, CommandId, CommandStatus, EffectCycle, ElementId,
    Entity, InputResult, KeyEvent, Modifiers, PinchPhase, PointerButton, PointerButtons,
    PointerEvent, Runtime, SemanticAction, SpawnError, SystemPreferences, TextInputEvent,
    TextMeasure, Theme, ThemeColor, Ui, UiError, UiPainter, View,
};
use rxui_draw::{FrameError, GraphicsContext, RenderTarget, SurfaceOptions, wgpu};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::{Rc, Weak},
    sync::Arc,
    time::Duration,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{
    AddEventListenerOptions, ClipboardEvent, CssStyleDeclaration, Element, Event, EventTarget,
    FocusEvent, HtmlCanvasElement, KeyboardEvent, Node, PointerEvent as DomPointerEvent,
    ResizeObserver, WebGl2RenderingContext, WebGlContextAttributes, WheelEvent, Window, console,
};

/// Longest run of task results before frames and input get their turn, as natively.
const TASK_BUDGET: Duration = Duration::from_millis(4);
/// Half of the caret blink period.
const BLINK_MS: f64 = 500.;
/// Presses this close in time and distance on one element count as a multi-click.
const MULTI_CLICK_MS: f64 = 500.;
const MULTI_CLICK_DISTANCE: f32 = 4.;
const EVENTS: [&str; 18] = [
    "pointermove",
    "pointerdown",
    "pointerup",
    "pointercancel",
    "pointerleave",
    "wheel",
    "keydown",
    "keyup",
    "focus",
    "blur",
    "contextmenu",
    "mousedown",
    "copy",
    "cut",
    "paste",
    "beforecopy",
    "beforecut",
    "beforepaste",
];

/// Events of the hidden text field that the canvas gets too while it has focus.
const FIELD_KEYS: [&str; 10] = [
    "keydown",
    "keyup",
    "focus",
    "blur",
    "copy",
    "cut",
    "paste",
    "beforecopy",
    "beforecut",
    "beforepaste",
];
/// Events that edit text through the hidden field.
const FIELD_EDITS: [&str; 5] = [
    "compositionstart",
    "compositionend",
    "beforeinput",
    "input",
    "selectionchange",
];

/// Why a canvas could not be mounted, updated or drawn.
#[derive(Debug)]
#[non_exhaustive]
pub enum WebError {
    /// The code is not running in a window, for example in a worker.
    NoWindow,
    /// No `<canvas>` element has this id.
    MissingCanvas(String),
    /// The browser has no WebGPU adapter and, with the `webgl` feature, no WebGL2 either.
    WebGpuUnavailable,
    /// The surface, adapter or device could not be created.
    Graphics(rxui_draw::Error),
    /// The surface could not provide a frame.
    Frame(FrameError),
    /// Preparing, routing input to or painting the view failed.
    Ui(UiError),
    /// Deferred effects exceeded the per-flush limit.
    Effects(EffectCycle),
    /// Task execution could not be configured.
    Tasks(SpawnError),
    /// The host is already running a listener, an update or a frame.
    Busy,
    /// A request through the application's context failed.
    Application(ApplicationError),
    /// A DOM call failed.
    Dom(String),
}
impl fmt::Display for WebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoWindow => f.write_str("no browser window"),
            Self::MissingCanvas(id) => write!(f, "no <canvas> element with id {id:?}"),
            Self::WebGpuUnavailable => f.write_str(if cfg!(feature = "webgl") {
                "this browser has neither WebGPU nor WebGL2"
            } else {
                "this browser has no WebGPU"
            }),
            Self::Graphics(error) => write!(f, "graphics setup failed: {error}"),
            Self::Frame(error) => write!(f, "{error}"),
            Self::Ui(error) => write!(f, "{error}"),
            Self::Effects(error) => write!(f, "{error}"),
            Self::Tasks(error) => write!(f, "{error}"),
            Self::Busy => f.write_str("the canvas host is already running a callback"),
            Self::Application(error) => write!(f, "{error}"),
            Self::Dom(message) => write!(f, "DOM call failed: {message}"),
        }
    }
}
impl std::error::Error for WebError {}
impl From<UiError> for WebError {
    fn from(error: UiError) -> Self {
        Self::Ui(error)
    }
}
impl From<EffectCycle> for WebError {
    fn from(error: EffectCycle) -> Self {
        Self::Effects(error)
    }
}
impl From<SpawnError> for WebError {
    fn from(error: SpawnError) -> Self {
        Self::Tasks(error)
    }
}
impl From<ApplicationError> for WebError {
    fn from(error: ApplicationError) -> Self {
        Self::Application(error)
    }
}
impl From<MirrorError> for WebError {
    fn from(error: MirrorError) -> Self {
        match error {
            MirrorError::Ui(error) => error.into(),
            MirrorError::Dom(error) => error.into(),
        }
    }
}
impl From<JsValue> for WebError {
    fn from(error: JsValue) -> Self {
        Self::Dom(format!("{error:?}"))
    }
}

/// Sends panic messages to `console.error`.
///
/// Without it a panic in a wasm module shows only as `unreachable`. This replaces the
/// process panic hook.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| {
        console::error_1(&info.to_string().into());
    }));
}

/// Media queries behind [`preferences`].
const PREFERENCES: [&str; 5] = [
    "(prefers-color-scheme: dark)",
    "(prefers-contrast: more)",
    "(forced-colors: active)",
    "(prefers-reduced-motion: reduce)",
    "(prefers-reduced-transparency: reduce)",
];
fn preferences(window: &Window) -> SystemPreferences {
    let [dark, contrast, forced, reduce_motion, reduce_transparency] = PREFERENCES.map(|query| {
        let list = window.match_media(query).ok().flatten();
        list.is_some_and(|list| list.matches())
    });
    SystemPreferences {
        color_scheme: Some(if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }),
        high_contrast: contrast || forced,
        reduce_motion,
        reduce_transparency,
        accent_color: None,
    }
}

/// Whether the browser runs on an Apple system, where Command is the shortcut modifier.
pub(crate) fn apple() -> bool {
    thread_local! {
        static APPLE: bool = web_sys::window()
            .and_then(|window| window.navigator().platform().ok())
            .is_some_and(|platform| {
                ["Mac", "iPhone", "iPad"].iter().any(|p| platform.contains(p))
            });
    }
    APPLE.with(|apple| *apple)
}

/// Mounts one view on an existing `<canvas>`.
///
/// The canvas keeps its CSS size; the host sizes its drawing buffer from that
/// size and the device pixel ratio. Give it no border or padding, so pointer
/// positions match what is drawn.
#[must_use = "call mount or spawn to start the host"]
pub struct WebCanvas {
    id: String,
    fonts: Vec<Arc<[u8]>>,
    theme: Option<Theme>,
    accessibility: bool,
}
impl WebCanvas {
    /// Selects the canvas by its element id.
    pub fn new(canvas_id: impl Into<String>) -> Self {
        Self {
            id: canvas_id.into(),
            fonts: Vec::new(),
            theme: None,
            accessibility: true,
        }
    }
    /// Registers TrueType or OpenType data. Browsers expose no system fonts, so
    /// text needs at least one font. The first is the default face.
    pub fn font(mut self, bytes: impl Into<Arc<[u8]>>) -> Self {
        self.fonts.push(bytes.into());
        self
    }
    /// Fixed theme. Without it the view follows the browser's color scheme and contrast
    /// preferences, as [`ThemeMode::System`](crate::ThemeMode::System) does.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }
    /// Tells assistive technology what the view shows, through invisible elements over the
    /// canvas (default true). A browser cannot tell whether anyone uses them, so they are kept
    /// up to date all the time. Set false when the page describes the canvas itself.
    pub fn accessibility(mut self, enabled: bool) -> Self {
        self.accessibility = enabled;
        self
    }
    /// Creates the WebGPU surface, or a WebGL2 one where the `webgl` feature is on and the
    /// browser has no WebGPU, mounts the view from `root` and schedules the
    /// first frame. Dropping the returned handle removes the listeners and
    /// restores the canvas attributes the host changed. A failed mount does the
    /// same before it returns.
    ///
    /// # Errors
    ///
    /// Fails when the canvas or graphics support is missing, the device cannot be created,
    /// a font is invalid or the root view cannot be mounted.
    pub async fn mount<T: View>(
        self,
        root: impl FnOnce(&mut AppContext<'_>) -> Entity<T>,
    ) -> Result<WebApp<T>, WebError> {
        let window = web_sys::window().ok_or(WebError::NoWindow)?;
        let canvas = window
            .document()
            .and_then(|document| document.get_element_by_id(&self.id))
            .and_then(|element| element.dyn_into::<HtmlCanvasElement>().ok())
            .ok_or_else(|| WebError::MissingCanvas(self.id.clone()))?;
        // The capacity of one merges wakes that arrive before the host has run.
        let (signal, signals) = async_channel::bounded(1);
        let mut backend = wgpu::Backends::BROWSER_WEBGPU;
        let mut gpu = Gpu::new(backend, &canvas, &self.fonts, &signal).await;
        // `navigator.gpu` can exist without an adapter, as in Chrome on many Linux systems,
        // and an adapter can refuse a device.
        if let Err(WebError::Graphics(
            error @ (rxui_draw::Error::Adapter(_) | rxui_draw::Error::Device(_)),
        )) = &gpu
        {
            if cfg!(feature = "webgl") {
                backend = wgpu::Backends::GL;
                gpu = Gpu::new(backend, &canvas, &self.fonts, &signal).await;
            } else if matches!(error, rxui_draw::Error::Adapter(_)) {
                return Err(WebError::WebGpuUnavailable);
            }
        }
        let gpu = gpu?;
        let mut runtime = Runtime::new();
        let wake = {
            let signal = signal.clone();
            move || {
                let _ = signal.try_send(());
            }
        };
        runtime.configure_tasks(Arc::new(PageExecutor), wake.clone())?;
        runtime.configure_local_tasks(Rc::new(PageExecutor), wake)?;
        let preferences = preferences(&window);
        runtime.set_reduce_motion(preferences.reduce_motion);
        let services = Rc::new(Services::new(Themes::new(self.theme, preferences)));
        *runtime.inner.web.borrow_mut() = Some(services.clone());
        let root = runtime.update(root);
        let mut ui = Ui::new(&mut runtime, root.clone())?;
        if let Some(theme) = services.themes.borrow_mut().take_changed() {
            ui.set_theme(theme)?;
        }
        let field = Field::new(&canvas)?;
        let mirror = match self.accessibility {
            true => Some(RefCell::new(Mirror::new(&canvas, &field)?)),
            false => None,
        };
        let host = Rc::new_cyclic(|this| Host {
            this: this.clone(),
            mac: apple(),
            started: now(&window),
            redraw: Cell::new(false),
            window,
            canvas,
            field,
            mirror,
            state: RefCell::new(State {
                runtime,
                services,
                ui,
                painter: gpu.painter,
                target: gpu.target,
                graphics: gpu.graphics,
                first_frame: None,
                surface_lost: false,
                logical: [0.; 2],
                scale: 1.,
                position: [0.; 2],
                buttons: PointerButtons::default(),
                clicks: None,
                suspended: true,
                text_focus: false,
                caret_visible: true,
                blink_at: 0.,
                cursor: "",
                drawn: None,
                mirror_at: None,
            }),
            frame: Cell::new(None),
            timer: Cell::new(None),
            capture: Cell::new(None),
            late_focus: Cell::new(None),
            tab: Cell::new(None),
            callbacks: RefCell::new(None),
            claimed: RefCell::new(Claimed::default()),
            signal,
            fonts: self.fonts,
            backend,
            context_lost: Cell::new(false),
            parked: Cell::new(false),
            recovering: Cell::new(false),
            recovery: RefCell::default(),
        });
        host.attach()?;
        host.listen(signals);
        host.request_frame();
        Ok(WebApp { host, root })
    }
    /// Mounts in the background and keeps the view for the lifetime of the page.
    /// A mount failure is written to `console.error`.
    pub fn spawn<T: View>(self, root: impl FnOnce(&mut AppContext<'_>) -> Entity<T> + 'static) {
        wasm_bindgen_futures::spawn_local(async move {
            match self.mount(root).await {
                Ok(app) => app.forget(),
                Err(error) => report(&error),
            }
        });
    }
}

/// A mounted view.
///
/// Dropping it removes the listeners, restores what the host changed on the canvas, and stops
/// drawing. That is `tabindex`, `touch-action` and `cursor`, and with accessibility also
/// `role`, `aria-owns` and `aria-activedescendant`.
pub struct WebApp<T: View> {
    host: Rc<Host>,
    root: Entity<T>,
}
impl<T: View> WebApp<T> {
    /// The mounted root entity.
    pub fn root(&self) -> &Entity<T> {
        &self.root
    }
    /// Changes application state from outside a view listener, for example when a
    /// fetch or timer completes, then redraws if anything changed.
    ///
    /// # Errors
    ///
    /// Returns [`WebError::Busy`] when called from inside a view listener or
    /// another update; use the listener's context there.
    pub fn update<R>(&self, f: impl FnOnce(&mut AppContext<'_>) -> R) -> Result<R, WebError> {
        let host = &self.host;
        let mut state = host.state.try_borrow_mut().map_err(|_| WebError::Busy)?;
        let result = state.runtime.update(f);
        let finished = state.finish_input(false);
        drop(state);
        host.after_input(finished)?;
        Ok(result)
    }
    /// Replaces the theme and redraws, as [`AppContext::set_theme`] does in a listener.
    ///
    /// # Errors
    ///
    /// Returns [`WebError::Busy`] inside a view listener, and
    /// [`WebError::Application`] for an invalid theme.
    pub fn set_theme(&self, theme: Theme) -> Result<(), WebError> {
        Ok(self.update(|cx| cx.set_theme(theme))??)
    }
    /// Schedules one frame, for content RXUI cannot observe, such as new pixels
    /// in an application texture.
    pub fn request_redraw(&self) {
        self.host.redraw.set(true);
        self.host.request_frame();
    }
    /// Keeps the view mounted for the lifetime of the page.
    pub fn forget(self) {
        std::mem::forget(self);
    }
}

type FrameCallback = Closure<dyn FnMut(f64)>;
type TimerCallback = Closure<dyn FnMut()>;
type EventCallback = Closure<dyn FnMut(Event)>;

struct Callbacks {
    frame: FrameCallback,
    timer: TimerCallback,
    /// Held for `observer`, which calls it.
    _resize: TimerCallback,
    observer: ResizeObserver,
    /// Listeners added so far, and whether they capture. `Drop` removes exactly these.
    events: Vec<(EventTarget, &'static str, EventCallback, bool)>,
}

/// Canvas attributes the host changed, and the inline values they replaced.
#[derive(Default)]
struct Claimed {
    /// The host added `tabindex="0"`.
    tab_index: bool,
    /// Inline `touch-action` value and priority before the host wrote `none`.
    touch_action: Option<(String, String)>,
    /// Inline `cursor` value and priority at mount.
    cursor: (String, String),
}

fn inline(style: &CssStyleDeclaration, name: &str) -> (String, String) {
    (
        style.get_property_value(name).unwrap_or_default(),
        style.get_property_priority(name),
    )
}
/// Puts back `prior` unless the page has replaced the host's value `ours`.
fn restore(style: &CssStyleDeclaration, name: &str, ours: &str, prior: &(String, String)) {
    if style.get_property_value(name).as_deref() != Ok(ours)
        || !style.get_property_priority(name).is_empty()
    {
        return;
    }
    let _ = if prior.0.is_empty() {
        style.remove_property(name).map(drop)
    } else {
        style.set_property_with_priority(name, &prior.0, &prior.1)
    };
}

struct Host {
    this: Weak<Host>,
    window: Window,
    canvas: HtmlCanvasElement,
    field: Field,
    /// None without accessibility.
    mirror: Option<RefCell<Mirror>>,
    state: RefCell<State>,
    /// The next frame is drawn even if RXUI sees no change.
    redraw: Cell<bool>,
    /// Pending `requestAnimationFrame` handle.
    frame: Cell<Option<i32>>,
    /// Pending `setTimeout` handle and its deadline on the frame clock.
    timer: Cell<Option<(i32, f64)>>,
    /// Pointer id the canvas captured on the last primary press.
    capture: Cell<Option<i32>>,
    /// The page's focus came or went while the view was in use, as when a listener focuses
    /// a page element. Holds whether it went.
    late_focus: Cell<Option<bool>>,
    /// Tab is down, with or without Shift. If the canvas gets the focus now, Tab gave it.
    tab: Cell<Option<bool>>,
    callbacks: RefCell<Option<Callbacks>>,
    claimed: RefCell<Claimed>,
    /// Asks [`Host::listen`] for a turn.
    signal: async_channel::Sender<()>,
    /// Registered again with the painter of a new device.
    fonts: Vec<Arc<[u8]>>,
    /// Chosen at mount. The canvas cannot change to another one, so a new device keeps it.
    backend: wgpu::Backends,
    /// The browser took the WebGL2 context away and has not given it back.
    context_lost: Cell<bool>,
    /// Recovery has stopped until the browser gives the context back.
    parked: Cell<bool>,
    recovering: Cell<bool>,
    recovery: RefCell<Recovery>,
    /// `performance.now()` at mount; the origin of the frame clock.
    started: f64,
    mac: bool,
}

/// Creates the WebGL2 context that wgpu then finds on the canvas. wgpu itself would ask for
/// one with alpha, through which the page shows, and panics on one that is lost.
fn claim_webgl(canvas: &HtmlCanvasElement) -> Result<(), WebError> {
    let attributes = WebGlContextAttributes::new();
    attributes.set_alpha(false);
    attributes.set_antialias(false);
    let context = canvas
        .get_context_with_context_options("webgl2", &attributes)?
        .ok_or(WebError::WebGpuUnavailable)?
        .unchecked_into::<WebGl2RenderingContext>();
    if context.is_context_lost() {
        return Err(WebError::Dom("the WebGL2 context is lost".into()));
    }
    Ok(())
}

/// Everything that belongs to one graphics device.
struct Gpu {
    graphics: GraphicsContext,
    target: RenderTarget<'static>,
    painter: UiPainter,
}
impl Gpu {
    /// `signal` wakes the host when the device is lost.
    async fn new(
        backend: wgpu::Backends,
        canvas: &HtmlCanvasElement,
        fonts: &[Arc<[u8]>],
        signal: &async_channel::Sender<()>,
    ) -> Result<Self, WebError> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        descriptor.backends = backend;
        let instance = wgpu::Instance::new(descriptor);
        let surface = wgpu::SurfaceTarget::Canvas(canvas.clone());
        // Zero-sized targets are suspended; the first frame applies the real size
        // once the device limit is known.
        let options = SurfaceOptions::new(0, 0);
        let (graphics, target) = if backend == wgpu::Backends::GL {
            claim_webgl(canvas)?;
            GraphicsContext::with_surface_instance(&instance, surface, options)
                .await
                .map_err(WebError::Graphics)?
        } else {
            // The device comes first: if there is none, the canvas is still free for WebGL2.
            let graphics = GraphicsContext::request(&instance, None)
                .await
                .map_err(WebError::Graphics)?;
            let target = graphics
                .create_surface(surface, options)
                .map_err(WebError::Graphics)?;
            (graphics, target)
        };
        let signal = signal.clone();
        graphics.set_device_lost_callback(move |_, _| {
            let _ = signal.try_send(());
        });
        let mut painter = UiPainter::with_graphics(&graphics);
        for font in fonts {
            painter.register_font(font.clone())?;
        }
        Ok(Self {
            graphics,
            target,
            painter,
        })
    }
}

struct State {
    runtime: Runtime,
    services: Rc<Services>,
    ui: Ui,
    painter: UiPainter,
    target: RenderTarget<'static>,
    graphics: GraphicsContext,
    /// Frame-clock milliseconds of the first frame of this device.
    first_frame: Option<f64>,
    /// The canvas gave no texture and needs a new surface.
    surface_lost: bool,
    /// Canvas size in CSS pixels.
    logical: [f32; 2],
    scale: f32,
    position: [f32; 2],
    buttons: PointerButtons,
    /// Time, position, target and count of the last primary press.
    clicks: Option<(f64, [f32; 2], Option<ElementId>, u8)>,
    /// Whether the drawing buffer has no pixels, so nothing is drawn or hit.
    /// True until the first frame has measured the canvas.
    suspended: bool,
    /// Whether a text input had focus at the last drawn frame.
    text_focus: bool,
    caret_visible: bool,
    /// Frame-clock milliseconds of the next caret toggle.
    blink_at: f64,
    cursor: &'static str,
    /// Paint revision and buffer size of the last drawn frame. The browser keeps the
    /// canvas until the next one.
    drawn: Option<(u64, [u32; 2])>,
    /// Frame-clock milliseconds of an update of the mirror that waits.
    mirror_at: Option<f64>,
}

/// What the host schedules after input or a frame.
struct Schedule {
    frame: bool,
    /// Frame-clock milliseconds of the next timed wakeup.
    wake: Option<f64>,
    cursor: Option<&'static str>,
    text: TextFocus,
}

fn now(window: &Window) -> f64 {
    window.performance().map_or(0., |p| p.now())
}
pub(super) fn report(error: &dyn fmt::Display) {
    console::error_1(&format!("rxui: {error}").into());
}
fn modifiers(shift: bool, control: bool, alt: bool, meta: bool) -> Modifiers {
    Modifiers {
        shift,
        control,
        alt,
        meta,
    }
}

impl Host {
    fn elapsed_ms(&self) -> f64 {
        (now(&self.window) - self.started).max(0.)
    }
    fn attach(self: &Rc<Self>) -> Result<(), WebError> {
        let weak = Rc::downgrade(self);
        let with_host = |weak: &Weak<Self>, f: &dyn Fn(&Self)| {
            if let Some(host) = weak.upgrade() {
                f(&host);
            }
        };
        let frame = {
            let weak = weak.clone();
            FrameCallback::new(move |_: f64| with_host(&weak, &|host| host.frame()))
        };
        let timer = {
            let weak = weak.clone();
            TimerCallback::new(move || {
                with_host(&weak, &|host| {
                    host.timer.set(None);
                    host.request_frame();
                })
            })
        };
        let resize = {
            let weak = weak.clone();
            TimerCallback::new(move || with_host(&weak, &|host| host.request_frame()))
        };
        let observer = ResizeObserver::new(resize.as_ref().unchecked_ref())?;
        // The host owns the table before the first registration. From here `Drop`
        // undoes what was added, also when a later step fails.
        *self.callbacks.borrow_mut() = Some(Callbacks {
            frame,
            timer,
            _resize: resize,
            observer,
            events: Vec::new(),
        });
        self.claim_canvas()?;
        for name in EVENTS {
            self.on(&self.canvas, name, move |host, event| {
                if let Err(error) = host.event(name, event) {
                    report(&error);
                }
            })?;
        }
        // wgpu does not report a lost WebGL2 context. A WebGPU canvas never gets these events.
        self.on(&self.canvas, "webglcontextlost", |host, event| {
            // Otherwise the browser never gives the context back.
            event.prevent_default();
            host.context_lost.set(true);
            if let Ok(mut state) = host.state.try_borrow_mut() {
                state.surface_lost = true;
            }
            // Now, because how long the device has drawn sets the wait.
            host.recover();
        })?;
        self.on(&self.canvas, "webglcontextrestored", |host, _| {
            host.context_lost.set(false);
            if host.parked.take() {
                host.retry_gpu(Duration::ZERO);
            }
        })?;
        for name in FIELD_KEYS {
            self.on_field(name, move |host, event| {
                if let Err(error) = host.event(name, event) {
                    report(&error);
                }
            })?;
        }
        for name in FIELD_EDITS {
            self.on_field(name, move |host, event| {
                if let Some(edit) = host.field.edit(name, event)
                    && let Err(error) = host.edit(edit)
                {
                    report(&error);
                }
            })?;
        }
        // Before anything on the page moves the focus.
        self.listen_to(&self.window, "keydown", true, |host, event| {
            let key: &KeyboardEvent = event.unchecked_ref();
            host.tab.set((key.key() == "Tab").then(|| key.shift_key()));
        })?;
        self.listen_to(&self.window, "keyup", true, |host, _| host.tab.set(None))?;
        // Zoom and monitor changes alter the pixel ratio without resizing the box.
        self.on(&self.window, "resize", |host, _| host.request_frame())?;
        for query in PREFERENCES {
            if let Some(list) = self.window.match_media(query)? {
                self.on(&list, "change", |host, _| host.preferences_changed())?;
            }
        }
        if let Some(mirror) = &self.mirror {
            let root = mirror.borrow().root.clone();
            for name in ["click", "focusin", "keydown", "input", "change"] {
                self.on(&root, name, move |host, event| {
                    if let Err(error) = host.assist(name, event) {
                        report(&error);
                    }
                })?;
            }
            // The canvas can be fixed, sticky, or in a scroll container that the mirror is not in.
            self.listen_to(&self.window, "scroll", true, |host, event| {
                // The document itself for the page.
                let area = event.target().and_then(|t| t.dyn_into::<Node>().ok());
                if area.is_some_and(|area| area.contains(Some(&host.canvas))) {
                    host.align();
                }
            })?;
        }
        if let Some(callbacks) = self.callbacks.borrow().as_ref() {
            callbacks.observer.observe(&self.canvas);
        }
        // A canvas that already has the focus gets no event for it.
        if self.canvas.matches(":focus")? {
            self.field.holder.set(Holder::Canvas);
        }
        Ok(())
    }
    /// Adds a listener that `Drop` removes.
    fn on(
        &self,
        target: &EventTarget,
        name: &'static str,
        run: impl Fn(&Self, &Event) + 'static,
    ) -> Result<(), WebError> {
        self.listen_to(target, name, false, run)
    }
    /// Listens to the hidden input, whichever it is. Focus events only capture.
    fn on_field(
        &self,
        name: &'static str,
        run: impl Fn(&Self, &Event) + 'static,
    ) -> Result<(), WebError> {
        self.listen_to(&self.field.frame, name, true, run)
    }
    fn listen_to(
        &self,
        target: &EventTarget,
        name: &'static str,
        capture: bool,
        run: impl Fn(&Self, &Event) + 'static,
    ) -> Result<(), WebError> {
        let host = self.this.clone();
        let callback = EventCallback::new(move |event: Event| {
            if let Some(host) = host.upgrade() {
                run(&host, &event);
            }
        });
        // Wheel and touch defaults can only be cancelled by non-passive listeners.
        let options = AddEventListenerOptions::new();
        options.set_passive(false);
        options.set_capture(capture);
        target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            callback.as_ref().unchecked_ref(),
            &options,
        )?;
        if let Some(callbacks) = self.callbacks.borrow_mut().as_mut() {
            callbacks
                .events
                .push((target.clone(), name, callback, capture));
        }
        Ok(())
    }
    fn preferences_changed(&self) {
        let preferences = preferences(&self.window);
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return report(&WebError::Busy);
        };
        let motion = preferences.reduce_motion;
        let mut themes = state.services.themes.borrow_mut();
        let motion_changed = themes.preferences().reduce_motion != motion;
        themes.set_preferences(preferences);
        drop(themes);
        if motion_changed {
            state.runtime.set_reduce_motion(motion);
        }
        let schedule = state.finish_input(false);
        drop(state);
        if let Err(error) = self.after_input(schedule) {
            report(&error);
        }
    }
    /// Serves task wakes in turns of their own until the host is dropped.
    fn listen(self: &Rc<Self>, signals: async_channel::Receiver<()>) {
        let weak = Rc::downgrade(self);
        wasm_bindgen_futures::spawn_local(async move {
            while signals.recv().await.is_ok() {
                let Some(host) = weak.upgrade() else { return };
                let behind = host.run_tasks();
                host.recover();
                drop(host);
                if behind {
                    // A wake alone would run before the browser draws or reads input.
                    sleep(Duration::ZERO).await;
                }
            }
        });
    }
    /// Starts to replace a lost device or surface. The view keeps its state and takes input,
    /// and the canvas shows the next frame once the browser provides a device again.
    fn recover(&self) {
        let Ok(state) = self.state.try_borrow() else {
            return;
        };
        if !state.lost() || self.recovering.replace(true) {
            return;
        }
        let drew = state
            .first_frame
            .map(|at| Duration::from_secs_f64((self.elapsed_ms() - at).max(0.) / 1000.));
        drop(state);
        let mut recovery = self.recovery.borrow_mut();
        let wait = recovery.next(drew);
        if !wait.is_zero() && recovery.report() {
            report(&"the graphics device was lost again, so the next attempts wait longer");
        }
        drop(recovery);
        self.retry_gpu(wait);
    }
    /// Tries for a new device after `wait`, and again until there is one.
    fn retry_gpu(&self, mut wait: Duration) {
        let weak = self.this.clone();
        wasm_bindgen_futures::spawn_local(async move {
            loop {
                sleep(wait).await;
                let Some(host) = weak.upgrade() else { return };
                if host.context_lost.get() {
                    // Nothing works before `webglcontextrestored`, which goes on from here.
                    host.parked.set(true);
                    return;
                }
                let (canvas, fonts) = (host.canvas.clone(), host.fonts.clone());
                let backend = host.backend;
                let signal = host.signal.clone();
                drop(host);
                let gpu = Gpu::new(backend, &canvas, &fonts, &signal).await;
                let Some(host) = weak.upgrade() else { return };
                match gpu {
                    // No callback runs across an await, so nothing else borrows the state.
                    Ok(gpu) => {
                        host.state.borrow_mut().replace_gpu(gpu);
                        host.recovering.set(false);
                        host.request_frame();
                        // The new device can be lost already.
                        let _ = signal.try_send(());
                        return;
                    }
                    Err(error) => {
                        // After a crash the browser may have no adapter for a while.
                        let mut recovery = host.recovery.borrow_mut();
                        if recovery.report() {
                            report(&error);
                        }
                        wait = recovery.next(None);
                    }
                }
            }
        });
    }
    /// Delivers finished tasks. Returns whether more wait for the next turn.
    fn run_tasks(&self) -> bool {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            let _ = self.signal.try_send(());
            return true;
        };
        let (_, behind) = state.runtime.deliver_tasks(Some(TASK_BUDGET));
        let schedule = state.finish_input(false);
        drop(state);
        if let Err(error) = self.after_input(schedule) {
            report(&error);
        }
        behind
    }
    /// Makes the canvas focusable and keeps touch input from panning the page,
    /// recording each change so `Drop` can undo it.
    fn claim_canvas(&self) -> Result<(), WebError> {
        let mut claimed = self.claimed.borrow_mut();
        let style = self.canvas.style();
        claimed.cursor = inline(&style, "cursor");
        if self.canvas.get_attribute("tabindex").is_none() {
            self.canvas.set_tab_index(0);
            claimed.tab_index = true;
        }
        let prior = inline(&style, "touch-action");
        style.set_property("touch-action", "none")?;
        claimed.touch_action = Some(prior);
        Ok(())
    }
    fn release_capture(&self) {
        if let Some(pointer) = self.capture.take() {
            // The browser may already have released it.
            let _ = self.canvas.release_pointer_capture(pointer);
        }
    }
    fn request_frame(&self) {
        if self.frame.get().is_some() {
            return;
        }
        let callbacks = self.callbacks.borrow();
        let Some(callbacks) = callbacks.as_ref() else {
            return;
        };
        match self
            .window
            .request_animation_frame(callbacks.frame.as_ref().unchecked_ref())
        {
            Ok(handle) => self.frame.set(Some(handle)),
            Err(error) => report(&WebError::from(error)),
        }
    }
    /// Keeps one timer armed for the earliest wakeup.
    fn wake_at(&self, deadline: Option<f64>) {
        if let Some((handle, armed)) = self.timer.get() {
            if deadline.is_some_and(|deadline| deadline >= armed) {
                return;
            }
            self.window.clear_timeout_with_handle(handle);
            self.timer.set(None);
        }
        let Some(deadline) = deadline else {
            return;
        };
        let callbacks = self.callbacks.borrow();
        let Some(callbacks) = callbacks.as_ref() else {
            return;
        };
        let delay = (deadline - self.elapsed_ms())
            .clamp(0., i32::MAX as f64)
            .ceil() as i32;
        match self
            .window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                callbacks.timer.as_ref().unchecked_ref(),
                delay,
            ) {
            Ok(handle) => self.timer.set(Some((handle, deadline))),
            Err(error) => report(&WebError::from(error)),
        }
    }
    /// Applies what the view needs from the page, and focus changes that had to wait for the
    /// view. Call it whenever the state has been used and is free again.
    fn after_input(&self, schedule: Result<Schedule, WebError>) -> Result<(), WebError> {
        let applied = self.apply(schedule);
        let Some(left) = self.late_focus.take() else {
            return applied;
        };
        let mut state = self.state.try_borrow_mut().map_err(|_| WebError::Busy)?;
        let mut changed = false;
        if left {
            self.release_capture();
            changed |= state.deactivate()?;
        }
        changed |= state
            .ui
            .set_active(self.field.holder.get() != Holder::Nothing);
        let schedule = state.finish_input(changed);
        drop(state);
        applied.and(self.apply(schedule))
    }
    fn apply(&self, schedule: Result<Schedule, WebError>) -> Result<(), WebError> {
        let schedule = schedule?;
        if let Some(cursor) = schedule.cursor {
            self.canvas.style().set_property("cursor", cursor)?;
        }
        if schedule.frame {
            self.request_frame();
        }
        self.wake_at(schedule.wake);
        // The description comes first, or a screen reader reads the old one.
        if let Some(mirror) = &self.mirror
            && mirror.borrow().focus != schedule.text.session.0
            && let Ok(mut state) = self.state.try_borrow_mut()
            // The next frame reports an error.
            && matches!(state.prepare_input(), Ok(true))
        {
            self.describe(&mut state, true);
        }
        self.field.sync(&schedule.text)?;
        Ok(())
    }
    /// Updates the mirror from the prepared view, or leaves that for later. `now` does not. An
    /// error is only reported, because the view works without the mirror.
    fn describe(&self, state: &mut State, now: bool) {
        let Some(mirror) = &self.mirror else {
            return;
        };
        let mut mirror = mirror.borrow_mut();
        let updated = if state.suspended {
            mirror.clear(&self.field).map_err(WebError::from)
        } else if state.ui.is_prepared() {
            let time = self.elapsed_ms();
            let next = mirror.update(&state.ui, state.scale, time, now, &self.field);
            next.map(|at| state.mirror_at = at).map_err(WebError::from)
        } else {
            Ok(())
        };
        if let Err(error) = updated {
            report(&error);
        }
    }
    fn align(&self) {
        if let Some(mirror) = &self.mirror
            && let Err(error) = mirror.borrow().align()
        {
            report(&WebError::from(error));
        }
    }
    /// Does what assistive technology asks for through an element of the mirror.
    fn assist(&self, name: &str, event: &Event) -> Result<(), WebError> {
        let Some(mirror) = &self.mirror else {
            return Ok(());
        };
        let request = mirror.borrow().request(name, event);
        let action = request.and_then(|request| mirror.borrow().tree.action(request));
        let done = match action {
            Some(action) => {
                event.prevent_default();
                self.semantic_action(action)
            }
            None => Ok(()),
        };
        match name {
            // The view has the focus on the control now, and the page has it on the holder.
            "focusin" if self.field.holder.get() == Holder::Nothing => self.canvas.focus()?,
            "focusin" if !self.field.keeps_focus() => self.field.regain()?,
            "input" | "change" => mirror.borrow().settle(event),
            _ => {}
        }
        done
    }
    fn semantic_action(&self, action: SemanticAction) -> Result<(), WebError> {
        let mut state = self.state.try_borrow_mut().map_err(|_| WebError::Busy)?;
        if !state.prepare_input()? {
            return Ok(());
        }
        let State {
            ui,
            runtime,
            painter,
            ..
        } = &mut *state;
        let changed = ui.semantic_action(runtime, action, painter)?;
        if changed {
            state.show_caret(self.elapsed_ms());
        }
        let schedule = state.finish_input(changed);
        if changed && matches!(state.prepare_input(), Ok(true)) {
            // The answer is read at once.
            self.describe(&mut state, true);
        }
        drop(state);
        self.after_input(schedule)?;
        self.menu_fallback()
    }
    fn frame(&self) {
        self.frame.set(None);
        let Ok(mut state) = self.state.try_borrow_mut() else {
            // A listener is running; draw once it has returned.
            self.request_frame();
            return;
        };
        if self.redraw.take() {
            state.drawn = None;
        }
        state.mirror_at = None;
        let rect = self.canvas.get_bounding_client_rect();
        let mut schedule = state.draw(
            [rect.width() as f32, rect.height() as f32],
            self.window.device_pixel_ratio() as f32,
            self.elapsed_ms(),
        );
        if let Ok(schedule) = &mut schedule {
            self.describe(&mut state, false);
            self.align();
            schedule.wake = next_wake(schedule.wake, state.mirror_at);
        }
        drop(state);
        self.recover();
        if let Err(error) = self.after_input(schedule) {
            // No further frame is scheduled, so a persistent error is reported once
            // per input or resize instead of sixty times a second.
            report(&error);
        }
    }
    fn mirrored(&self, target: Option<EventTarget>) -> bool {
        let element = target.and_then(|t| t.dyn_into::<Element>().ok());
        let root = self.mirror.as_ref().map(|m| m.borrow().root.clone());
        element.is_some_and(|e| root.is_some_and(|root| root.contains(Some(&e))))
    }
    fn event(&self, name: &str, event: &Event) -> Result<(), WebError> {
        // Ignore secondary touches before they can focus the canvas or end
        // the primary gesture, even while the canvas is collapsed.
        if name.starts_with("pointer") && !event.unchecked_ref::<DomPointerEvent>().is_primary() {
            return Ok(());
        }
        let touch = name.starts_with("pointer")
            && event.unchecked_ref::<DomPointerEvent>().pointer_type() == "touch";
        let on_field = event.target().as_deref() == Some(self.field.input().as_ref());
        match name {
            "pointerdown" => {
                self.tab.set(None);
                self.field.touching.set(touch);
                // Focusing dispatches `focus` synchronously, so do it before borrowing.
                if self.field.holder.get() == Holder::Nothing {
                    self.canvas.focus()?;
                }
            }
            "pointerup" | "pointercancel" => self.field.touching.set(false),
            "focus" | "blur" if self.field.moving.get() => return Ok(()),
            // `assist` gives it back.
            "blur" if self.mirrored(event.unchecked_ref::<FocusEvent>().related_target()) => {
                return Ok(());
            }
            "focus" => {
                self.field.holder.set(if on_field {
                    Holder::Field
                } else {
                    Holder::Canvas
                });
                self.field.expose(on_field)?;
            }
            "blur" => {
                self.field.holder.set(Holder::Nothing);
                self.field.clear();
                self.field.expose(false)?;
            }
            // Secondary presses belong to the view, and a press must not take the focus
            // back from the text field.
            "contextmenu" | "mousedown" => {
                event.prevent_default();
                return Ok(());
            }
            _ => {}
        }
        if name.starts_with("before") {
            // Chromium and WebKit then allow the Edit menu and `execCommand` to copy and
            // paste although the canvas holds no DOM text.
            event.prevent_default();
            return Ok(());
        }
        let Ok(mut state) = self.state.try_borrow_mut() else {
            if matches!(name, "focus" | "blur") {
                let left = name == "blur" || self.late_focus.get() == Some(true);
                self.late_focus.set(Some(left));
                return Ok(());
            }
            return Err(WebError::Busy);
        };
        let time = self.elapsed_ms();
        let mut tapped_text = false;
        let used = |used| InputResult {
            changed: used,
            default_prevented: used,
        };
        let handled = if needs_geometry(name) {
            state.prepare_input().and_then(|ready| match name {
                // A release that cannot be routed ends the gesture without
                // activating anything.
                "pointerup" if !ready => {
                    self.release_capture();
                    state.cancel_pointer().map(used)
                }
                _ if !ready => Ok(used(false)),
                "wheel" => state.wheel(event.unchecked_ref()).map(used),
                "copy" | "cut" | "paste" => {
                    state.transfer(name, event.unchecked_ref(), time).map(used)
                }
                "keydown" | "keyup" => {
                    state.key(event.unchecked_ref(), name == "keydown", self.mac, time)
                }
                _ => {
                    let pointer: &DomPointerEvent = event.unchecked_ref();
                    if name == "pointerdown" {
                        // Keep receiving the gesture when it leaves the canvas.
                        let id = pointer.pointer_id();
                        if self.canvas.set_pointer_capture(id).is_ok() {
                            self.capture.set(Some(id));
                        }
                    } else if name == "pointerup" {
                        // The browser releases capture after the last button.
                        self.capture.set(None);
                        let at = [pointer.offset_x() as f32, pointer.offset_y() as f32];
                        let target = state.ui.click_target(at);
                        tapped_text = touch
                            && self.field.holder.get() == Holder::Field
                            && target.is_some()
                            && target == state.ui.focused_element();
                    }
                    state.pointer(name, pointer, time).map(used)
                }
            })
        } else {
            // Focus changes and cancellation hit nothing, so they also apply to a
            // collapsed canvas and to a view whose preparation fails.
            match name {
                "focus" => {
                    let active = state.ui.set_active(true);
                    match self.tab.take() {
                        Some(reverse) => state
                            .prepare_input()
                            .map(|ready| ready && state.ui.focus_from_page(reverse) || active),
                        None => Ok(active),
                    }
                }
                "blur" => {
                    self.release_capture();
                    state.deactivate()
                }
                "pointercancel" => {
                    self.release_capture();
                    state.cancel_pointer()
                }
                _ => Ok(false),
            }
            .map(used)
        };
        let schedule = handled.and_then(|handled| {
            // What the view used must not also scroll the page or replace the clipboard.
            // The field never takes pasted text or gives up its own.
            if (handled.default_prevented || on_field && matches!(name, "cut" | "paste"))
                && matches!(
                    name,
                    "wheel" | "keydown" | "keyup" | "copy" | "cut" | "paste"
                )
            {
                event.prevent_default();
            }
            state.finish_input(handled.changed)
        });
        drop(state);
        self.after_input(schedule)?;
        if tapped_text {
            self.field.refocus()?;
        }
        self.menu_fallback()
    }
    /// Text from an input method or a software keyboard.
    fn edit(&self, input: TextInputEvent) -> Result<(), WebError> {
        let mut state = self.state.try_borrow_mut().map_err(|_| WebError::Busy)?;
        if !state.prepare_input()? {
            return Ok(());
        }
        let State {
            ui,
            runtime,
            painter,
            ..
        } = &mut *state;
        ui.text_input(runtime, input, painter)?;
        state.show_caret(self.elapsed_ms());
        let schedule = state.finish_input(true);
        drop(state);
        self.after_input(schedule)
    }
    /// Applies a standard command chosen in one of the view's own menus, such as Copy, when
    /// no action handled it.
    fn menu_fallback(&self) -> Result<(), WebError> {
        let Ok(mut state) = self.state.try_borrow_mut() else {
            return Ok(());
        };
        let Some(id) = state.runtime.inner.menu_fallback.take() else {
            return Ok(());
        };
        let time = self.elapsed_ms();
        if id == CommandId::of::<crate::standard_commands::Paste>() {
            // The browser gives a menu no paste event, so this waits for the clipboard, and
            // perhaps for the user's permission. The focus can move meanwhile.
            let target = state.ui.focused_element();
            let host = self.this.clone();
            let text = read_text();
            wasm_bindgen_futures::spawn_local(async move {
                let text = text.await;
                let Some(host) = host.upgrade() else { return };
                let pasted = text.map_err(WebError::from).and_then(|text| {
                    let mut state = host.state.try_borrow_mut().map_err(|_| WebError::Busy)?;
                    if state.ui.focused_element() != target || !host.field.keeps_focus() {
                        return Ok(());
                    }
                    state.command_default(id, Some(text), time)?;
                    let schedule = state.finish_input(true);
                    drop(state);
                    host.after_input(schedule)
                });
                if let Err(error) = pasted {
                    report(&error);
                }
            });
            return Ok(());
        }
        let changed = state.command_default(id, None, time)?;
        let schedule = state.finish_input(changed);
        drop(state);
        self.after_input(schedule)
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if let Some(handle) = self.frame.take() {
            let _ = self.window.cancel_animation_frame(handle);
        }
        if let Some((handle, _)) = self.timer.take() {
            self.window.clear_timeout_with_handle(handle);
        }
        self.release_capture();
        let claimed = self.claimed.get_mut();
        let style = self.canvas.style();
        if claimed.tab_index && self.canvas.get_attribute("tabindex").as_deref() == Some("0") {
            let _ = self.canvas.remove_attribute("tabindex");
        }
        if let Some(prior) = &claimed.touch_action {
            restore(&style, "touch-action", "none", prior);
        }
        let cursor = self.state.get_mut().cursor;
        if !cursor.is_empty() {
            restore(&style, "cursor", cursor, &claimed.cursor);
        }
        if let Some(callbacks) = self.callbacks.get_mut().take() {
            callbacks.observer.disconnect();
            for (target, name, callback, capture) in &callbacks.events {
                let _ = target.remove_event_listener_with_callback_and_bool(
                    name,
                    callback.as_ref().unchecked_ref(),
                    *capture,
                );
            }
        }
    }
}

impl State {
    fn lost(&self) -> bool {
        self.surface_lost || self.graphics.is_device_lost()
    }
    fn replace_gpu(&mut self, gpu: Gpu) {
        self.graphics = gpu.graphics;
        self.target = gpu.target;
        self.painter = gpu.painter;
        self.surface_lost = false;
        self.first_frame = None;
        self.drawn = None;
        // The new painter has shaped no text yet.
        self.ui.invalidate_geometry();
    }
    /// Brings geometry up to date so input is routed against what is on screen.
    /// Returns false while the drawing buffer has no pixels.
    fn prepare_input(&mut self) -> Result<bool, WebError> {
        if self.suspended {
            return Ok(false);
        }
        if self
            .ui
            .needs_prepare(&self.runtime)
            .map_err(UiError::from)?
            || self.ui.measurement_generation() != TextMeasure::generation(&self.painter)
        {
            self.ui
                .prepare(&mut self.runtime, self.logical, &mut self.painter)?;
        }
        Ok(self.ui.is_prepared())
    }
    /// Gives the view a theme that changed since the last call. Returns whether one did.
    fn apply_theme(&mut self) -> Result<bool, WebError> {
        let changed = self.services.themes.borrow_mut().take_changed();
        let Some(theme) = changed else {
            return Ok(false);
        };
        self.ui.set_theme(theme)?;
        Ok(true)
    }
    /// Flushes effects and reports what to schedule.
    fn finish_input(&mut self, changed: bool) -> Result<Schedule, WebError> {
        self.runtime.flush()?;
        let frame = self.apply_theme()?
            || changed
            || self
                .ui
                .needs_prepare(&self.runtime)
                .map_err(UiError::from)?;
        self.schedule(frame)
    }
    fn schedule(&mut self, frame: bool) -> Result<Schedule, WebError> {
        let cursor = css_cursor(self.ui.cursor());
        // A caret nobody can see must not wake the page.
        let caret =
            (!self.suspended && !self.lost() && self.ui.has_text_focus()).then_some(self.blink_at);
        let wake = next_wake(
            self.runtime
                .next_wakeup()
                .map(|at| at.as_secs_f64() * 1000.),
            next_wake(caret, self.mirror_at),
        );
        let text = self.text_focus()?;
        Ok(Schedule {
            text,
            frame,
            wake,
            cursor: (cursor != self.cursor).then(|| {
                self.cursor = cursor;
                cursor
            }),
        })
    }
    fn text_focus(&mut self) -> Result<TextFocus, WebError> {
        let ui = &mut self.ui;
        let mode = if self.suspended || ui.raw_keyboard() {
            Mode::Keys
        } else if ui.accepts_ime() {
            Mode::Edit
        } else if ui.accepts_text_input() {
            Mode::Password
        } else if ui.has_text_focus() {
            Mode::Read
        } else {
            Mode::Keys
        };
        Ok(TextFocus {
            mode,
            session: (ui.focused_element(), ui.ime_reset_revision()),
            caret: if mode == Mode::Edit {
                ui.ime_cursor_area(&mut self.painter)?
            } else {
                None
            },
        })
    }
    fn draw(&mut self, css: [f32; 2], scale: f32, time: f64) -> Result<Schedule, WebError> {
        let scale = if scale.is_finite() && scale > 0. {
            scale
        } else {
            1.
        };
        // Views and their timers go on without a device. Only drawing waits for one.
        let lost = self.lost();
        let limit = self.graphics.device().limits().max_texture_dimension_2d;
        let [width, height] = buffer_size(css, scale, limit);
        if !lost {
            self.target.resize(width, height).map_err(UiError::from)?;
        }
        if css != self.logical || scale != self.scale {
            self.logical = css;
            self.scale = scale;
            self.ui.invalidate_geometry();
        }
        self.runtime
            .begin_frame(Duration::from_secs_f64(time / 1000.));
        self.runtime.flush()?;
        self.apply_theme()?;
        // A nonzero CSS size can still round to an empty buffer.
        self.suspended = width == 0 || height == 0;
        if self.suspended {
            // The next drawn frame restarts the blink with the caret shown.
            self.text_focus = false;
            return self.schedule(false);
        }
        let text_focus = self.ui.has_text_focus();
        if text_focus && !self.text_focus {
            // A newly focused input starts with its caret shown.
            self.show_caret(time);
        } else if text_focus && time >= self.blink_at {
            self.caret_visible = !self.caret_visible;
            self.ui.set_caret_visible(self.caret_visible);
            self.blink_at = time + BLINK_MS;
        }
        self.text_focus = text_focus;
        self.ui
            .prepare(&mut self.runtime, self.logical, &mut self.painter)?;
        if lost {
            // The new device requests a frame, which continues any animation.
            return self.schedule(false);
        }
        let next = (self.ui.paint_revision(), [width, height]);
        if self.drawn == Some(next)
            && !self.painter.text_atlas_full(&self.ui)
            && !self.runtime.animation_frame_requested()
        {
            let again = self
                .ui
                .needs_prepare(&self.runtime)
                .map_err(UiError::from)?;
            return self.schedule(again);
        }
        self.drawn = None;
        self.painter
            .prepare(&self.ui, &self.target.render_format(), scale)?;
        let mut frame = match self.target.begin_frame() {
            Ok(frame) => frame,
            Err(FrameError::Retry) => return self.schedule(true),
            Err(FrameError::Suspended) => return self.schedule(false),
            Err(FrameError::SurfaceLost) => {
                self.surface_lost = true;
                return self.schedule(false);
            }
            Err(error) => return Err(WebError::Frame(error)),
        };
        // Theme colors are linear, as the clear color is.
        let [r, g, b, a] = self.ui.theme().color(ThemeColor::Background).map(f64::from);
        self.painter
            .compose(&self.ui, &mut frame, scale, |frame, ui| {
                let mut pass = frame
                    .render_pass()
                    .clear_color(wgpu::Color { r, g, b, a })
                    .begin()?;
                ui.paint(&mut pass)
            })?;
        frame.finish().map_err(UiError::from)?;
        self.drawn = Some(next);
        self.first_frame.get_or_insert(time);
        let again = self.runtime.animation_frame_requested()
            || self
                .ui
                .needs_prepare(&self.runtime)
                .map_err(UiError::from)?;
        self.schedule(again)
    }
    /// What a standard command does to the focused text, as in the native host. `pasted` is
    /// the clipboard text for Paste. Returns whether it did something.
    fn command_default(
        &mut self,
        id: CommandId,
        pasted: Option<String>,
        time: f64,
    ) -> Result<bool, WebError> {
        use crate::standard_commands::{Copy, Cut};
        if !self.ui.native_command_info(id).is_some_and(|i| i.enabled) {
            return Ok(false);
        }
        let input = if id == CommandId::of::<Copy>() || id == CommandId::of::<Cut>() {
            let Some(text) = self.ui.selected_text().map(str::to_owned) else {
                return Ok(false);
            };
            self.services.write_text(text)?;
            if id == CommandId::of::<Copy>() {
                return Ok(true);
            }
            TextInputEvent::Insert(String::new())
        } else {
            match command_edit(id, pasted) {
                Some(edit) => edit,
                None => return Ok(false),
            }
        };
        self.ui
            .native_text_input(&mut self.runtime, input, &mut self.painter)?;
        self.show_caret(time);
        Ok(true)
    }
    /// A `copy`, `cut` or `paste` event.
    fn transfer(
        &mut self,
        name: &str,
        event: &ClipboardEvent,
        time: f64,
    ) -> Result<bool, WebError> {
        use crate::standard_commands::{Copy, Cut, Paste};
        let data = event.clipboard_data();
        let mut pasted = None;
        let id = match name {
            "copy" => CommandId::of::<Copy>(),
            "cut" => CommandId::of::<Cut>(),
            _ => {
                let text = data.as_ref().and_then(|d| d.get_data("text/plain").ok());
                pasted = Some(text.unwrap_or_default());
                CommandId::of::<Paste>()
            }
        };
        match &pasted {
            Some(text) => self.services.begin_paste(text.clone()),
            None => self.services.begin_copy(),
        }
        let handled = match self.ui.dispatch_command_id(&mut self.runtime, id) {
            Ok(CommandStatus::Unhandled) => self.command_default(id, pasted, time),
            Ok(_) => Ok(true),
            Err(error) => Err(error.into()),
        };
        let copied = self.services.end_transfer();
        if let (Some(data), Some(text)) = (data, copied) {
            data.set_data("text/plain", &text)?;
        }
        handled
    }
    fn show_caret(&mut self, time: f64) -> bool {
        self.blink_at = time + BLINK_MS;
        self.caret_visible = true;
        self.ui.set_caret_visible(true)
    }
    fn pointer(
        &mut self,
        name: &str,
        event: &DomPointerEvent,
        time: f64,
    ) -> Result<bool, WebError> {
        let modifiers = modifiers(
            event.shift_key(),
            event.ctrl_key(),
            event.alt_key(),
            event.meta_key(),
        );
        let extend = modifiers.shift;
        let position = [event.offset_x() as f32, event.offset_y() as f32];
        let send = |state: &mut Self, event, count| {
            state
                .ui
                .pointer_with_text_clicks(
                    &mut state.runtime,
                    event,
                    &mut state.painter,
                    extend,
                    count,
                )
                .map_err(WebError::from)
        };
        let moved = PointerEvent::Motion {
            position,
            modifiers,
        };
        match name {
            "pointermove" => {
                self.position = position;
                if let Some((_, at, _, _)) = self.clicks
                    && (at[0] - position[0]).hypot(at[1] - position[1]) > MULTI_CLICK_DISTANCE
                {
                    self.clicks = None;
                }
                send(self, moved, 1)
            }
            "pointerdown" => {
                let Some(button) = pointer_button(event.button()) else {
                    return Ok(false);
                };
                self.position = position;
                // Touch presses arrive without a preceding move.
                let mut changed = send(self, moved, 1)?;
                let count = if button == PointerButton::Primary {
                    self.click_count(time, position)
                } else {
                    1
                };
                self.buttons.set(button, true);
                changed |= send(
                    self,
                    PointerEvent::Down {
                        position,
                        button,
                        modifiers,
                    },
                    count,
                )?;
                changed |= self.show_caret(time);
                Ok(changed)
            }
            "pointerup" => {
                let Some(button) = pointer_button(event.button()) else {
                    return Ok(false);
                };
                if !self.buttons.contains(button) {
                    return Ok(false);
                }
                self.position = position;
                self.buttons.set(button, false);
                let mut changed = send(
                    self,
                    PointerEvent::Up {
                        position,
                        button,
                        modifiers,
                    },
                    1,
                )?;
                // A lifted finger no longer hovers anything.
                if event.pointer_type() == "touch" {
                    changed |= send(self, PointerEvent::Left, 1)?;
                }
                Ok(changed)
            }
            "pointerleave" => send(self, PointerEvent::Left, 1),
            _ => self.cancel_pointer(),
        }
    }
    fn click_count(&mut self, time: f64, position: [f32; 2]) -> u8 {
        let target = self.ui.click_target(position);
        let count = self
            .clicks
            .filter(|(at, last, id, count)| {
                time - at <= MULTI_CLICK_MS
                    && (last[0] - position[0]).hypot(last[1] - position[1]) <= MULTI_CLICK_DISTANCE
                    && *id == target
                    && *count < 3
            })
            .map_or(1, |(_, _, _, count)| count + 1);
        self.clicks = Some((time, position, target, count));
        count
    }
    /// Releases held buttons without activating anything, then ends capture.
    fn cancel_pointer(&mut self) -> Result<bool, WebError> {
        let held = std::mem::take(&mut self.buttons);
        self.clicks = None;
        let mut changed = false;
        for button in PointerButton::ALL {
            if held.contains(button) {
                changed |= self.ui.pointer(
                    &mut self.runtime,
                    PointerEvent::CancelledUp {
                        position: self.position,
                        button,
                        modifiers: Modifiers::default(),
                    },
                )?;
            }
        }
        changed |= self
            .ui
            .pointer(&mut self.runtime, PointerEvent::Cancelled)?;
        Ok(changed)
    }
    fn deactivate(&mut self) -> Result<bool, WebError> {
        let changed = self.cancel_pointer()?;
        Ok(self.ui.set_active(false) | changed)
    }
    fn wheel(&mut self, event: &WheelEvent) -> Result<bool, WebError> {
        let (delta, source) = wheel_delta(
            [event.delta_x(), event.delta_y()],
            event.delta_mode(),
            self.logical,
        );
        let position = [event.offset_x() as f32, event.offset_y() as f32];
        let modifiers = modifiers(
            event.shift_key(),
            event.ctrl_key(),
            event.alt_key(),
            event.meta_key(),
        );
        // Browsers report a trackpad pinch as a wheel with Ctrl, which nobody holds.
        if modifiers.control {
            let (ui, runtime) = (&mut self.ui, &mut self.runtime);
            let held = Modifiers {
                control: false,
                ..modifiers
            };
            let zoom = pinch_delta(delta[1]);
            if ui.pinch(runtime, position, zoom, PinchPhase::Changed, held)? {
                return Ok(true);
            }
        }
        let result =
            self.ui
                .wheel_with_source(&mut self.runtime, position, delta, modifiers, source)?;
        Ok(result.changed || result.default_prevented)
    }
    fn key(
        &mut self,
        event: &KeyboardEvent,
        pressed: bool,
        mac: bool,
        time: f64,
    ) -> Result<InputResult, WebError> {
        // Keys of a composition, including the Enter or Escape that ends it, belong to
        // the input method and reach no listener, shortcut or control. Software keyboards
        // send the same code for every key; their edits arrive through the text field.
        if composing(event.is_composing(), event.key_code()) {
            return Ok(InputResult::default());
        }
        let key = KeyEvent {
            key: logical_key(&event.key()),
            physical_key: physical_key(&event.code()),
            pressed,
            repeat: event.repeat(),
            modifiers: modifiers(
                event.shift_key(),
                event.ctrl_key(),
                event.alt_key(),
                event.meta_key(),
            ),
        };
        let (result, caret) = route_key(
            &mut self.ui,
            &mut self.runtime,
            &mut self.painter,
            &key,
            mac,
        )?;
        if caret {
            self.show_caret(time);
        }
        Ok(result)
    }
}
