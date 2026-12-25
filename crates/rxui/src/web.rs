//! Browser canvas host. [The web guide](https://github.com/hxyulin/rxui/blob/main/docs/web.md)
//! lists what it covers.
//!
//! On `wasm32` targets `WebCanvas` mounts one view on an existing `<canvas>` and
//! draws it with WebGPU, or WebGL2 with the `webgl` feature. It redraws on demand:
//! after input that changed something, a resize, an animation frame request or a view
//! wakeup. On other targets this module is empty, so `--all-features` builds are unaffected.
//!
//! ```ignore
//! use rxui::{prelude::*, web::WebCanvas};
//!
//! struct Hello;
//! impl View for Hello {
//!     fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
//!         label("Hello from a canvas")
//!     }
//! }
//!
//! fn main() {
//!     // The browser has no system fonts: register at least one.
//!     WebCanvas::new("app")
//!         .font(include_bytes!("font.otf").as_slice())
//!         .spawn(|cx| cx.new(|_| Hello));
//! }
//! ```
// The translation below has no browser dependency, so native test runs cover it.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

mod aria;
#[cfg(target_arch = "wasm32")]
mod field;
#[cfg(target_arch = "wasm32")]
mod host;
#[cfg(target_arch = "wasm32")]
mod mirror;
#[cfg(target_arch = "wasm32")]
mod services;
mod theme;
#[cfg(target_arch = "wasm32")]
pub(crate) use host::apple;
#[cfg(target_arch = "wasm32")]
pub use host::{WebApp, WebCanvas, WebError, log_panics};
#[cfg(target_arch = "wasm32")]
pub(crate) use services::Services;

use crate::{
    CommandId, CommandStatus, Cursor, InputResult, KeyEvent, KeyboardKey, Modifiers, PhysicalKey,
    PointerButton, Runtime, TextInputEvent, TextMeasure, TextMovement, Ui, UiError, WheelSource,
};
use std::time::Duration;

/// Logical pixels scrolled by one `DOM_DELTA_LINE` step, as the native host uses.
const LINE: f32 = 40.;

/// Drawing buffer size in device pixels for a CSS size, clamped to the device's
/// texture limit. A side is zero when the box rounds to no pixels.
fn buffer_size(css: [f32; 2], scale: f32, limit: u32) -> [u32; 2] {
    css.map(|side| ((side * scale).round().max(0.) as u32).min(limit))
}

/// The earlier of the runtime wakeup and the caret toggle, in frame-clock
/// milliseconds. The host passes no caret deadline while nothing is drawn.
fn next_wake(runtime: Option<f64>, caret: Option<f64>) -> Option<f64> {
    runtime.into_iter().chain(caret).reduce(f64::min)
}

/// When to try for a new graphics device after a loss.
#[derive(Default)]
struct Recovery {
    wait: Duration,
    reported: bool,
}
impl Recovery {
    const FIRST: Duration = Duration::from_millis(500);
    const LAST: Duration = Duration::from_secs(30);
    /// How long a device must have drawn before its loss counts as a new problem. The first
    /// frame alone proves little, because drawing it may be what loses the device.
    const STABLE: Duration = Duration::from_secs(5);

    /// The wait before the next attempt: none at first, then twice as long each time. `drew`
    /// is how long the last device has been drawing, if it did.
    fn next(&mut self, drew: Option<Duration>) -> Duration {
        if drew.is_some_and(|drew| drew >= Self::STABLE) {
            *self = Self::default();
        }
        let wait = self.wait;
        self.wait = (wait * 2).clamp(Self::FIRST, Self::LAST);
        wait
    }
    /// Whether to tell the developer. True once until a device is stable.
    fn report(&mut self) -> bool {
        !std::mem::replace(&mut self.reported, true)
    }
}

/// Whether routing a DOM event needs prepared geometry. Focus changes and
/// pointer cancellation hit nothing, so they also reach a collapsed canvas.
fn needs_geometry(event: &str) -> bool {
    !matches!(event, "focus" | "blur" | "pointercancel")
}

/// Whether a key event belongs to an input method composition. Safari reports
/// the key that ends a composition with `isComposing` false and key code 229.
fn composing(is_composing: bool, key_code: u32) -> bool {
    is_composing || key_code == 229
}

/// `KeyboardEvent.key` to a logical key.
fn logical_key(key: &str) -> KeyboardKey {
    use KeyboardKey as K;
    match key {
        "Escape" => K::Escape,
        "Enter" => K::Enter,
        " " => K::Space,
        "Tab" => K::Tab,
        "ArrowLeft" => K::ArrowLeft,
        "ArrowRight" => K::ArrowRight,
        "ArrowUp" => K::ArrowUp,
        "ArrowDown" => K::ArrowDown,
        "Home" => K::Home,
        "End" => K::End,
        "PageUp" => K::PageUp,
        "PageDown" => K::PageDown,
        "Backspace" => K::Backspace,
        "Delete" => K::Delete,
        "Shift" => K::Shift,
        "Control" => K::Control,
        "Alt" => K::Alt,
        "AltGraph" => K::AltGraph,
        "Fn" => K::Fn,
        "FnLock" => K::FnLock,
        // Browsers report the Command and Windows keys as "Meta".
        "Meta" | "OS" => K::Super,
        "Hyper" => K::Hyper,
        "Symbol" => K::Symbol,
        "SymbolLock" => K::SymbolLock,
        "CapsLock" => K::CapsLock,
        "NumLock" => K::NumLock,
        "ScrollLock" => K::ScrollLock,
        "Insert" => K::Insert,
        "Pause" => K::Pause,
        "PrintScreen" => K::PrintScreen,
        "ContextMenu" => K::ContextMenu,
        _ => {
            if let Some(number) = function_number(key) {
                K::Function(number)
            } else if key.chars().count() == 1 || !key.is_ascii() {
                // Named keys are ASCII identifiers; anything else is produced text.
                K::Character(key.to_owned())
            } else {
                K::Other(key.to_owned())
            }
        }
    }
}

