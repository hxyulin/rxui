//! The listeners and frames of one canvas.
use super::{
    bitmap::Bitmap,
    clipboard::{PageClipboard, Transfer, during},
    field::{Edit, Field, Holder, Kind, Session},
    graphics::GraphicsError,
    input::{Input, PageWindow},
    mirror::Mirror,
    now,
    renderer::{Renderer, WindowCanvas},
    settings,
    translate::{is_composing, key, key_code, picture_size, text, wheel_distance},
    unseen::Unseen,
};
use crate::{
    Cursor, Density, Entity, Key, KeyEvent, Modifiers, MotionEvent, RawKeyEvent, Rendering,
    ThemeMode, Themes, View, WheelPhase, Window as Content, app,
    clipboard::set_clipboard,
    close,
    engine::Engine,
    focus::{has_mac_keys, set_mac_keys},
    scene::Color,
    theme, timer,
    value::set_waker,
};
use std::{
    cell::{Cell, RefCell},
    fmt,
    rc::{Rc, Weak},
    time::Duration,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{
    AddEventListenerOptions, ClipboardEvent, Event, EventTarget, FocusEvent, HtmlCanvasElement,
    KeyboardEvent, MouseEvent, Node, PointerEvent, ResizeObserver, WheelEvent, Window, console,
};

/// A finger that moves this far scrolls.
const SLOP: f32 = 8.;
/// The longest side of a picture that the CPU draws.
const LIMIT: u32 = 16384;

/// Events of the canvas.
const POINTER: [&str; 7] = [
    "pointermove",
    "pointerdown",
    "pointerup",
    "pointercancel",
    "pointerleave",
    "contextmenu",
    "mousedown",
];
/// What assistive technology does to elements of the mirror.
const REQUESTS: [&str; 6] = ["click", "focusin", "keydown", "input", "change", "scroll"];
/// Events of the canvas and of the hidden field.
const KEYS: [&str; 10] = [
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
const EDITS: [&str; 5] = [
    "compositionstart",
    "compositionend",
    "beforeinput",
    "input",
    "selectionchange",
];

/// The drawing API used by one canvas, including which GPU API the browser granted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WebBackend {
    /// CPU drawing into a 2D context.
    Cpu,
    /// WebGPU, with the `wgpu` feature.
    WebGpu,
    /// WebGL2, with the `webgl` feature.
    WebGl2,
}

/// Why a view cannot be in a canvas.
#[derive(Debug)]
#[non_exhaustive]
pub enum WebError {
    /// The code does not run in a page, but for example in a worker.
    NoPage,
    /// The page has no `<canvas>` with this id.
    NoCanvas(String),
    /// The canvas already has a context of another kind.
    CanvasInUse,
    /// The canvas could not use the required drawing API.
    BackendUnavailable(WebBackend, String),
    /// The font has no face that can be used.
    InvalidFont,
    /// Drawing failed.
    Graphics(GraphicsError),
    /// A call of the browser failed.
    Browser(String),
}
impl fmt::Display for WebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPage => f.write_str("this is not the thread of a page"),
            Self::NoCanvas(id) => write!(f, "the page has no canvas with the id {id:?}"),
            Self::CanvasInUse => f.write_str("the canvas already has another context"),
            Self::BackendUnavailable(backend, reason) => {
                write!(f, "{backend:?} is unavailable: {reason}")
            }
            Self::InvalidFont => f.write_str("a font has no usable face"),
            Self::Graphics(error) => write!(f, "drawing failed: {error}"),
            Self::Browser(error) => write!(f, "the browser failed: {error}"),
        }
    }
}
impl std::error::Error for WebError {}
impl From<GraphicsError> for WebError {
    fn from(error: GraphicsError) -> Self {
        Self::Graphics(error)
    }
}
impl From<JsValue> for WebError {
    fn from(error: JsValue) -> Self {
        Self::Browser(format!("{error:?}"))
    }
}
fn report(error: &dyn fmt::Display) {
    console::error_1(&format!("rxui: {error}").into());
}
/// Writes panics to the console, which otherwise shows only `unreachable`.
pub fn log_panics() {
    std::panic::set_hook(Box::new(|info| report(&info)));
}

