use super::*;
use crate::{ColorScheme, SystemState};

/// Contrast of a text color on what is behind it, with the surface below that.
fn on(theme: &Theme, text: Color, fill: Color, under: Color) -> f32 {
    let of = |name| {
        let [r, g, b, a] = theme.color(name);
        [decode(r), decode(g), decode(b), a]
    };
    contrast(of(text), over(of(fill), of(under)))
}
fn check_contrast(theme: &Theme, what: &str) {
    for under in [BACKGROUND, SURFACE, RAISED] {
        for (text, faint) in [
            (FOCUS, ACCENT_SUBTLE),
            (DANGER, DANGER_SUBTLE),
            (WARNING, WARNING_SUBTLE),
            (SUCCESS, SUCCESS_SUBTLE),
        ] {
            for fill in [under, faint] {
                let got = on(theme, text, fill, under);
                assert!(got >= 4.49, "{what}: {text:?} on {fill:?} is {got}");
            }
        }
        assert!(on(theme, TEXT, ROW_HOVER, under) >= 7., "{what}");
        assert!(on(theme, TEXT_MUTED, under, under) >= 4.49, "{what}");
    }
    for (text, fill) in [
        (ACCENT_TEXT, ACCENT),
        (ACCENT_TEXT, ACCENT_HOVER),
        (ACCENT_TEXT, ACCENT_PRESSED),
        (SELECTION_TEXT, SELECTION),
        (TEXT, ROW_SELECTED),
        (TEXT, ROW_SELECTED_INACTIVE),
        (TEXT, CONTROL),
        (TEXT, INPUT),
    ] {
        let got = on(theme, text, fill, SURFACE);
        assert!(got >= 4.49, "{what}: {text:?} on {fill:?} is {got}");
    }
}