/// `KeyboardEvent.code` to a layout-independent position.
fn physical_key(code: &str) -> PhysicalKey {
    use PhysicalKey as P;
    const LETTERS: [PhysicalKey; 26] = [
        P::KeyA,
        P::KeyB,
        P::KeyC,
        P::KeyD,
        P::KeyE,
        P::KeyF,
        P::KeyG,
        P::KeyH,
        P::KeyI,
        P::KeyJ,
        P::KeyK,
        P::KeyL,
        P::KeyM,
        P::KeyN,
        P::KeyO,
        P::KeyP,
        P::KeyQ,
        P::KeyR,
        P::KeyS,
        P::KeyT,
        P::KeyU,
        P::KeyV,
        P::KeyW,
        P::KeyX,
        P::KeyY,
        P::KeyZ,
    ];
    const DIGITS: [PhysicalKey; 10] = [
        P::Digit0,
        P::Digit1,
        P::Digit2,
        P::Digit3,
        P::Digit4,
        P::Digit5,
        P::Digit6,
        P::Digit7,
        P::Digit8,
        P::Digit9,
    ];
    let indexed = |prefix: &str, base: u8, keys: &[PhysicalKey]| {
        let [byte] = code.strip_prefix(prefix)?.as_bytes() else {
            return None;
        };
        keys.get(usize::from(byte.checked_sub(base)?)).cloned()
    };
    if let Some(key) = indexed("Key", b'A', &LETTERS).or_else(|| indexed("Digit", b'0', &DIGITS)) {
        return key;
    }
    match code {
        "ShiftLeft" => P::ShiftLeft,
        "ShiftRight" => P::ShiftRight,
        "ControlLeft" => P::ControlLeft,
        "ControlRight" => P::ControlRight,
        "AltLeft" => P::AltLeft,
        "AltRight" => P::AltRight,
        "MetaLeft" | "OSLeft" => P::SuperLeft,
        "MetaRight" | "OSRight" => P::SuperRight,
        "Escape" => P::Escape,
        "Tab" => P::Tab,
        "Enter" => P::Enter,
        "Space" => P::Space,
        "Backspace" => P::Backspace,
        "Delete" => P::Delete,
        "Insert" => P::Insert,
        "Home" => P::Home,
        "End" => P::End,
        "PageUp" => P::PageUp,
        "PageDown" => P::PageDown,
        "ArrowLeft" => P::ArrowLeft,
        "ArrowRight" => P::ArrowRight,
        "ArrowUp" => P::ArrowUp,
        "ArrowDown" => P::ArrowDown,
        "Backquote" => P::Backquote,
        "Minus" => P::Minus,
        "Equal" => P::Equal,
        "BracketLeft" => P::BracketLeft,
        "BracketRight" => P::BracketRight,
        "Backslash" => P::Backslash,
        "Semicolon" => P::Semicolon,
        "Quote" => P::Quote,
        "Comma" => P::Comma,
        "Period" => P::Period,
        "Slash" => P::Slash,
        "CapsLock" => P::CapsLock,
        "NumLock" => P::NumLock,
        "ScrollLock" => P::ScrollLock,
        "" | "Unidentified" => P::Unidentified,
        _ => function_number(code).map_or_else(|| P::Code(code.to_owned()), P::Function),
    }
}

/// `F1` to `F35`.
fn function_number(name: &str) -> Option<u8> {
    let digits = name.strip_prefix('F')?;
    if digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|n| (1..=35).contains(n))
}

/// `MouseEvent.button` to a button RXUI routes. The browser navigates its history
/// with buttons 3 and 4, so views do not see them.
fn pointer_button(button: i16) -> Option<PointerButton> {
    match button {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Middle),
        2 => Some(PointerButton::Secondary),
        _ => None,
    }
}

/// A `WheelEvent` delta in logical pixels. `page` is the canvas size, the length of
/// one `DOM_DELTA_PAGE` step. Positive values scroll toward the end on both sides.
fn wheel_delta(delta: [f64; 2], mode: u32, page: [f32; 2]) -> ([f32; 2], WheelSource) {
    let [x, y] = delta.map(|v| v as f32);
    match mode {
        1 => ([x * LINE, y * LINE], WheelSource::Lines),
        2 => ([x * page[0], y * page[1]], WheelSource::Lines),
        _ => ([x, y], WheelSource::Precise),
    }
}

/// The relative zoom of a wheel event with Ctrl, which is how browsers report a trackpad
/// pinch. Their delta is -100 times the logarithm of the zoom. The limit keeps a step of a
/// real mouse wheel, often 100 or more, to a useful zoom.
fn pinch_delta(delta: f32) -> f32 {
    (-delta.clamp(-25., 25.) / 100.).exp_m1()
}

