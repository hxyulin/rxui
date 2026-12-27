//! Resolve theme names on the Rust side. The browser does layout and converts numbers to CSS.
use crate::{
    Theme,
    scene::Color,
    style::{self, Length, Look, Style},
};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/dom/host.js")]
extern "C" {
    fn dimension(el: &JsValue, axis: u32, kind: u32, value: f32, min: f32, max: f32);
    fn sides(el: &JsValue, name: &str, top: f32, right: f32, bottom: f32, left: f32);
    fn flow(el: &JsValue, align: u32, justify: u32, gap: f32, columns: u32, clip: bool);
    fn font(el: &JsValue, size: f32, weight: u32, line: f32, wrap: bool, italic: bool);
    fn paint(el: &JsValue, property: &str, rgba: u32);
    fn state(el: &JsValue, disabled: bool, inert: bool, opacity: f32);
}

pub(super) fn color(el: &JsValue, theme: &Theme, property: &str, c: Color) {
    let rgba = theme.color(c).map(|v| (v * 255. + 0.5) as u8);
    paint(el, property, u32::from_be_bytes(rgba));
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
        dimension(el, axis as u32, kind, size.value, l.min[axis], l.max[axis]);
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
    let [a, b, c, d] = p.radii;
    sides(el, "border-radius", a, b, c, d);
    flow(el, l.align, l.justify, l.gap, l.columns, p.clip != 0);
    font(
        el,
        l.font_size,
        l.weight,
        l.line_height,
        l.wraps(),
        l.font & style::LayoutStyle::ITALIC != 0,
    );
    for (name, color_value) in [
        ("--rx-bg", p.background),
        ("color", p.color),
        ("border-color", p.border_color),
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
        p.opacity,
    );
}
