//! Key bindings: which shortcuts run which typed commands, and where.
use crate::{
    AppContext, Command, CommandId, Element, KeyboardKey, Listener, Modifiers, Shortcut,
    ViewContext,
};
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::Arc,
};

/// One entry of a [`Keymap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    /// Chord or sequence to press.
    pub shortcut: Shortcut,
    /// Command to run; resolve it from a type with [`CommandId::of`].
    pub command: CommandId,
    /// Limits the binding to focus inside an [`Element::key_context`] of this name.
    /// `None` applies everywhere.
    pub context: Option<Arc<str>>,
}

/// The application's key bindings.
///
/// Install one with [`AppContext::set_keymap`], and install a changed one at any time
/// to rebind keys. Clones share their bindings.
///
/// A shortcut has one command per context: binding it again replaces the command.
/// Commands can have several shortcuts, and menus show the first.
///
/// ```
/// use rxui::prelude::*;
/// struct Save;
/// impl Command for Save {}
/// struct SaveAll;
/// impl Command for SaveAll {}
/// struct Clear;
/// impl Command for Clear {}
/// let keymap = Keymap::new()
///     .bind::<Save>(Shortcut::primary("s"))
///     .bind::<SaveAll>(Shortcut::primary("k").then(Shortcut::primary("s")))
///     // Inside `.key_context("terminal")` this runs at once, without waiting.
///     .bind_in::<Clear>("terminal", Shortcut::primary("k"));
/// let mut runtime = Runtime::new();
/// runtime.update(|cx| cx.set_keymap(keymap.clone()));
/// // Rebind Save.
/// let keymap = keymap
///     .unbind(CommandId::of::<Save>())
///     .bind::<Save>(Shortcut::new(KeyboardKey::Function(2), Modifiers::default()));
/// runtime.update(|cx| cx.set_keymap(keymap));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Keymap {
    bindings: Rc<Vec<KeyBinding>>,
}
impl Keymap {
    /// Creates an empty keymap.
    pub fn new() -> Self {
        Self::default()
    }
    /// Binds `shortcut` to command `C` everywhere the command has a handler.
    pub fn bind<C: Command>(self, shortcut: Shortcut) -> Self {
        self.with(KeyBinding {
            shortcut,
            command: CommandId::of::<C>(),
            context: None,
        })
    }
    /// Binds `shortcut` to command `C` while focus is inside `context`.
    pub fn bind_in<C: Command>(self, context: impl Into<Arc<str>>, shortcut: Shortcut) -> Self {
        self.with(KeyBinding {
            shortcut,
            command: CommandId::of::<C>(),
            context: Some(context.into()),
        })
    }
    /// Adds a binding built at runtime, such as one from a settings file.
    pub fn with(mut self, binding: KeyBinding) -> Self {
        let bindings = Rc::make_mut(&mut self.bindings);
        match bindings
            .iter_mut()
            .find(|b| b.shortcut == binding.shortcut && b.context == binding.context)
        {
            Some(old) => *old = binding,
            None => bindings.push(binding),
        }
        self
    }
    /// Removes every binding of `command`.
    pub fn unbind(mut self, command: CommandId) -> Self {
        Rc::make_mut(&mut self.bindings).retain(|b| b.command != command);
        self
    }
    /// The bindings in the order they were added.
    pub fn bindings(&self) -> &[KeyBinding] {
        &self.bindings
    }
    /// The shortcut to show for `command`: its first binding that applies
    /// everywhere, else its first binding.
    pub fn shortcut(&self, command: CommandId) -> Option<&Shortcut> {
        let mut bindings = self.bindings.iter().filter(|b| b.command == command);
        let first = bindings.clone().next()?;
        Some(
            &bindings
                .find(|b| b.context.is_none())
                .unwrap_or(first)
                .shortcut,
        )
    }
}
/// The installed keymap with lookup tables, so key presses and the native menu
/// checks that follow every event do not depend on the number of bindings.
#[derive(Default)]
pub(crate) struct Installed {
    pub keymap: Keymap,
    commands: HashMap<CommandId, Vec<usize>>,
    /// Binding indices by the [`bucket`] of their first chord.
    chords: HashMap<u64, Vec<usize>>,
}
impl Installed {
    fn new(keymap: Keymap) -> Self {
        let mut commands: HashMap<_, Vec<_>> = HashMap::new();
        let mut chords: HashMap<_, Vec<_>> = HashMap::new();
        for (index, binding) in keymap.bindings.iter().enumerate() {
            commands.entry(binding.command).or_default().push(index);
            let first = &binding.shortcut.chords()[0];
            let bucket = bucket(&first.key, first.modifiers);
            chords.entry(bucket).or_default().push(index);
        }
        Self {
            keymap,
            commands,
            chords,
        }
    }
    /// Bindings that can start with this chord. Compare their chords to be sure.
    pub fn starting_with(
        &self,
        key: &KeyboardKey,
        modifiers: Modifiers,
    ) -> impl Iterator<Item = (usize, &KeyBinding)> {
        let found = self.chords.get(&bucket(key, modifiers));
        found
            .into_iter()
            .flatten()
            .map(|&i| (i, &self.keymap.bindings[i]))
    }
    /// Shortcuts of `command` that apply where `context` holds, contexts first.
    pub fn active(&self, command: CommandId, context: impl Fn(&str) -> bool) -> Vec<Shortcut> {
        let bound = |scoped: bool| {
            let found = self.commands.get(&command);
            found
                .into_iter()
                .flatten()
                .map(|&i| &self.keymap.bindings[i])
                .filter(move |b| b.context.is_some() == scoped)
        };
        bound(true)
            .filter(|b| b.context.as_deref().is_some_and(&context))
            .chain(bound(false))
            .map(|b| b.shortcut.clone())
            .collect()
    }
}
/// Hash of a chord; chords that compare equal share it.
fn bucket(key: &KeyboardKey, modifiers: Modifiers) -> u64 {
    let mut hasher = DefaultHasher::new();
    modifiers.hash(&mut hasher);
    std::mem::discriminant(key).hash(&mut hasher);
    match key {
        KeyboardKey::Character(text) => {
            for byte in text.bytes() {
                byte.to_ascii_lowercase().hash(&mut hasher);
            }
        }
        KeyboardKey::Function(number) => number.hash(&mut hasher),
        _ => {}
    }
    hasher.finish()
}
impl AppContext<'_> {
    /// Replaces the application's key bindings in every window. All views are
    /// evaluated again, so menus show the new shortcuts.
    pub fn set_keymap(&mut self, keymap: Keymap) {
        if self.runtime.keymap.borrow().keymap == keymap {
            return;
        }
        *self.runtime.keymap.borrow_mut() = Rc::new(Installed::new(keymap));
        self.runtime.invalidate_mounts();
    }
    /// The current key bindings. Change a copy and pass it to [`Self::set_keymap`].
    pub fn keymap(&self) -> Keymap {
        self.runtime.keymap.borrow().keymap.clone()
    }
}
impl<T> ViewContext<'_, T> {
    /// The current key bindings, for showing shortcuts. The view is evaluated again
    /// when they change.
    pub fn keymap(&self) -> Keymap {
        self.runtime.keymap.borrow().keymap.clone()
    }
}