/// CSS `cursor` keyword for a portable cursor.
fn css_cursor(cursor: Cursor) -> &'static str {
    use Cursor as C;
    match cursor {
        C::Default => "default",
        C::Pointer => "pointer",
        C::Text => "text",
        C::Grab => "grab",
        C::Grabbing => "grabbing",
        C::ResizeHorizontal | C::ResizeColumn => "col-resize",
        C::ResizeVertical | C::ResizeRow => "row-resize",
        C::Crosshair => "crosshair",
        C::NotAllowed => "not-allowed",
        C::ResizeNorthSouth => "ns-resize",
        C::ResizeEastWest => "ew-resize",
        C::ResizeNorthEastSouthWest => "nesw-resize",
        C::ResizeNorthWestSouthEast => "nwse-resize",
        C::Move => "move",
        C::Wait => "wait",
        C::Progress => "progress",
        C::Help => "help",
        C::ZoomIn => "zoom-in",
        C::ZoomOut => "zoom-out",
        C::ContextMenu => "context-menu",
        C::Copy => "copy",
        C::Alias => "alias",
        C::NoDrop => "no-drop",
        C::VerticalText => "vertical-text",
        C::Cell => "cell",
        C::Hidden => "none",
    }
}

/// The standard editing command of a key press. Copy, cut and paste are not here: the
/// browser turns their shortcuts into events of their own. Close and quit belong to it.
fn standard_shortcut(event: &KeyEvent, mac: bool) -> Option<CommandId> {
    use crate::standard_commands::{Redo, SelectAll, Undo};
    let KeyboardKey::Character(key) = &event.key else {
        return None;
    };
    let primary = Modifiers {
        meta: mac,
        control: !mac,
        ..Modifiers::default()
    };
    let shifted = Modifiers {
        shift: true,
        ..primary
    };
    let plain = event.modifiers == primary;
    match key.to_ascii_lowercase().as_str() {
        "z" if event.modifiers == shifted => Some(CommandId::of::<Redo>()),
        "z" if plain => Some(CommandId::of::<Undo>()),
        "y" if plain && !mac => Some(CommandId::of::<Redo>()),
        "a" if plain => Some(CommandId::of::<SelectAll>()),
        _ => None,
    }
}

/// Routes a key press or release to the view, then does what the key does to the focused text
/// or control. `default_prevented` tells the host to keep the key from the browser: the view
/// asked for that, or the key did something here. A listener that only ran is no reason, or
/// one that watches keys would stop copy, paste and dead keys. The flag beside it asks for a
/// visible caret.
fn route_key(
    ui: &mut Ui,
    runtime: &mut Runtime,
    measure: &mut impl TextMeasure,
    key: &KeyEvent,
    mac: bool,
) -> Result<(InputResult, bool), UiError> {
    let mut result = ui.key(runtime, key.clone())?;
    if !key.pressed || result.default_prevented {
        return Ok((result, false));
    }
    let mut caret = false;
    let used = if key.key == KeyboardKey::Tab {
        // A held Tab moves once, but its repeats must not move the page's focus either.
        // Past the last control nothing has the focus, and the browser goes on in the page.
        result.changed |= !key.repeat && ui.focus_next_or_leave(key.modifiers.shift);
        ui.focused_element().is_some()
    } else if let Some(id) = standard_shortcut(key, mac) {
        let unhandled = ui.dispatch_command_id(runtime, id)? == CommandStatus::Unhandled;
        if unhandled
            && ui.native_command_info(id).is_some_and(|i| i.enabled)
            && let Some(edit) = command_edit(id, None)
        {
            ui.native_text_input(runtime, edit, measure)?;
            caret = true;
        }
        let selects = id == CommandId::of::<crate::standard_commands::SelectAll>();
        !unhandled || ui.accepts_text_input() || selects && ui.has_text_focus()
    } else if ui.has_text_focus() {
        match text_edit(key, mac) {
            Some(edit) => {
                caret = true;
                edit_text(ui, runtime, measure, edit)?
            }
            None => false,
        }
    } else if ui.focused_text_client().is_some() {
        match text_edit(key, mac) {
            Some(edit @ TextInputEvent::Insert(_)) => {
                ui.text_input(runtime, edit, measure)?;
                true
            }
            // Nothing changes without a composition, and then the page may want the key.
            Some(edit @ TextInputEvent::CancelComposition) => {
                ui.text_input(runtime, edit, measure)?
            }
            _ => false,
        }
    } else if matches!(key.key, KeyboardKey::Enter | KeyboardKey::Space)
        && ui.can_activate_focused()
    {
        // A held key activates once, but its repeats must not scroll the page.
        if !key.repeat {
            ui.activate_focused(runtime)?;
        }
        true
    } else {
        false
    };
    result.changed |= used;
    result.default_prevented |= used;
    Ok((result, caret))
}

/// Applies the edit of a key press to the focused text. Returns whether the text has a use for
/// the key; the browser gets the others, such as Space in read-only text, which scrolls.
fn edit_text(
    ui: &mut Ui,
    runtime: &mut Runtime,
    measure: &mut impl TextMeasure,
    edit: TextInputEvent,
) -> Result<bool, UiError> {
    let id = ui.focused_element();
    let before = id.and_then(|id| ui.text_input_info(id));
    let editable = ui.accepts_text_input();
    let kind = edit.clone();
    let done = ui.text_input(runtime, edit, measure)?;
    Ok(match kind {
        TextInputEvent::CancelComposition => before.is_some_and(|b| b.preedit_range.is_some()),
        _ if editable => true,
        TextInputEvent::Move { extend, .. } => {
            // A selectable label has no caret, so only a change of its selection shows. An
            // input shows its caret after each edit.
            let caret = id.and_then(|id| ui.text_input_info(id));
            extend
                || before.is_some_and(|b| !b.selection.is_collapsed())
                || caret.is_some_and(|i| i.caret_visible)
        }
        // Read-only inputs still submit with Enter.
        _ => done,
    })
}

