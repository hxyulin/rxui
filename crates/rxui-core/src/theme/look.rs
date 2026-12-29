//! The themes and the density of the application, which all its windows share.
use super::Theme;
use crate::{ColorScheme, Entity, SystemState, scene::Color, settings};
use std::cell::{Cell, RefCell};

/// How the application chooses among its [`Themes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ThemeMode {
    /// As the system is set, also for high contrast.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
    /// Always the one with high contrast, for a setting of the application. [`Self::System`] already
    /// follows a user who chose more contrast for the whole system.
    HighContrast,
}
/// How much room controls and text take. It counts for all windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Density {
    /// Text of 13 points in controls that are 28 high.
    #[default]
    Balanced,
    /// Text of 12 points in controls that are 24 high.
    Compact,
}
/// The themes of an application. By default they are those of RXUI.
#[derive(Clone, Debug, PartialEq)]
pub struct Themes {
    light: Theme,
    dark: Theme,
    high_contrast: Theme,
    has_system_accent: bool,
}
impl Default for Themes {
    fn default() -> Self {
        Self::new(Theme::light(), Theme::dark())
    }
}
impl Themes {
    /// The themes for a light system, and for a dark one or one that does not tell. The one with
    /// high contrast is that of RXUI.
    pub fn new(light: Theme, dark: Theme) -> Self {
        Self {
            light,
            dark,
            high_contrast: Theme::high_contrast(),
            has_system_accent: false,
        }
    }
    /// Replaces the theme for [`ThemeMode::HighContrast`], and for [`ThemeMode::System`] if the user
    /// wants more contrast.
    #[must_use]
    pub fn with_high_contrast(mut self, theme: Theme) -> Self {
        self.high_contrast = theme;
        self
    }
    /// Uses the accent color that the user chose in the system, as [`Theme::with_accent`] does, and
    /// follows its changes. The theme with high contrast keeps its own accent.
    ///
    /// While the system tells no color, both themes have their own. macOS and Windows always tell one. Linux does
    /// if the desktop has the setting, and a browser never does.
    #[must_use]
    pub fn with_system_accent(mut self) -> Self {
        self.has_system_accent = true;
        self
    }
    /// The one for a light system.
    pub fn light(&self) -> &Theme {
        &self.light
    }
    /// The one for a dark system.
    pub fn dark(&self) -> &Theme {
        &self.dark
    }
    /// The one with high contrast.
    pub fn high_contrast(&self) -> &Theme {
        &self.high_contrast
    }
}

/// What the application chose, and what the system says.
#[derive(Default)]
struct Choice {
    themes: Themes,
    mode: ThemeMode,
    density: Density,
    scheme: Option<ColorScheme>,
    has_high_contrast: bool,
    accent: Option<Color>,
    /// The size of text in percent, or zero if the system did not tell it.
    text: u16,
}
impl Choice {
    fn theme(&self) -> Theme {
        let themes = &self.themes;
        let theme = match (self.mode, self.scheme) {
            (ThemeMode::HighContrast, _) => &themes.high_contrast,
            (ThemeMode::System, _) if self.has_high_contrast => &themes.high_contrast,
            (ThemeMode::Light, _) | (ThemeMode::System, Some(ColorScheme::Light)) => &themes.light,
            _ => &themes.dark,
        };
        let is_own = !themes.has_system_accent || std::ptr::eq(theme, &themes.high_contrast);
        let theme = match self.accent.filter(|_| !is_own) {
            Some(accent) => theme.clone().with_accent(accent),
            None => theme.clone(),
        };
        let theme = theme.in_density(self.density);
        match self.text {
            0 => theme,
            text => theme.in_text_size(text),
        }
    }
}
/// The look of the application now.
#[derive(Clone)]
pub(crate) struct Look {
    pub theme: Theme,
    /// Differs after each change of the sizes.
    pub sizes: u32,
}
struct State {
    choice: Choice,
    look: Look,
}
thread_local! {
    static STATE: RefCell<State> = RefCell::new(State {
        choice: Choice::default(),
        look: Look {
            theme: Theme::dark(),
            sizes: 1,
        },
    });
    /// Counts all changes. Each window reads it in each frame.
    static VERSION: Cell<u32> = const { Cell::new(1) };
}
pub(crate) fn look() -> Look {
    STATE.with_borrow(|s| s.look.clone())
}
/// Whether the application chose a light or a dark theme. None if it follows the system.
pub(crate) fn chosen_scheme() -> Option<ColorScheme> {
    STATE.with_borrow(|s| match s.choice.mode {
        ThemeMode::System => None,
        _ => Some(s.look.theme.scheme()),
    })
}
/// The number that differs after each change of the look.
pub(crate) fn version() -> u32 {
    VERSION.get()
}
/// Runs `f` with the sizes, and the number that differs after each change of them.
pub(crate) fn sizes<R>(f: impl FnOnce(&[f32], u32) -> R) -> R {
    STATE.with_borrow(|s| f(s.look.theme.sizes(), s.look.sizes))
}
/// Lets all windows look for a change, such as a new font.
pub(crate) fn notify() {
    VERSION.set(VERSION.get() + 1);
    // JavaScript can change the theme or load a font while every canvas is idle.
    #[cfg(target_arch = "wasm32")]
    crate::value::wake();
}
fn change(f: impl FnOnce(&mut Choice)) {
    let changed = STATE.with_borrow_mut(|s| {
        f(&mut s.choice);
        let new = s.choice.theme();
        if new == s.look.theme {
            return false;
        }
        s.look.sizes += u32::from(new.sizes() != s.look.theme.sizes());
        s.look.theme = new;
        true
    });
    // A host can run handlers synchronously when woken.
    if changed {
        notify();
    }
}
/// Replaces the themes of the application. All windows of this thread show the change in their next
/// frame.
pub(crate) fn set_themes(themes: Themes) {
    change(|c| c.themes = themes);
    follow_system();
}
/// Chooses among the themes, see [`Cx::set_theme_mode`](crate::Cx::set_theme_mode).
pub(crate) fn set_theme_mode(mode: ThemeMode) {
    change(|c| c.mode = mode);
    follow_system();
}
/// Changes the sizes, see [`Cx::set_density`](crate::Cx::set_density).
pub(crate) fn set_density(density: Density) {
    change(|c| c.density = density);
}
/// Tells what the system is set to, for [`ThemeMode::System`], the accent and the size of text. Without a scheme, the
/// theme is the dark one.
pub(crate) fn set_system(system: &SystemState) {
    change(|c| {
        (c.scheme, c.has_high_contrast) = (system.color_scheme, system.high_contrast);
        c.accent = system.accent_color;
        c.text = system.text_percent;
    });
}
/// Follows the settings of the system from now on. If the application chose a theme with an accent of
/// its own, this never asks the system. Each new window calls it, because another host can have come.
pub(crate) fn follow_system() {
    thread_local!(static IS_DONE: Cell<bool> = const { Cell::new(false) });
    // Windows also tells the size of text, which counts for all themes.
    let choice = |s: &State| {
        s.choice.mode == ThemeMode::System || s.choice.themes.has_system_accent || cfg!(windows)
    };
    if !STATE.with_borrow(choice) {
        return;
    }
    if IS_DONE.replace(true) {
        return read_system();
    }
    let follower = Entity::new(());
    follower.update(|(), cx| {
        // Not the derived values. They tell nothing if a setting changes and changes back, and in
        // between a new window can have read it.
        cx.on_change(&settings::value(), |(), _, _| read_system());
    });
    read_system();
    // It belongs to the thread.
    std::mem::forget(follower);
}
fn read_system() {
    set_system(&settings::value().now());
}
