//! Complete themes generated from an accent color.
//!
//! Lightness steps are chosen in OKLCH, where equal lightness looks equally light across hues, so
//! one ramp serves every accent and neutral tint. All calculations are in linear light.
use super::{self as theme};
use super::{
    Linear, SCRIM_LINEAR, SCROLL_BAR_DARK, SCROLL_BAR_LIGHT, SHADOW_DARK, SHADOW_LIGHT,
    SUBTLE_DARK, SUBTLE_LIGHT, Theme, contrast, css_alpha, linear, luminance, over,
};
use crate::ColorScheme;
use crate::scene::Color;

/// What [`Theme::generate`] starts with.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Color, ColorScheme, Theme, ThemeSeed, theme};
/// let seed = ThemeSeed::new(ColorScheme::Dark, Color::hex(0x10a37f)).neutral(250., 0.012);
/// assert!(Theme::generate(seed).is_dark());
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSeed {
    /// Light or dark surfaces.
    pub scheme: ColorScheme,
    /// The accent, which is not a color of the theme. Its alpha does not count, and its
    /// lightness can change so that text on it stays readable.
    pub accent: Color,
    /// Hue in OKLCH, in degrees, that tints surfaces, borders and text.
    pub neutral_hue: f32,
    /// Chroma in OKLCH of that tint: 0 for pure grays, and about 0.02 for a clear tint.
    pub neutral_chroma: f32,
}
impl ThemeSeed {
    /// A seed whose neutral colors have a faint tint of the accent.
    pub fn new(scheme: ColorScheme, accent: Color) -> Self {
        Self {
            scheme,
            accent,
            neutral_hue: oklch(linear(accent))[2],
            neutral_chroma: 0.006,
        }
    }
    /// Another tint of the neutral colors: hue in degrees, and chroma.
    #[must_use]
    pub fn neutral(self, hue: f32, chroma: f32) -> Self {
        Self {
            neutral_hue: hue,
            neutral_chroma: chroma,
            ..self
        }
    }
}

const WHITE: Linear = [1., 1., 1., 1.];
const BLACK: Linear = [0., 0., 0., 1.];

impl Theme {
    /// Makes a complete theme from an accent color.
    ///
    /// Text on the accent is white, unless the accent would have to change much for that, as
    /// yellow would. Then it is black. The accent gets as dark or as light as needed for a contrast
    /// of 4.5. The colors for errors, warnings and success have fixed hues, and also reach 4.5 on
    /// all surfaces.
    pub fn generate(seed: ThemeSeed) -> Self {
        let dark = seed.scheme == ColorScheme::Dark;
        let (hue, chroma) = (seed.neutral_hue, seed.neutral_chroma.max(0.));
        let n = |l: f32| from_oklch(l, chroma, hue);
        // Text carries less tint so it reads as neutral.
        let t = |l: f32| from_oklch(l, chroma * 0.5, hue);
        let pick = |dark_l: f32, light_l: f32| if dark { dark_l } else { light_l };

        let background = n(pick(0.18, 0.975));
        let surface = n(pick(0.205, 1.));
        let control = n(pick(0.255, 1.));
        let control_hover = n(pick(0.285, 0.965));
        let input = n(pick(0.155, 1.));
        let raised = n(pick(0.235, 1.));
        let text = t(pick(0.93, 0.22));
        let on = Surfaces {
            dark,
            background,
            surface,
            raised,
            others: [control, control_hover, input],
            hover: css_alpha(if dark { WHITE } else { BLACK }, surface, pick(0.075, 0.06)),
        };
        // Status tints at fixed OKLCH lightness, chroma and hue per scheme.
        let status = |dark: [f32; 3], light: [f32; 3]| {
            let lch = if seed.scheme == ColorScheme::Dark {
                dark
            } else {
                light
            };
            let tint = on.subtle(from_oklch(lch[0], lch[1], lch[2]));
            (on.readable(lch, tint, &[]), tint)
        };
        let (danger, danger_subtle) = status([0.64, 0.2, 23.], [0.58, 0.2, 25.]);
        let (warning, warning_subtle) = status([0.79, 0.16, 72.], [0.64, 0.14, 70.]);
        let (success, success_subtle) = status([0.65, 0.14, 157.], [0.54, 0.12, 160.]);
        let shadow = if dark { SHADOW_DARK } else { SHADOW_LIGHT };
        let bar = if dark {
            SCROLL_BAR_DARK
        } else {
            SCROLL_BAR_LIGHT
        };
        let mut colors = vec![
            (theme::BACKGROUND, background),
            (theme::SURFACE, surface),
            (theme::RAISED, raised),
            (theme::CONTROL, control),
            (theme::CONTROL_HOVER, control_hover),
            (theme::CONTROL_PRESSED, n(pick(0.31, 0.94))),
            (theme::CONTROL_DISABLED, n(pick(0.22, 0.975))),
            (theme::TEXT, text),
            (theme::TEXT_MUTED, t(pick(0.76, 0.47))),
            (theme::TEXT_DISABLED, t(pick(0.5, 0.74))),
            (theme::BORDER, n(pick(0.33, 0.875))),
            (theme::BORDER_DISABLED, n(pick(0.27, 0.925))),
            (theme::INPUT, input),
            (theme::INPUT_BORDER, n(pick(0.33, 0.855))),
            (theme::DIVIDER, n(pick(0.27, 0.925))),
            (theme::RAISED_BORDER, n(pick(0.27, 0.925))),
            (theme::SCRIM, SCRIM_LINEAR),
            (theme::SELECTION_TEXT, text),
            (theme::CARET, text),
            (theme::PREEDIT, text),
            (theme::ROW_HOVER, on.hover),
            (theme::ROW_SELECTED_INACTIVE, n(pick(0.27, 0.945))),
            (theme::DANGER, danger),
            (theme::WARNING, warning),
            (theme::SUCCESS, success),
            (theme::DANGER_SUBTLE, danger_subtle),
            (theme::WARNING_SUBTLE, warning_subtle),
            (theme::SUCCESS_SUBTLE, success_subtle),
            (theme::SCROLL_BAR, bar[0]),
            (theme::SCROLL_BAR_HELD, bar[1]),
            (theme::POPOVER_SHADOW_COLOR, shadow[0]),
            (theme::MODAL_SHADOW_COLOR, shadow[1]),
        ];
        colors.extend(on.accents(linear(seed.accent)));
        Self::from_linear(&colors)
    }
    /// The same theme with another accent: the fill of primary buttons and of what is on, their text,
    /// the focus, selected text and selected rows. All else stays.
    ///
    /// As with [`Self::generate`], the accent gets as dark or as light as needed for the text on
    /// it. [`Themes::with_system_accent`](crate::Themes::with_system_accent) does this with the
    /// color of the system.
    #[must_use]
    pub fn with_accent(self, accent: Color) -> Self {
        let of = |name| self.linear(name);
        let on = Surfaces {
            dark: self.is_dark(),
            background: of(theme::BACKGROUND),
            surface: of(theme::SURFACE),
            raised: of(theme::RAISED),
            others: [
                of(theme::CONTROL),
                of(theme::CONTROL_HOVER),
                of(theme::INPUT),
            ],
            hover: of(theme::ROW_HOVER),
        };
        let accents = on.accents(self.linear(accent));
        self.with_linear(&accents)
    }
}