/// The edit that a standard command makes to the focused text. Copy and Cut need the
/// clipboard first. `pasted` is its text for Paste; without any, such as for an image, there
/// is nothing to paste and the selection stays.
fn command_edit(id: CommandId, pasted: Option<String>) -> Option<TextInputEvent> {
    use crate::standard_commands::{Paste, Redo, SelectAll, Undo};
    if id == CommandId::of::<Paste>() {
        pasted.filter(|t| !t.is_empty()).map(TextInputEvent::Paste)
    } else if id == CommandId::of::<Undo>() {
        Some(TextInputEvent::Undo)
    } else if id == CommandId::of::<Redo>() {
        Some(TextInputEvent::Redo)
    } else if id == CommandId::of::<SelectAll>() {
        Some(TextInputEvent::SelectAll)
    } else {
        None
    }
}

/// The edit that a cancelable `beforeinput` event asks for. Physical keyboards reach
/// [`text_edit`] first; this serves software keyboards and the system's own editing keys.
fn input_edit(kind: &str, data: Option<String>) -> Option<TextInputEvent> {
    use TextInputEvent as E;
    Some(match kind {
        "insertText" => E::Insert(data.filter(|text| !text.is_empty())?),
        "insertLineBreak" | "insertParagraph" => E::Enter {
            modifiers: Modifiers::default(),
            repeat: false,
        },
        "deleteContentBackward" => E::Backspace,
        "deleteContentForward" => E::Delete,
        "deleteWordBackward" => E::BackspaceWord,
        "deleteWordForward" => E::DeleteWord,
        "deleteSoftLineBackward" | "deleteHardLineBackward" => E::BackspaceToStart,
        "deleteSoftLineForward" | "deleteHardLineForward" => E::DeleteToEnd,
        "historyUndo" => E::Undo,
        "historyRedo" => E::Redo,
        _ => return None,
    })
}

/// Byte offset of a position in UTF-16 units, which is how the DOM counts.
fn byte_offset(text: &str, utf16: u32) -> usize {
    let mut units = 0;
    text.char_indices()
        .find(|(_, c)| {
            let here = units;
            units += c.len_utf16();
            here >= utf16 as usize
        })
        .map_or(text.len(), |(at, _)| at)
}

/// Text a key press inserts, when no command modifier is held. `mac` selects
/// Apple's modifier conventions, which the browser reports at run time.
fn inserted_text(event: &KeyEvent, mac: bool) -> Option<String> {
    let modifiers = event.modifiers;
    // Control+Alt is AltGr. Option alone types characters on a Mac; Alt alone
    // elsewhere reaches menus and accelerators.
    let command = modifiers.meta
        || (modifiers.control && !modifiers.alt)
        || (!mac && modifiers.alt && !modifiers.control);
    if command {
        return None;
    }
    match &event.key {
        KeyboardKey::Space => Some(" ".to_owned()),
        KeyboardKey::Character(text) if text.chars().any(|c| !c.is_control()) => Some(text.clone()),
        _ => None,
    }
}

