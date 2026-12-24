use super::*;
use crate::commands::{Action, Command, CommandId, CommandInfo, CommandStatus, invoke};
use crate::keymap::{Installed, is_modifier};
use crate::{
    InputResult, KeyChord, KeyEvent, KeySequenceEvent, KeyboardKey, Listener, Modifiers, Shortcut,
};
use std::time::Duration;

/// How long a sequence waits for its next key before it is dropped.
const SEQUENCE_TIMEOUT: Duration = Duration::from_secs(5);
/// The wait when the chords so far are bound themselves; that command then runs.
const AMBIGUOUS_TIMEOUT: Duration = Duration::from_secs(1);

/// Chords typed so far that begin at least one longer binding.
struct Sequence {
    chords: Vec<KeyChord>,
    /// Focus the sequence was typed with; another focus ends it.
    focus: Option<ElementId>,
    /// Whether the chords so far are a complete binding too.
    complete: bool,
    /// Set by the first frame after the last chord, whose time is current.
    deadline: Option<Duration>,
    listeners: Vec<Listener<KeySequenceEvent>>,
}
#[derive(Default)]
pub(super) struct KeyState {
    sequence: Option<Box<Sequence>>,
    notify: Vec<(Listener<KeySequenceEvent>, KeySequenceEvent)>,
}
impl KeyState {
    pub(super) fn pending(&self) -> bool {
        !self.notify.is_empty()
    }
}
/// A binding whose command has a live handler. Sorting puts the one that applies
/// nearest to focus first, then those of a context, then longer sequences.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Match {
    /// Route distance from focus to the binding's context or handler, if nearer.
    level: usize,
    everywhere: bool,
    complete: bool,
    index: usize,
}

