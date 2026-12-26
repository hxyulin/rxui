//! Key names and the keys that produce a text.
use super::protocol::Failure;
use crate::{Key, KeyCode, Modifiers};

/// A key to press, with the modifiers held.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Press {
    pub(super) key: Key,
    /// Its place on a US keyboard.
    pub(super) code: KeyCode,
    pub(super) text: Option<String>,
    pub(super) modifiers: Modifiers,
}
const NONE: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
    meta: false,
};
/// The modifier of the platform's standard shortcuts.
pub(super) const PRIMARY: Modifiers = Modifiers {
    meta: cfg!(target_os = "macos"),
    control: !cfg!(target_os = "macos"),
    ..NONE
};
const NAMED: [(&str, Key, KeyCode); 27] = [
    ("enter", Key::Enter, KeyCode::Enter),
    ("tab", Key::Tab, KeyCode::Tab),
    ("space", Key::Char(' '), KeyCode::Space),
    ("escape", Key::Escape, KeyCode::Escape),
    ("backspace", Key::Backspace, KeyCode::Other),
    ("delete", Key::Delete, KeyCode::Other),
    ("home", Key::Home, KeyCode::Other),
    ("end", Key::End, KeyCode::Other),
    ("pageup", Key::PageUp, KeyCode::Other),
    ("pagedown", Key::PageDown, KeyCode::Other),
    ("up", Key::Up, KeyCode::Up),
    ("down", Key::Down, KeyCode::Down),
    ("left", Key::Left, KeyCode::Left),
    ("right", Key::Right, KeyCode::Right),
    ("menu", Key::Menu, KeyCode::Other),
    ("f1", Key::F(1), KeyCode::Function(1)),
    ("f2", Key::F(2), KeyCode::Function(2)),
    ("f3", Key::F(3), KeyCode::Function(3)),
    ("f4", Key::F(4), KeyCode::Function(4)),
    ("f5", Key::F(5), KeyCode::Function(5)),
    ("f6", Key::F(6), KeyCode::Function(6)),
    ("f7", Key::F(7), KeyCode::Function(7)),
    ("f8", Key::F(8), KeyCode::Function(8)),
    ("f9", Key::F(9), KeyCode::Function(9)),
    ("f10", Key::F(10), KeyCode::Function(10)),
    ("f11", Key::F(11), KeyCode::Function(11)),
    ("f12", Key::F(12), KeyCode::Function(12)),
];

/// The key of a US keyboard that produces `c`, and whether Shift is held for it.
fn us_key(c: char) -> Option<(KeyCode, bool)> {
    const PLAIN: &str = "`1234567890-=[]\\;',./";
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    if c.is_ascii_alphabetic() {
        return Some((
            KeyCode::Char(c.to_ascii_uppercase()),
            c.is_ascii_uppercase(),
        ));
    }
    let code = |at: usize| match PLAIN.as_bytes()[at] {
        b'`' => KeyCode::Backquote,
        digit if digit.is_ascii_digit() => KeyCode::Char(char::from(digit)),
        _ => KeyCode::Other,
    };
    let plain = PLAIN.find(c).map(|at| (code(at), false));
    plain.or_else(|| SHIFTED.find(c).map(|at| (code(at), true)))
}
/// The key press that produces `c`.
pub(super) fn character(c: char) -> Press {
    let press = |key, code, text, modifiers| Press {
        key,
        code,
        text,
        modifiers,
    };
    let text = Some(c.to_string());
    match c {
        '\n' => return press(Key::Enter, KeyCode::Enter, None, NONE),
        '\t' => return press(Key::Tab, KeyCode::Tab, None, NONE),
        ' ' => return press(Key::Char(' '), KeyCode::Space, text, NONE),
        _ => {}
    }
    let (code, shift) = us_key(c).unwrap_or((KeyCode::Other, false));
    let mut lower = c.to_lowercase();
    let key = match (lower.next(), lower.next()) {
        (Some(c), None) => Key::Char(c),
        _ => Key::Other,
    };
    press(key, code, text, Modifiers { shift, ..NONE })
}
/// Reads keys such as `enter`, `cmd+shift+p` or the sequence `ctrl+k ctrl+s`.
pub(super) fn parse(keys: &str) -> Result<Vec<Press>, Failure> {
    let presses: Vec<_> = keys
        .split_whitespace()
        .map(chord)
        .collect::<Result<_, _>>()?;
    if presses.is_empty() {
        return Err(Failure::invalid("`keys` names no key"));
    }
    Ok(presses)
}
fn chord(text: &str) -> Result<Press, Failure> {
    let unknown = |name: &str| {
        let names: Vec<_> = NAMED.iter().map(|(name, ..)| *name).collect();
        Failure::invalid(format!(
            "`{name}` is not a key; use one character or one of {}, after modifiers from \
             ctrl, alt, shift, cmd and primary, such as primary+shift+p",
            names.join(", ")
        ))
    };
    // The last part is the key, which may be `+` itself.
    let (held, key) = match text.strip_suffix('+') {
        Some(held) => (held.strip_suffix('+').unwrap_or(held), "+"),
        None => text.rsplit_once('+').unwrap_or(("", text)),
    };
    let mut modifiers = NONE;
    for name in held.split('+').filter(|name| !name.is_empty()) {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => modifiers.control = true,
            "alt" | "option" => modifiers.alt = true,
            "shift" => modifiers.shift = true,
            "cmd" | "command" | "super" | "win" | "meta" => modifiers.meta = true,
            "primary" if PRIMARY.meta => modifiers.meta = true,
            "primary" => modifiers.control = true,
            _ => return Err(unknown(name)),
        }
    }
    let mut chars = key.chars();
    let mut press = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            let shifted = modifiers.shift && c.is_ascii_lowercase();
            character(if shifted { c.to_ascii_uppercase() } else { c })
        }
        _ => {
            let key = key.to_ascii_lowercase();
            let key = match key.as_str() {
                "esc" => "escape",
                "return" => "enter",
                other => other,
            };
            let found = NAMED.iter().find(|(name, ..)| *name == key);
            let (_, name, code) = found.ok_or_else(|| unknown(key))?;
            Press {
                key: *name,
                code: *code,
                text: (*name == Key::Char(' ')).then(|| " ".to_owned()),
                modifiers: NONE,
            }
        }
    };
    modifiers.shift |= press.modifiers.shift;
    press.modifiers = modifiers;
    if modifiers.control || modifiers.meta {
        press.text = None;
    }
    Ok(press)
}
