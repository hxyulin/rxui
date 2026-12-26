//! What the values of browser events mean. Nothing here needs a browser, so other systems test it.
use crate::{Key, KeyCode, Modifiers, PointerButton};
use std::ops::Range;

/// Logical pixels for a line of a wheel, as on other systems.
const LINE: f64 = 40.;

/// The size of a picture in pixels, for a size in CSS pixels. A side is zero if there is nothing
/// to draw.
pub fn picture_size(css: [f64; 2], scale: f64, limit: u32) -> [u32; 2] {
    css.map(|side| ((side * scale).round().max(0.) as u32).min(limit))
}
/// The distance of a `WheelEvent` in logical pixels. A page is as large as the canvas.
pub fn wheel_distance(delta: [f64; 2], mode: u32, page: [f64; 2]) -> [f32; 2] {
    let step = match mode {
        1 => [LINE; 2],
        2 => page,
        _ => [1.; 2],
    };
    [0, 1].map(|a| (delta[a] * step[a]) as f32)
}
/// The buttons in `MouseEvent.buttons`, with their bits.
pub const BUTTONS: [(u16, PointerButton); 5] = [
    (1, PointerButton::Primary),
    (2, PointerButton::Secondary),
    (4, PointerButton::Middle),
    (8, PointerButton::Back),
    (16, PointerButton::Forward),
];

/// Whether an input method uses the key. Safari tells it only by the number 229 for the key that
/// ends a composition.
pub fn is_composing(is_composing: bool, key_code: u32) -> bool {
    is_composing || key_code == 229
}
/// A key from `KeyboardEvent.key`. With Option, a Mac gives the character that it writes, so the
/// place of the key on a US keyboard counts there.
pub fn key(name: &str, code: &str, modifiers: Modifiers) -> Key {
    match name {
        "Enter" => Key::Enter,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "ArrowLeft" => Key::Left,
        "ArrowRight" => Key::Right,
        "ArrowUp" => Key::Up,
        "ArrowDown" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        "ContextMenu" => Key::Menu,
        _ => {
            let number = name.strip_prefix('F').and_then(|n| n.parse().ok());
            if let Some(number) = number {
                return Key::F(number);
            }
            if modifiers.alt
                && let KeyCode::Char(c) = key_code(code)
            {
                return Key::Char(c.to_ascii_lowercase());
            }
            let mut chars = name.chars().flat_map(char::to_lowercase);
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => Key::Other,
            }
        }
    }
}
/// The place of a key from `KeyboardEvent.code`.
pub fn key_code(code: &str) -> KeyCode {
    let place = code.strip_prefix("Key").or(code.strip_prefix("Digit"));
    if let Some(&[c]) = place.map(str::as_bytes) {
        return KeyCode::Char(c.into());
    }
    if let Some(Ok(number)) = code.strip_prefix('F').map(str::parse) {
        return KeyCode::Function(number);
    }
    match code {
        "Backquote" => KeyCode::Backquote,
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Tab" => KeyCode::Tab,
        "Space" => KeyCode::Space,
        "ShiftLeft" => KeyCode::ShiftLeft,
        "ShiftRight" => KeyCode::ShiftRight,
        "ControlLeft" => KeyCode::ControlLeft,
        "ControlRight" => KeyCode::ControlRight,
        "AltLeft" => KeyCode::AltLeft,
        "AltRight" => KeyCode::AltRight,
        "ArrowLeft" => KeyCode::Left,
        "ArrowRight" => KeyCode::Right,
        "ArrowUp" => KeyCode::Up,
        "ArrowDown" => KeyCode::Down,
        _ => KeyCode::Other,
    }
}
/// The text that a key writes, from `KeyboardEvent.key`.
pub fn text(name: &str, modifiers: Modifiers, has_mac_keys: bool) -> Option<&str> {
    let Modifiers {
        control, alt, meta, ..
    } = modifiers;
    // Control with Alt is AltGr. Alone, Alt writes only on a Mac.
    let is_command = meta
        || match has_mac_keys {
            true => control,
            false => control != alt,
        };
    let mut chars = name.chars();
    // Names of keys are longer than one character and ASCII.
    let is_text = !name.is_ascii() || (chars.next().is_some() && chars.next().is_none());
    (is_text && !is_command).then_some(name)
}
/// The byte at a position in UTF-16, which browsers count in.
pub fn byte_offset(text: &str, utf16: u32) -> usize {
    let mut units = 0;
    let at = text.char_indices().find(|(_, c)| {
        let here = units;
        units += c.len_utf16();
        here >= utf16 as usize
    });
    at.map_or(text.len(), |(at, _)| at)
}
/// Bytes as a position in UTF-16.
pub fn utf16_offset(text: &str, at: usize) -> u32 {
    text[..at].encode_utf16().count() as u32
}
/// The part of a text that an edit replaced, and what is there now. `selected` is what the browser
/// replaces first, because equal characters leave the place open.
pub fn replaced<'a>(old: &str, selected: Range<usize>, new: &'a str) -> (Range<usize>, &'a str) {
    let (before, after) = (&old[..selected.start], &old[selected.end..]);
    if let Some(middle) = (new.strip_prefix(before)).and_then(|new| new.strip_suffix(after)) {
        return (selected, middle);
    }
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
    let start = same.map(|(c, _)| c.len_utf8()).sum();
    let (old_rest, rest) = (&old[start..], &new[start..]);
    let same = (old_rest.chars().rev()).zip(rest.chars().rev());
    let end: usize = (same.take_while(|(a, b)| a == b))
        .map(|(c, _)| c.len_utf8())
        .sum();
    (start..old.len() - end, &rest[..rest.len() - end])
}
/// The key of an edit that a cancelable `beforeinput` event asks for, and whether it deletes a
/// word. Software keyboards send these in place of keys.
pub fn edit_key(kind: &str) -> Option<(Key, bool)> {
    Some(match kind {
        "insertLineBreak" | "insertParagraph" => (Key::Enter, false),
        "deleteContentBackward" => (Key::Backspace, false),
        "deleteContentForward" => (Key::Delete, false),
        "deleteWordBackward" => (Key::Backspace, true),
        "deleteWordForward" => (Key::Delete, true),
        _ => return None,
    })
}