/// The edit a key press performs in a focused text input, mirroring the native host.
fn text_edit(event: &KeyEvent, mac: bool) -> Option<TextInputEvent> {
    let modifiers = event.modifiers;
    let primary = if mac {
        modifiers.meta
    } else {
        modifiers.control && !modifiers.alt
    };
    let word = if mac {
        modifiers.alt
    } else {
        modifiers.control
    };
    let extend = modifiers.shift;
    let movement = |movement| Some(TextInputEvent::Move { movement, extend });
    let delete = |backward: bool| {
        Some(match (mac && primary, word, backward) {
            (true, _, true) => TextInputEvent::BackspaceToStart,
            (true, _, false) => TextInputEvent::DeleteToEnd,
            (false, true, true) => TextInputEvent::BackspaceWord,
            (false, true, false) => TextInputEvent::DeleteWord,
            (false, false, true) => TextInputEvent::Backspace,
            (false, false, false) => TextInputEvent::Delete,
        })
    };
    match &event.key {
        // Back, forward and the home page of browsers outside Apple systems.
        KeyboardKey::ArrowLeft | KeyboardKey::ArrowRight | KeyboardKey::Home
            if !mac && modifiers.alt && !modifiers.control =>
        {
            None
        }
        KeyboardKey::ArrowLeft | KeyboardKey::ArrowRight => {
            let right = event.key == KeyboardKey::ArrowRight;
            movement(match (mac && primary, word, right) {
                (true, _, true) => TextMovement::LineEnd,
                (true, _, false) => TextMovement::LineStart,
                (false, true, true) => TextMovement::WordRight,
                (false, true, false) => TextMovement::WordLeft,
                (false, false, true) => TextMovement::Right,
                (false, false, false) => TextMovement::Left,
            })
        }
        KeyboardKey::ArrowUp if mac && primary => movement(TextMovement::Start),
        KeyboardKey::ArrowDown if mac && primary => movement(TextMovement::End),
        KeyboardKey::ArrowUp => movement(TextMovement::Up),
        KeyboardKey::ArrowDown => movement(TextMovement::Down),
        KeyboardKey::PageUp => movement(TextMovement::PageUp),
        KeyboardKey::PageDown => movement(TextMovement::PageDown),
        KeyboardKey::Home if mac || primary => movement(TextMovement::Start),
        KeyboardKey::Home => movement(TextMovement::LineStart),
        KeyboardKey::End if mac || primary => movement(TextMovement::End),
        KeyboardKey::End => movement(TextMovement::LineEnd),
        KeyboardKey::Backspace => delete(true),
        KeyboardKey::Delete => delete(false),
        KeyboardKey::Escape => Some(TextInputEvent::CancelComposition),
        KeyboardKey::Enter => Some(TextInputEvent::Enter {
            modifiers,
            repeat: event.repeat,
        }),
        _ => inserted_text(event, mac).map(TextInputEvent::Insert),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FixedMeasure, PointerEvent, prelude::*};

    fn press(key: &str, modifiers: Modifiers) -> KeyEvent {
        KeyEvent {
            key: logical_key(key),
            physical_key: PhysicalKey::Unidentified,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn a_box_that_rounds_to_no_pixels_has_an_empty_buffer() {
        assert_eq!(buffer_size([300., 150.], 2., 8192), [600, 300]);
        assert_eq!(buffer_size([0., 150.], 2., 8192), [0, 300]);
        // Nonzero CSS sizes still suspend drawing.
        assert_eq!(buffer_size([0.4, 150.], 1., 8192), [0, 150]);
        assert_eq!(buffer_size([300., 0.2], 2., 8192), [600, 0]);
        assert_eq!(buffer_size([-1., f32::NAN], 1., 8192), [0, 0]);
        assert_eq!(buffer_size([5000., 10.], 2., 8192), [8192, 20]);
    }

    #[test]
    fn a_suspended_caret_adds_no_wakeup() {
        // The host passes `None` for the caret while the buffer is empty, so an
        // expired blink deadline cannot rearm the timer.
        assert_eq!(next_wake(None, None), None);
        assert_eq!(next_wake(Some(900.), None), Some(900.));
        assert_eq!(next_wake(None, Some(500.)), Some(500.));
        assert_eq!(next_wake(Some(900.), Some(500.)), Some(500.));
        assert_eq!(next_wake(Some(100.), Some(500.)), Some(100.));
    }

    #[test]
    fn devices_that_keep_failing_are_replaced_ever_more_slowly() {
        let ms = Duration::from_millis;
        let mut recovery = Recovery::default();
        assert_eq!(recovery.next(Some(Duration::from_secs(60))), ms(0));
        assert!(recovery.report());
        // No frame, or a loss right after the first ones.
        assert_eq!(recovery.next(None), ms(500));
        assert_eq!(recovery.next(Some(ms(16))), ms(1000));
        assert!(!recovery.report());
        for _ in 0..10 {
            recovery.next(None);
        }
        assert_eq!(recovery.next(None), Recovery::LAST);
        assert_eq!(recovery.next(Some(Recovery::STABLE)), ms(0));
        assert!(recovery.report());
    }

    #[test]
    fn blur_and_cancel_do_not_wait_for_geometry() {
        for event in ["focus", "blur", "pointercancel"] {
            assert!(!needs_geometry(event), "{event}");
        }
        for event in [
            "pointermove",
            "pointerdown",
            "pointerup",
            "pointerleave",
            "wheel",
            "keydown",
            "keyup",
        ] {
            assert!(needs_geometry(event), "{event}");
        }
    }

    #[test]
    fn editing_shortcuts_follow_the_platform() {
        use crate::standard_commands::{Redo, SelectAll, Undo};
        let command = Modifiers {
            meta: true,
            ..Modifiers::default()
        };
        let control = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let shift = |modifiers| Modifiers {
            shift: true,
            ..modifiers
        };
        let find = |key, modifiers, mac| standard_shortcut(&press(key, modifiers), mac);
        for (primary, other, mac) in [(command, control, true), (control, command, false)] {
            assert_eq!(find("z", primary, mac), Some(CommandId::of::<Undo>()));
            assert_eq!(
                find("Z", shift(primary), mac),
                Some(CommandId::of::<Redo>())
            );
            assert_eq!(find("a", primary, mac), Some(CommandId::of::<SelectAll>()));
            assert_eq!(find("y", primary, mac).is_some(), !mac);
            for key in ["z", "a", "y"] {
                assert_eq!(find(key, other, mac), None);
                assert_eq!(find(key, Modifiers::default(), mac), None);
            }
            // The browser sends events for these, or closes the page.
            for key in ["c", "x", "v", "w", "q"] {
                assert_eq!(find(key, primary, mac), None);
            }
        }
    }

    /// A text input that holds "hello", inside a view that watches every key.
    struct Watched {
        value: String,
        seen: usize,
        prevent: bool,
    }
    impl View for Watched {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .on_key_down(cx.listener(|this, key: &KeyInput, _| {
                    this.seen += 1;
                    if this.prevent {
                        key.prevent_default();
                    }
                }))
                .child(text_input(self.value.clone()).key("name").on_change(
                    cx.listener(|this, edit: &TextChangeEvent, _| this.value = edit.value.clone()),
                ))
        }
    }
    struct Page {
        runtime: Runtime,
        ui: Ui,
        root: Entity<Watched>,
    }
    impl Page {
        /// Focuses the input.
        fn new(prevent: bool) -> Self {
            let mut runtime = Runtime::new();
            let root = runtime.update(|cx| {
                cx.new(|_| Watched {
                    value: "hello".into(),
                    seen: 0,
                    prevent,
                })
            });
            let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
            ui.prepare(&mut runtime, [200., 100.], &mut FixedMeasure)
                .unwrap();
            ui.focus_next(false);
            assert!(ui.has_text_focus());
            Self { runtime, ui, root }
        }
        fn press(&mut self, key: &str, modifiers: Modifiers) -> InputResult {
            let key = press(key, modifiers);
            self.ui
                .prepare(&mut self.runtime, [200., 100.], &mut FixedMeasure)
                .unwrap();
            route_key(
                &mut self.ui,
                &mut self.runtime,
                &mut FixedMeasure,
                &key,
                true,
            )
            .unwrap()
            .0
        }
        fn value(&mut self) -> String {
            self.runtime.update(|cx| self.root.read(cx).value.clone())
        }
    }

    #[test]
    fn a_listener_that_watches_keys_leaves_the_browser_its_defaults() {
        let command = Modifiers {
            meta: true,
            ..Modifiers::default()
        };
        let mut page = Page::new(false);
        for (key, modifiers) in [
            ("c", command),
            ("x", command),
            ("v", command),
            ("Dead", Modifiers::default()),
            ("Meta", command),
            ("F5", Modifiers::default()),
        ] {
            let result = page.press(key, modifiers);
            assert!(result.changed && !result.default_prevented, "{key}");
        }
        assert_eq!(page.value(), "hello");
        // What the key did here must not happen again in the page.
        for (key, modifiers) in [("a", command), ("ArrowLeft", Modifiers::default())] {
            assert!(page.press(key, modifiers).default_prevented, "{key}");
        }
        assert!(page.press("!", Modifiers::default()).default_prevented);
        assert_eq!(page.value().len(), 6);

        let mut page = Page::new(true);
        assert!(page.press("v", command).default_prevented);
        assert!(page.press("!", Modifiers::default()).default_prevented);
        assert_eq!(page.value(), "hello");
    }

    /// Text that cannot change, or buttons, for keys that the page may want.
    struct Controls {
        label: bool,
        buttons: usize,
        clicks: usize,
    }
    impl View for Controls {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .children(self.label.then(|| label("read only").selectable(true)))
                .children((0..self.buttons).map(|index| {
                    button("Add")
                        .key(index)
                        .on_click(cx.listener(|this, _, _| this.clicks += 1))
                }))
        }
    }
    /// Presses keys, as on Windows and Linux, while the first control has the focus, if any.
    struct Keys {
        runtime: Runtime,
        ui: Ui,
        root: Entity<Controls>,
    }
    impl Keys {
        fn new(label: bool, buttons: usize) -> Self {
            let mut runtime = Runtime::new();
            let root = runtime.update(|cx| {
                cx.new(|_| Controls {
                    label,
                    buttons,
                    clicks: 0,
                })
            });
            let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
            ui.prepare(&mut runtime, [200., 100.], &mut FixedMeasure)
                .unwrap();
            if label {
                // Tab skips labels. A click puts the caret at the start.
                for event in [
                    PointerEvent::Pressed([0., 5.]),
                    PointerEvent::Released([0., 5.]),
                ] {
                    ui.pointer(&mut runtime, event).unwrap();
                }
            } else {
                ui.focus_next(false);
            }
            Self { runtime, ui, root }
        }
        /// Whether the view keeps the key from the browser.
        fn keeps(&mut self, key: &str, modifiers: Modifiers, repeat: bool) -> bool {
            let key = KeyEvent {
                repeat,
                ..press(key, modifiers)
            };
            let (ui, runtime) = (&mut self.ui, &mut self.runtime);
            ui.prepare(runtime, [200., 100.], &mut FixedMeasure)
                .unwrap();
            let (result, _) = route_key(ui, runtime, &mut FixedMeasure, &key, false).unwrap();
            result.default_prevented
        }
        fn clicks(&mut self) -> usize {
            self.runtime.update(|cx| self.root.read(cx).clicks)
        }
    }

    #[test]
    fn repeats_of_a_used_key_stay_in_the_view() {
        let none = Modifiers::default();
        let mut keys = Keys::new(false, 2);
        let first = keys.ui.focused_element();
        assert!(keys.keeps("Tab", none, false));
        let second = keys.ui.focused_element();
        assert!(second.is_some() && second != first);
        assert!(keys.keeps("Tab", none, true));
        assert_eq!(keys.ui.focused_element(), second);
        for (index, key) in [" ", "Enter"].into_iter().enumerate() {
            assert!(keys.keeps(key, none, false));
            assert!(keys.keeps(key, none, true));
            assert_eq!(keys.clicks(), index + 1);
        }
    }

    #[test]
    fn tab_leaves_the_view_at_both_ends() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        for (buttons, modifiers) in [
            (1, Modifiers::default()),
            (3, shift),
            (3, Modifiers::default()),
        ] {
            let mut keys = Keys::new(false, buttons);
            let first = keys.ui.focused_element();
            keys.ui.focus_from_page(modifiers.shift);
            let start = keys.ui.focused_element();
            assert_eq!(start == first, buttons == 1 || !modifiers.shift);
            for _ in 1..buttons {
                assert!(keys.keeps("Tab", modifiers, false));
            }
            assert!(keys.ui.focused_element().is_some());
            // The repeats of the Tab that reached the last control stay.
            assert!(keys.keeps("Tab", modifiers, true));
            assert!(!keys.keeps("Tab", modifiers, false));
            assert_eq!(keys.ui.focused_element(), None);
            assert!(!keys.keeps("Tab", modifiers, true));
            // Without a page element to go to, the browser may leave the focus here.
            assert!(keys.keeps("Tab", modifiers, false));
            assert_eq!(keys.ui.focused_element(), start);
        }
        let mut none = Keys::new(false, 0);
        for repeat in [false, true] {
            assert!(!none.keeps("Tab", Modifiers::default(), repeat));
        }
        // Nothing to activate, so Space can scroll the page.
        assert!(!none.keeps(" ", Modifiers::default(), false));
        assert!(!none.keeps(" ", Modifiers::default(), true));
    }

    #[test]
    fn read_only_text_keeps_only_the_keys_that_select() {
        let none = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..none
        };
        let control = Modifiers {
            control: true,
            ..none
        };
        let mut keys = Keys::new(true, 0);
        assert!(keys.ui.has_text_focus() && !keys.ui.accepts_text_input());
        for key in [
            " ",
            "x",
            "Enter",
            "Escape",
            "Backspace",
            "Delete",
            "PageDown",
            "ArrowDown",
            "ArrowLeft",
        ] {
            assert!(!keys.keeps(key, none, false), "{key}");
        }
        assert!(!keys.keeps("z", control, false));
        assert!(keys.keeps("ArrowRight", shift, false));
        // This collapses the selection. The next press finds none.
        assert!(keys.keeps("ArrowRight", none, false));
        assert!(!keys.keeps("ArrowRight", none, false));
        assert!(keys.keeps("a", control, false));
    }

    #[test]
    fn escape_is_used_only_to_cancel_a_composition() {
        let mut page = Page::new(false);
        let escape = |page: &mut Page| page.press("Escape", Modifiers::default());
        assert!(!escape(&mut page).default_prevented);
        let preedit = TextInputEvent::Preedit {
            text: "か".into(),
            cursor: None,
        };
        page.ui
            .text_input(&mut page.runtime, preedit, &mut FixedMeasure)
            .unwrap();
        assert!(escape(&mut page).default_prevented);
        assert!(!escape(&mut page).default_prevented);
    }

    #[test]
    fn a_paste_without_text_edits_nothing() {
        use crate::standard_commands::{Paste, Undo};
        let paste = CommandId::of::<Paste>();
        assert_eq!(command_edit(paste, None), None);
        assert_eq!(command_edit(paste, Some(String::new())), None);
        assert_eq!(
            command_edit(paste, Some("x".into())),
            Some(TextInputEvent::Paste("x".into()))
        );
        assert_eq!(
            command_edit(CommandId::of::<Undo>(), None),
            Some(TextInputEvent::Undo)
        );
    }

    #[test]
    fn dom_offsets_become_byte_offsets() {
        let text = "aか😀b";
        for (utf16, bytes) in [(0, 0), (1, 1), (2, 4), (4, 8), (5, 9), (9, 9)] {
            assert_eq!(byte_offset(text, utf16), bytes, "{utf16}");
        }
        // Inside a surrogate pair, the next boundary.
        assert_eq!(byte_offset(text, 3), 8);
        assert_eq!(byte_offset("", 1), 0);
    }

    #[test]
    fn software_keyboards_edit_through_beforeinput() {
        use TextInputEvent as E;
        let edit = |kind| input_edit(kind, None);
        assert_eq!(
            input_edit("insertText", Some("hi".into())),
            Some(E::Insert("hi".into()))
        );
        assert_eq!(edit("insertText"), None);
        assert_eq!(edit("deleteContentBackward"), Some(E::Backspace));
        assert_eq!(edit("deleteWordBackward"), Some(E::BackspaceWord));
        assert_eq!(edit("deleteHardLineForward"), Some(E::DeleteToEnd));
        assert!(matches!(
            edit("insertLineBreak"),
            Some(E::Enter { repeat: false, .. })
        ));
        // Composition and paste have events of their own.
        for kind in ["insertCompositionText", "insertFromPaste", "formatBold"] {
            assert_eq!(edit(kind), None, "{kind}");
        }
    }

    #[test]
    fn composition_keys_are_recognized() {
        assert!(composing(true, 13));
        assert!(composing(true, 229));
        // Safari ends a composition with `isComposing` already false.
        assert!(composing(false, 229));
        assert!(!composing(false, 13));
        assert!(!composing(false, 27));
    }

    #[test]
    fn named_keys_are_distinct_from_produced_text() {
        assert_eq!(logical_key("Enter"), KeyboardKey::Enter);
        assert_eq!(logical_key(" "), KeyboardKey::Space);
        assert_eq!(logical_key("Meta"), KeyboardKey::Super);
        assert_eq!(logical_key("F12"), KeyboardKey::Function(12));
        assert_eq!(logical_key("a"), KeyboardKey::Character("a".into()));
        assert_eq!(logical_key("F"), KeyboardKey::Character("F".into()));
        assert_eq!(logical_key("é"), KeyboardKey::Character("é".into()));
        assert_eq!(logical_key("한글"), KeyboardKey::Character("한글".into()));
        // Dead and unknown named keys never insert text.
        assert_eq!(logical_key("Dead"), KeyboardKey::Other("Dead".into()));
        assert_eq!(logical_key("F0"), KeyboardKey::Other("F0".into()));
        assert_eq!(logical_key("F36"), KeyboardKey::Other("F36".into()));
    }

    #[test]
    fn codes_map_to_positions() {
        assert_eq!(physical_key("KeyA"), PhysicalKey::KeyA);
        assert_eq!(physical_key("KeyZ"), PhysicalKey::KeyZ);
        assert_eq!(physical_key("Digit7"), PhysicalKey::Digit7);
        assert_eq!(physical_key("MetaLeft"), PhysicalKey::SuperLeft);
        assert_eq!(physical_key("F5"), PhysicalKey::Function(5));
        assert_eq!(physical_key(""), PhysicalKey::Unidentified);
        assert_eq!(physical_key("Numpad1"), PhysicalKey::Code("Numpad1".into()));
        // Not a letter position, despite the prefix.
        assert_eq!(physical_key("Keyé"), PhysicalKey::Code("Keyé".into()));
        assert_eq!(physical_key("Key["), PhysicalKey::Code("Key[".into()));
    }

    #[test]
    fn a_wheel_with_control_becomes_a_relative_zoom() {
        assert_eq!(pinch_delta(0.), 0.);
        // Opposite motions cancel out.
        let there_and_back = (1. + pinch_delta(-10.)) * (1. + pinch_delta(10.));
        assert!(pinch_delta(-10.) > 0.1 && (there_and_back - 1.).abs() < 1e-6);
        assert_eq!(pinch_delta(120.), pinch_delta(25.));
        assert!(pinch_delta(f32::MAX) > -1.);
    }

    #[test]
    fn wheel_modes_convert_to_logical_pixels() {
        let page = [800., 600.];
        assert_eq!(
            wheel_delta([3., -12.5], 0, page),
            ([3., -12.5], WheelSource::Precise)
        );
        assert_eq!(
            wheel_delta([0., 3.], 1, page),
            ([0., 120.], WheelSource::Lines)
        );
        assert_eq!(
            wheel_delta([0., -1.], 2, page),
            ([0., -600.], WheelSource::Lines)
        );
    }

    #[test]
    fn buttons_and_cursors() {
        assert_eq!(pointer_button(0), Some(PointerButton::Primary));
        assert_eq!(pointer_button(1), Some(PointerButton::Middle));
        assert_eq!(pointer_button(2), Some(PointerButton::Secondary));
        assert_eq!(pointer_button(3), None);
        assert_eq!(css_cursor(Cursor::ResizeColumn), "col-resize");
        assert_eq!(css_cursor(Cursor::Hidden), "none");
    }

    #[test]
    fn text_keys_follow_the_platform_convention() {
        let none = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..none
        };
        let control = Modifiers {
            control: true,
            ..none
        };
        let meta = Modifiers { meta: true, ..none };
        let alt = Modifiers { alt: true, ..none };
        assert_eq!(
            text_edit(&press("a", none), false),
            Some(TextInputEvent::Insert("a".into()))
        );
        assert_eq!(
            text_edit(&press(" ", none), false),
            Some(TextInputEvent::Insert(" ".into()))
        );
        assert_eq!(
            text_edit(&press("ArrowLeft", shift), false),
            Some(TextInputEvent::Move {
                movement: TextMovement::Left,
                extend: true
            })
        );
        // Control moves by word elsewhere; Option does on a Mac.
        assert_eq!(
            text_edit(&press("ArrowRight", control), false),
            Some(TextInputEvent::Move {
                movement: TextMovement::WordRight,
                extend: false
            })
        );
        assert_eq!(
            text_edit(&press("ArrowRight", alt), true),
            Some(TextInputEvent::Move {
                movement: TextMovement::WordRight,
                extend: false
            })
        );
        assert_eq!(
            text_edit(&press("Backspace", meta), true),
            Some(TextInputEvent::BackspaceToStart)
        );
        assert_eq!(
            text_edit(&press("Backspace", control), false),
            Some(TextInputEvent::BackspaceWord)
        );
        assert_eq!(
            text_edit(&press("Home", none), false),
            Some(TextInputEvent::Move {
                movement: TextMovement::LineStart,
                extend: false
            })
        );
        assert_eq!(
            text_edit(&press("Home", none), true),
            Some(TextInputEvent::Move {
                movement: TextMovement::Start,
                extend: false
            })
        );
        // Browser and application shortcuts insert nothing.
        assert_eq!(text_edit(&press("r", control), false), None);
        assert_eq!(text_edit(&press("r", meta), true), None);
        assert_eq!(text_edit(&press("f", alt), false), None);
        // Browser shortcuts, except on Apple systems.
        for key in ["ArrowLeft", "ArrowRight", "Home"] {
            assert_eq!(text_edit(&press(key, alt), false), None, "{key}");
            assert!(text_edit(&press(key, alt), true).is_some(), "{key}");
        }
        assert_eq!(
            text_edit(&press("ƒ", alt), true),
            Some(TextInputEvent::Insert("ƒ".into()))
        );
        assert_eq!(text_edit(&press("Dead", none), false), None);
        // AltGr reports Control+Alt and still produces text.
        let alt_graph = Modifiers {
            control: true,
            alt: true,
            ..none
        };
        assert_eq!(
            text_edit(&press("@", alt_graph), false),
            Some(TextInputEvent::Insert("@".into()))
        );
    }
}
