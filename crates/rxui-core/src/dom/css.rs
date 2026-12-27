//! Resolve theme names on the Rust side. The browser does layout and converts numbers to CSS.
use crate::{
    FontFamily, Icon, Theme,
    scene::Color,
    style::{self, Length, Look, Style},
    theme,
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/dom/host.js")]
extern "C" {
    fn dimension(el: &JsValue, axis: u32, kind: u32, value: f32, min: f32, max: f32, align: u32);
    fn palette(el: &JsValue, dark: bool, icon: f32, small: f32);
    fn shadow(el: &JsValue, x: f32, y: f32, blur: f32, spread: f32);
    fn icon(el: &JsValue, side: usize, path: &str, filled: bool, size: f32);
    fn sides(el: &JsValue, name: &str, top: f32, right: f32, bottom: f32, left: f32);
    fn flow(el: &JsValue, align: u32, justify: u32, gap: f32, columns: u32, clip: bool);
    fn font(
        el: &JsValue,
        size: f32,
        weight: u32,
        line: f32,
        wrap: bool,
        italic: bool,
        mono: bool,
        tabular: bool,
    );
    fn paint(el: &JsValue, property: &str, rgba: u32);
    fn state(el: &JsValue, disabled: bool, inert: bool, opacity: f32);
}

pub(super) fn color(el: &JsValue, theme: &Theme, property: &str, c: Color) {
    let rgba = theme.color(c).map(|v| (v * 255. + 0.5) as u8);
    paint(el, property, u32::from_be_bytes(rgba));
}

pub(super) fn root(el: &JsValue, theme: &Theme) {
    palette(
        el,
        theme.is_dark(),
        theme.size(theme::ICON_SIZE),
        theme.size(theme::RADIUS_SMALL),
    );
    for (name, c) in [
        ("background-color", theme::BACKGROUND),
        ("--rx-ink", theme::TEXT),
        ("--rx-muted", theme::TEXT_MUTED),
        ("--rx-input", theme::INPUT),
        ("--rx-accent", theme::ACCENT),
        ("--rx-on-accent", theme::ACCENT_TEXT),
        ("--rx-rail", theme::BORDER),
        ("--rx-caret", theme::CARET),
        ("--rx-selection", theme::SELECTION),
        ("--rx-selected-text", theme::SELECTION_TEXT),
        ("--rx-selected", theme::ROW_SELECTED),
        ("--rx-inactive", theme::ROW_SELECTED_INACTIVE),
        ("--rx-row-hover", theme::ROW_HOVER),
    ] {
        color(el, theme, name, c);
    }
}

pub(super) fn apply(el: &JsValue, style: &Style, theme: &Theme) {
    let resolved = style::resolve(style, theme.sizes());
    let (l, p) = (&resolved.layout, &resolved.look);
    for (axis, size) in l.size.iter().enumerate() {
        let kind = match size.kind {
            Length::FIXED => 1,
            Length::FILL => 2,
            Length::FRACTION => 3,
            _ => 0,
        };
        dimension(
            el,
            axis as u32,
            kind,
            size.value,
            l.min[axis],
            l.max[axis],
            l.align_self[axis],
        );
    }
    for (key, [left, top, right, bottom]) in [
        ("padding", l.padding),
        ("margin", l.margin),
        ("border-width", p.borders),
    ] {
        if [left, top, right, bottom] != [0.; 4] || key == "border-width" {
            sides(el, key, top, right, bottom, left);
        }
    }
    if p.shadow > 0. && p.changes & Look::TEXT_SHADOW == 0 {
        color(el, theme, "--rx-shadow", p.shadow_color);
        shadow(
            el,
            p.shadow_offset[0],
            p.shadow_offset[1],
            p.shadow,
            p.shadow_spread,
        );
    }
    // Send each SVG path separately. The separator keeps relative path commands independent.
    for (side, code) in l.icons.iter().enumerate() {
        if let Some(shape) = Icon::from_code(*code)
            && let Some(paths) = shape.paths()
        {
            icon(el, side, &paths.join("|"), shape.is_filled(), l.icon_size);
        } else {
            icon(el, side, "", false, 0.);
        }
    }
    let [a, b, c, d] = p.radii;
    sides(el, "border-radius", a, b, c, d);
    flow(el, l.align, l.justify, l.gap, l.columns, p.clip != 0);
    font(
        el,
        l.font_size,
        l.weight,
        l.line(),
        l.wraps(),
        l.font & style::LayoutStyle::ITALIC != 0,
        FontFamily(l.font as u16) == FontFamily::MONOSPACE,
        l.font & style::LayoutStyle::TABULAR != 0,
    );
    for (name, color_value) in [
        ("--rx-bg", p.background),
        ("color", p.color),
        ("--rx-line", p.border_color),
        ("--rx-hover", p.hover_background),
        ("--rx-down", p.pressed_background),
        ("--rx-focus", p.focus_border),
    ] {
        color(el, theme, name, color_value);
    }
    state(
        el,
        p.disabled != 0,
        p.focusable & Look::INERT != 0,
        p.shown_opacity(theme),
    );
}