/// Pixels with premultiplied alpha become ones with straight alpha, which `putImageData` takes.
/// The browser multiplies them again and gets the same bytes.
pub fn write_straight(from: &[u32], to: &mut Vec<u32>) {
    to.extend(from.iter().map(|&pixel| {
        // The bytes are red, green, blue and alpha, and wasm32 is little-endian.
        let alpha = pixel >> 24;
        if alpha == 255 || alpha == 0 {
            return pixel;
        }
        let straight = |shift: u32| {
            let c = pixel >> shift & 255;
            ((c * 255 + alpha / 2) / alpha).min(255) << shift
        };
        straight(0) | straight(8) | straight(16) | alpha << 24
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers {
        shift: false,
        control: false,
        alt: false,
        meta: false,
    };
    #[test]
    fn keys_have_names_or_characters() {
        assert_eq!(key("V", "KeyV", NONE), Key::Char('v'));
        assert_eq!(key(" ", "Space", NONE), Key::Char(' '));
        assert_eq!(key("Dead", "KeyE", NONE), Key::Other);
        assert_eq!(key("F5", "F5", NONE), Key::F(5));
        let alt = Modifiers { alt: true, ..NONE };
        assert_eq!(key("å", "KeyA", alt), Key::Char('a'));
        assert_eq!(key("ArrowLeft", "ArrowLeft", alt), Key::Left);
        assert_eq!(key_code("KeyW"), KeyCode::Char('W'));
        assert_eq!(key_code("Digit3"), KeyCode::Char('3'));
        assert_eq!(key_code("F12"), KeyCode::Function(12));
        assert_eq!(key_code("ArrowUp"), KeyCode::Up);
        assert_eq!(key_code("Fn"), KeyCode::Other);
    }
    #[test]
    fn only_some_modifiers_leave_text() {
        let with = |control, alt, meta| Modifiers {
            control,
            alt,
            meta,
            shift: true,
        };
        for (modifiers, mac, other) in [
            (NONE, true, true),
            (with(false, true, false), true, false),
            (with(true, true, false), false, true),
            (with(true, false, false), false, false),
            (with(false, false, true), false, false),
        ] {
            assert_eq!(text("é", modifiers, true).is_some(), mac, "{modifiers:?}");
            assert_eq!(
                text("é", modifiers, false).is_some(),
                other,
                "{modifiers:?}"
            );
        }
        assert_eq!(text("Shift", NONE, false), None);
        assert_eq!(text("", NONE, false), None);
    }
    #[test]
    fn distances_and_sizes_are_logical() {
        assert_eq!(wheel_distance([1., -3.], 1, [9., 9.]), [40., -120.]);
        assert_eq!(wheel_distance([0., 1.], 2, [300., 200.]), [0., 200.]);
        assert_eq!(wheel_distance([2.5, 0.], 0, [9., 9.]), [2.5, 0.]);
        assert_eq!(picture_size([100.4, 0.2], 1.5, 8192), [151, 0]);
        assert_eq!(picture_size([1e6, -1.], 1., 8192), [8192, 0]);
    }
    #[test]
    fn positions_count_in_utf_16() {
        assert_eq!([0, 1, 3, 9].map(|at| byte_offset("a🙂b", at)), [0, 1, 5, 6]);
        assert_eq!(
            [0, 1, 5, 6].map(|at| utf16_offset("a🙂b", at)),
            [0, 1, 3, 4]
        );
    }
    #[test]
    fn an_edit_is_found_in_the_new_text() {
        // At the caret, also where the same letter follows.
        assert_eq!(replaced("aab", 1..1, "aaab"), (1..1, "a"));
        assert_eq!(replaced("one two", 4..7, "one 2"), (4..7, "2"));
        assert_eq!(replaced("abc", 1..2, "ac"), (1..2, ""));
        assert_eq!(replaced("", 0..0, "漢"), (0..0, "漢"));
        // Somewhere else, such as a corrected word.
        assert_eq!(replaced("teh cat", 7..7, "the cat"), (1..3, "he"));
        assert_eq!(replaced("aa", 0..0, "a"), (1..2, ""));
        assert_eq!(replaced("é", 2..2, "è"), (0..2, "è"));
    }
    #[test]
    fn a_browser_gets_the_premultiplied_pixels_back() {
        let mut all = Vec::new();
        for alpha in 0..=255u32 {
            all.extend((0..=alpha).map(|c| alpha << 24 | c << 16 | c << 8 | c));
        }
        let mut straight = Vec::new();
        write_straight(&all, &mut straight);
        for (pixel, straight) in all.iter().zip(straight) {
            let [c, _, _, alpha] = straight.to_le_bytes().map(u32::from);
            let again = (c * alpha + 127) / 255;
            assert_eq!([again, alpha], [pixel & 255, pixel >> 24]);
        }
    }
}
