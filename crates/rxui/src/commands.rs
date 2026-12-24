//! Typed command actions, scoped routing and explicit application registrations.
//!
//! ```
//! use rxui::prelude::*;
//! struct Save;
//! impl Command for Save {}
//! struct Editor { saves: usize, can_save: bool }
//! impl View for Editor {
//!     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
//!         let save = cx.command(Save, |s, _, _| s.saves += 1)
//!             .label("Save").enabled(self.can_save);
//!         column().on_command(save.clone()).child(save.button())
//!     }
//! }
//! let mut runtime = Runtime::new();
//! runtime.update(|cx| {
//!     cx.set_keymap(Keymap::new().bind::<Save>(Shortcut::primary("s")));
//! });
//! ```
use crate::runtime::RuntimeInner;
use crate::*;
use std::{
    any::TypeId,
    cell::RefCell,
    fmt,
    marker::PhantomData,
    rc::{Rc, Weak},
};

/// Marks a type as a command, such as Save or Find.
///
/// A command can carry data in its fields. [`CommandAction`] gives it a handler, and a
/// [`Keymap`] binds keys to its type.
///
/// ```
/// use rxui::prelude::*;
/// struct Save;
/// impl Command for Save {}
/// let keymap = Keymap::new().bind::<Save>(Shortcut::primary("s"));
/// ```
pub trait Command: 'static {}