/// Shows a view in a `<canvas>` of the page.
#[derive(Debug)]
#[must_use = "`mount` or `spawn` shows the view"]
pub struct WebCanvas {
    id: String,
    fonts: Vec<Vec<u8>>,
    family: Option<String>,
    rendering: Rendering,
    required: Option<WebBackend>,
    background: Option<Color>,
    is_above: bool,
    has_accessibility: bool,
}
impl WebCanvas {
    /// Selects the canvas by its id.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            fonts: Vec::new(),
            family: None,
            rendering: Rendering::Auto,
            required: None,
            background: None,
            is_above: false,
            has_accessibility: true,
        }
    }
    /// Adds a TrueType or OpenType font. The first one is the default.
    pub fn font(mut self, data: impl Into<Vec<u8>>) -> Self {
        self.fonts.push(data.into());
        self
    }
    /// Selects the family of all text.
    pub fn font_family(mut self, family: impl Into<String>) -> Self {
        self.family = Some(family.into());
        self
    }
    /// Selects what draws. A GPU preference allows fallback to the CPU.
    /// Calling this clears a previous [`Self::require_backend`].
    pub fn rendering(mut self, rendering: Rendering) -> Self {
        self.rendering = rendering;
        self.required = None;
        self
    }
    /// Use exactly this API or fail before constructing the view. This overrides
    /// [`Self::rendering`]. A transparent canvas with [`Self::above_page`] requires the CPU.
    /// If a failed attempt already acquired a context, use a fresh canvas for a different API.
    pub fn require_backend(mut self, backend: WebBackend) -> Self {
        self.required = Some(backend);
        self
    }
    /// The themes of all canvases, instead of those of RXUI.
    pub fn themes(self, themes: Themes) -> Self {
        theme::set_themes(themes);
        self
    }
    /// Chooses among the themes. By default, they follow the browser. See
    /// [`Cx::set_theme_mode`](crate::Cx::set_theme_mode) for a change later.
    pub fn theme_mode(self, mode: ThemeMode) -> Self {
        theme::set_theme_mode(mode);
        self
    }
    /// How much room text and controls take. See [`Cx::set_density`](crate::Cx::set_density) for a
    /// change later.
    pub fn density(self, density: Density) -> Self {
        theme::set_density(density);
        self
    }
    /// The color behind everything. By default, it is that of the theme.
    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }
    /// Lets the page show through where no element is, for example a `<video>` that CSS puts
    /// below the canvas. There is no background then, and the CPU draws: the browser mixes sRGB
    /// values, and only the CPU backend allows for that.
    pub fn above_page(mut self) -> Self {
        self.is_above = true;
        self
    }
    /// Whether screen readers find the elements of the view. By default they do: the page gets one
    /// invisible element over the canvas for each of them. A browser does not tell whether anybody
    /// uses them, so they are always there. Turn this off if the page itself describes the canvas.
    ///
    /// The canvas gets the role `group` and is part of the view for a screen reader. Give it an
    /// `aria-label`, which names the group.
    pub fn accessibility(mut self, is_on: bool) -> Self {
        self.has_accessibility = is_on;
        self
    }
    /// Shows the view from `root` until the result is dropped.
    ///
    /// # Errors
    ///
    /// Fails without the canvas, if it is in use, or if a font or required backend cannot be used.
    pub async fn mount<V: View>(
        self,
        root: impl FnOnce() -> Entity<V>,
    ) -> Result<WebApp, WebError> {
        let page = web_sys::window().ok_or(WebError::NoPage)?;
        let platform = page.navigator().platform().unwrap_or_default();
        set_mac_keys(
            ["Mac", "iPhone", "iPad"]
                .iter()
                .any(|p| platform.contains(p)),
        );
        let document = page.document().ok_or(WebError::NoPage)?;
        let element = (document.get_element_by_id(&self.id))
            .and_then(|element| element.dyn_into::<HtmlCanvasElement>().ok())
            .ok_or(WebError::NoCanvas(self.id))?;
        let mut engine = Engine::new();
        for font in self.fonts {
            engine.load_font(font).map_err(|_| WebError::InvalidFont)?;
        }
        if let Some(family) = self.family {
            engine.set_family(family);
        }
        let (renderer, output) = output(
            &element,
            engine,
            self.rendering,
            self.required,
            self.is_above,
        )
        .await?;
        crate::app::set_rendering(renderer.rendering());
        // Before the first window, which asks for the theme.
        settings::prepare();
        let mut content = Content::new(&root(), [0.; 2], 1.);
        content.set_background(self.background);
        content.set_tab_leaves(true);
        set_clipboard(PageClipboard);
        let native = PageWindow {
            document,
            element: element.clone(),
            cursor: Cursor::default(),
            hides_cursor: false,
        };
        Host::start(
            page,
            element,
            State {
                content,
                canvas: match self.is_above {
                    true => WindowCanvas::above(),
                    false => WindowCanvas::new(None),
                },
                renderer,
                output,
                css: [0.; 2],
                input: Input {
                    has_left: true,
                    ..Input::default()
                },
                native,
                finger: None,
            },
            self.has_accessibility,
        )
        .map(WebApp)
    }
    /// Shows the view as long as the page exists. An error goes to the console.
    pub fn spawn<V: View>(self, root: impl FnOnce() -> Entity<V> + 'static) {
        wasm_bindgen_futures::spawn_local(async move {
            match self.mount(root).await {
                Ok(app) => app.forget(),
                Err(error) => report(&error),
            }
        });
    }
}

/// A view in a canvas. Dropping it removes the view and all listeners. The canvas keeps its last
/// picture and its context.
#[must_use = "dropping it removes the view"]
pub struct WebApp(Rc<Host>);
impl fmt::Debug for WebApp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("WebApp")
    }
}
impl WebApp {
    /// Whether the GPU draws the canvas.
    pub fn is_gpu(&self) -> bool {
        self.backend() != WebBackend::Cpu
    }
    /// The API actually drawing this canvas, after any fallback.
    pub fn backend(&self) -> WebBackend {
        self.0.backend
    }
    /// Schedule a browser frame to process pending changes. Repeated requests coalesce.
    /// Unchanged content keeps its picture.
    pub fn request_frame(&self) {
        self.0.request_frame();
    }
    /// Shows the view as long as the page exists.
    pub fn forget(self) {
        std::mem::forget(self);
    }
}

enum Output {
    Bitmap(Box<Bitmap>),
    #[cfg(feature = "wgpu")]
    Gpu(WebBackend),
}
async fn output(
    element: &HtmlCanvasElement,
    engine: Engine,
    rendering: Rendering,
    required: Option<WebBackend>,
    is_above: bool,
) -> Result<(Renderer, Output), WebError> {
    let wants_gpu = required.map_or(rendering == Rendering::Gpu && !is_above, |api| {
        api != WebBackend::Cpu
    });
    if let Some(api) = required.filter(|_| wants_gpu) {
        let reason = if is_above {
            Some("transparent canvases need the CPU")
        } else if api == WebBackend::WebGl2 && !cfg!(feature = "webgl") {
            Some("enable the webgl feature")
        } else if !cfg!(feature = "wgpu") {
            Some("enable the wgpu feature")
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(WebError::BackendUnavailable(api, reason.into()));
        }
    }
    #[cfg(feature = "wgpu")]
    if wants_gpu {
        for api in [WebBackend::WebGpu, WebBackend::WebGl2] {
            let webgl = api == WebBackend::WebGl2;
            if required.is_some_and(|want| want != api) || webgl && !cfg!(feature = "webgl") {
                continue;
            }
            match super::gpu::Gpu::for_canvas(element, webgl).await {
                Ok(gpu) => return Ok((Renderer::with_gpu(engine, gpu), Output::Gpu(api))),
                Err(error) if required.is_some() => {
                    return Err(WebError::BackendUnavailable(api, error.to_string()));
                }
                Err(error) => log::info!("the canvas tries something else: {error}"),
            }
        }
    }
    let bitmap = Bitmap::new(element, is_above)?.ok_or(WebError::CanvasInUse)?;
    let renderer = Renderer::new(engine, Rendering::Cpu)?;
    Ok((renderer, Output::Bitmap(Box::new(bitmap))))
}

