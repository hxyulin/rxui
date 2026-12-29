//! A view inside of a program with a window system and events of its own.
//!
//! The view draws into a texture or into memory, and the program puts that where it wants. The
//! program gives the pointer, keys, text and time. Not included are input methods for text, screen
//! readers, the clipboard of the system, and popups outside of the picture.
//!
//! ```
//! # extern crate rxui_core as rxui;
//! use rxui::{
//!     Entity, PointerButton, Ui, Value, View,
//!     embed::{Embedded, Painter},
//!     render::{cpu::{CpuTarget, Format}, engine::Engine},
//! };
//!
//! struct Counter(Value<u32>);
//! impl View for Counter {
//!     fn build(&self, ui: &mut Ui<'_, Self>) {
//!         ui.button("More")
//!             .width(80.)
//!             .height(30.)
//!             .on_click(|this, _| this.0.update(|n| *n += 1));
//!     }
//! }
//! let count = Value::new(0);
//! // One for all views of the program.
//! let mut painter = Painter::cpu(Engine::new());
//! let mut panel = Embedded::new(&Entity::new(Counter(count.clone())), [80., 30.], 2.);
//! let mut pixels = vec![0; 160 * 60 * 4];
//! # let mut draw = |panel: &mut Embedded<_>| {
//! if panel.needs_frame() {
//!     let target = CpuTarget {
//!         pixels: &mut pixels,
//!         stride: 160 * 4,
//!         format: Format::Rgba,
//!         age: 0,
//!         newest: None,
//!         is_layer: false,
//!     };
//!     panel.draw(&mut painter, target).unwrap();
//! }
//! # };
//! # draw(&mut panel);
//! // From the events of the program.
//! panel.pointer_moved([40., 15.]);
//! panel.pointer_pressed(PointerButton::Primary);
//! panel.pointer_cancelled(PointerButton::Primary);
//! assert_eq!(count.get(), 0);
//! panel.pointer_pressed(PointerButton::Primary);
//! panel.pointer_released(PointerButton::Primary);
//! assert_eq!(count.get(), 1);
//! ```
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
pub use crate::host::{
    GraphicsError, Host, Refresh, Renderer, Report, Stopper, Target, TestInput, Tester,
    WindowCanvas, now,
};
#[cfg(feature = "wgpu")]
use crate::webgpu::WebGpu;
use crate::{
    Cursor, Entity, KeyEvent, PointerButton, RawKeyEvent, View, WheelPhase, WindowEvent, app,
    cpu::{Cpu, CpuScene, CpuTarget, Format},
    engine::Engine,
    scene::{Backend, Color},
    text::TextEngine,
    theme::Theme,
    timer,
};
pub use crate::{
    clipboard::set_clipboard,
    edit::Clipboard,
    settings::set_system,
    value::set_waker,
    window::{FrameCounts, Window},
    windows::Windows,
};
use std::{fmt, time::Duration};

/// Fonts and what draws, for all embedded views of a thread.
pub struct Painter<B> {
    engine: Engine,
    backend: B,
    /// Counts the backends, so that a view knows whether its scene belongs to this one.
    version: u32,
}
impl<B> fmt::Debug for Painter<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Painter")
    }
}
impl Painter<Cpu> {
    /// Draws into memory, without a GPU.
    pub fn cpu(engine: Engine) -> Self {
        Self::with_backend(engine, Cpu::new())
    }
}
#[cfg(feature = "wgpu")]
impl Painter<WebGpu> {
    /// Draws with the device of the program, into views of textures with the format
    /// `Rgba8UnormSrgb` or `Bgra8UnormSrgb`. The pixels have premultiplied alpha.
    ///
    /// RXUI sends its own commands to the queue, so a view has to be drawn before the program
    /// submits what shows the texture. It does not touch the callbacks of the device for errors.
    pub fn wgpu(engine: Engine, device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Self::with_backend(engine, WebGpu::for_guest(device, queue))
    }
    /// Goes on with another device, after the program lost the last one. Only the program hears of
    /// that. The next frame of each view then draws everything.
    pub fn set_device(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.backend = WebGpu::for_guest(device, queue);
        self.engine.upload_again();
        self.version += 1;
    }
}
impl<B: Backend> Painter<B> {
    /// Draws with an own backend.
    pub fn with_backend(engine: Engine, backend: B) -> Self {
        Self {
            engine,
            backend,
            version: 0,
        }
    }
}

