//! Keys and input methods.
use crate::{Key, KeyCode, KeyEvent, Modifiers, RawKeyEvent, Window};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, KeyEvent as NativeKey, WindowEvent},
    keyboard::{Key as LogicalKey, KeyCode as Place, ModifiersState, NamedKey, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

/// A key of the system went down or up.
#[derive(Clone, Debug)]
pub(super) struct Press {
    pub place: PhysicalKey,
    pub key: Key,
    pub is_down: bool,
    pub repeat: bool,
    /// What the key writes.
    pub text: Option<String>,
}
impl Press {
    fn new(event: &NativeKey) -> Self {
        Self {
            place: event.physical_key,
            key: key(&event.key_without_modifiers()),
            is_down: event.state == ElementState::Pressed,
            repeat: event.repeat,
            text: event.text_with_all_modifiers().map(str::to_owned),
        }
    }
}

/// What the system changes in the text with the focus, besides typed letters and compositions.
/// Ranges are bytes of the text that it sees.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(super) enum SystemEdit {
    /// A text replaces a range, or the selection with what is composed.
    Insert(Option<std::ops::Range<usize>>, String),
    /// The next composition replaces this range.
    ComposeAt(std::ops::Range<usize>),
}
/// What an input method of Wayland says at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg(any(target_os = "linux", test))]
pub(super) struct Step {
    /// How many bytes go before the caret, and after it.
    pub deletes: [usize; 2],
    /// It goes to the place of what was composed.
    pub text: Option<String>,
    /// The unfinished text after that, and the part of it that it works on.
    pub composed: Option<(String, Option<(usize, usize)>)>,
}
/// The keyboard of one window.
#[derive(Debug, Default)]
pub(super) struct Keyboard {
    held: Modifiers,
    /// Keys that were pressed in this window and not released yet.
    pub down: Vec<(PhysicalKey, KeyCode)>,
    /// Whether the window gets the keys.
    pub is_active: bool,
    /// Where the input method shows its list. None while no input has the focus.
    caret: Option<[f32; 4]>,
    /// The input that has the unfinished text of the input method of this window.
    composes: Option<(u32, u32)>,
    /// The range that the next composition replaces.
    compose_at: Option<std::ops::Range<usize>>,
}
impl Keyboard {
    /// The window got the keyboard, or lost it.
    pub fn set_active(&mut self, is_active: bool) {
        self.is_active = is_active;
        if !is_active {
            self.held = Modifiers::default();
        }
    }
    pub fn event(&mut self, window: &mut Window, event: &WindowEvent) {
        match event {
            WindowEvent::ModifiersChanged(new) => {
                self.held = modifiers(new.state());
                window.set_modifiers(self.held);
            }
            // X11 makes up events for keys that are down when the focus changes.
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => self.key(window, Press::new(event)),
            WindowEvent::Ime(event) => self.input_method(window, event),
            _ => {}
        }
    }
    pub fn input_method(&mut self, window: &mut Window, event: &Ime) {
        let input = window.focused_input();
        // This is for the input that had the focus before, see `check_composition`.
        if self.composes.is_some_and(|before| Some(before) != input) {
            return;
        }
        match event {
            Ime::Preedit(text, caret) => {
                let range = self.compose_at.take();
                let caret = caret.map_or(text.len()..text.len(), |(start, end)| start..end);
                window.compose_shown(range, text, caret);
                self.composes = input.filter(|_| !text.is_empty());
            }
            Ime::Commit(text) => {
                self.composes = None;
                window.text_committed(text);
            }
            // Its last text will not come.
            Ime::Disabled => {
                self.composes = None;
                window.composition_changed("", 0);
            }
            Ime::Enabled => {}
        }
    }
    /// An input method of Wayland did something.
    #[cfg(any(target_os = "linux", test))]
    pub fn step(&mut self, window: &mut Window, step: Step) {
        let mut text = step.text;
        let is_known = self.composes.is_none() || self.composes == window.focused_input();
        let composed = step.composed.filter(|(text, _)| !text.is_empty());
        let nothing = Ime::Preedit(String::new(), None);
        if step.deletes != [0; 2] && is_known {
            if self.composes.is_some() {
                self.input_method(window, &nothing);
            }
            if let Some(state) = window.text_state() {
                let range = state.around_selection(step.deletes);
                window.replace_shown(Some(range), &text.take().unwrap_or_default());
            }
        }
        if let Some(text) = text {
            self.input_method(window, &Ime::Commit(text));
        } else if composed.is_none() && self.composes.is_some() {
            self.input_method(window, &nothing);
        }
        if let Some((text, part)) = composed {
            self.input_method(window, &Ime::Preedit(text, part));
        }
    }
    /// The system changes something else than the selection. Returns whether something took it.
    #[cfg(any(target_os = "macos", test))]
    pub fn edit(&mut self, window: &mut Window, edit: SystemEdit) -> bool {
        match edit {
            SystemEdit::Insert(range, text) => {
                self.composes = None;
                window.replace_shown(range, &text)
            }
            SystemEdit::ComposeAt(range) => {
                self.compose_at = Some(range);
                true
            }
        }
    }
    /// An input method belongs to one window of the system and to one input. If the input goes to
    /// another window or loses the focus, its unfinished text ends. Returns whether the input
    /// method of this window has to forget its text.
    pub fn check_composition(&mut self, window: &mut Window) -> bool {
        let input = window.focused_input();
        if window.is_composing() && self.composes != input {
            // It came from another window.
            window.composition_changed("", 0);
        }
        // A press can accept the text too.
        let is_over = self.composes.is_some() && (self.composes != input || !window.is_composing());
        if is_over {
            self.composes = None;
        }
        is_over
    }
    /// Gives a key to the window, first as a raw key. A key counts from its press in this window
    /// until its release, or until the host lets go of it. Everything else is left out.
    pub fn key(&mut self, window: &mut Window, press: Press) {
        let event = KeyEvent {
            key: press.key,
            modifiers: self.held,
            is_repeat: press.repeat,
        };
        // Listeners for raw keys get nothing of a key for the inspector. Its release is unknown below.
        #[cfg(feature = "devtools")]
        if press.is_down && window.tool_key(event) {
            return;
        }
        let raw = RawKeyEvent {
            code: code(press.place),
            is_pressed: press.is_down,
            is_repeat: press.repeat,
        };
        let known = self
            .down
            .iter()
            .position(|(place, _)| *place == press.place);
        match (press.is_down, known) {
            (true, None) if press.repeat => return,
            (true, None) => self.down.push((press.place, raw.code)),
            // The system lost the release.
            (true, Some(_)) if !press.repeat => {
                window.raw_key(RawKeyEvent {
                    is_pressed: false,
                    ..raw
                });
            }
            (true, Some(_)) => {}
            (false, None) => return,
            (false, Some(at)) => {
                self.down.remove(at);
            }
        }
        if window.raw_key(raw) || !press.is_down {
            return;
        }
        let used = window.key_pressed(event);
        // On Windows, a letter with Alt belongs to a menu. winit takes the Alt of AltGr away.
        let is_menu = cfg!(windows) && self.held.alt;
        if used || self.held.control || self.held.meta || is_menu {
            return;
        }
        if let Some(text) = &press.text
            && !text.contains(char::is_control)
        {
            window.text_committed(text);
        }
    }
    /// Tells the input method where the caret is, after a frame. Returns whether it had
    /// unfinished text that is over.
    pub fn follow_caret(&mut self, window: &mut Window, native: &winit::window::Window) -> bool {
        let is_over = self.check_composition(window);
        if is_over && self.caret.take().is_some() {
            // It starts again below.
            native.set_ime_allowed(false);
        }
        let caret = (window.takes_composition()).then(|| window.caret_place(self.caret));
        if caret == self.caret {
            return is_over;
        }
        if caret.is_some() != self.caret.is_some() {
            native.set_ime_allowed(caret.is_some());
        }
        self.caret = caret;
        if let Some([x, y, w, h]) = caret {
            native.set_ime_cursor_area(LogicalPosition::new(x, y), LogicalSize::new(w, h));
        }
        is_over
    }
}
fn modifiers(state: ModifiersState) -> Modifiers {
    Modifiers {
        shift: state.shift_key(),
        control: state.control_key(),
        alt: state.alt_key(),
        meta: state.super_key(),
    }
}
/// The place of a key, with its name on a US keyboard.
fn code(place: PhysicalKey) -> KeyCode {
    let PhysicalKey::Code(place) = place else {
        return KeyCode::Other;
    };
    match place {
        Place::Backquote => KeyCode::Backquote,
        Place::Enter => KeyCode::Enter,
        Place::Escape => KeyCode::Escape,
        Place::Tab => KeyCode::Tab,
        Place::Space => KeyCode::Space,
        Place::ShiftLeft => KeyCode::ShiftLeft,
        Place::ShiftRight => KeyCode::ShiftRight,
        Place::ControlLeft => KeyCode::ControlLeft,
        Place::ControlRight => KeyCode::ControlRight,
        Place::AltLeft => KeyCode::AltLeft,
        Place::AltRight => KeyCode::AltRight,
        Place::ArrowLeft => KeyCode::Left,
        Place::ArrowRight => KeyCode::Right,
        Place::ArrowUp => KeyCode::Up,
        Place::ArrowDown => KeyCode::Down,
        // The names of the others are `KeyA`, `Digit1` and `F1`.
        _ => {
            let name = format!("{place:?}");
            let last = |head: &str| name.strip_prefix(head)?.parse::<char>().ok();
            if let Some(c) = last("Key").or_else(|| last("Digit")) {
                return KeyCode::Char(c);
            }
            let number = name.strip_prefix('F').and_then(|n| n.parse().ok());
            number.map_or(KeyCode::Other, KeyCode::Function)
        }
    }
}
fn key(key: &LogicalKey) -> Key {
    match key {
        LogicalKey::Character(text) => {
            let mut chars = text.chars().flat_map(char::to_lowercase);
            match (chars.next(), chars.next()) {
                (Some(c), None) => Key::Char(c),
                _ => Key::Other,
            }
        }
        LogicalKey::Named(name) => match name {
            NamedKey::ContextMenu => Key::Menu,
            NamedKey::Space => Key::Char(' '),
            NamedKey::Enter => Key::Enter,
            NamedKey::Escape => Key::Escape,
            NamedKey::Tab => Key::Tab,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            // The others are `F1` and so on.
            _ => {
                let name = format!("{name:?}");
                let number = name.strip_prefix('F').and_then(|n| n.parse().ok());
                number.map_or(Key::Other, Key::F)
            }
        },
        _ => Key::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_character_without_shift() {
        assert_eq!(key(&LogicalKey::Character("V".into())), Key::Char('v'));
        assert_eq!(key(&LogicalKey::Character("ß".into())), Key::Char('ß'));
        assert_eq!(key(&LogicalKey::Named(NamedKey::Space)), Key::Char(' '));
        assert_eq!(key(&LogicalKey::Named(NamedKey::F5)), Key::F(5));
        assert_eq!(key(&LogicalKey::Dead(None)), Key::Other);
    }
    #[test]
    fn places_have_the_names_of_a_us_keyboard() {
        let code = |place| code(PhysicalKey::Code(place));
        assert_eq!(code(Place::KeyW), KeyCode::Char('W'));
        assert_eq!(code(Place::Digit7), KeyCode::Char('7'));
        assert_eq!(code(Place::F12), KeyCode::Function(12));
        assert_eq!(code(Place::ArrowUp), KeyCode::Up);
        assert_eq!(code(Place::Numpad7), KeyCode::Other);
        assert_eq!(code(Place::Fn), KeyCode::Other);
    }
}
