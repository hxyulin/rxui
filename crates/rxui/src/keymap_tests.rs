use crate::*;
use std::time::Duration;

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.len() as f32 * 7., 18.])
    }
}
struct Save;
impl Command for Save {}
struct SaveAll;
impl Command for SaveAll {}
struct Fold;
impl Command for Fold {}
struct Clear;
impl Command for Clear {}
struct Down;
impl Command for Down {}
struct Global;
impl Command for Global {}

/// Window commands around a terminal, a list, an editor and a plain text field.
#[derive(Default)]
struct Ide {
    ran: Vec<&'static str>,
    pending: Vec<Option<String>>,
    text: String,
    clear_disabled: bool,
    dialog: bool,
    views: std::cell::Cell<usize>,
}
impl View for Ide {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        self.views.set(self.views.get() + 1);
        let run = |name| move |s: &mut Self, _: &mut Context<'_, Self>| s.ran.push(name);
        macro_rules! command {
            ($c:ident, $name:literal) => {{
                let run = run($name);
                cx.command($c, move |s, _, cx| run(s, cx)).label($name)
            }};
        }
        let input = |key: &'static str| {
            text_input(self.text.clone())
                .key(key)
                .on_change(cx.listener(|s, e: &TextChangeEvent, _| s.text = e.value.clone()))
        };
        let save = command!(Save, "save");
        let mut root = column()
            .size(400., 300.)
            .on_command(save.clone())
            .on_command(command!(SaveAll, "save all"))
            .on_command(command!(Fold, "fold"))
            .on_command(command!(Down, "down"))
            .on_key_sequence(cx.listener(|s, e: &KeySequenceEvent, _| {
                s.pending.push(e.pending.as_ref().map(|p| p.format(false)))
            }))
            .child(menu_button(cx, button("Menu").key("actions"), || {
                Menu::new("Menu").item(&save)
            }))
            .child(
                column()
                    .key("terminal")
                    .key_context("terminal")
                    .focusable(true)
                    .on_command(command!(Clear, "clear").enabled(!self.clear_disabled))
                    .child(button("Inner").key("inner")),
            )
            .child(
                column()
                    .key_context("list")
                    .child(button("Row").key("row"))
                    .child(input("filter")),
            )
            .child(input("editor").key_context("vim"))
            .child(input("field"));
        if self.dialog {
            root = root.child(modal(button("OK").key("ok")).key("dialog"));
        }
        root
    }
}
/// A character with Control held.
fn ctrl(c: &str) -> Shortcut {
    Shortcut::new(
        KeyboardKey::Character(c.into()),
        Modifiers {
            control: true,
            ..Default::default()
        },
    )
}
fn plain(c: &str) -> Shortcut {
    Shortcut::new(KeyboardKey::Character(c.into()), Modifiers::default())
}
struct Harness {
    r: Runtime,
    e: Entity<Ide>,
    ui: Ui<Ide>,
}
impl Harness {
    fn new(keymap: Keymap) -> Self {
        let mut r = Runtime::new();
        let e = r.update(|cx| {
            cx.set_keymap(keymap);
            cx.new(|_| Ide::default())
        });
        let ui = Ui::new(&mut r, e.clone()).unwrap();
        let mut h = Self { r, e, ui };
        h.prepare();
        h
    }
    fn prepare(&mut self) {
        self.ui
            .prepare(&mut self.r, [400., 300.], &mut Measure)
            .unwrap();
    }
    fn frame(&mut self, millis: u64) {
        self.r.begin_frame(Duration::from_millis(millis));
        self.prepare();
    }
    fn focus(&mut self, key: &str) {
        let id = self.id(key);
        self.ui.focus(id);
        self.prepare();
    }
    fn id(&self, key: &str) -> ElementId {
        let key = Key::from(key);
        self.ui.elements().find(|e| e.key == Some(&key)).unwrap().id
    }
    /// Presses each chord; returns whether the last one was consumed.
    fn press(&mut self, shortcut: Shortcut) -> bool {
        let mut consumed = false;
        for chord in shortcut.chords() {
            consumed = self.event(chord, false);
        }
        consumed
    }
    fn event(&mut self, chord: &KeyChord, repeat: bool) -> bool {
        let event = KeyEvent {
            key: chord.key.clone(),
            physical_key: Default::default(),
            pressed: true,
            repeat,
            modifiers: chord.modifiers,
        };
        let result = self.ui.key(&mut self.r, event).unwrap();
        self.prepare();
        result.default_prevented
    }
    fn ran(&mut self) -> Vec<&'static str> {
        self.r
            .update(|cx| self.e.update(cx, |s, _| std::mem::take(&mut s.ran)))
    }
    fn pending(&mut self) -> Vec<Option<String>> {
        self.r
            .update(|cx| self.e.update(cx, |s, _| std::mem::take(&mut s.pending)))
    }
}
fn some(text: &str) -> Option<String> {
    Some(text.into())
}
/// Save on Ctrl+S, Save all on Ctrl+K Ctrl+S.
fn sequences() -> Keymap {
    Keymap::new()
        .bind::<Save>(ctrl("s"))
        .bind::<SaveAll>(ctrl("k").then(ctrl("s")))
}