/// Draws the changes of a window. After an error, the next frame has to contain everything.
fn paint<B: Backend>(
    window: &mut Window,
    engine: &mut dyn TextEngine,
    backend: &mut B,
    scene: &mut B::Scene,
    target: B::Target<'_>,
) -> Result<FrameCounts, B::Error> {
    let counts = window.frame(engine);
    // Before another window, which can empty the textures.
    let glyphs = engine.take_uploads();
    if let Err(error) = backend.set_glyphs(engine.texture_size(), &glyphs) {
        engine.upload_again();
        return Err(error);
    }
    backend.draw(scene, &window.scene(), target)?;
    Ok(counts)
}
/// The picture of a window as straight rows of red, green, blue and alpha, for tests.
pub(crate) fn picture(window: &mut Window, engine: &mut dyn TextEngine) -> Vec<u8> {
    let [width, height] = window.physical_size();
    let mut pixels = vec![0; width * height * 4];
    engine.upload_again();
    window.invalidate_scene();
    let target = CpuTarget {
        pixels: &mut pixels,
        stride: width * 4,
        format: Format::Rgba,
        age: 0,
        newest: None,
        is_layer: false,
    };
    let result = paint(
        window,
        engine,
        &mut Cpu::new(),
        &mut CpuScene::default(),
        target,
    );
    result.expect("the picture has the size of the window");
    // The next frame is for another scene.
    window.invalidate_scene();
    pixels
}