/// A finger on the canvas.
struct Finger {
    /// Where it was when the content last followed it.
    at: [f32; 2],
    scrolls: bool,
}
struct State {
    /// The elements. Each canvas has its own, so a movable stays in it.
    content: Content,
    canvas: WindowCanvas,
    renderer: Renderer,
    output: Output,
    /// The size of the canvas. Zero before the first frame.
    css: [f64; 2],
    input: Input,
    native: PageWindow,
    finger: Option<Finger>,
}

type Listener = Closure<dyn FnMut(Event)>;
type Callback = Closure<dyn FnMut()>;
struct Callbacks {
    frame: Callback,
    timer: Callback,
    observer: ResizeObserver,
    /// `observer` calls it.
    _resized: Callback,
    listeners: Vec<(EventTarget, &'static str, Listener, bool)>,
}
/// What the page had before.
#[derive(Default)]
struct Before {
    has_tab_index: bool,
    touch_action: String,
}
struct Host {
    this: Weak<Self>,
    page: Window,
    element: HtmlCanvasElement,
    field: Field,
    /// None without accessibility.
    mirror: Option<RefCell<Mirror>>,
    /// When the mirror wants its next update, in seconds.
    mirror_at: Cell<Option<f64>>,
    backend: WebBackend,
    /// Listeners of the view run while this is borrowed, so they cannot run while the host calls
    /// the browser in a way that sends events.
    state: RefCell<State>,
    callbacks: RefCell<Option<Callbacks>>,
    before: RefCell<Before>,
    /// The animation frame that was asked for.
    frame: Cell<Option<i32>>,
    /// The timer for the caret and for `cx.after`, and when it rings in seconds.
    timer: Cell<Option<(i32, f64)>>,
    /// The canvas can have another size.
    is_resized: Cell<bool>,
    /// Tab is down, and whether Shift is too. If the canvas gets the focus now, it came by Tab.
    tab: Cell<Option<bool>>,
    #[cfg(feature = "wgpu")]
    recovery: Recovery,
}
#[cfg(feature = "wgpu")]
#[derive(Default)]
struct Recovery {
    is_running: Cell<bool>,
    /// The browser took the WebGL2 context, and has not given it back.
    has_no_context: Cell<bool>,
}
thread_local! {
    /// All canvases of the page, for [`set_waker`].
    static HOSTS: RefCell<Vec<Weak<Host>>> = const { RefCell::new(Vec::new()) };
    static UNSEEN: RefCell<Unseen> = RefCell::default();
    /// Whether the timer for [`UNSEEN`] runs.
    static LOOKS: Cell<bool> = const { Cell::new(false) };
}
/// Handles messages and changes that no frame takes in time, because the page is hidden. A browser
/// runs the timers of a hidden page only about once in a second, or later still.
fn look() {
    // Handlers run in here, and wake the page again.
    LOOKS.set(true);
    let mut unseen = UNSEEN.take();
    let next = unseen.turn(now());
    UNSEEN.set(unseen);
    if let Some(at) = timer::next().map(|at| at.as_secs_f64()) {
        // Without a frame, no window asks when the next one is due. One of them is enough.
        let host = HOSTS.with_borrow(|hosts| hosts.iter().find_map(Weak::upgrade));
        if let Some(host) = host
            && host.timer.get().is_none_or(|timer| at < timer.1)
        {
            host.wake_at(Some(at));
        }
    }
    let Some((time, page)) = next.zip(web_sys::window()) else {
        return LOOKS.set(false);
    };
    let run = Closure::once_into_js(look);
    let wait = ((time - now()) * 1e3).ceil().max(0.) as i32;
    let result =
        page.set_timeout_with_callback_and_timeout_and_arguments_0(run.unchecked_ref(), wait);
    if let Err(error) = result {
        LOOKS.set(false);
        report(&WebError::from(error));
    }
}

impl Host {
    fn start(
        page: Window,
        element: HtmlCanvasElement,
        state: State,
        has_accessibility: bool,
    ) -> Result<Rc<Self>, WebError> {
        let field = Field::new(&element)?;
        let mirror = match has_accessibility {
            true => Some(RefCell::new(Mirror::new(&element, &field, now())?)),
            false => None,
        };
        let host = Rc::new_cyclic(|this| Self {
            this: this.clone(),
            page,
            element,
            field,
            mirror,
            mirror_at: Cell::new(None),
            backend: match &state.output {
                Output::Bitmap(_) => WebBackend::Cpu,
                #[cfg(feature = "wgpu")]
                Output::Gpu(api) => *api,
            },
            state: RefCell::new(state),
            callbacks: RefCell::new(None),
            before: RefCell::default(),
            frame: Cell::new(None),
            timer: Cell::new(None),
            is_resized: Cell::new(true),
            tab: Cell::new(None),
            #[cfg(feature = "wgpu")]
            recovery: Recovery::default(),
        });
        host.listen()?;
        HOSTS.with_borrow_mut(|hosts| {
            hosts.retain(|host| host.strong_count() > 0);
            hosts.push(host.this.clone());
        });
        // A listener of the view can run now, so this only asks for a frame.
        set_waker(|| {
            HOSTS.with_borrow(|hosts| {
                hosts
                    .iter()
                    .filter_map(Weak::upgrade)
                    .for_each(|host| host.request_frame());
            });
            if !LOOKS.get() {
                look();
            }
        });
        host.request_frame();
        Ok(host)
    }
    fn callback(&self, run: impl Fn(&Self) + 'static) -> Callback {
        let host = self.this.clone();
        Closure::new(move || {
            if let Some(host) = host.upgrade() {
                run(&host);
            }
        })
    }
    fn listen(&self) -> Result<(), WebError> {
        let frame = self.callback(|host| {
            host.frame.set(None);
            host.draw();
        });
        let timer = self.callback(|host| {
            host.timer.set(None);
            timer::set_now(Duration::from_secs_f64(now()));
            host.request_frame();
            // A hidden page has no frames.
            if timer::is_due() && !LOOKS.get() {
                look();
            }
        });
        // This runs before the browser shows the page. A frame later, it would have shown the old
        // picture in the new size.
        let resized = self.callback(|host| {
            host.is_resized.set(true);
            host.draw();
        });
        let observer = ResizeObserver::new(resized.as_ref().unchecked_ref())?;
        // From here on, `Drop` takes back what was done, also after an error.
        self.callbacks.replace(Some(Callbacks {
            frame,
            timer,
            observer,
            _resized: resized,
            listeners: Vec::new(),
        }));
        let style = self.element.style();
        self.before.replace(Before {
            has_tab_index: self.element.has_attribute("tabindex"),
            touch_action: style.get_property_value("touch-action")?,
        });
        if !self.element.has_attribute("tabindex") {
            self.element.set_tab_index(0);
        }
        // The browser would scroll the page with a finger, and take the pointer away.
        style.set_property("touch-action", "none")?;

        for name in POINTER {
            self.on(&self.element, name, false, move |host, event| {
                host.pointer(name, event)
            })?;
        }
        self.on(&self.element, "wheel", false, |host, event| {
            host.wheel(event.unchecked_ref())
        })?;
        for (target, captures) in [(self.element.as_ref(), false), (&*self.field.frame, true)] {
            for name in KEYS {
                self.on(target, name, captures, move |host, event| {
                    host.keyboard(name, event)
                })?;
            }
        }
        for name in EDITS {
            self.on(&self.field.frame, name, true, move |host, event| match host
                .field
                .edit(name, event)
            {
                Some(edit) => host.edit(edit),
                None => Ok(()),
            })?;
        }
        if let Some(mirror) = &self.mirror {
            let root = mirror.borrow().root.clone();
            for name in REQUESTS {
                // `scroll` does not bubble.
                self.on(&root, name, true, move |host, event| {
                    host.assist(name, event)
                })?;
            }
            // The canvas can be fixed, sticky, or in an area that the mirror is not in.
            self.on(&self.page, "scroll", true, |host, event| {
                // The document itself for the page.
                let area = event.target().and_then(|t| t.dyn_into::<Node>().ok());
                match &host.mirror {
                    Some(mirror) if area.is_some_and(|a| a.contains(Some(&host.element))) => {
                        Ok(mirror.borrow().align()?)
                    }
                    _ => Ok(()),
                }
            })?;
        }
        // Before anything on the page moves the focus.
        self.on(&self.page, "keydown", true, |host, event| {
            let event: &KeyboardEvent = event.unchecked_ref();
            host.tab
                .set((event.key() == "Tab").then(|| event.shift_key()));
            Ok(())
        })?;
        self.on(&self.page, "keyup", true, |host, _| {
            host.tab.set(None);
            Ok(())
        })?;
        self.on(&self.page, "beforeunload", false, |_, event| {
            // The browser then asks the user in its own words.
            if !close::can_leave() {
                event.prevent_default();
            }
            Ok(())
        })?;
        for name in ["pointerlockchange", "pointerlockerror", "fullscreenchange"] {
            let Some(document) = self.page.document() else {
                return Err(WebError::NoPage);
            };
            self.on(&document, name, false, move |host, _| {
                host.with(|state| state.window_event(name));
                Ok(())
            })?;
        }
        // Zoom and another screen change the scale, and maybe not the size.
        self.on(&self.page, "resize", false, |host, _| {
            host.is_resized.set(true);
            host.request_frame();
            Ok(())
        })?;
        self.on(
            &self.element,
            "contextrestored",
            false,
            |host, _| match &mut host.state.borrow_mut().output {
                Output::Bitmap(bitmap) => Ok(bitmap.show_all()?),
                #[cfg(feature = "wgpu")]
                Output::Gpu(_) => Ok(()),
            },
        )?;
        #[cfg(feature = "wgpu")]
        {
            self.on(&self.element, "webglcontextlost", false, |host, event| {
                // Otherwise the browser never gives it back.
                event.prevent_default();
                host.recovery.has_no_context.set(true);
                Ok(())
            })?;
            self.on(&self.element, "webglcontextrestored", false, |host, _| {
                host.recovery.has_no_context.set(false);
                host.recover();
                Ok(())
            })?;
        }
        if let Some(callbacks) = &*self.callbacks.borrow() {
            callbacks.observer.observe(&self.element);
        }
        // A canvas that has the focus gets no event for it.
        if self.element.matches(":focus")? {
            self.field.holder.set(Holder::Canvas);
            self.with(|state| state.focus(true));
        }
        Ok(())
    }
    fn on(
        &self,
        target: &EventTarget,
        name: &'static str,
        captures: bool,
        run: impl Fn(&Self, &Event) -> Result<(), WebError> + 'static,
    ) -> Result<(), WebError> {
        let host = self.this.clone();
        let listener = Listener::new(move |event: Event| {
            if let Some(host) = host.upgrade()
                && let Err(error) = run(&host, &event)
            {
                report(&error);
            }
        });
        let options = AddEventListenerOptions::new();
        // Only such a listener can keep the wheel from the page.
        options.set_passive(false);
        options.set_capture(captures);
        target.add_event_listener_with_callback_and_add_event_listener_options(
            name,
            listener.as_ref().unchecked_ref(),
            &options,
        )?;
        if let Some(callbacks) = &mut *self.callbacks.borrow_mut() {
            (callbacks.listeners).push((target.clone(), name, listener, captures));
        }
        Ok(())
    }