#[test]
fn sequences_run_their_command_and_report_pending_chords() {
    let mut h = Harness::new(sequences());
    assert!(h.press(ctrl("s")));
    assert_eq!(h.ran(), ["save"]);
    assert!(h.pending().is_empty());

    assert!(h.press(ctrl("k")));
    assert!(h.ui.key_sequence_pending());
    assert_eq!(h.pending(), [some("Ctrl+K")]);
    assert!(h.ran().is_empty());
    // Bare modifiers and the held first key do not end the sequence.
    h.event(
        &KeyChord {
            key: KeyboardKey::Control,
            modifiers: Modifiers::default(),
        },
        false,
    );
    assert!(h.event(&ctrl("k").chords()[0].clone(), true));
    assert!(h.ui.key_sequence_pending());
    assert!(h.press(ctrl("s")));
    assert_eq!(h.ran(), ["save all"]);
    assert_eq!(h.pending(), [None]);
    assert!(!h.ui.key_sequence_pending());
}

#[test]
fn a_key_that_does_not_match_ends_the_sequence_and_is_consumed() {
    let mut h = Harness::new(sequences().bind::<Fold>(ctrl("f")));
    h.focus("field");
    for key in [
        ctrl("f"),
        plain("x"),
        Shortcut::new(KeyboardKey::Escape, Modifiers::default()),
    ] {
        h.press(ctrl("k"));
        assert!(h.press(key));
        assert!(!h.ui.key_sequence_pending());
    }
    assert!(h.ran().is_empty());
    assert_eq!(h.pending().len(), 6);
    // The next key starts afresh.
    h.press(ctrl("f"));
    assert_eq!(h.ran(), ["fold"]);
}

#[test]
fn a_bound_prefix_runs_after_a_wait_or_when_the_next_key_does_not_match() {
    let mut h = Harness::new(sequences().bind::<Fold>(ctrl("k")));
    h.frame(1_000);
    h.press(ctrl("k"));
    assert!(h.ran().is_empty());
    // The first frame after the key starts the wait, however old the last one was.
    h.frame(60_000);
    assert_eq!(h.r.next_wakeup(), Some(Duration::from_millis(61_000)));
    assert_eq!(h.ui.next_wakeup(&h.r), h.r.next_wakeup());
    h.frame(60_900);
    assert!(h.ran().is_empty());
    h.frame(61_000);
    assert_eq!(h.ran(), ["fold"]);
    assert_eq!(h.pending(), [some("Ctrl+K"), None]);
    h.prepare();
    assert_eq!(h.r.next_wakeup(), None);

    // A key that does not continue the sequence runs Fold first, then counts itself.
    h.press(ctrl("k"));
    h.press(ctrl("s").shift());
    assert_eq!(h.ran(), ["fold"]);
    h.press(ctrl("k"));
    h.press(ctrl("k").then(ctrl("s")));
    assert_eq!(h.ran(), ["fold", "save all"]);
}

#[test]
fn an_unbound_prefix_times_out_without_running_anything() {
    let mut h = Harness::new(sequences());
    h.frame(1_000);
    h.press(ctrl("k"));
    h.frame(2_000);
    assert_eq!(h.r.next_wakeup(), Some(Duration::from_millis(7_000)));
    h.frame(7_000);
    assert!(!h.ui.key_sequence_pending());
    assert_eq!(h.pending(), [some("Ctrl+K"), None]);
    h.press(ctrl("s"));
    assert_eq!(h.ran(), ["save"]);
    // Ending a sequence early also ends its timer.
    h.press(ctrl("k"));
    h.frame(8_000);
    assert!(h.r.next_wakeup().is_some());
    h.press(ctrl("s"));
    assert_eq!(h.r.next_wakeup(), None);
    h.frame(8_100);
    assert!(!h.r.animation_frame_requested());
}

