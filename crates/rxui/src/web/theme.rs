//! The application theme on a page: an explicit one, or a mode that follows the browser.
use crate::{SystemPreferences, Theme, ThemeMode, ThemeSet};

pub(crate) struct Themes {
    current: Theme,
    /// None while the application chose a theme itself.
    mode: Option<ThemeMode>,
    set: ThemeSet,
    preferences: SystemPreferences,
    /// `current` has not reached the view yet.
    changed: bool,
}
impl Themes {
    pub(crate) fn new(explicit: Option<Theme>, preferences: SystemPreferences) -> Self {
        let mode = explicit.is_none().then_some(ThemeMode::System);
        let set = ThemeSet::default();
        Self {
            current: explicit.unwrap_or_else(|| set.resolve(ThemeMode::System, &preferences)),
            mode,
            set,
            preferences,
            changed: true,
        }
    }
    pub(crate) fn current(&self) -> &Theme {
        &self.current
    }
    pub(crate) fn mode(&self) -> Option<ThemeMode> {
        self.mode
    }
    pub(crate) fn preferences(&self) -> &SystemPreferences {
        &self.preferences
    }
    pub(crate) fn choose(&mut self, theme: Theme) {
        self.mode = None;
        self.install(theme);
    }
    pub(crate) fn set_mode(&mut self, mode: ThemeMode) {
        self.mode = Some(mode);
        self.resolve();
    }
    pub(crate) fn set_themes(&mut self, set: ThemeSet) {
        self.set = set;
        self.resolve();
    }
    pub(crate) fn set_preferences(&mut self, preferences: SystemPreferences) {
        self.preferences = preferences;
        self.resolve();
    }
    /// The theme to give the view, once after each change.
    pub(crate) fn take_changed(&mut self) -> Option<Theme> {
        std::mem::take(&mut self.changed).then(|| self.current.clone())
    }
    fn resolve(&mut self) {
        if let Some(mode) = self.mode {
            self.install(self.set.resolve(mode, &self.preferences));
        }
    }
    fn install(&mut self, theme: Theme) {
        self.changed |= self.current != theme;
        self.current = theme;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ColorScheme;

    fn prefers(scheme: ColorScheme) -> SystemPreferences {
        SystemPreferences {
            color_scheme: Some(scheme),
            ..SystemPreferences::default()
        }
    }

    #[test]
    fn the_browser_scheme_is_followed_until_the_application_chooses() {
        let mut themes = Themes::new(None, prefers(ColorScheme::Light));
        assert_eq!(themes.take_changed(), Some(Theme::light()));
        assert_eq!(themes.take_changed(), None);
        themes.set_preferences(prefers(ColorScheme::Dark));
        assert_eq!(themes.take_changed(), Some(Theme::dark()));

        themes.choose(Theme::high_contrast());
        assert_eq!(themes.mode(), None);
        assert_eq!(themes.take_changed(), Some(Theme::high_contrast()));
        themes.set_preferences(prefers(ColorScheme::Light));
        assert_eq!(themes.take_changed(), None);

        themes.set_mode(ThemeMode::System);
        assert_eq!(themes.take_changed(), Some(Theme::light()));
        themes.set_themes(ThemeSet::default().map(Theme::compact));
        assert_eq!(themes.take_changed(), Some(Theme::light().compact()));
        themes.set_mode(ThemeMode::Dark);
        themes.set_preferences(prefers(ColorScheme::Light));
        assert_eq!(themes.take_changed(), Some(Theme::dark().compact()));
    }

    #[test]
    fn an_explicit_theme_ignores_the_browser_from_the_start() {
        let mut themes = Themes::new(Some(Theme::dark()), prefers(ColorScheme::Light));
        themes.set_preferences(SystemPreferences {
            high_contrast: true,
            ..prefers(ColorScheme::Light)
        });
        assert_eq!(themes.current(), &Theme::dark());
    }
}