impl Ui {
    /// Live actions with their route distance from focus, nearest first.
    /// Application registrations are farther than any element.
    fn resolve_command(&self, matches: impl Fn(&Action) -> bool) -> Vec<(usize, Action)> {
        let mut actions = Vec::new();
        let mut level = 0;
        let mut current = self.focused.or(self.root);
        while let Some(id) = current {
            let node = &self.nodes[&id];
            // Modal background ancestors do not supply commands to a dialog.
            if self.input_available_unconfined(id)
                && let Some(input) = &node.element.input
            {
                actions.extend(
                    input
                        .commands
                        .iter()
                        .filter(|a| {
                            matches(a) && (a.allow_in_modal || self.modal_allows(id)) && (a.live)()
                        })
                        .map(|a| (level, a.clone())),
                );
            }
            level += 1;
            current = node.parent;
        }
        #[cfg(feature = "devtools")]
        actions.extend(
            self.inspector
                .action()
                .filter(|a| matches(a))
                .map(|a| (usize::MAX, a.clone())),
        );
        if let Some(runtime) = self.runtime.upgrade() {
            actions.extend(
                runtime
                    .commands
                    .borrow()
                    .iter()
                    .rev()
                    .filter_map(|r| r.upgrade())
                    .filter_map(|r| {
                        let action = r.action.borrow();
                        (matches(&action)
                            && (action.allow_in_modal || self.active_modal().is_none())
                            && (action.live)())
                        .then(|| (usize::MAX, action.clone()))
                    }),
            );
        }
        actions
    }
    /// Resolves a typed action from focus through ancestors, then application
    /// registrations. Uses the handler's bound payload; invoke a CommandAction
    /// directly when a button/menu targets a particular action instance.
    pub fn dispatch_command<C: Command>(
        &self,
        runtime: &mut Runtime,
    ) -> Result<CommandStatus, UiError> {
        self.owner.dirty(runtime)?;
        if !self.is_prepared() || !self.active {
            return Ok(CommandStatus::Unhandled);
        }
        self.dispatch_command_id(runtime, CommandId::of::<C>())
    }
    /// Queries the current focused scope and application fallbacks. Preparation
    /// must have reconciled model changes; native activation does not erase focus.
    pub fn query_command<C: Command>(&self) -> Option<CommandInfo> {
        self.query_command_id(CommandId::of::<C>())
    }
    /// Queries an erased command identity without invoking its callback.
    pub fn query_command_id(&self, id: CommandId) -> Option<CommandInfo> {
        if !self.is_prepared() {
            return None;
        }
        let actions = self.resolve_command(|a| a.kind == id.0);
        let (_, action) = actions.first()?;
        let runtime = self.runtime.upgrade()?;
        let keymap = runtime.keymap.borrow();
        Some(action.info(keymap.active(id, |name| self.context_level(name).is_some())))
    }
    pub(crate) fn dispatch_command_id(
        &self,
        runtime: &mut Runtime,
        id: CommandId,
    ) -> Result<CommandStatus, UiError> {
        self.owner.dirty(runtime)?;
        if !self.is_prepared() {
            return Ok(CommandStatus::Unhandled);
        }
        for (_, action) in self.resolve_command(|a| a.kind == id.0) {
            let status = runtime.update(|cx| {
                cx.dispatch_mount = Some(self.owner.mount_id());
                invoke(&action, cx)
            })?;
            if status != CommandStatus::Unhandled {
                return Ok(status);
            }
        }
        Ok(CommandStatus::Unhandled)
    }
    /// Route distance from focus to the nearest key context called `name`.
    fn context_level(&self, name: &str) -> Option<usize> {
        let mut current = self.focused.or(self.root);
        let mut level = 0;
        while let Some(id) = current {
            let node = &self.nodes[&id];
            let context = node
                .element
                .input
                .as_ref()
                .and_then(|p| p.key_context.as_deref());
            if context == Some(name) && self.modal_allows(id) {
                return Some(level);
            }
            level += 1;
            current = node.parent;
        }
        None
    }
    /// Bindings that `test` accepts and that apply to the focus, best first. `test`
    /// tells complete bindings from the start of longer ones.
    fn matching(
        &self,
        keymap: &Installed,
        first: (&KeyboardKey, Modifiers),
        test: impl Fn(&crate::KeyBinding) -> Option<bool>,
    ) -> Vec<Match> {
        let mut found: Vec<_> = keymap
            .starting_with(first.0, first.1)
            .filter_map(|(index, binding)| {
                let complete = test(binding)?;
                let context = match &binding.context {
                    Some(name) => Some(self.context_level(name)?),
                    None => None,
                };
                let actions = self.resolve_command(|a| a.kind == binding.command.0);
                let handler = actions.first()?.0;
                Some(Match {
                    level: context.map_or(handler, |level| level.min(handler)),
                    everywhere: context.is_none(),
                    complete,
                    index,
                })
            })
            .collect();
        found.sort_unstable();
        found
    }
    /// The command a menu accelerator for this chord would have to run.
    #[cfg(all(
        feature = "native-menus",
        any(target_os = "macos", target_os = "windows")
    ))]
    pub(crate) fn shortcut_command(&self, shortcut: &Shortcut) -> Option<CommandId> {
        let runtime = self.runtime.upgrade()?;
        let keymap = runtime.keymap.borrow();
        let chords = shortcut.chords();
        let first = (&chords[0].key, chords[0].modifiers);
        let found = self.matching(&keymap, first, |b| {
            let bound = b.shortcut.chords();
            bound
                .starts_with(chords)
                .then_some(bound.len() == chords.len())
        });
        Some(keymap.keymap.bindings()[found.first()?.index].command)
    }
    /// Runs the first live command among `matches`.
    fn run_bindings(
        &mut self,
        runtime: &mut Runtime,
        keymap: &Installed,
        matches: &[Match],
        repeat: bool,
    ) -> Result<InputResult, UiError> {
        for found in matches.iter().filter(|m| m.complete) {
            let id = keymap.keymap.bindings()[found.index].command;
            for (_, action) in self.resolve_command(|a| a.kind == id.0) {
                if repeat && !action.repeat {
                    return Ok(CONSUMED);
                }
                let status = runtime.update(|cx| {
                    cx.dispatch_mount = Some(self.owner.mount_id());
                    invoke(&action, cx)
                })?;
                if status != CommandStatus::Unhandled {
                    return Ok(InputResult {
                        changed: status == CommandStatus::Handled,
                        default_prevented: true,
                    });
                }
            }
        }
        Ok(InputResult::default())
    }
    pub(super) fn command_key(
        &mut self,
        runtime: &mut Runtime,
        event: &KeyEvent,
    ) -> Result<InputResult, UiError> {
        if is_modifier(&event.key) {
            return Ok(InputResult::default());
        }
        let modified = event.modifiers.control || event.modifiers.alt || event.modifiers.meta;
        // Editing and confirming a composition belongs to the input method.
        if !modified && self.composing() {
            self.cancel_key_sequence();
            return Ok(InputResult::default());
        }
        let sequence = &self.input.keys.sequence;
        if sequence.as_ref().is_some_and(|s| s.focus != self.focused) {
            self.cancel_key_sequence();
        }
        let typed = match &self.input.keys.sequence {
            // The held key of the last chord is not the next one.
            Some(_) if event.repeat => return Ok(CONSUMED),
            Some(sequence) => sequence.chords.as_slice(),
            None => &[],
        };
        // Only a context on the text input itself can take the keys that type into it.
        let types = typed.is_empty()
            && !modified
            && matches!(event.key, KeyboardKey::Character(_) | KeyboardKey::Space)
            && self.accepts_text_input();
        let keymap = runtime.inner.keymap.borrow().clone();
        let first = typed
            .first()
            .map_or((&event.key, event.modifiers), |c| (&c.key, c.modifiers));
        let matches = self.matching(&keymap, first, |b| {
            let (start, rest) = b.shortcut.chords().split_at_checked(typed.len())?;
            let (next, rest) = rest.split_first()?;
            let taken = next.matches(event) && start == typed;
            let allowed = !types
                || b.context
                    .as_deref()
                    .is_some_and(|name| self.context_level(name) == Some(0));
            (taken && allowed).then_some(rest.is_empty())
        });
        if matches.first().is_some_and(|m| !m.complete) {
            if !event.repeat {
                let complete = matches.iter().any(|m| m.complete);
                self.extend_key_sequence(event, complete);
            }
            // A frame is needed to time the sequence.
            return Ok(InputResult {
                changed: !event.repeat,
                ..CONSUMED
            });
        }
        let ended = self.end_key_sequence();
        let mut result = self.run_bindings(runtime, &keymap, &matches, event.repeat)?;
        if let Some(sequence) = ended
            && !result.default_prevented
        {
            // A key that does not continue the sequence ends it. If the chords so
            // far were bound, that command runs and the key counts on its own.
            if !sequence.complete {
                return Ok(CONSUMED);
            }
            let changed = self.run_chords(runtime, &sequence.chords)?;
            result = self.command_key(runtime, event)?;
            result.changed |= changed;
        }
        Ok(result)
    }
    /// Runs the command bound to exactly these chords.
    fn run_chords(&mut self, runtime: &mut Runtime, chords: &[KeyChord]) -> Result<bool, UiError> {
        let keymap = runtime.inner.keymap.borrow().clone();
        let first = (&chords[0].key, chords[0].modifiers);
        let matches = self.matching(&keymap, first, |b| {
            (b.shortcut.chords() == chords).then_some(true)
        });
        Ok(self
            .run_bindings(runtime, &keymap, &matches, false)?
            .changed)
    }
    /// Whether an input method is composing in the focused input or text client.
    fn composing(&self) -> bool {
        self.client_composing()
            || self
                .focused
                .and_then(|id| self.nodes.get(&id))
                .and_then(|n| n.editor.as_ref())
                .is_some_and(|e| e.composition.is_some())
    }
    /// Whether a key sequence waits for its next chord.
    pub fn key_sequence_pending(&self) -> bool {
        self.input.keys.sequence.is_some()
    }
    fn extend_key_sequence(&mut self, event: &KeyEvent, complete: bool) {
        let old = self.input.keys.sequence.take();
        let mut sequence = old.unwrap_or_else(|| {
            let mut listeners = Vec::new();
            let mut current = self.focused.or(self.root);
            while let Some(id) = current {
                let node = &self.nodes[&id];
                listeners.extend(
                    node.element
                        .input
                        .as_ref()
                        .and_then(|p| p.key_sequence.clone()),
                );
                current = node.parent;
            }
            Box::new(Sequence {
                chords: Vec::new(),
                focus: self.focused,
                complete,
                deadline: None,
                listeners,
            })
        });
        sequence.chords.push(KeyChord {
            key: event.key.clone(),
            modifiers: event.modifiers,
        });
        sequence.complete = complete;
        sequence.deadline = None;
        let event = KeySequenceEvent {
            pending: Some(Shortcut::from_chords(sequence.chords.clone())),
        };
        self.input.keys.notify.extend(
            sequence
                .listeners
                .iter()
                .map(|l| (l.clone(), event.clone())),
        );
        self.input.keys.sequence = Some(sequence);
        if let Some(runtime) = self.runtime.upgrade() {
            // The last frame's time can be long past, so the next one sets the timeout.
            let owner = self.owner.mount_id();
            runtime.key_timeouts.borrow_mut().remove(&owner);
            runtime.frames.borrow_mut().0.insert(owner);
        }
    }
    /// Ends a pending sequence without running anything.
    pub(super) fn cancel_key_sequence(&mut self) {
        self.end_key_sequence();
    }
    /// Takes the pending sequence and queues its listeners.
    fn end_key_sequence(&mut self) -> Option<Box<Sequence>> {
        let sequence = self.input.keys.sequence.take()?;
        self.input.keys.notify.extend(
            sequence
                .listeners
                .iter()
                .map(|l| (l.clone(), KeySequenceEvent { pending: None })),
        );
        if let Some(runtime) = self.runtime.upgrade() {
            runtime
                .key_timeouts
                .borrow_mut()
                .remove(&self.owner.mount_id());
        }
        Some(sequence)
    }
    /// Sets a new sequence's timeout, or ends one that reached it.
    pub(super) fn advance_key_sequence(&mut self, runtime: &mut Runtime) -> Result<(), UiError> {
        let (now, in_frame) = self.frame_time();
        let focus = self.focused;
        let Some(sequence) = &mut self.input.keys.sequence else {
            return Ok(());
        };
        if sequence.focus != focus {
            self.cancel_key_sequence();
            return Ok(());
        }
        match sequence.deadline {
            None if in_frame => {
                let wait = if sequence.complete {
                    AMBIGUOUS_TIMEOUT
                } else {
                    SEQUENCE_TIMEOUT
                };
                let deadline = now.saturating_add(wait);
                sequence.deadline = Some(deadline);
                let mut timeouts = runtime.inner.key_timeouts.borrow_mut();
                timeouts.insert(self.owner.mount_id(), deadline);
            }
            Some(deadline) if now >= deadline => {
                let sequence = self.end_key_sequence().expect("pending sequence");
                if sequence.complete {
                    self.run_chords(runtime, &sequence.chords)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn flush_key_sequence(&mut self, runtime: &mut Runtime) -> Result<bool, UiError> {
        let mut changed = false;
        for (listener, event) in std::mem::take(&mut self.input.keys.notify) {
            changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
        }
        Ok(changed)
    }
}
/// The key did its work, or belongs to a sequence, and nothing else handles it.
const CONSUMED: InputResult = InputResult {
    changed: false,
    default_prevented: true,
};

#[cfg(any(feature = "native", all(feature = "web", target_arch = "wasm32")))]
impl Ui {
    pub(crate) fn native_command_info(&self, id: CommandId) -> Option<CommandInfo> {
        let mut info = self.declared_command_info(id)?;
        if self.key_sequence_pending() {
            // An accelerator would take the key that continues the sequence.
            info.shortcuts.clear();
        }
        Some(info)
    }
    pub(super) fn declared_command_info(&self, id: CommandId) -> Option<CommandInfo> {
        if let Some(info) = self.query_command_id(id) {
            return Some(info);
        }
        let text = self
            .focused
            .is_some_and(|id| self.enabled(id) && self.nodes[&id].editor.is_some());
        let editable = text
            && self.focused.is_some_and(|id| {
                matches!(
                    self.nodes[&id].element.kind,
                    ElementKind::TextInput {
                        read_only: false,
                        change: Some(_),
                        ..
                    }
                )
            });
        // A text input client takes the default Paste as committed text. Its own
        // command handlers, found above, provide copy, cut, undo and select all.
        let editable = editable || self.focused.is_some_and(|id| self.is_text_client(id));
        crate::commands::standard_info(
            id,
            true,
            crate::commands::StandardEditing {
                text,
                editable,
                selection: self.selected_text().is_some(),
                undo: self
                    .focused
                    .and_then(|id| self.nodes[&id].editor.as_ref())
                    .is_some_and(|e| e.info(!editable, false).can_undo),
                redo: self
                    .focused
                    .and_then(|id| self.nodes[&id].editor.as_ref())
                    .is_some_and(|e| e.info(!editable, false).can_redo),
            },
            self.active_modal().is_some(),
        )
    }
    pub(crate) fn native_text_input(
        &mut self,
        runtime: &mut Runtime,
        event: crate::TextInputEvent,
        measure: &mut impl crate::TextMeasure,
    ) -> Result<bool, UiError> {
        // A native menu may temporarily deactivate the native window; its remembered
        // logical focus is still the intended editing target. Do not call set_active:
        // doing so would cancel composition/capture merely to execute a menu item.
        let active = self.active;
        self.active = true;
        let result = self.text_input(runtime, event, measure);
        self.active = active;
        result
    }
}