    fn request_frame(&self) {
        if self.frame.get().is_some() {
            return;
        }
        if let Some(callbacks) = &*self.callbacks.borrow() {
            let run = callbacks.frame.as_ref().unchecked_ref();
            match self.page.request_animation_frame(run) {
                Ok(id) => self.frame.set(Some(id)),
                Err(error) => report(&WebError::from(error)),
            }
        }
    }
    /// Keeps one timer for the caret and for `cx.after`. It asks for a frame when it rings, so a
    /// hidden tab ends the blinking.
    fn wake_at(&self, time: Option<f64>) {
        if self.timer.get().map(|timer| timer.1) == time {
            return;
        }
        if let Some((id, _)) = self.timer.take() {
            self.page.clear_timeout_with_handle(id);
        }
        if let (Some(time), Some(callbacks)) = (time, &*self.callbacks.borrow()) {
            let run = callbacks.timer.as_ref().unchecked_ref();
            let wait = ((time - now()) * 1e3).ceil().max(0.) as i32;
            match (self.page).set_timeout_with_callback_and_timeout_and_arguments_0(run, wait) {
                Ok(id) => self.timer.set(Some((id, time))),
                Err(error) => report(&WebError::from(error)),
            }
        }
    }
    /// Lets `f` change the state, and then does what the window needs from the page.
    fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> Option<R> {
        // Code of the view caused an event of the browser. The window is in use then.
        let Ok(mut state) = self.state.try_borrow_mut() else {
            self.request_frame();
            return None;
        };
        let is_active = self.field.holder.get() != Holder::Nothing;
        let time = Duration::from_secs_f64(now());
        timer::set_now(time);
        if is_active {
            state.content.set_time(time);
        }
        let result = f(&mut state);
        let State {
            content,
            input,
            native,
            ..
        } = &mut *state;
        // Browsers allow fullscreen and a lock only while the event of a press runs, so now.
        input.fulfill(content, native, now());
        native.show_cursor(content.cursor());
        let window = &state.content;
        let is_visible = !state.css.contains(&0.);
        if is_visible && state.canvas.needs_frame(window) {
            self.request_frame();
        }
        let caret_wakes = window.wakes_at().filter(|_| is_active && is_visible);
        let bars = window.bars_hide_at().filter(|_| is_visible);
        let motion = window.moves_at().filter(|_| is_visible);
        let values = crate::animation::next();
        let mirror = (self.mirror_at.get()).map(|at| Duration::from_secs_f64(at.max(0.)));
        let mirror = mirror.filter(|_| is_visible);
        let wakes = [caret_wakes, bars, timer::next(), values, motion, mirror];
        let wakes = wakes.into_iter().flatten().min();
        let (session, caret) = (session(window), window.caret_rect());
        let piece = piece(window);
        // The description comes before the focus, or a screen reader reads the old one.
        if let Some(mirror) = &self.mirror
            && let Err(error) = mirror.borrow_mut().follow(window, &self.field, is_active)
        {
            report(&WebError::from(error));
        }
        // Moving the focus sends events.
        drop(state);
        self.wake_at(wakes.map(|time| time.as_secs_f64()));
        let synced = self.field.sync(session, caret);
        if let Err(error) = synced.and_then(|()| self.field.fill_piece(piece)) {
            report(&WebError::from(error));
        }
        Some(result)
    }