/// Identifies a command type.
///
/// It holds no command value or handler. Focus and state choose the handler when the command
/// runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CommandId(pub(crate) TypeId);
impl CommandId {
    /// Identifies an application or standard command type.
    pub fn of<C: Command>() -> Self {
        Self(TypeId::of::<C>())
    }
}
/// Snapshot of the nearest live command's public presentation properties.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CommandInfo {
    /// Human-readable caption from the currently resolved action.
    pub label: String,
    /// Whether invocation is currently permitted. Disabled handlers shadow parents.
    pub enabled: bool,
    /// Shortcuts the keymap binds to this command, those of an active key context
    /// first. See [`Keymap`].
    pub shortcuts: Vec<Shortcut>,
    /// Mark for a menu item that shows an on/off state or a choice.
    pub mark: Option<MenuMark>,
}
/// The state a menu item shows before its caption.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuMark {
    /// An on/off item; a check mark while on.
    Check(bool),
    /// One choice of a group; a dot while chosen.
    Radio(bool),
}
/// Standard desktop requests.
///
/// Native hosts supply editing/lifecycle fallbacks; scoped application handlers can
/// override any of these command types.
pub mod standard_commands {
    use super::Command;
    /// Requests undo in the focused input; applications may override for document history.
    pub struct Undo;
    impl Command for Undo {}
    /// Requests redo in the focused input.
    pub struct Redo;
    impl Command for Redo {}
    /// Copies the current text selection, including from read-only inputs.
    pub struct Copy;
    impl Command for Copy {}
    /// Copies and removes the current editable text selection.
    pub struct Cut;
    impl Command for Cut {}
    /// Inserts clipboard text into the focused editable input.
    pub struct Paste;
    impl Command for Paste {}
    /// Selects the focused input's complete value.
    pub struct SelectAll;
    impl Command for SelectAll {}
    /// Requests closing the source window, honoring Application::close_requested.
    pub struct CloseWindow;
    impl Command for CloseWindow {}
    /// Requests application shutdown, honoring Application::quit_requested.
    pub struct Quit;
    impl Command for Quit {}
    /// Opens or closes the inspector of the window with focus, where it is enabled.
    /// Without a binding for it in the [`Keymap`](crate::Keymap), it runs on
    /// Command+Shift+I on macOS and Ctrl+Shift+I elsewhere.
    #[cfg(feature = "devtools")]
    pub struct ToggleInspector;
    #[cfg(feature = "devtools")]
    impl Command for ToggleInspector {}
}
/// A key pressed with exactly these modifiers. See [`Shortcut`] to create one.
///
/// Letters match without regard to ASCII case.
#[derive(Clone, Debug)]
pub struct KeyChord {
    /// Logical key, independent of text insertion and IME composition.
    pub key: KeyboardKey,
    /// Required modifier snapshot; additional modifiers do not match.
    pub modifiers: Modifiers,
}
impl PartialEq for KeyChord {
    fn eq(&self, other: &Self) -> bool {
        self.modifiers == other.modifiers && same_key(&self.key, &other.key)
    }
}
impl Eq for KeyChord {}
impl KeyChord {
    pub(crate) fn matches(&self, event: &KeyEvent) -> bool {
        self.modifiers == event.modifiers && same_key(&self.key, &event.key)
    }
}
/// The keys that run a command: one chord, or several pressed in sequence.
///
/// ```
/// use rxui::prelude::*;
/// let save = Shortcut::primary("s");
/// let save_all = Shortcut::primary("k").then(Shortcut::primary("s"));
/// assert_eq!(save.chords().len(), 1);
/// assert_eq!(save_all.chords().len(), 2);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shortcut {
    /// Never empty.
    chords: Vec<KeyChord>,
}
impl Shortcut {
    /// Creates an exact key chord.
    pub fn new(key: KeyboardKey, modifiers: Modifiers) -> Self {
        Self {
            chords: vec![KeyChord { key, modifiers }],
        }
    }
    /// Creates a character chord with the conventional primary modifier: Command on
    /// macOS and Control elsewhere.
    pub fn primary(character: impl Into<String>) -> Self {
        Self::new(
            KeyboardKey::Character(character.into()),
            Modifiers {
                meta: crate::input::apple(),
                control: !crate::input::apple(),
                ..Default::default()
            },
        )
    }
    /// Adds Shift to the last chord.
    pub fn shift(mut self) -> Self {
        self.last().modifiers.shift = true;
        self
    }
    /// Adds Alt/Option to the last chord.
    pub fn alt(mut self) -> Self {
        self.last().modifiers.alt = true;
        self
    }
    /// Requires `next` after this shortcut, making a key sequence.
    pub fn then(mut self, next: Self) -> Self {
        self.chords.extend(next.chords);
        self
    }
    /// The chords in the order they are pressed; at least one.
    pub fn chords(&self) -> &[KeyChord] {
        &self.chords
    }
    fn last(&mut self) -> &mut KeyChord {
        self.chords.last_mut().expect("a shortcut has a chord")
    }
    pub(crate) fn from_chords(chords: Vec<KeyChord>) -> Self {
        debug_assert!(!chords.is_empty());
        Self { chords }
    }
    /// The chord as this platform's menus show it: modifier symbols in the order
    /// ⌃⌥⇧⌘ followed by the key on macOS (`⌘⇧P`), and `Ctrl+Alt+Shift+Super+P`
    /// elsewhere. Character keys are uppercase and named keys use their usual
    /// labels, such as `↩` or `Enter` and `F2`. A space separates the chords of a
    /// sequence, as in `⌘K ⌘S`.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// let palette = Shortcut::primary("p").shift();
    /// let expected = if cfg!(target_os = "macos") { "⇧⌘P" } else { "Ctrl+Shift+P" };
    /// assert_eq!(palette.label(), expected);
    /// ```
    pub fn label(&self) -> String {
        self.format(crate::input::apple())
    }
    /// [`Self::label`] with macOS conventions or the Windows and Linux ones.
    pub(crate) fn format(&self, mac: bool) -> String {
        let chords: Vec<_> = self.chords.iter().map(|c| c.format(mac)).collect();
        chords.join(" ")
    }
}
impl KeyChord {
    fn format(&self, mac: bool) -> String {
        use KeyboardKey as K;
        let m = self.modifiers;
        let key: std::borrow::Cow<'_, str> = match &self.key {
            K::Character(c) if c == " " => "Space".into(),
            K::Character(c) => c.to_uppercase().into(),
            K::Function(n) => format!("F{n}").into(),
            K::Other(name) => name.as_str().into(),
            key => {
                let (symbol, word) = match key {
                    K::Escape => ("⎋", "Esc"),
                    K::Enter => ("↩", "Enter"),
                    K::Space => ("Space", "Space"),
                    K::Tab => ("⇥", "Tab"),
                    K::ArrowLeft => ("←", "Left"),
                    K::ArrowRight => ("→", "Right"),
                    K::ArrowUp => ("↑", "Up"),
                    K::ArrowDown => ("↓", "Down"),
                    K::Home => ("↖", "Home"),
                    K::End => ("↘", "End"),
                    K::PageUp => ("⇞", "PgUp"),
                    K::PageDown => ("⇟", "PgDn"),
                    K::Backspace => ("⌫", "Backspace"),
                    K::Delete => ("⌦", "Del"),
                    K::Insert => ("Insert", "Ins"),
                    K::Shift => ("⇧", "Shift"),
                    K::Control => ("⌃", "Ctrl"),
                    K::Alt => ("⌥", "Alt"),
                    K::Super | K::Meta => ("⌘", "Super"),
                    K::CapsLock => ("⇪", "Caps Lock"),
                    K::ContextMenu => ("Menu", "Menu"),
                    K::Pause => ("Pause", "Pause"),
                    K::PrintScreen => ("Print Screen", "PrtSc"),
                    K::AltGraph => ("AltGr", "AltGr"),
                    K::Fn => ("fn", "Fn"),
                    K::FnLock => ("Fn Lock", "Fn Lock"),
                    K::Hyper => ("Hyper", "Hyper"),
                    K::Symbol => ("Symbol", "Symbol"),
                    K::SymbolLock => ("Symbol Lock", "Symbol Lock"),
                    K::NumLock => ("Num Lock", "Num Lock"),
                    K::ScrollLock => ("Scroll Lock", "Scroll Lock"),
                    K::Character(_) | K::Function(_) | K::Other(_) => unreachable!(),
                };
                if mac { symbol } else { word }.into()
            }
        };
        if mac {
            let mut text = String::new();
            for (held, symbol) in [
                (m.control, "⌃"),
                (m.alt, "⌥"),
                (m.shift, "⇧"),
                (m.meta, "⌘"),
            ] {
                if held {
                    text.push_str(symbol);
                }
            }
            text + &key
        } else {
            let mut parts: Vec<&str> = [
                (m.control, "Ctrl"),
                (m.alt, "Alt"),
                (m.shift, "Shift"),
                (m.meta, "Super"),
            ]
            .into_iter()
            .filter_map(|(held, name)| held.then_some(name))
            .collect();
            parts.push(&key);
            parts.join("+")
        }
    }
}
fn same_key(a: &KeyboardKey, b: &KeyboardKey) -> bool {
    match (a, b) {
        (KeyboardKey::Character(a), KeyboardKey::Character(b)) => a.eq_ignore_ascii_case(b),
        (a, b) => a == b,
    }
}
type Callback = dyn Fn(&mut AppContext<'_>) -> Result<Dispatch, AccessError>;
#[derive(Clone)]
pub(crate) struct Action {
    pub allow_in_modal: bool,
    pub kind: TypeId,
    pub label: String,
    pub enabled: bool,
    pub repeat: bool,
    pub mark: Option<MenuMark>,
    pub callback: Rc<Callback>,
    pub live: Rc<dyn Fn() -> bool>,
    /// Supplies the live keymap.
    pub runtime: Weak<RuntimeInner>,
}
/// A command's handler, caption and enabled state.
///
/// Create it with `ViewContext::command`. Clone it to use the same action for
/// `on_command`, a button and a menu item. The view supplies new values each time it is
/// evaluated.
///
/// ```
/// use rxui::prelude::*;
/// struct Save;
/// impl Command for Save {}
/// struct Editor { saves: usize, can_save: bool }
/// impl View for Editor {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let save = cx.command(Save, |s, _, _| s.saves += 1)
///             .label("Save").enabled(self.can_save);
///         column().on_command(save.clone()).child(save.button())
///     }
/// }
/// let mut runtime = Runtime::new();
/// runtime.update(|cx| {
///     cx.set_keymap(Keymap::new().bind::<Save>(Shortcut::primary("s")));
/// });
/// ```
pub struct CommandAction<C: Command> {
    pub(crate) action: Action,
    marker: PhantomData<fn() -> C>,
}
impl<C: Command> Clone for CommandAction<C> {
    fn clone(&self) -> Self {
        Self {
            action: self.action.clone(),
            marker: PhantomData,
        }
    }
}
impl<C: Command> fmt::Debug for CommandAction<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandAction")
            .field("label", &self.action.label)
            .field("enabled", &self.action.enabled)
            .finish_non_exhaustive()
    }
}
impl<C: Command> CommandAction<C> {
    pub(crate) fn new(
        runtime: &Rc<RuntimeInner>,
        callback: impl Fn(&mut AppContext<'_>) -> Result<Dispatch, AccessError> + 'static,
    ) -> Self {
        Self {
            action: Action {
                allow_in_modal: false,
                kind: TypeId::of::<C>(),
                label: std::any::type_name::<C>().into(),
                enabled: true,
                repeat: false,
                mark: None,
                callback: Rc::new(callback),
                live: Rc::new(|| true),
                runtime: Rc::downgrade(runtime),
            },
            marker: PhantomData,
        }
    }
    /// Human-readable caption used by command buttons and menu items.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.action.label = label.into();
        self
    }
    /// Controlled availability. A disabled scoped action shadows outer actions of
    /// the same type or key rather than accidentally invoking a different owner.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.action.enabled = enabled;
        self
    }
    /// Allows this action in outer/application scopes while a modal is open.
    /// Default false prevents background shortcuts from acting through a dialog;
    /// opt in explicitly for global actions such as application Help or Quit.
    pub fn allow_in_modal(mut self, allow: bool) -> Self {
        self.action.allow_in_modal = allow;
        self
    }
    /// Shows the command as an on/off item with this state in menus.
    pub fn checked(mut self, checked: bool) -> Self {
        self.action.mark = Some(MenuMark::Check(checked));
        self
    }
    /// Shows the command as one choice of a group in menus, chosen or not.
    pub fn radio(mut self, chosen: bool) -> Self {
        self.action.mark = Some(MenuMark::Radio(chosen));
        self
    }
    /// Allows repeated keyboard invocations in RXUI's routed input (default false).
    /// Matching repeats are consumed even when repetition is disabled. Native menu
    /// accelerators use the platform menu system's repetition policy.
    pub fn repeat(mut self, repeat: bool) -> Self {
        self.action.repeat = repeat;
        self
    }
    /// Current description's enabled state.
    pub fn is_enabled(&self) -> bool {
        self.action.enabled
    }
    /// Current human-readable caption.
    pub fn caption(&self) -> &str {
        &self.action.label
    }
    /// Builds a button targeting this specific action, independent of focus routing.
    /// Its listener retains the action's weak mount/owner binding.
    pub fn button(&self) -> Element {
        let action = self.action.clone();
        button(action.label.clone())
            .disabled(!action.enabled)
            .on_click(Listener::new(move |_: &ClickEvent, cx| {
                Ok(match invoke(&action, cx)? {
                    CommandStatus::Handled => Dispatch::Handled,
                    CommandStatus::Unhandled | CommandStatus::Disabled => Dispatch::TargetGone,
                })
            }))
    }
    /// Invokes this specific action inside an update scope. Disabled actions never
    /// run; wrong-runtime/reentrant accesses use the ordinary listener errors.
    pub fn invoke(&self, cx: &mut AppContext<'_>) -> Result<CommandStatus, AccessError> {
        invoke(&self.action, cx)
    }
}
/// Result of resolving and invoking a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandStatus {
    /// A live callback ran.
    Handled,
    /// No live handler was found.
    Unhandled,
    /// The nearest matching action is disabled; outer handlers are shadowed.
    Disabled,
}
pub(crate) fn invoke(
    action: &Action,
    cx: &mut AppContext<'_>,
) -> Result<CommandStatus, AccessError> {
    if !(action.live)() {
        return Ok(CommandStatus::Unhandled);
    }
    if !action.enabled {
        return Ok(CommandStatus::Disabled);
    }
    Ok(match (action.callback)(cx)? {
        Dispatch::Handled | Dispatch::Unchanged => CommandStatus::Handled,
        Dispatch::TargetGone => CommandStatus::Unhandled,
    })
}
impl<T> ViewContext<'_, T> {
    /// Creates an action weakly bound to this mounted component's live state. Attach
    /// with Element::on_command for scoped shortcut/type routing, or use button().
    pub fn command<C: Command>(
        &self,
        command: C,
        callback: impl Fn(&mut T, &C, &mut Context<'_, T>) + 'static,
    ) -> CommandAction<C> {
        let listener = self.listener(callback);
        let runtime = Rc::downgrade(self.runtime);
        let mount = self.placement_scope().expect("view placement");
        let mut action =
            CommandAction::new(self.runtime, move |cx| listener.dispatch(&command, cx));
        action.action.live =
            Rc::new(move || runtime.upgrade().is_some_and(|r| r.mount_live(mount)));
        action
    }
}
pub(crate) struct Registration {
    pub action: RefCell<Action>,
    runtime: u64,
}
/// Keeps an application-wide command handler registered.
///
/// Dropping the last clone removes the handler. A later registration for the same command
/// takes precedence over an earlier one, and a handler in the window's focused scope takes
/// precedence over both.
#[derive(Clone)]
pub struct CommandRegistration(Rc<Registration>);
impl fmt::Debug for CommandRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CommandRegistration")
            .finish_non_exhaustive()
    }
}
impl CommandRegistration {
    /// Replaces the captured action snapshot in an update scope belonging to the
    /// registration's runtime.
    pub fn replace<C: Command>(
        &self,
        action: &CommandAction<C>,
        cx: &mut AppContext<'_>,
    ) -> Result<(), AccessError> {
        if cx.runtime.id != self.0.runtime {
            return Err(AccessError::WrongRuntime);
        }
        *self.0.action.borrow_mut() = action.action.clone();
        Ok(())
    }
}
impl AppContext<'_> {
    /// Creates an application action. Capture weak entities/services where needed;
    /// the callback executes on the UI thread inside a fresh update scope.
    pub fn command<C: Command>(
        &self,
        command: C,
        callback: impl Fn(&C, &mut AppContext<'_>) + 'static,
    ) -> CommandAction<C> {
        let runtime = self.runtime.id;
        CommandAction::new(self.runtime, move |cx| {
            if cx.runtime.id != runtime {
                return Err(AccessError::WrongRuntime);
            }
            callback(&command, cx);
            Ok(Dispatch::Handled)
        })
    }
    /// Registers a retained application fallback. Keep the returned handle alive;
    /// refresh its snapshot explicitly if application availability changes.
    pub fn register_command<C: Command>(
        &mut self,
        action: &CommandAction<C>,
    ) -> CommandRegistration {
        let registration = Rc::new(Registration {
            action: RefCell::new(action.action.clone()),
            runtime: self.runtime.id,
        });
        let mut commands = self.runtime.commands.borrow_mut();
        commands.retain(|c| c.strong_count() != 0);
        commands.push(Rc::downgrade(&registration));
        CommandRegistration(registration)
    }
}
impl Element {
    /// Installs one typed action in this element's scope. Focused descendant scopes
    /// resolve before ancestors; duplicate action types in a scope are errors.
    pub fn on_command<C: Command>(mut self, action: CommandAction<C>) -> Self {
        self.input
            .get_or_insert_with(Default::default)
            .commands
            .push(action.action);
        self
    }
}