/// What the colors of text and tints have to fit to.
struct Surfaces {
    dark: bool,
    background: Linear,
    surface: Linear,
    raised: Linear,
    others: [Linear; 3],
    hover: Linear,
}
impl Surfaces {
    /// Tints and row hover are CSS alphas over the surface, stored as the linear alphas that look the
    /// same.
    fn subtle(&self, c: Linear) -> Linear {
        let alpha = if self.dark { SUBTLE_DARK } else { SUBTLE_LIGHT };
        css_alpha(c, self.surface, alpha)
    }
    /// Text in a tone's color reads at 4.5:1 on the window surfaces and on its tint over them: from
    /// the tint's lightness it moves away from the surfaces (lighter when dark) until it gets there.
    fn readable(&self, [l, c, h]: [f32; 3], tint: Linear, also: &[Linear]) -> Linear {
        let away = if self.dark { 0.01 } else { -0.01 };
        let own = [self.background, self.surface, self.raised];
        let tinted = own.map(|under| over(tint, under));
        let against = [&own[..], &self.others, &tinted, also].concat();
        from_oklch(reach(l, c, h, away, &against, 4.5), c, h)
    }
    /// All colors that come from the accent.
    fn accents(&self, accent: Linear) -> [(Color, Linear); 8] {
        let pick = |dark: f32, light: f32| if self.dark { dark } else { light };
        let [l, c, h] = oklch(accent);
        let fill = AccentFill::new([l, c, h], WHITE);
        let subtle = self.subtle(fill.step(0.));
        // Highlighted matches and links can appear on a hovered or selected row.
        let selected = from_oklch(pick(0.32, 0.94), c.min(pick(0.07, 0.04)), h);
        let [background, surface, raised] =
            [self.background, self.surface, self.raised].map(|under| over(self.hover, under));
        let focus = self.readable([l, c, h], subtle, &[background, surface, raised, selected]);
        [
            (theme::ACCENT, fill.step(0.)),
            (theme::ACCENT_HOVER, fill.step(HOVER_STEP)),
            (theme::ACCENT_PRESSED, fill.step(PRESSED_STEP)),
            (theme::ACCENT_TEXT, fill.text),
            (theme::ACCENT_SUBTLE, subtle),
            (theme::FOCUS, focus),
            (
                theme::SELECTION,
                from_oklch(pick(0.42, 0.88), c.min(pick(0.12, 0.07)), h),
            ),
            (theme::ROW_SELECTED, selected),
        ]
    }
}