#[test]
fn focus_changes_presses_and_deactivation_drop_the_sequence() {
    let mut h = Harness::new(sequences().bind::<Fold>(ctrl("k")));
    h.focus("row");
    h.press(ctrl("k"));
    h.focus("field");
    assert!(!h.ui.key_sequence_pending());
    h.press(ctrl("k"));
    h.ui.set_active(false);
    h.prepare();
    h.ui.set_active(true);
    h.prepare();
    assert!(!h.ui.key_sequence_pending());
    h.press(ctrl("k"));
    h.ui.pointer(&mut h.r, PointerEvent::Pressed([399., 299.]))
        .unwrap();
    h.prepare();
    assert!(!h.ui.key_sequence_pending());
    assert!(h.ran().is_empty());
    assert_eq!(h.pending().iter().filter(|p| p.is_none()).count(), 3);
}

#[test]
fn the_context_or_handler_nearest_to_focus_wins() {
    let keymap = sequences()
        .bind::<Fold>(ctrl("l"))
        .bind_in::<Down>("list", ctrl("l"))
        .bind_in::<Clear>("terminal", ctrl("k"));
    let mut h = Harness::new(keymap);
    // Without focus, only bindings for everywhere apply.
    h.press(ctrl("l"));
    h.focus("row");
    h.press(ctrl("l"));
    assert_eq!(h.ran(), ["fold", "down"]);
    // The terminal's chord hides the window's sequence, so it runs at once.
    h.focus("inner");
    h.press(ctrl("k"));
    assert!(!h.ui.key_sequence_pending());
    assert_eq!(h.ran(), ["clear"]);
    // A disabled command still hides it.
    h.r.update(|cx| h.e.update(cx, |s, _| s.clear_disabled = true));
    h.prepare();
    assert!(h.press(ctrl("k")));
    assert!(!h.ui.key_sequence_pending());
    assert!(h.ran().is_empty());
    // A binding whose command has no handler here does not take the key.
    let mut h = Harness::new(Keymap::new().bind::<Clear>(ctrl("k")));
    h.focus("row");
    assert!(!h.press(ctrl("k")));
}

#[test]
fn handlers_nearer_than_a_context_win_and_modals_hide_outer_contexts() {
    let keymap = Keymap::new()
        .bind::<Clear>(ctrl("l"))
        .bind_in::<Global>("terminal", ctrl("g"));
    let mut h = Harness::new(keymap);
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = calls.clone();
    let _registration = h.r.update(|cx| {
        let action = cx.command(Global, move |_, _| count.set(count.get() + 1));
        cx.register_command(&action.allow_in_modal(true))
    });
    h.focus("inner");
    h.press(ctrl("l"));
    assert_eq!(h.ran(), ["clear"]);
    // A context can give a key to an application command.
    h.press(ctrl("g"));
    assert_eq!(calls.get(), 1);
    h.r.update(|cx| h.e.update(cx, |s, _| s.dialog = true));
    h.prepare();
    assert_eq!(h.ui.focused_element(), Some(h.id("ok")));
    assert!(!h.press(ctrl("g")));
    assert!(!h.press(ctrl("l")));
}

#[test]
fn typing_goes_to_text_inputs_unless_the_input_is_the_context() {
    let keymap = Keymap::new()
        .bind::<Fold>(plain("z"))
        .bind_in::<Down>("list", plain("j"))
        .bind_in::<SaveAll>("vim", plain("g").then(plain("g")))
        .bind::<Save>(ctrl("k").then(plain("s")));
    let mut h = Harness::new(keymap);
    h.focus("row");
    assert!(h.press(plain("z")));
    assert!(h.press(plain("j")));
    assert_eq!(h.ran(), ["fold", "down"]);
    // The same keys type into the list's filter and the plain field.
    for key in ["filter", "field"] {
        h.focus(key);
        assert!(!h.press(plain("z")));
        assert!(!h.press(plain("j")));
    }
    // An editor that is itself the context handles its own plain keys.
    h.focus("editor");
    assert!(h.press(plain("g").then(plain("g"))));
    assert_eq!(h.ran(), ["save all"]);
    // Later chords of a sequence never type.
    h.focus("field");
    assert!(h.press(ctrl("k").then(plain("s"))));
    assert_eq!(h.ran(), ["save"]);
}