    /// Draws all changes. This is the frame of the browser, or the canvas has a new size.
    fn draw(&self) {
        app::refuse_requests("a page");
        let drawn = self.with(|state| {
            let scale = self.page.device_pixel_ratio().max(0.01);
            let is_resized = self.is_resized.take();
            if is_resized {
                let rect = self.element.get_bounding_client_rect();
                state.css = [rect.width(), rect.height()];
            }
            let drawn = state.draw(scale);
            if matches!(drawn, Ok(true))
                && let Err(error) = self.describe(state, scale, is_resized)
            {
                // The view works without the mirror.
                report(&error);
            }
            drawn
        });
        match drawn {
            Some(Ok(true)) => {}
            // The GPU is behind.
            Some(Ok(false)) => self.request_frame(),
            Some(Err(error)) => self.failed(error),
            None => {}
        }
    }
    /// Tells assistive technology what the last frame changed, or leaves that for later.
    fn describe(&self, state: &mut State, scale: f64, is_resized: bool) -> Result<(), WebError> {
        let Some(mirror) = &self.mirror else {
            return Ok(());
        };
        let mut mirror = mirror.borrow_mut();
        let window = &mut state.content;
        if state.css.contains(&0.) {
            self.mirror_at.set(None);
            return Ok(mirror.clear(window, &self.field)?);
        }
        if is_resized {
            mirror.align()?;
        }
        if state.canvas.needs_frame(window) && mirror.can_wait(now()) {
            // Another frame comes first.
            return Ok(());
        }
        let has_focus = self.field.holder.get() != Holder::Nothing;
        // The number that the frame got, or sizes would differ by its rounding.
        let scale = f64::from(scale as f32);
        let next = mirror.update(window, &self.field, scale, now(), has_focus)?;
        self.mirror_at.set(next);
        Ok(())
    }
    /// Somebody waits for what the mirror says next.
    fn hurry(&self) {
        if let Some(mirror) = &self.mirror {
            mirror.borrow().is_urgent.set(true);
        }
    }
    /// Does what assistive technology asks for through an element of the mirror.
    fn assist(&self, name: &str, event: &Event) -> Result<(), WebError> {
        let Some(mirror) = &self.mirror else {
            return Ok(());
        };
        let request = match self.state.try_borrow() {
            Ok(state) => mirror.borrow().request(&state.content, name, event),
            Err(_) => return Ok(()),
        };
        let mut is_led = name == "focusin";
        if let Some(request) = request {
            event.prevent_default();
            let focus = self.with(|state| {
                let before = state.content.accessibility_focus();
                state.content.accessibility_action(&request);
                before
            });
            // The answer is read at once.
            self.hurry();
            self.draw();
            // A press can open a list or a dialog, which then waits for keys.
            let now = self.state.try_borrow();
            is_led |= now.is_ok_and(|s| Some(s.content.accessibility_focus()) != focus);
        }
        match name {
            // The view has the focus on the control now, and the page has to have it here.
            _ if is_led && self.field.holder.get() == Holder::Nothing => self.element.focus()?,
            "focusin" if !self.field.has_page_focus() => self.field.regain()?,
            "input" | "change" | "scroll" => mirror.borrow_mut().settle(event),
            _ => {}
        }
        Ok(())
    }
    fn failed(&self, error: WebError) {
        let WebError::Graphics(error) = error else {
            return report(&error);
        };
        #[cfg(feature = "wgpu")]
        if self.backend != WebBackend::Cpu {
            log::warn!("the canvas needs a new device: {error}");
            return self.recover();
        }
        let again = self.with(|state| state.renderer.recover(error, [&mut state.canvas]));
        match again {
            Some(Err(error)) => report(&error),
            _ => self.request_frame(),
        }
    }
    /// Asks for new devices until there is one, with more and more time in between. The view goes
    /// on without one.
    #[cfg(feature = "wgpu")]
    fn recover(&self) {
        if self.recovery.has_no_context.get() || self.recovery.is_running.replace(true) {
            return;
        }
        let host = self.this.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let mut wait = 0;
            loop {
                sleep(wait).await;
                let Some(this) = host.upgrade() else { return };
                if this.recovery.has_no_context.get() {
                    // `webglcontextrestored` starts this again.
                    this.recovery.is_running.set(false);
                    return;
                }
                let element = this.element.clone();
                let webgl = this.backend == WebBackend::WebGl2;
                drop(this);
                let gpu = super::gpu::Gpu::for_canvas(&element, webgl).await;
                let Some(this) = host.upgrade() else { return };
                match gpu {
                    Ok(gpu) => {
                        // Nothing else runs between two events.
                        let state = &mut *this.state.borrow_mut();
                        state.renderer.set_gpu(gpu, &mut state.canvas);
                        this.recovery.is_running.set(false);
                        this.request_frame();
                        return;
                    }
                    Err(error) if wait == 0 => report(&error),
                    Err(_) => {}
                }
                wait = (wait * 2).clamp(500, 30_000);
            }
        });
    }

    fn pointer(&self, name: &str, event: &Event) -> Result<(), WebError> {
        if matches!(name, "contextmenu" | "mousedown") {
            // The second button belongs to the view, and a press must not take the focus from the
            // hidden field.
            event.prevent_default();
            return Ok(());
        }
        let event: &PointerEvent = event.unchecked_ref();
        if !event.is_primary() {
            return Ok(());
        }
        let is_touch = event.pointer_type() == "touch";
        match name {
            "pointerdown" => {
                self.tab.set(None);
                self.field.is_touching.set(is_touch);
                if self.field.holder.get() == Holder::Nothing {
                    self.element.focus()?;
                }
                // The canvas also gets what happens outside until the last button is up. An event
                // that a script made has no pointer.
                self.element.set_pointer_capture(event.pointer_id()).ok();
            }
            "pointerup" | "pointercancel" => self.field.is_touching.set(false),
            _ => {}
        }
        let had_keyboard = self.field.holder.get() == Holder::Field;
        let at = [event.offset_x() as f32, event.offset_y() as f32];
        let modifiers = held_keys(event);
        let is_tap = self.with(|state| {
            state.content.set_modifiers(modifiers);
            match name {
                "pointercancel" => {
                    state.cancel_pointer();
                    false
                }
                "pointerleave" => {
                    state.input.has_left = true;
                    if state.input.buttons.is_empty() {
                        state.content.pointer_left();
                    }
                    false
                }
                _ if is_touch => state.finger(name, at),
                _ => {
                    if name == "pointerdown" {
                        // No button was down before.
                        state.input.bits = 0;
                    }
                    let delta = [event.movement_x(), event.movement_y()].map(f64::from);
                    if name == "pointermove" && delta != [0.; 2] {
                        let time = event.time_stamp() / 1e3;
                        let motion = MotionEvent { delta, time };
                        state.input.motion(&mut state.content, motion);
                    }
                    state.mouse(at, event.buttons());
                    false
                }
            }
        });
        if had_keyboard && is_tap == Some(true) {
            self.field.refocus()?;
        }
        Ok(())
    }
    fn wheel(&self, event: &WheelEvent) -> Result<(), WebError> {
        let at = [event.offset_x() as f32, event.offset_y() as f32];
        let was_used = self.with(|state| {
            if !event.ctrl_key() {
                state.content.set_modifiers(held_keys(event));
            }
            let delta = [event.delta_x(), event.delta_y()];
            if !state.input.capture.lock().is_active() {
                state.content.pointer_moved(at);
            }
            let [x, y] = wheel_distance(delta, event.delta_mode(), state.css);
            if event.ctrl_key() {
                // Browsers synthesize Ctrl for trackpad pinches. Keep it local to this
                // event and leave page zoom alone unless the view prevents it.
                let zoom = (-f64::from(y).clamp(-25., 25.) / 100.).exp_m1();
                state
                    .content
                    .pinch_with(crate::PinchPhase::Changed, zoom, held_keys(event))
            } else {
                state.content.wheel([x, y])
            }
        });
        if was_used == Some(true) {
            event.prevent_default();
        }
        Ok(())
    }
    fn keyboard(&self, name: &str, event: &Event) -> Result<(), WebError> {
        match name {
            "focus" | "blur" if self.field.is_moving.get() => {}
            // `assist` gives it back.
            "blur" if self.is_mirrored(event.unchecked_ref()) => {}
            "focus" => {
                let is_field = event.target().as_ref() == Some(self.field.input().as_ref());
                self.field.holder.set(match is_field {
                    true => Holder::Field,
                    false => Holder::Canvas,
                });
                let tab = self.tab.take();
                self.with(|state| {
                    state.focus(true);
                    tab.is_some_and(|back| state.content.focus_from_outside(back))
                });
            }
            "blur" => {
                self.field.holder.set(Holder::Nothing);
                self.field.clear();
                self.with(|state| {
                    state.content.composition_changed("", 0);
                    state.finger = None;
                    state.focus(false);
                });
            }
            "keydown" | "keyup" => {
                let event: &KeyboardEvent = event.unchecked_ref();
                self.hurry();
                if self.with(|state| state.key(event, name == "keydown")) == Some(true) {
                    event.prevent_default();
                }
            }
            "copy" | "cut" | "paste" => {
                let event: &ClipboardEvent = event.unchecked_ref();
                self.hurry();
                self.with(|state| state.transfer(name, event));
            }
            // Chromium and WebKit then let the Edit menu copy and paste.
            _ => event.prevent_default(),
        }
        Ok(())
    }
    /// Whether the focus goes to an element of the mirror.
    fn is_mirrored(&self, event: &FocusEvent) -> bool {
        let to = event.related_target();
        let to = to.and_then(|to| to.dyn_into::<Node>().ok());
        let mirror = self.mirror.as_ref();
        to.is_some_and(|to| mirror.is_some_and(|m| m.borrow().root.contains(Some(&to))))
    }
    fn edit(&self, edit: Edit) -> Result<(), WebError> {
        self.hurry();
        let known = self.field.text();
        let start = self.field.piece();
        self.with(|state| {
            let window = &mut state.content;
            if let Some(start) = start.filter(|_| window.focused_target().is_some())
                && !matches!(edit, Edit::Key(..))
            {
                return edit_document(window, edit, start, &known);
            }
            // The places mean nothing in another text.
            let select = |window: &mut Content, [anchor, caret]: [usize; 2]| {
                let input = window.focused_input().map(|(e, _)| e);
                if let Some(e) = input.filter(|e| window.tree.texts[*e as usize].as_str() == known)
                {
                    window.go_to(e, anchor, caret);
                }
                input.is_some()
            };
            let replace = |window: &mut Content, range: Option<std::ops::Range<usize>>| {
                if let Some(range) = range {
                    select(window, [range.start, range.end]);
                }
            };
            match edit {
                Edit::Compose(range, text, caret) => {
                    replace(window, range);
                    window.composition_changed(&text, caret)
                }
                Edit::Commit(range, text) => {
                    replace(window, range);
                    match text.is_empty() {
                        true => window.key_pressed(Key::Backspace),
                        false => window.text_committed(&text),
                    }
                }
                Edit::Select(ends) => select(window, ends),
                Edit::Key(key, by_word) => {
                    let mac = has_mac_keys();
                    window.key_pressed(KeyEvent {
                        key,
                        modifiers: Modifiers {
                            alt: by_word && mac,
                            control: by_word && !mac,
                            ..Modifiers::default()
                        },
                        is_repeat: false,
                    })
                }
            }
        });
        Ok(())
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        if let Some(id) = self.frame.take() {
            self.page.cancel_animation_frame(id).ok();
        }
        if let Some((id, _)) = self.timer.take() {
            self.page.clear_timeout_with_handle(id);
        }
        let Some(callbacks) = self.callbacks.get_mut().take() else {
            return;
        };
        callbacks.observer.disconnect();
        for (target, name, listener, captures) in &callbacks.listeners {
            let run = listener.as_ref().unchecked_ref();
            (target.remove_event_listener_with_callback_and_bool(name, run, *captures)).ok();
        }
        let before = self.before.get_mut();
        if !before.has_tab_index {
            self.element.remove_attribute("tabindex").ok();
        }
        let style = self.element.style();
        style
            .set_property("touch-action", &before.touch_action)
            .ok();
    }
}
#[cfg(feature = "wgpu")]
async fn sleep(milliseconds: i32) {
    if milliseconds == 0 {
        return;
    }
    let promise = web_sys::js_sys::Promise::new(&mut |done, _| {
        if let Some(page) = web_sys::window() {
            // Without a timer, the host would wait forever, as without a device.
            page.set_timeout_with_callback_and_timeout_and_arguments_0(&done, milliseconds)
                .ok();
        }
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.ok();
}

/// Does an edit of the field for an element that keeps its text itself. The field has the text
/// `known` from a byte of the document on.
fn edit_document(window: &mut Content, edit: Edit, start: usize, known: &str) -> bool {
    // The places mean nothing in another text.
    let is_known = piece(window).is_some_and(|now| now.0 == start && now.1 == known);
    let place = |range: Option<std::ops::Range<usize>>| {
        let range = range.filter(|_| is_known)?;
        Some(start + range.start..start + range.end)
    };
    match edit {
        Edit::Compose(range, text, caret) => {
            window.compose_in_target(place(range), &text, caret..caret)
        }
        Edit::Commit(range, text) => window.insert_in_target(place(range), &text),
        Edit::Select([anchor, caret]) if is_known => {
            window.select_in_target(start + anchor, start + caret)
        }
        _ => false,
    }
}
/// The text around the caret of an element that keeps it itself: where it starts, and the ends of
/// the selection in it.
fn piece(window: &Content) -> Option<(usize, String, [usize; 2])> {
    window.focused_target()?;
    let state = window.text_state()?.without_composition();
    let ends = [state.anchor, state.caret].map(|at| at - state.start);
    Some((state.start, state.text, ends))
}
/// The input of the window that has the focus.
fn session(window: &Content) -> Option<Session> {
    if let Some(input) = window.focused_target() {
        return Some(Session {
            input,
            kind: Kind::Area,
            is_read_only: false,
        });
    }
    let input = window.focused_input()?;
    let spec = &window.tree.input(input.0)?.spec;
    Some(Session {
        input,
        kind: match spec.area {
            _ if spec.is_password => Kind::Password,
            Some(_) => Kind::Area,
            None => Kind::Line,
        },
        is_read_only: spec.is_read_only(),
    })
}
/// The keys that are held during an event of the pointer or the wheel.
fn held_keys(event: &MouseEvent) -> Modifiers {
    Modifiers {
        shift: event.shift_key(),
        control: event.ctrl_key(),
        alt: event.alt_key(),
        meta: event.meta_key(),
    }
}

impl State {
    /// Returns false if the GPU has no room for a frame now.
    fn draw(&mut self, scale: f64) -> Result<bool, WebError> {
        let limit = match self.renderer.rendering() {
            #[cfg(feature = "wgpu")]
            Rendering::Gpu => self.renderer.gpu().map_or(LIMIT, |gpu| gpu.limit()),
            _ => LIMIT,
        };
        let size = picture_size(self.css, scale, limit);
        if size.contains(&0) {
            self.css = [0.; 2];
            return Ok(true);
        }
        let is_new_size = size != self.canvas.size();
        if !is_new_size && !self.canvas.needs_frame(&self.content) {
            return Ok(true);
        }
        if !self.renderer.ready(&mut self.canvas) {
            return Ok(false);
        }
        let (renderer, canvas) = (&mut self.renderer, &mut self.canvas);
        let window = &mut self.content;
        let scale = scale as f32;
        match &mut self.output {
            Output::Bitmap(bitmap) => {
                bitmap.draw(size, canvas, |canvas, target| {
                    renderer.draw(canvas, window, size, scale, target)
                })?;
            }
            #[cfg(feature = "wgpu")]
            Output::Gpu(_) => {
                let mut image = None;
                renderer.draw_into(canvas, window, size, scale, |renderer| {
                    let gpu = renderer.gpu().expect("it draws this canvas");
                    let (_, view) = image.insert(gpu.image(size)?);
                    Ok((&*view).into())
                })?;
                if let Some((image, _)) = image {
                    renderer.gpu().expect("as above").present(image);
                }
            }
        }
        Ok(true)
    }
    fn mouse(&mut self, at: [f32; 2], buttons: u16) {
        self.input.mouse(&mut self.content, at, buttons);
    }
    /// The canvas got the keyboard, or lost it.
    fn focus(&mut self, has_focus: bool) {
        (self.input).focus(has_focus, &mut self.content, &mut self.native);
    }
    /// The pointer lock or fullscreen changed, whoever asked for it.
    fn window_event(&mut self, name: &str) {
        let (window, native) = (&mut self.content, &mut self.native);
        match name {
            "pointerlockerror" => self.input.lock_refused(window, native),
            "pointerlockchange" if native.has_lock() => self.input.lock_started(window, native),
            "pointerlockchange" => {
                // The user can end it with Escape at any time. A request can still wait, if the
                // lock before it ends only now.
                if self.input.capture.lock().is_active() {
                    self.input.let_go(window, native);
                }
            }
            _ => {
                let is_on = native.is_fullscreen();
                self.input.fullscreen_ended(is_on, window, native, now());
            }
        }
    }
    /// Returns whether this was a tap.
    fn finger(&mut self, name: &str, at: [f32; 2]) -> bool {
        match name {
            "pointerdown" => {
                self.input.bits = 0;
                self.mouse(at, 1);
                self.finger = Some(Finger { at, scrolls: false });
                false
            }
            "pointerup" => {
                let scrolled = self.finger.take().is_some_and(|finger| finger.scrolls);
                match scrolled {
                    true => {
                        self.content.wheel_in(WheelPhase::Ended, [0.; 2]);
                    }
                    false => self.mouse(at, 0),
                }
                // A finger that is gone is above nothing.
                self.input.has_left = true;
                self.content.pointer_left();
                !scrolled
            }
            _ => {
                let window = &mut self.content;
                if window.is_captured() {
                    window.pointer_moved(at);
                    return false;
                }
                let Some(finger) = &mut self.finger else {
                    return false;
                };
                let by = [finger.at[0] - at[0], finger.at[1] - at[1]];
                if finger.scrolls || by[0].hypot(by[1]) > SLOP {
                    let is_first = !std::mem::replace(&mut finger.scrolls, true);
                    finger.at = at;
                    let phase = match is_first {
                        true => {
                            self.input.cancel_buttons(window);
                            WheelPhase::Began
                        }
                        false => WheelPhase::Changed,
                    };
                    window.wheel_in(phase, by);
                }
                false
            }
        }
    }
    fn cancel_pointer(&mut self) {
        if self.finger.take().is_some_and(|finger| finger.scrolls) {
            self.content.wheel_in(WheelPhase::Ended, [0.; 2]);
        }
        self.input.cancel_buttons(&mut self.content);
        self.input.has_left = true;
        self.content.pointer_left();
    }
    /// Returns whether the page must not use the key.
    fn key(&mut self, event: &KeyboardEvent, pressed: bool) -> bool {
        let window = &mut self.content;
        // An input method can take a key between its press and its release.
        if pressed && is_composing(event.is_composing(), event.key_code()) {
            return false;
        }
        let (name, code) = (event.key(), event.code());
        let mut modifiers = Modifiers {
            shift: event.shift_key(),
            control: event.ctrl_key(),
            alt: event.alt_key(),
            meta: event.meta_key(),
        };
        window.set_modifiers(modifiers);
        let raw = RawKeyEvent {
            code: key_code(&code),
            is_pressed: pressed,
            is_repeat: event.repeat(),
        };
        let was_used = self.input.raw_key(window, code.clone(), raw);
        if !pressed && name == "Meta" && has_mac_keys() {
            // Browsers on a Mac do not tell the release of a key while Command is held.
            self.input.release_keys(window);
        }
        if was_used {
            return true;
        }
        if !pressed {
            return false;
        }
        let has_input = window.focused_input().is_some();
        let key = key(&name, &code, modifiers);
        if has_input && modifiers.command() && matches!(key, Key::Char('c' | 'x' | 'v')) {
            // An event with the clipboard follows.
            return false;
        }
        if key == Key::Tab && event.repeat() {
            // A key that is held moves the focus once, and not out of the canvas.
            return window.focused().is_some();
        }
        let text = text(&name, modifiers, has_mac_keys());
        if text.is_some() && modifiers.control {
            // AltGr is no shortcut.
            (modifiers.control, modifiers.alt) = (false, false);
        }
        let repeat = event.repeat();
        window.key_pressed(KeyEvent {
            key,
            modifiers,
            is_repeat: repeat,
        }) || text.is_some_and(|text| window.text_committed(text))
            // The browser would do something with the hidden field.
            || has_input && matches!(key, Key::Enter | Key::Backspace | Key::Delete)
    }
    /// Does a `copy`, `cut` or `paste` event with the key that causes it on other systems.
    fn transfer(&mut self, name: &str, event: &ClipboardEvent) {
        let window = &mut self.content;
        if window.focused_input().is_none() {
            return;
        }
        event.prevent_default();
        let data = event.clipboard_data();
        let (key, transfer) = match name {
            "copy" => ('c', data.map_or(Transfer::None, Transfer::Out)),
            "cut" => ('x', data.map_or(Transfer::None, Transfer::Out)),
            _ => {
                let text = data
                    .as_ref()
                    .and_then(|data| data.get_data("text/plain").ok());
                match text.filter(|text| !text.is_empty()) {
                    Some(text) => ('v', Transfer::In(text)),
                    // Something else, such as a picture.
                    None => return,
                }
            }
        };
        during(transfer, || {
            window.key_pressed(Key::Char(key).with_command());
        });
    }
}