/// A view that a program shows itself. All places and sizes are in logical pixels, from the top
/// left corner of the view.
///
/// It can also open a [popup](crate::Ui::popup) or a dialog, but only inside of its own area. Other
/// windows and quitting belong to the program: what the view asks for there goes to the log.
pub struct Embedded<B: Backend> {
    window: Window,
    scene: B::Scene,
    /// The painter that has the scene. None if the next frame has to contain everything.
    drawn_by: Option<u32>,
}
impl<B: Backend> fmt::Debug for Embedded<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Embedded")
    }
}
impl<B: Backend> Embedded<B> {
    /// Shows a view in a size. Nothing is behind its elements, see [`Self::set_background`].
    pub fn new<V: View>(view: &Entity<V>, size: [f32; 2], scale_factor: f32) -> Self {
        let mut window = Window::new(view, size, scale_factor);
        window.set_background(Color::NONE);
        Self {
            window,
            scene: B::Scene::default(),
            drawn_by: None,
        }
    }
    /// Sets the color behind everything.
    pub fn set_background(&mut self, color: Color) {
        self.window.set_background(color);
    }
    /// Gives the view a theme of its own, or that of all windows again. Only its colors count.
    /// [`Cx::set_themes`](crate::Cx::set_themes) changes that of all windows.
    pub fn set_theme(&mut self, theme: impl Into<Option<Theme>>) {
        self.window.set_theme(theme);
    }
    /// Changes the size. The next target has to fit.
    pub fn resize(&mut self, size: [f32; 2], scale_factor: f32) {
        self.window.resize(size, scale_factor);
    }
    /// Width and height that a target needs, in physical pixels.
    pub fn physical_size(&self) -> [u32; 2] {
        self.window.physical_size().map(|side| side as u32)
    }
    /// Whether something changed since the last frame. If not, its picture stays right. See also
    /// [`Self::wakes_at`].
    pub fn needs_frame(&self) -> bool {
        self.drawn_by.is_none() || self.window.needs_frame()
    }
    /// Draws the changes into a target, which gets the whole picture.
    ///
    /// # Errors
    ///
    /// Fails if the target does not fit, or if the backend failed. The next call then draws
    /// everything. The texture has no useful content until that.
    pub fn draw(
        &mut self,
        painter: &mut Painter<B>,
        target: B::Target<'_>,
    ) -> Result<FrameCounts, B::Error> {
        if self.drawn_by.replace(painter.version) != Some(painter.version) {
            self.scene = B::Scene::default();
            self.window.invalidate_scene();
        }
        let (engine, backend) = (&mut painter.engine, &mut painter.backend);
        let result = paint(&mut self.window, engine, backend, &mut self.scene, target);
        if result.is_err() {
            self.drawn_by = None;
        }
        app::refuse_requests("an embedded view");
        result
    }
    /// Tells the time since any start, for the caret, for double clicks and for
    /// [`Cx::after`](crate::Cx::after). It never goes back. Call it before events and frames.
    pub fn set_time(&mut self, now: Duration) {
        timer::set_now(now);
        self.window.set_time(now);
    }
    /// When the view needs [`Self::set_time`] and then a look at [`Self::needs_frame`], even if
    /// nothing else happens. [`set_waker`] tells of changes from other threads.
    pub fn wakes_at(&self) -> Option<Duration> {
        [
            self.window.wakes_at(),
            self.window.bars_hide_at(),
            self.window.moves_at(),
            crate::animation::next(),
            timer::next(),
        ]
        .into_iter()
        .flatten()
        .min()
    }
    /// The pointer is at a place. While a button is down, this can be outside of the view.
    pub fn pointer_moved(&mut self, position: [f32; 2]) {
        self.window.pointer_moved(position);
    }
    /// The pointer left the view, or something of the program is above it.
    pub fn pointer_left(&mut self) {
        self.window.pointer_left();
    }
    /// A button went down where the pointer is.
    pub fn pointer_pressed(&mut self, button: PointerButton) {
        self.window.pointer_pressed(button);
    }
    /// A button went up. The view needs this also if the pointer is outside.
    /// Without a position after [`Self::pointer_left`], the press is cancelled.
    pub fn pointer_released(&mut self, button: PointerButton) {
        self.window.pointer_released(button);
    }
    /// The host lost the press, for example on focus loss. This sends a cancelled
    /// pointer up without a click. Use it in place of [`Self::pointer_released`].
    pub fn pointer_cancelled(&mut self, button: PointerButton) {
        self.window.pointer_cancelled(button);
    }
    /// Turns the wheel by a distance below the pointer. Returns whether the view used it.
    pub fn wheel(&mut self, delta: [f32; 2]) -> bool {
        self.window.wheel(delta)
    }
    /// As [`Self::wheel`], if the program knows the phase of a gesture on a touchpad.
    pub fn wheel_in(&mut self, phase: WheelPhase, delta: [f32; 2]) -> bool {
        self.window.wheel_in(phase, delta)
    }
    /// Deliver a trackpad pinch at the last pointer position. Returns whether the
    /// view prevented the host's default action.
    pub fn pinch(&mut self, phase: crate::PinchPhase, delta: f64) -> bool {
        self.window.pinch(phase, delta)
    }
    /// A key went down. Returns whether the view used it. If not, a key that writes something also
    /// needs [`Self::write`].
    pub fn key(&mut self, key: impl Into<KeyEvent>) -> bool {
        self.window.key_pressed(key)
    }
    /// A key of the keyboard went down or up, for listeners of raw keys. Returns whether one used
    /// it. This comes before [`Self::key`], which a used key does not need.
    pub fn raw_key(&mut self, event: RawKeyEvent) -> bool {
        self.window.raw_key(event)
    }
    /// Writes a text into the input with the focus. Returns whether there is one.
    pub fn write(&mut self, text: &str) -> bool {
        self.window.text_committed(text)
    }
    /// The view got the keyboard, or lost it. The caret only blinks with it.
    pub fn set_focus(&mut self, has_focus: bool) {
        self.window.window_event(WindowEvent::Focus(has_focus));
    }
    /// The shape that the pointer should have above the view.
    pub fn cursor(&self) -> Cursor {
        self.window.cursor()
    }
}
