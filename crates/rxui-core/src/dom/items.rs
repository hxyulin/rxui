//! Accessible children of a custom drawing. The visual stays under the app's control.
use super::{height, width};
use crate::{AccessibilityItems, Role, access::Access};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "/src/dom/items.js")]
extern "C" {
    fn begin_parts(el: &JsValue);
    fn part(
        el: &JsValue,
        key: u32,
        role: &str,
        label: &str,
        value: &str,
        rect: &[f32],
        selected: Option<bool>,
        active: bool,
        pressable: bool,
    );
    fn end_parts(el: &JsValue);
}

pub(crate) fn update(el: &JsValue, access: &Access) {
    let Some(read) = &access.items else { return };
    let mut items = AccessibilityItems {
        size: [width(el), height(el)],
        ..Default::default()
    };
    read(&mut items);
    begin_parts(el);
    for item in items.all {
        let pressable = item.can_press && access.press.is_some();
        let role = match item.role {
            Role::CheckBox => "checkbox",
            Role::Switch => "switch",
            Role::RadioButton => "radio",
            Role::Link => "link",
            Role::Button => "button",
            _ if pressable => "button",
            Role::Image | Role::Video => "img",
            Role::Heading => "heading",
            Role::Group | Role::Canvas => "group",
            _ => "",
        };
        part(
            el,
            item.key,
            role,
            &item.label,
            &item.value,
            &item.rect,
            item.selected,
            items.active == Some(item.key),
            pressable,
        );
    }
    end_parts(el);
}