/// Most OKLCH lightness an accent gives up so its preferred text reaches 4.5:1.
/// Mid-tone blues, purples, pinks, reds, greens, oranges and grays need well under
/// it; bright yellows and limes need about 0.29 and would turn olive or brown, so
/// they take the opposite text color instead.
const MAX_ACCENT_SHIFT: f32 = 0.25;
/// OKLCH lightness steps of the accent's hover and pressed states away from the
/// accent text.
const HOVER_STEP: f32 = 0.04;
const PRESSED_STEP: f32 = 0.08;

/// An accent fill readable under its text: OKLCH hue and chroma of the source,
/// and a lightness that reaches 4.5:1 with `text`.
#[derive(Clone, Copy, Debug)]
struct AccentFill {
    /// Text over the fill.
    text: Linear,
    lightness: f32,
    chroma: f32,
    hue: f32,
    /// Lightness direction away from the text: -1 darkens, 1 lightens.
    away: f32,
}
impl AccentFill {
    /// Keeps `preferred` text unless the fill would have to move more than
    /// [`MAX_ACCENT_SHIFT`] in lightness to reach 4.5:1 with it; then the
    /// opposite of black and white is used when that needs a smaller move.
    fn new([l, c, h]: [f32; 3], preferred: Linear) -> Self {
        let fill = |text: Linear| {
            let away = away_from(text);
            let lightness = reach(l, c, h, away * 0.01, &[text], 4.5);
            Self {
                text,
                lightness,
                chroma: c,
                hue: h,
                away,
            }
        };
        let shift = |f: &Self| (f.lightness - l).abs();
        let mut chosen = fill(preferred);
        if shift(&chosen) > MAX_ACCENT_SHIFT {
            let other = fill(if luminance(preferred) > 0.5 {
                BLACK
            } else {
                WHITE
            });
            if shift(&other) < shift(&chosen) {
                chosen = other;
            }
        }
        // Leave room for the hover and pressed steps, so they stay distinct from
        // a near-white or near-black accent.
        chosen.lightness = chosen.lightness.clamp(0.08, 0.92);
        chosen
    }
    /// The fill moved `d` further away from the text: 0 for the accent itself,
    /// [`HOVER_STEP`] and [`PRESSED_STEP`] for its states.
    fn step(&self, d: f32) -> Linear {
        from_oklch(
            (self.lightness + self.away * d).clamp(0., 1.),
            self.chroma,
            self.hue,
        )
    }
}

/// Lightness direction that raises contrast with `text`: -1 darkens under light
/// text, 1 lightens under dark text. 0.18 is the luminance with equal contrast
/// against white and black.
fn away_from(text: Linear) -> f32 {
    if luminance(text) > 0.18 { -1. } else { 1. }
}

/// OKLCH lightness from `l`, moving by `step` until `(l, c, h)` reaches `min`
/// contrast with every color in `against` or the lightness range ends.
fn reach(mut l: f32, c: f32, h: f32, step: f32, against: &[Linear], min: f32) -> f32 {
    for _ in 0..100 {
        let color = from_oklch(l, c, h);
        if against.iter().all(|a| contrast(color, *a) >= min) {
            break;
        }
        l = (l + step).clamp(0., 1.);
    }
    l
}

/// Linear sRGB to OKLab `[L, a, b]`.
fn oklab(c: Linear) -> [f32; 3] {
    let [r, g, b] = [c[0], c[1], c[2]];
    let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}
/// OKLab to linear sRGB, unclamped.
fn linear_from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
        -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
    ]
}
/// Linear sRGB to OKLCH `[L, C, h°]`.
fn oklch(c: Linear) -> [f32; 3] {
    let [l, a, b] = oklab(c);
    [l, a.hypot(b), b.atan2(a).to_degrees().rem_euclid(360.)]
}
/// Opaque linear sRGB for an OKLCH color, reducing chroma until it fits the gamut.
fn from_oklch(l: f32, c: f32, h: f32) -> Linear {
    let (sin, cos) = h.to_radians().sin_cos();
    let rgb = |c: f32| linear_from_oklab([l, c * cos, c * sin]);
    let inside = |v: [f32; 3]| v.iter().all(|x| (-1e-4..=1. + 1e-4).contains(x));
    let mut best = rgb(c);
    if !inside(best) {
        let (mut lo, mut hi) = (0., c);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.;
            if inside(rgb(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        best = rgb(lo);
    }
    let [r, g, b] = best.map(|v| if v.is_nan() { v } else { v.clamp(0., 1.) });
    [r, g, b, 1.]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oklch_round_trips_and_maps_colors_outside_of_srgb() {
        for color in [0x3a6fe5, 0xffffff, 0x111214].map(|c| linear(Color::hex(c))) {
            let [l, c, h] = oklch(color);
            let back = from_oklch(l, c, h);
            for i in 0..3 {
                assert!((back[i] - color[i]).abs() < 1e-3, "{color:?} {back:?}");
            }
        }
        let mapped = from_oklch(0.7, 0.5, 150.);
        assert!(mapped.iter().all(|v| (0. ..=1.).contains(v)));
    }
}