/// A key sequence started, advanced or ended; see [`Element::on_key_sequence`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct KeySequenceEvent {
    /// The chords pressed so far, or `None` once the sequence ran a command, was
    /// cancelled or timed out.
    pub pending: Option<Shortcut>,
}
impl Element {
    /// Names this subtree for bindings made with [`Keymap::bind_in`], which apply
    /// while focus is inside it. Without focus, only the root's context applies.
    pub fn key_context(mut self, name: impl Into<Arc<str>>) -> Self {
        self.0
            .input
            .get_or_insert_with(Default::default)
            .key_context = Some(name.into());
        self
    }
    /// Reports the pending chords of a key sequence typed with focus in this
    /// subtree, for example to show `⌘K` in a status bar until the next key.
    pub fn on_key_sequence(mut self, listener: Listener<KeySequenceEvent>) -> Self {
        Listener::append(
            &mut self
                .0
                .input
                .get_or_insert_with(Default::default)
                .key_sequence,
            listener,
        );
        self
    }
}
/// Whether pressing this key alone only changes modifier state.
pub(crate) fn is_modifier(key: &KeyboardKey) -> bool {
    use KeyboardKey as K;
    matches!(
        key,
        K::Shift
            | K::Control
            | K::Alt
            | K::AltGraph
            | K::Fn
            | K::FnLock
            | K::Meta
            | K::Hyper
            | K::Symbol
            | K::SymbolLock
            | K::Super
            | K::CapsLock
            | K::NumLock
            | K::ScrollLock
    )
}
