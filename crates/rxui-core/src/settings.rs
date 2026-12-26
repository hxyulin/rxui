//! What the user set in the system, as values.
use crate::{
    Cx, Ui,
    scene::Color,
    value::{Derived, Value},
};
use std::cell::{OnceCell, RefCell};

/// Light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorScheme {
    /// Dark text on light surfaces.
    Light,
    /// Light text on dark surfaces.
    Dark,
}
/// The settings of a system at one time, for [`TestUi::set_system`](crate::TestUi::set_system).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemState {
    /// See [`SystemSettings::color_scheme`].
    pub color_scheme: Option<ColorScheme>,
    /// See [`SystemSettings::high_contrast`].
    pub high_contrast: bool,
    /// See [`SystemSettings::reduce_motion`].
    pub reduce_motion: bool,
    /// See [`SystemSettings::reduce_transparency`].
    pub reduce_transparency: bool,
    /// See [`SystemSettings::accent_color`].
    pub accent_color: Option<Color>,
    /// See [`SystemSettings::text_percent`].
    pub text_percent: u16,
}
impl Default for SystemState {
    /// What counts for a system that tells nothing.
    fn default() -> Self {
        Self {
            color_scheme: None,
            high_contrast: false,
            reduce_motion: false,
            reduce_transparency: false,
            accent_color: None,
            text_percent: 100,
        }
    }
}
/// What the user set in the system, from [`Cx::system`] or [`Ui::system`].
///
/// Bindings and parts follow these values, and so does [`Cx::on_change`]. All windows have the same
/// ones.
///
/// Linux tells them through the settings portal of the desktop. Without it, they stay at `None` and
/// `false`. macOS and Windows always tell them.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct SystemSettings {
    /// Light or dark, or `None` if the system does not tell or has no preference.
    pub color_scheme: Derived<Option<ColorScheme>>,
    /// The user wants more contrast.
    pub high_contrast: Derived<bool>,
    /// The user wants no unnecessary motion, so changes should appear at once.
    pub reduce_motion: Derived<bool>,
    /// The user wants no transparent surfaces. Linux does not tell this.
    pub reduce_transparency: Derived<bool>,
    /// The color that the user chose for highlights.
    pub accent_color: Derived<Option<Color>>,
    /// The size of text that the user wants, in percent of the usual one. Only Windows tells
    /// another number than 100, up to 225. The sizes of the theme follow it by themselves, see
    /// [`theme::BODY`](crate::theme::BODY).
    pub text_percent: Derived<u16>,
}
struct Store {
    state: Value<SystemState>,
    settings: SystemSettings,
}
impl Store {
    fn new() -> Self {
        let state = Value::new(SystemState::default());
        let settings = SystemSettings {
            color_scheme: state.derive(|s| s.color_scheme),
            high_contrast: state.derive(|s| s.high_contrast),
            reduce_motion: state.derive(|s| s.reduce_motion),
            reduce_transparency: state.derive(|s| s.reduce_transparency),
            accent_color: state.derive(|s| s.accent_color),
            text_percent: state.derive(|s| s.text_percent),
        };
        Self { state, settings }
    }
}
/// Gets whether it can wait shortly for the answer of the system.
type Start = Box<dyn FnOnce(&Value<SystemState>, bool)>;
thread_local! {
    static STORE: OnceCell<Store> = const { OnceCell::new() };
    static START: RefCell<Option<Start>> = const { RefCell::new(None) };
}
/// The host reads the settings when something uses them for the first time. So an application that
/// does not need them pays nothing.
#[cfg_attr(
    not(any(
        all(
            any(target_os = "macos", target_os = "linux", windows),
            feature = "native"
        ),
        all(target_arch = "wasm32", feature = "web")
    )),
    allow(dead_code, reason = "only hosts know the system")
)]
pub(crate) fn on_first_use(start: impl FnOnce(&Value<SystemState>, bool) + 'static) {
    START.set(Some(Box::new(start)));
}
/// Forgets what an earlier test or host set.
pub(crate) fn forget() {
    let old = START.take();
    drop(old);
    if let Some(state) = STORE.with(|store| store.get().map(|store| store.state.clone())) {
        state.set(SystemState::default());
    }
}
fn store<R>(can_wait: bool, f: impl FnOnce(&Store) -> R) -> R {
    STORE.with(|store| {
        let store = store.get_or_init(Store::new);
        if let Some(start) = START.take() {
            start(&store.state, can_wait);
        }
        f(store)
    })
}
/// Tells the settings of the system, for a program that shows [`Embedded`](crate::embed::Embedded)
/// views. All views of this thread get them. An `App` reads them itself.
pub fn set_system(state: SystemState) {
    let value = store(true, |store| store.state.clone());
    value.set(state);
}
/// All settings as one value, after the system had time to answer.
pub(crate) fn value() -> Value<SystemState> {
    store(true, |store| store.state.clone())
}
/// Whether movements should end at once. A movement does not wait for the system to answer. It ends
/// when the answer comes.
pub(crate) fn reduces_motion() -> bool {
    store(false, |store| store.state.now().reduce_motion)
}
impl<V: 'static> Cx<'_, V> {
    /// What the user set in the system, such as less motion.
    pub fn system(&self) -> SystemSettings {
        store(true, |store| store.settings.clone())
    }
}
impl<V: 'static> Ui<'_, V> {
    /// What the user set in the system.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{ColorScheme, SystemState, TestUi, Ui, View};
    ///
    /// struct Page;
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         let scheme = ui.system().color_scheme;
    ///         ui.label(scheme.derive(|s| match s {
    ///             Some(ColorScheme::Dark) => "Dark",
    ///             _ => "Light",
    ///         }));
    ///     }
    /// }
    /// let mut t = TestUi::new(Page, [200., 100.]);
    /// assert!(t.has("Light"));
    /// t.set_system(SystemState {
    ///     color_scheme: Some(ColorScheme::Dark),
    ///     ..SystemState::default()
    /// });
    /// assert!(t.has("Dark"));
    /// ```
    pub fn system(&self) -> SystemSettings {
        store(true, |store| store.settings.clone())
    }
}
