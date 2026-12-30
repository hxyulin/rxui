//! Colors and sizes by name, and the themes that give them values.
//!
//! A style can have a name instead of a color or a number: `background(theme::SURFACE)`. A new
//! theme changes the table of colors, and a new [`Density`] the sizes. Neither runs the code of a
//! view, except for parts and canvases that read `ui.theme()`.
mod generate;
mod look;
mod presets;

use crate::{
    ColorScheme,
    scene::Color,
    style::{Shadow, Size},
};
pub use generate::ThemeSeed;
#[cfg(test)]
pub(crate) use look::set_system;
pub use look::{Density, ThemeMode, Themes};
pub(crate) use look::{
    chosen_scheme, follow_system, look, notify, set_density, set_theme_mode, set_themes, sizes,
    version,
};
use std::{
    fmt,
    sync::{Arc, OnceLock},
};

/// Entries at the start of the table that belong to RXUI.
pub(crate) const RESERVED: u32 = 64;

macro_rules! colors {
    ($($(#[$doc:meta])+ $name:ident;)+) => {
        #[expect(non_camel_case_types, clippy::upper_case_acronyms, reason = "gives the numbers")]
        enum Numbers { $($name),+ }
        $($(#[$doc])+
        pub const $name: Color = Color::theme(Numbers::$name as u32);)+
        /// The names of all colors of a theme, for example to load one from a file.
        pub const COLORS: &[(&str, Color)] = &[$((stringify!($name), $name)),+];
    };
}
colors! {
    /// Behind everything in a window.
    BACKGROUND;
    /// A panel.
    SURFACE;
    /// A menu, a popup or a dialog.
    RAISED;
    /// A button.
    CONTROL;
    /// A button under the pointer.
    CONTROL_HOVER;
    /// A pressed button.
    CONTROL_PRESSED;
    /// A control that is disabled.
    CONTROL_DISABLED;
    /// Text.
    TEXT;
    /// Less important text.
    TEXT_MUTED;
    /// Text of something that is disabled.
    TEXT_DISABLED;
    /// The border of a control.
    BORDER;
    /// The border of a control that is disabled.
    BORDER_DISABLED;
    /// A text input.
    INPUT;
    /// The border of a text input.
    INPUT_BORDER;
    /// A line between areas, weaker than [`BORDER`].
    DIVIDER;
    /// The border of a menu, a popup or a dialog.
    RAISED_BORDER;
    /// Covers the window behind a dialog.
    SCRIM;
    /// The most important button, and marks.
    ACCENT;
    /// [`ACCENT`] under the pointer.
    ACCENT_HOVER;
    /// [`ACCENT`] while pressed.
    ACCENT_PRESSED;
    /// Text on [`ACCENT`].
    ACCENT_TEXT;
    /// The border of what has the keyboard focus, links, and text in the color of the accent. It is readable on all surfaces.
    FOCUS;
    /// Behind selected text.
    SELECTION;
    /// Selected text.
    SELECTION_TEXT;
    /// The caret of an input.
    CARET;
    /// The line below text that an input method composes.
    PREEDIT;
    /// A row of a list or a menu under the pointer.
    ROW_HOVER;
    /// A selected row.
    ROW_SELECTED;
    /// A selected row of a list without the keyboard focus.
    ROW_SELECTED_INACTIVE;
    /// Text, borders and icons for errors and for what destroys something.
    DANGER;
    /// Text, borders and icons for warnings.
    WARNING;
    /// Text, borders and icons for success.
    SUCCESS;
    /// A faint background in the accent.
    ACCENT_SUBTLE;
    /// A faint background for errors.
    DANGER_SUBTLE;
    /// A faint background for warnings.
    WARNING_SUBTLE;
    /// A faint background for success.
    SUCCESS_SUBTLE;
    /// The thumb of a scroll bar, above the content.
    SCROLL_BAR;
    /// The thumb that the pointer holds.
    SCROLL_BAR_HELD;
    /// The color of [`POPOVER_SHADOW`].
    POPOVER_SHADOW_COLOR;
    /// The color of [`MODAL_SHADOW`].
    MODAL_SHADOW_COLOR;
    /// The color of [`TEXT_SHADOW`].
    TEXT_SHADOW_COLOR;
}
/// What is disabled shows these instead of [`ACCENT`] and [`ACCENT_TEXT`]. An application does not see
/// them. See [`Theme::with_disabled_style`].
pub(crate) const DISABLED_ACCENT: Color = Color::theme(RESERVED - 1);
pub(crate) const DISABLED_ACCENT_TEXT: Color = Color::theme(RESERVED - 2);

/// A color of the application, which gives the numbers from 0 itself. Each theme gets their values
/// from [`Theme::with_own_colors`].
///
/// A color without a value is magenta, and debug builds log its number. A library of controls
/// should take a [`Color`] instead, because another one could use the same number.
pub const fn own_color(number: u32) -> Color {
    Color::theme(RESERVED + number)
}

macro_rules! sizes {
    ($($(#[$doc:meta])+ $name:ident $balanced:literal $compact:literal;)+
     private $($hidden:ident $value:literal;)+) => {
        #[expect(non_camel_case_types, clippy::upper_case_acronyms, reason = "gives the numbers")]
        enum SizeNumbers { $($name,)+ $($hidden),+ }
        $($(#[$doc])+
        pub const $name: Size = Size::name(SizeNumbers::$name as u32);)+
        $(const $hidden: Size = Size::name(SizeNumbers::$hidden as u32);)+
        /// The names of all sizes of a theme.
        pub const SIZES: &[(&str, Size)] = &[$((stringify!($name), $name)),+];
        const BALANCED: [f32; COUNT] = [$($balanced,)+ $($value),+];
        const COMPACT: [f32; COUNT] = [$($compact,)+ $($value),+];
    };
}
/// How many sizes have a name.
const COUNT: usize = 26;
sizes! {
    /// Size of text.
    BODY 13. 12.;
    /// Size of small text beside something.
    CAPTION 11. 11.;
    /// Size of the smallest heading.
    SUBHEADING 15. 14.;
    /// Size of the heading of a section.
    HEADING 18. 16.;
    /// Size of the title of a page or a dialog.
    TITLE 24. 20.;
    /// Height of a button, an input and other controls. See
    /// [`Element::control_height`](crate::Element::control_height).
    CONTROL_HEIGHT 28. 24.;
    /// Room at the left and right of the text in a button.
    CONTROL_PADDING 12. 8.;
    /// Room at the left and right of the text in an input.
    INPUT_PADDING 10. 8.;
    /// Height of a row of a list, a menu or a table.
    ROW_HEIGHT 24. 22.;
    /// Room at the left and right in such a row.
    ROW_PADDING 8. 6.;
    /// Radius of a control.
    RADIUS 6. 5.;
    /// Radius of a small mark.
    RADIUS_SMALL 4. 3.;
    /// Radius of a panel, a popup or a dialog.
    RADIUS_LARGE 8. 8.;
    /// Width and height of an icon.
    ICON_SIZE 16. 14.;
    private
    POPOVER_X 0.;
    POPOVER_Y 8.;
    POPOVER_BLUR 24.;
    POPOVER_SPREAD 0.;
    MODAL_X 0.;
    MODAL_Y 16.;
    MODAL_BLUR 48.;
    MODAL_SPREAD 0.;
    TEXT_X 0.;
    TEXT_Y 0.;
    TEXT_BLUR 2.;
    TEXT_SPREAD 2.;
}
/// The shadow of a popup or a menu. Themes with high contrast have none.
pub const POPOVER_SHADOW: Shadow = Shadow {
    color: POPOVER_SHADOW_COLOR,
    offset: [POPOVER_X, POPOVER_Y],
    blur: POPOVER_BLUR,
    spread: POPOVER_SPREAD,
};
/// The shadow of a dialog.
pub const MODAL_SHADOW: Shadow = Shadow {
    color: MODAL_SHADOW_COLOR,
    offset: [MODAL_X, MODAL_Y],
    blur: MODAL_BLUR,
    spread: MODAL_SPREAD,
};
/// Makes white text readable above a picture or a video. It is black, and looks like an outline
/// with soft edges.
pub const TEXT_SHADOW: Shadow = Shadow {
    color: TEXT_SHADOW_COLOR,
    offset: [TEXT_X, TEXT_Y],
    blur: TEXT_BLUR,
    spread: TEXT_SPREAD,
};

/// A color in linear light with straight alpha, for calculations.
type Linear = [f32; 4];
fn decode(v: f32) -> f32 {
    match v <= 0.04045 {
        true => v / 12.92,
        false => ((v + 0.055) / 1.055).powf(2.4),
    }
}
fn encode(v: f32) -> f32 {
    match v <= 0.003_130_8 {
        true => v * 12.92,
        false => 1.055 * v.powf(1. / 2.4) - 0.055,
    }
}
/// A color that is not one of a theme.
fn linear(color: Color) -> Linear {
    let [r, g, b, a] = color.srgb();
    [decode(r), decode(g), decode(b), a]
}
fn luminance(c: Linear) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}
/// The contrast of two opaque colors as WCAG defines it.
fn contrast(a: Linear, b: Linear) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn over(top: Linear, under: Linear) -> Linear {
    let mix = |i: usize| top[i] * top[3] + under[i] * (1. - top[3]);
    [mix(0), mix(1), mix(2), 1.]
}
/// CSS alphas of the faint backgrounds.
const SUBTLE_DARK: f32 = 0.14;
const SUBTLE_LIGHT: f32 = 0.08;
/// Black in linear light, which looks like a CSS alpha of about 21% above any color.
const SCRIM_LINEAR: Linear = [0., 0., 0., 0.4];
/// The colors of the shadows of popups and dialogs. Half transparent black is a weaker cover in
/// linear light than in a browser, so the light theme has higher alphas than CSS would need.
const SHADOW_DARK: [Linear; 2] = [[0., 0., 0., 0.5], [0., 0., 0., 0.6]];
/// The thumb of a scroll bar, and while the pointer holds it. A little of the content shows below.
const SCROLL_BAR_DARK: [Linear; 2] = [[0.25, 0.27, 0.31, 0.8], [0.46, 0.48, 0.53, 0.95]];
const SCROLL_BAR_LIGHT: [Linear; 2] = [[0.18, 0.19, 0.22, 0.85], [0.08, 0.09, 0.11, 0.95]];
const SHADOW_LIGHT: [Linear; 2] = [
    [0.0052, 0.0091, 0.0212, 0.34],
    [0.0052, 0.0091, 0.0212, 0.4],
];
/// `color` with the alpha in linear light that gives the luminance which CSS shows for `alpha`.
///
/// RXUI blends in linear light and browsers do it in sRGB. With the same alpha, a light color above
/// a dark surface looks much stronger in linear light, and a dark one above a light surface weaker.
fn css_alpha(color: Linear, backdrop: Linear, alpha: f32) -> Linear {
    let shown = [0, 1, 2].map(|i| {
        let under = encode(backdrop[i]);
        decode(under + alpha * (encode(color[i]) - under))
    });
    let (top, under) = (luminance(color), luminance(backdrop));
    let shown = luminance([shown[0], shown[1], shown[2], 1.]);
    let alpha = match (top - under).abs() < 1e-4 {
        true => alpha,
        false => ((shown - under) / (top - under)).clamp(0., 1.),
    };
    [color[0], color[1], color[2], alpha]
}

#[derive(Clone, Debug, PartialEq)]
struct Data {
    /// Straight sRGB, by the number of a color.
    colors: Vec<[f32; 4]>,
    sizes: [f32; COUNT],
    /// Sizes that differ from those of the density.
    own_sizes: Vec<(u32, f32)>,
    disabled_opacity: f32,
}
/// Sources for the names of colors and sizes. A clone is cheap, and changes make a new theme.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Color, Theme, theme};
/// const TRACE: Color = theme::own_color(0);
/// let dark = Theme::dark()
///     .with_color(theme::ACCENT, Color::hex(0x10a37f))
///     .with_own_colors([Color::hex(0x58a6ff)]);
/// assert_eq!(dark.color(TRACE)[2], 1.);
/// assert!(dark.is_dark());
/// ```
#[derive(Clone)]
pub struct Theme(Arc<Data>);
impl PartialEq for Theme {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}
impl fmt::Debug for Theme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let colors = COLORS
            .iter()
            .map(|(name, paint)| (name, self.color(*paint)));
        f.debug_map().entries(colors).finish()
    }
}
/// The dark theme.
impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}
/// A color that is missing in a theme.
const MAGENTA: [f32; 4] = [1., 0., 1., 1.];
impl Theme {
    /// Gray surfaces with a blue accent, for a dark room.
    pub fn dark() -> Self {
        static THEME: OnceLock<Theme> = OnceLock::new();
        THEME.get_or_init(presets::dark).clone()
    }
    /// White surfaces with a blue accent.
    pub fn light() -> Self {
        static THEME: OnceLock<Theme> = OnceLock::new();
        THEME.get_or_init(presets::light).clone()
    }
    /// White on black, with a yellow accent and without shadows.
    pub fn high_contrast() -> Self {
        static THEME: OnceLock<Theme> = OnceLock::new();
        THEME.get_or_init(presets::high_contrast).clone()
    }
    fn from_linear(colors: &[(Color, Linear)]) -> Self {
        let mut all = vec![MAGENTA; RESERVED as usize];
        let black = Numbers::TEXT_SHADOW_COLOR as usize;
        all[black] = [0., 0., 0., 1.];
        Self(Arc::new(Data {
            colors: all,
            sizes: BALANCED,
            own_sizes: Vec::new(),
            disabled_opacity: 1.,
        }))
        .with_linear(colors)
    }
    fn with_linear(mut self, new: &[(Color, Linear)]) -> Self {
        let colors = &mut Arc::make_mut(&mut self.0).colors;
        for (name, [r, g, b, a]) in new {
            let at = name.theme_index().expect("the name of a color");
            colors[at as usize] = [encode(*r), encode(*g), encode(*b), *a];
        }
        self.with_disabled_style()
    }
    fn linear(&self, color: Color) -> Linear {
        let [r, g, b, a] = self.color(color);
        [decode(r), decode(g), decode(b), a]
    }
    /// How much of each disabled element shows. Linear light needs a stronger
    /// foreground on white than on black to leave the label readable.
    pub(crate) fn disabled_opacity(&self) -> f32 {
        self.0.disabled_opacity
    }
    /// When text and the surface have the same lightness, fading an accent into
    /// the surface hides its label. Use a faint tint and contrasting ink there.
    fn with_disabled_style(mut self) -> Self {
        let light = |name| luminance(self.linear(name));
        let dark = self.is_dark();
        let new = if dark == (light(ACCENT_TEXT) < light(ACCENT)) {
            // A focus ring can be a different hue, or invisible on this fill.
            [ACCENT_SUBTLE, TEXT]
        } else {
            [ACCENT, ACCENT_TEXT]
        };
        let new = new.map(|name| self.color(name));
        let data = Arc::make_mut(&mut self.0);
        data.disabled_opacity = if dark { 0.4 } else { 0.72 };
        let colors = &mut data.colors;
        for (name, color) in [DISABLED_ACCENT, DISABLED_ACCENT_TEXT].into_iter().zip(new) {
            colors[name.theme_index().expect("it is a name") as usize] = color;
        }
        self
    }
    /// Replaces a color, for example `theme::ACCENT`. The colors for hover and pressed do not
    /// follow by themselves, but [`Self::with_accent`] calculates them.
    ///
    /// # Panics
    /// If `name` is not a color of [`theme`](self).
    #[must_use]
    pub fn with_color(mut self, name: Color, color: Color) -> Self {
        let at = name.theme_index().expect("the name of a color of a theme") as usize;
        let color = self.color(color);
        let colors = &mut Arc::make_mut(&mut self.0).colors;
        colors.resize(colors.len().max(at + 1), MAGENTA);
        colors[at] = color;
        self.with_disabled_style()
    }
    /// Gives values to the colors of the application, from [`own_color(0)`](own_color) on.
    #[must_use]
    pub fn with_own_colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        let new: Vec<_> = colors.into_iter().map(|c| self.color(c)).collect();
        let all = &mut Arc::make_mut(&mut self.0).colors;
        all.truncate(RESERVED as usize);
        all.extend(new);
        self
    }
    /// Replaces a size in all densities, for example `theme::RADIUS`.
    ///
    /// All windows share their sizes, which come from the theme of the application. So a change
    /// between two themes with different sizes lays out all windows.
    ///
    /// # Panics
    /// If `name` is not a size of [`theme`](self).
    #[must_use]
    pub fn with_size(mut self, name: Size, size: f32) -> Self {
        let at = name.number().expect("the name of a size of a theme");
        let data = Arc::make_mut(&mut self.0);
        data.own_sizes.retain(|own| own.0 != at);
        data.own_sizes.push((at, size));
        data.sizes[at as usize] = size;
        self
    }
    /// Replaces [`POPOVER_SHADOW`], [`MODAL_SHADOW`] or [`TEXT_SHADOW`].
    ///
    /// # Panics
    /// If `name` is another shadow.
    #[must_use]
    pub fn with_shadow(self, name: Shadow, shadow: Shadow) -> Self {
        let [x, y] = [0, 1].map(|a| (name.offset[a], self.size(shadow.offset[a])));
        let blur = (name.blur, self.size(shadow.blur));
        let spread = (name.spread, self.size(shadow.spread));
        let sizes = [x, y, blur, spread].into_iter();
        let new = sizes.fold(self, |theme, (name, size)| theme.with_size(name, size));
        new.with_color(name.color, shadow.color)
    }
    /// A color as straight sRGB with alpha, all from 0 to 1. A [`Color`] that is not a name stays
    /// what it is.
    pub fn color(&self, color: Color) -> [f32; 4] {
        match color.theme_index() {
            Some(at) => {
                let [r, g, b, a] = *self.0.colors.get(at as usize).unwrap_or(&MAGENTA);
                [r, g, b, a * color.share()]
            }
            None => color.srgb(),
        }
    }
    /// The number behind a size, in logical pixels.
    pub fn size(&self, size: impl Into<Size>) -> f32 {
        size.into().resolve(&self.0.sizes)
    }
    pub(crate) fn scheme(&self) -> ColorScheme {
        match self.is_dark() {
            true => ColorScheme::Dark,
            false => ColorScheme::Light,
        }
    }
    /// Whether the background is dark.
    pub fn is_dark(&self) -> bool {
        luminance(self.linear(BACKGROUND)) < 0.18
    }
    /// The table for a backend.
    pub(crate) fn table(&self) -> &[[f32; 4]] {
        &self.0.colors
    }
    pub(crate) fn sizes(&self) -> &[f32] {
        &self.0.sizes
    }
    /// The same theme with the sizes of a density.
    fn in_density(mut self, density: Density) -> Self {
        let mut sizes = match density {
            Density::Balanced => BALANCED,
            Density::Compact => COMPACT,
        };
        for (at, size) in &self.0.own_sizes {
            sizes[*at as usize] = *size;
        }
        if self.0.sizes != sizes {
            Arc::make_mut(&mut self.0).sizes = sizes;
        }
        self
    }
    /// The same theme with text of another size, in percent, and with room for it. This comes after
    /// [`Self::in_density`].
    fn in_text_size(mut self, percent: u16) -> Self {
        if percent != 100 {
            let sizes = &mut Arc::make_mut(&mut self.0).sizes;
            for name in [
                BODY,
                CAPTION,
                SUBHEADING,
                HEADING,
                TITLE,
                CONTROL_HEIGHT,
                ROW_HEIGHT,
                ICON_SIZE,
            ] {
                let size = &mut sizes[name.number().expect("it is a name") as usize];
                // Half a pixel is as fine as text needs it.
                *size = (*size * f32::from(percent) / 50.).round() / 2.;
            }
        }
        self
    }
    /// The same colors with the sizes of another theme.
    pub(crate) fn sized_like(mut self, other: &Self) -> Self {
        if self.0.sizes != other.0.sizes {
            Arc::make_mut(&mut self.0).sizes = other.0.sizes;
        }
        self
    }
}

/// The sizes that the layout tests of the core were written for.
#[cfg(test)]
pub(crate) fn set_test_sizes() {
    thread_local!(static IS_DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if IS_DONE.replace(true) {
        return;
    }
    let sized = |theme: Theme| theme.with_size(BODY, 14.).with_size(INPUT_PADDING, 6.);
    let themes = Themes::new(sized(Theme::light()), sized(Theme::dark()));
    set_themes(themes.with_high_contrast(sized(Theme::high_contrast())));
}

#[cfg(test)]
mod tests;