#[test]
fn composition_keeps_its_keys_and_ends_a_sequence() {
    let enter = Shortcut::new(KeyboardKey::Enter, Modifiers::default());
    let mut h = Harness::new(sequences().bind::<Fold>(enter.clone()));
    h.focus("field");
    h.press(ctrl("k"));
    let preedit = |h: &mut Harness, text: &str| {
        let event = TextInputEvent::Preedit {
            text: text.into(),
            cursor: None,
        };
        h.ui.text_input(&mut h.r, event, &mut Measure).unwrap();
        h.prepare();
    };
    preedit(&mut h, "か");
    assert!(!h.ui.key_sequence_pending());
    // Enter confirms the composition; a chord with a modifier is still a shortcut.
    assert!(!h.press(enter.clone()));
    h.press(ctrl("s"));
    assert_eq!(h.ran(), ["save"]);
    h.ui.text_input(&mut h.r, TextInputEvent::Commit("か".into()), &mut Measure)
        .unwrap();
    h.prepare();
    assert!(h.press(enter));
    assert_eq!(h.ran(), ["fold"]);
}

#[test]
fn rebinding_applies_at_once_and_updates_menus() {
    let mut h = Harness::new(sequences());
    h.focus("actions");
    h.press(Shortcut::new(KeyboardKey::Enter, Modifiers::default()));
    let shown = |h: &Harness| {
        let mut nodes = h.ui.elements().filter_map(|e| h.ui.semantic_node(e.id));
        let item = nodes.find(|n| n.role == SemanticRole::MenuItem).unwrap();
        item.keyboard_shortcut.map(str::to_owned)
    };
    assert_eq!(shown(&h), Some(ctrl("s").label()));
    let views = h.r.update(|cx| h.e.read(cx).views.get());
    h.r.update(|cx| {
        // An equal keymap changes nothing.
        cx.set_keymap(cx.keymap());
        cx.set_keymap(sequences());
    });
    h.prepare();
    assert_eq!(h.r.update(|cx| h.e.read(cx).views.get()), views);
    h.r.update(|cx| {
        let keymap = cx
            .keymap()
            .unbind(CommandId::of::<Save>())
            .with(KeyBinding {
                shortcut: ctrl("k").then(ctrl("w")),
                command: CommandId::of::<Save>(),
                context: None,
            });
        cx.set_keymap(keymap);
    });
    h.prepare();
    assert_eq!(shown(&h), Some(ctrl("k").then(ctrl("w")).label()));
    assert_eq!(
        h.ui.query_command::<Save>().unwrap().shortcuts,
        [ctrl("k").then(ctrl("w"))]
    );
    h.press(Shortcut::new(KeyboardKey::Escape, Modifiers::default()));
    assert!(!h.press(ctrl("s")));
    h.press(ctrl("k").then(ctrl("w")));
    assert_eq!(h.ran(), ["save"]);
}

#[test]
fn binding_a_shortcut_again_replaces_its_command_per_context() {
    let keymap = Keymap::new()
        .bind::<Save>(ctrl("S"))
        .bind_in::<Fold>("list", ctrl("s"))
        .bind::<SaveAll>(ctrl("s"));
    assert_eq!(keymap.bindings().len(), 2);
    assert_eq!(keymap.shortcut(CommandId::of::<Save>()), None);
    assert_eq!(
        keymap.shortcut(CommandId::of::<SaveAll>()),
        Some(&ctrl("s"))
    );
    // Active contexts come first in a query.
    let keymap = keymap.bind_in::<SaveAll>("terminal", ctrl("t"));
    let mut h = Harness::new(keymap);
    let shortcuts = |h: &Harness| h.ui.query_command::<SaveAll>().unwrap().shortcuts;
    assert_eq!(shortcuts(&h), [ctrl("s")]);
    h.focus("terminal");
    assert_eq!(shortcuts(&h), [ctrl("t"), ctrl("s")]);
}

#[cfg(all(
    feature = "native-menus",
    any(target_os = "macos", target_os = "windows")
))]
#[test]
fn menu_accelerators_yield_to_sequences_and_nearer_bindings() {
    let mut h = Harness::new(sequences().bind_in::<Fold>("list", ctrl("s")));
    let save = CommandId::of::<Save>();
    assert_eq!(h.ui.shortcut_command(&ctrl("s")), Some(save));
    // A menu item for Ctrl+K would take the first key of the sequence.
    assert_eq!(
        h.ui.shortcut_command(&ctrl("k")),
        Some(CommandId::of::<SaveAll>())
    );
    h.focus("row");
    assert_eq!(
        h.ui.shortcut_command(&ctrl("s")),
        Some(CommandId::of::<Fold>())
    );
    assert_eq!(
        h.ui.native_command_info(save).unwrap().shortcuts,
        [ctrl("s")]
    );
    h.press(ctrl("k"));
    assert!(h.ui.native_command_info(save).unwrap().shortcuts.is_empty());
}