impl Action {
    pub(crate) fn info(&self, shortcuts: Vec<Shortcut>) -> CommandInfo {
        CommandInfo {
            label: self.label.clone(),
            enabled: self.enabled,
            shortcuts,
            mark: self.mark,
        }
    }
    /// The shortcut menus show for this command now.
    pub(crate) fn shortcut(&self) -> Option<Shortcut> {
        let runtime = self.runtime.upgrade()?;
        let installed = runtime.keymap.borrow();
        installed.keymap.shortcut(CommandId(self.kind)).cloned()
    }
}
impl AppContext<'_> {
    /// Queries the latest live application fallback without selecting a window.
    pub fn query_command<C: Command>(&self) -> Option<CommandInfo> {
        self.query_application_command(CommandId::of::<C>())
    }
    pub(crate) fn query_application_command(&self, id: CommandId) -> Option<CommandInfo> {
        let action = self.application_command(id)?;
        Some(action.info(self.runtime.keymap.borrow().active(id, |_| false)))
    }
    /// Invokes an application registration without selecting a window. View scopes
    /// are resolved by Ui::dispatch_command or the native host instead.
    pub fn dispatch_command<C: Command>(&mut self) -> Result<CommandStatus, AccessError> {
        self.dispatch_application_command(CommandId::of::<C>())
    }
    pub(crate) fn application_command(&self, id: CommandId) -> Option<Action> {
        self.runtime
            .commands
            .borrow()
            .iter()
            .rev()
            .filter_map(|r| r.upgrade())
            .find_map(|r| {
                let a = r.action.borrow();
                (a.kind == id.0 && (a.live)()).then(|| a.clone())
            })
    }
    pub(crate) fn dispatch_application_command(
        &mut self,
        id: CommandId,
    ) -> Result<CommandStatus, AccessError> {
        let Some(a) = self.application_command(id) else {
            return Ok(CommandStatus::Unhandled);
        };
        invoke(&a, self)
    }
}

