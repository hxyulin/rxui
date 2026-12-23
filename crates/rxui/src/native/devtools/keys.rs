//! Key names and the keys that produce a text.
use super::protocol::Failure;
use rxui_host::winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};

/// A key to press, with the modifiers held.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Press {
    pub(super) key: Key,
    pub(super) physical: PhysicalKey,
    pub(super) text: Option<String>,
    pub(super) modifiers: ModifiersState,
}
/// Modifiers with the keys that hold them.
pub(super) const MODIFIERS: [(ModifiersState, NamedKey, KeyCode); 4] = [
    (
        ModifiersState::CONTROL,
        NamedKey::Control,
        KeyCode::ControlLeft,
    ),
    (ModifiersState::ALT, NamedKey::Alt, KeyCode::AltLeft),
    (ModifiersState::SHIFT, NamedKey::Shift, KeyCode::ShiftLeft),
    (ModifiersState::SUPER, NamedKey::Super, KeyCode::SuperLeft),
];
/// The modifier of the platform's standard shortcuts.
pub(super) const PRIMARY: ModifiersState = if cfg!(target_os = "macos") {
    ModifiersState::SUPER
} else {
    ModifiersState::CONTROL
};

const NAMED: [(&str, NamedKey, KeyCode); 28] = [
    ("enter", NamedKey::Enter, KeyCode::Enter),
    ("tab", NamedKey::Tab, KeyCode::Tab),
    ("space", NamedKey::Space, KeyCode::Space),
    ("escape", NamedKey::Escape, KeyCode::Escape),
    ("backspace", NamedKey::Backspace, KeyCode::Backspace),
    ("delete", NamedKey::Delete, KeyCode::Delete),
    ("insert", NamedKey::Insert, KeyCode::Insert),
    ("home", NamedKey::Home, KeyCode::Home),
    ("end", NamedKey::End, KeyCode::End),
    ("pageup", NamedKey::PageUp, KeyCode::PageUp),
    ("pagedown", NamedKey::PageDown, KeyCode::PageDown),
    ("up", NamedKey::ArrowUp, KeyCode::ArrowUp),
    ("down", NamedKey::ArrowDown, KeyCode::ArrowDown),
    ("left", NamedKey::ArrowLeft, KeyCode::ArrowLeft),
    ("right", NamedKey::ArrowRight, KeyCode::ArrowRight),
    ("menu", NamedKey::ContextMenu, KeyCode::ContextMenu),
    ("f1", NamedKey::F1, KeyCode::F1),
    ("f2", NamedKey::F2, KeyCode::F2),
    ("f3", NamedKey::F3, KeyCode::F3),
    ("f4", NamedKey::F4, KeyCode::F4),
    ("f5", NamedKey::F5, KeyCode::F5),
    ("f6", NamedKey::F6, KeyCode::F6),
    ("f7", NamedKey::F7, KeyCode::F7),
    ("f8", NamedKey::F8, KeyCode::F8),
    ("f9", NamedKey::F9, KeyCode::F9),
    ("f10", NamedKey::F10, KeyCode::F10),
    ("f11", NamedKey::F11, KeyCode::F11),
    ("f12", NamedKey::F12, KeyCode::F12),
];

fn named(name: NamedKey, code: KeyCode, modifiers: ModifiersState) -> Press {
    let text = (name == NamedKey::Space).then(|| " ".to_owned());
    Press {
        key: Key::Named(name),
        physical: PhysicalKey::Code(code),
        text,
        modifiers,
    }
}
/// The key of a US keyboard that produces `c`, and whether Shift is held for it.
fn us_key(c: char) -> Option<(KeyCode, bool)> {
    use KeyCode::*;
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const PLAIN: &str = "`1234567890-=[]\\;',./";
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    const CODES: [KeyCode; 21] = [
        Backquote,
        Digit1,
        Digit2,
        Digit3,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        Digit0,
        Minus,
        Equal,
        BracketLeft,
        BracketRight,
        Backslash,
        Semicolon,
        Quote,
        Comma,
        Period,
        Slash,
    ];
    if c.is_ascii_alphabetic() {
        let letter = c.to_ascii_lowercase() as usize - 'a' as usize;
        return Some((LETTERS[letter], c.is_ascii_uppercase()));
    }
    if let Some(index) = PLAIN.find(c) {
        return Some((CODES[index], false));
    }
    SHIFTED.find(c).map(|index| (CODES[index], true))
}
/// The key press that produces `c`.
pub(super) fn character(c: char) -> Press {
    let none = ModifiersState::empty();
    match c {
        '\n' => return named(NamedKey::Enter, KeyCode::Enter, none),
        '\t' => return named(NamedKey::Tab, KeyCode::Tab, none),
        ' ' => return named(NamedKey::Space, KeyCode::Space, none),
        _ => {}
    }
    let (physical, shift) = match us_key(c) {
        Some((code, shift)) => (PhysicalKey::Code(code), shift),
        None => (
            PhysicalKey::Unidentified(rxui_host::winit::keyboard::NativeKeyCode::Unidentified),
            false,
        ),
    };
    Press {
        key: Key::Character(c.to_string().into()),
        physical,
        text: Some(c.to_string()),
        modifiers: if shift { ModifiersState::SHIFT } else { none },
    }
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
    let mut modifiers = ModifiersState::empty();
    for name in held.split('+').filter(|name| !name.is_empty()) {
        modifiers |= match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => ModifiersState::CONTROL,
            "alt" | "option" => ModifiersState::ALT,
            "shift" => ModifiersState::SHIFT,
            "cmd" | "command" | "super" | "win" | "meta" => ModifiersState::SUPER,
            "primary" => PRIMARY,
            _ => return Err(unknown(name)),
        };
    }
    let mut chars = key.chars();
    let mut press = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            let shifted = modifiers.shift_key() && c.is_ascii_lowercase();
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
            named(*name, *code, ModifiersState::empty())
        }
    };
    press.modifiers |= modifiers;
    if press
        .modifiers
        .intersects(ModifiersState::CONTROL | ModifiersState::SUPER)
    {
        press.text = None;
    }
    Ok(press)
}
