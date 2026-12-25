//! The themes and the density of the application, which all its windows share.
use super::Theme;
use std::cell::RefCell;

/// Light or dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorScheme {
    /// Dark text on light surfaces.
    Light,
    /// Light text on dark surfaces.
    Dark,
}
/// How the application chooses among its [`Themes`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThemeMode {
    /// As the system is set, also for high contrast.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}
/// How much room controls and text take. It counts for all windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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
    /// For a light system.
    pub light: Theme,
    /// For a dark system, or one that does not tell.
    pub dark: Theme,
    /// For [`ThemeMode::System`] if the user wants more contrast.
    pub high_contrast: Theme,
}
impl Default for Themes {
    fn default() -> Self {
        Self {
            light: Theme::light(),
            dark: Theme::dark(),
            high_contrast: Theme::high_contrast(),
        }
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
}
impl Choice {
    fn theme(&self) -> Theme {
        let themes = &self.themes;
        let theme = match (self.mode, self.scheme) {
            (ThemeMode::System, _) if self.has_high_contrast => &themes.high_contrast,
            (ThemeMode::Light, _) | (ThemeMode::System, Some(ColorScheme::Light)) => &themes.light,
            _ => &themes.dark,
        };
        theme.clone().in_density(self.density)
    }
}
/// The look of the application now.
#[derive(Clone)]
pub(crate) struct Look {
    pub theme: Theme,
    /// Differs after each change. The second one only counts changes of sizes.
    pub version: u32,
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
            version: 1,
            sizes: 1,
        },
    });
}
pub(crate) fn look() -> Look {
    STATE.with_borrow(|s| s.look.clone())
}
/// The number that differs after each change of the look.
pub(crate) fn version() -> u32 {
    STATE.with_borrow(|s| s.look.version)
}
/// Runs `f` with the sizes, and the number that differs after each change of them.
pub(crate) fn sizes<R>(f: impl FnOnce(&[f32], u32) -> R) -> R {
    STATE.with_borrow(|s| f(s.look.theme.sizes(), s.look.sizes))
}
/// Lets all windows look for a change, such as a new font.
pub(crate) fn notify() {
    STATE.with_borrow_mut(|s| s.look.version += 1);
}
fn change(f: impl FnOnce(&mut Choice)) {
    // The old themes go last, in case that they are the last clones.
    STATE.with_borrow_mut(|s| {
        f(&mut s.choice);
        let new = s.choice.theme();
        if new != s.look.theme {
            s.look.sizes += u32::from(new.sizes() != s.look.theme.sizes());
            s.look.version += 1;
            s.look.theme = new;
        }
    });
}
/// Replaces the themes of the application. All windows of this thread show the change in their next
/// frame.
pub(crate) fn set_themes(themes: Themes) {
    change(|c| c.themes = themes);
}
/// Chooses among the themes, see [`Cx::set_theme_mode`](crate::Cx::set_theme_mode).
pub(crate) fn set_theme_mode(mode: ThemeMode) {
    change(|c| c.mode = mode);
}
/// Changes the sizes, see [`Cx::set_density`](crate::Cx::set_density).
pub(crate) fn set_density(density: Density) {
    change(|c| c.density = density);
}
/// Tells what the system is set to, for [`ThemeMode::System`]. Without a scheme, the theme is the
/// dark one.
#[cfg_attr(not(test), expect(dead_code, reason = "the host will call it"))]
pub(crate) fn set_system(scheme: Option<ColorScheme>, has_high_contrast: bool) {
    change(|c| (c.scheme, c.has_high_contrast) = (scheme, has_high_contrast));
}