#[test]
fn all_themes_are_complete_and_readable() {
    let mut themes = vec![
        ("light".to_owned(), Theme::light()),
        ("dark".to_owned(), Theme::dark()),
        ("high contrast".to_owned(), Theme::high_contrast()),
    ];
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        for accent in [
            0x3a6fe5, 0x10a37f, 0xffc600, 0xf74f9e, 0x8c8c8c, 0xffffff, 0,
        ] {
            let theme = Theme::generate(ThemeSeed::new(scheme, Color::hex(accent)));
            assert_eq!(theme.is_dark(), scheme == ColorScheme::Dark);
            themes.push((format!("{scheme:?} {accent:06x}"), theme));
        }
    }
    for (what, theme) in &themes {
        for (name, paint) in COLORS {
            assert_ne!(theme.color(*paint), MAGENTA, "{what} has no {name}");
        }
        check_contrast(theme, what);
    }
}
#[test]
fn the_names_have_the_numbers_of_the_table() {
    assert!(COLORS.len() <= RESERVED as usize);
    for (n, (_, paint)) in COLORS.iter().enumerate() {
        assert_eq!(paint.theme_index(), Some(n as u32));
    }
    assert_eq!(own_color(0).theme_index(), Some(64));
    assert_eq!(Theme::dark().color(own_color(3)), MAGENTA);
    let theme = Theme::dark().with_own_colors([Color::hex(0xff0000), DANGER]);
    assert_eq!(theme.color(own_color(0)), [1., 0., 0., 1.]);
    assert_eq!(theme.color(own_color(1)), theme.color(DANGER));
    assert_eq!(theme.table().len(), 66);
}
#[test]
fn a_theme_can_change_sizes_and_shadows() {
    let ring = Shadow::new(Color::hex(0xffffff)).spread(1.);
    let theme = Theme::dark()
        .with_size(RADIUS, 0.)
        .with_shadow(POPOVER_SHADOW, ring);
    for density in [Density::Balanced, Density::Compact] {
        let theme = theme.clone().in_density(density);
        let sizes = [RADIUS, POPOVER_BLUR, POPOVER_Y, POPOVER_SPREAD].map(|s| theme.size(s));
        assert_eq!(sizes, [0., 0., 0., 1.]);
    }
    let compact = theme.in_density(Density::Compact);
    assert_eq!((compact.size(BODY), compact.size(3.)), (12., 3.));
    assert_eq!(compact.color(POPOVER_SHADOW_COLOR), [1.; 4]);
    // The themes of RXUI have the same sizes, so a switch changes only colors.
    let sizes = [Theme::light(), Theme::dark(), Theme::high_contrast()].map(|t| t.0.sizes);
    assert!(sizes.iter().all(|s| *s == sizes[0]));
}
fn system(color_scheme: Option<ColorScheme>, high_contrast: bool, accent_color: Option<Color>) {
    let state = SystemState {
        color_scheme,
        high_contrast,
        accent_color,
        ..SystemState::default()
    };
    // A change of the mode reads them again.
    crate::settings::set_system(state);
    set_system(&state);
}
#[test]
fn a_theme_gets_another_accent() {
    let teal = Color::hex(0x10a37f);
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        // The same neutral colors, so only the accent differs.
        let seed = |accent| ThemeSeed::new(scheme, accent).neutral(250., 0.01);
        let theme = Theme::generate(seed(Color::hex(0x3a6fe5)));
        let [new, generated] = [theme.with_accent(teal), Theme::generate(seed(teal))];
        for (new, generated) in new.table().iter().zip(generated.table()) {
            assert!((0..4).all(|i| (new[i] - generated[i]).abs() < 1e-3));
        }
    }
    for accent in [0x007aff, 0xffc600, 0xff5257, 0x8c8c8c, 0xffffff, 0] {
        for theme in [Theme::light(), Theme::dark()] {
            let is_dark = theme.is_dark();
            let own = theme.color(DANGER);
            let theme = theme.with_accent(Color::hex(accent)).with_size(RADIUS, 2.);
            check_contrast(&theme, &format!("{accent:06x}, dark: {is_dark}"));
            assert_eq!((theme.is_dark(), theme.color(DANGER)), (is_dark, own));
        }
    }
}
#[test]
fn themes_follow_the_accent_of_the_system() {
    let now = || look().theme;
    let light = Some(ColorScheme::Light);
    let [green, red] = [0x30a14e, 0xff5257].map(Color::hex);
    system(light, false, Some(green));
    assert_eq!(now(), Theme::light());
    set_themes(Themes::default().with_system_accent());
    assert_eq!(now(), Theme::light().with_accent(green));
    system(light, false, Some(red));
    assert_eq!(now(), Theme::light().with_accent(red));
    set_theme_mode(ThemeMode::Dark);
    assert_eq!(now(), Theme::dark().with_accent(red));
    set_theme_mode(ThemeMode::HighContrast);
    assert_eq!(now(), Theme::high_contrast());
    set_theme_mode(ThemeMode::Light);
    system(light, false, None);
    assert_eq!(now(), Theme::light());
}
#[test]
fn the_mode_and_the_system_choose_the_theme() {
    let now = || look().theme;
    assert_eq!(now(), Theme::dark());
    system(Some(ColorScheme::Light), false, None);
    assert_eq!(now(), Theme::light());
    system(Some(ColorScheme::Light), true, None);
    assert_eq!(now(), Theme::high_contrast());
    let before = version();
    set_theme_mode(ThemeMode::Dark);
    assert_eq!((now(), version()), (Theme::dark(), before + 1));
    // Nothing differs, so no window does anything.
    system(None, false, None);
    set_theme_mode(ThemeMode::System);
    assert_eq!(version(), before + 1);
}
#[test]
fn a_disabled_primary_button_stays_readable_on_black() {
    let faded = |theme: &Theme, [fill, text]: [Color; 2]| {
        let of = |name, opacity| {
            let [r, g, b, a] = theme.color(name);
            [decode(r), decode(g), decode(b), a * opacity]
        };
        // Each is drawn with the opacity of what is disabled.
        let fill = over(of(fill, 0.4), of(SURFACE, 1.));
        contrast(over(of(text, 0.4), fill), fill)
    };
    let yellow = ThemeSeed::new(ColorScheme::Dark, Color::hex(0xffc600));
    for theme in [Theme::high_contrast(), Theme::generate(yellow)] {
        let old = faded(&theme, [ACCENT, ACCENT_TEXT]);
        let new = faded(&theme, [DISABLED_ACCENT, DISABLED_ACCENT_TEXT]);
        assert!(new > 3. && new > old, "{old} became {new}");
    }
    // White text on the usual accent only fades. A changed accent counts too.
    let theme = Theme::dark();
    assert_eq!(theme.color(DISABLED_ACCENT), theme.color(ACCENT));
    let theme = theme.with_color(ACCENT, Color::hex(0x10a37f));
    assert_eq!(theme.color(DISABLED_ACCENT), theme.color(ACCENT));
    assert_eq!(theme.color(DISABLED_ACCENT_TEXT), theme.color(ACCENT_TEXT));
}