#[cfg(any(feature = "native", all(feature = "web", target_arch = "wasm32")))]
#[derive(Default)]
pub(crate) struct StandardEditing {
    pub text: bool,
    pub editable: bool,
    pub selection: bool,
    pub undo: bool,
    pub redo: bool,
}

#[cfg(any(feature = "native", all(feature = "web", target_arch = "wasm32")))]
pub(crate) fn standard_info(
    id: CommandId,
    window: bool,
    editing: StandardEditing,
    modal: bool,
) -> Option<CommandInfo> {
    use standard_commands::*;
    let StandardEditing {
        text,
        editable,
        selection,
        undo,
        redo,
    } = editing;
    let (label, enabled, key) = if id == CommandId::of::<Undo>() {
        ("Undo", editable && undo, "z")
    } else if id == CommandId::of::<Redo>() {
        ("Redo", editable && redo, "z")
    } else if id == CommandId::of::<Copy>() {
        ("Copy", text && selection, "c")
    } else if id == CommandId::of::<Cut>() {
        ("Cut", editable && selection, "x")
    } else if id == CommandId::of::<Paste>() {
        ("Paste", editable, "v")
    } else if id == CommandId::of::<SelectAll>() {
        ("Select All", text, "a")
    } else if id == CommandId::of::<CloseWindow>() {
        ("Close Window", window && !modal, "w")
    } else if id == CommandId::of::<Quit>() {
        ("Quit", true, "q")
    } else {
        return None;
    };
    Some(CommandInfo {
        label: label.into(),
        enabled,
        mark: None,
        shortcuts: if id == CommandId::of::<Redo>() {
            if crate::input::apple() {
                vec![Shortcut::primary("z").shift()]
            } else {
                vec![Shortcut::primary("y"), Shortcut::primary("z").shift()]
            }
        } else {
            vec![Shortcut::primary(key)]
        },
    })
}
