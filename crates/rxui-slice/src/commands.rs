//! Commands: what a menu item, a key and a button of a toolbar have in common.
use crate::{
    entity::{Cx, Entity},
    focus::KeyEvent,
    input::{Data, EventState, Named, On},
    record::{Bound, IntoText, OfView, Run, Setting, Site, Target, TextSource},
    refs::request_command,
    style::Look,
    tree::NONE,
    value::{Value, settle_values},
    view::{Element, Ui, kinds},
    window::Window,
    words::Out,
};
use std::{
    cell::{Cell, RefCell},
    fmt::{self, Write as _},
    rc::{Rc, Weak},
};

struct Inner {
    id: u32,
    name: Box<str>,
    shortcut: Value<Option<KeyEvent>>,
    is_enabled: Value<bool>,
    is_watched: Cell<bool>,
}
/// Something that the user can do, such as "Save", with a name and a key.
///
/// The application makes each command once and keeps it. A clone is another handle to the same
/// one. An element says with [`Element::on_command`] what the command does there. Menus, buttons
/// and keys only name the command, and the focus decides which element gets it.
///
/// ```
/// use rxui_slice::{Command, Key, TestUi, Ui, Value, View};
///
/// struct Editor {
///     save: Command,
///     is_changed: Value<bool>,
/// }
/// impl View for Editor {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.column()
///             .on_command_when(
///                 &self.save,
///                 |this| this.is_changed.get(),
///                 |this, _| this.is_changed.set(false),
///             )
///             .show(|ui| {
///                 ui.button("Save").command(&self.save);
///             });
///     }
/// }
/// let save = Command::new("Save").with_shortcut(Key::Char('s').with_command());
/// let mut t = TestUi::new(Editor { save, is_changed: Value::new(true) }, [400., 300.]);
/// t.settle();
/// assert!(!t.find("Save").is_disabled);
/// t.key(Key::Char('s').with_command());
/// assert!(t.find("Save").is_disabled);
/// ```
#[derive(Clone)]
pub struct Command(Rc<Inner>);
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Command").field(&self.0.name).finish()
    }
}
impl PartialEq for Command {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}
impl Eq for Command {}

thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(1) };
    /// Commands whose [`Command::is_enabled`] something has read.
    static WATCHED: RefCell<Vec<Weak<Inner>>> = const { RefCell::new(Vec::new()) };
    /// Whether there are such commands. Each frame asks, and this has no destructor to look after.
    static ANY: Cell<bool> = const { Cell::new(false) };
    /// The window that got the last key or press, or zero. Its focus decides for the menu of the
    /// application.
    static ACTIVE: Cell<u16> = const { Cell::new(0) };
}
/// The window whose focus decides, or zero before the first event.
pub(crate) fn active_window() -> u16 {
    ACTIVE.get()
}
fn has_watched() -> bool {
    ANY.get()
}

impl Command {
    /// Makes a command. `name` is for people, in menus and tooltips.
    pub fn new(name: impl Into<String>) -> Self {
        Self(Rc::new(Inner {
            id: NEXT.replace(NEXT.get() + 1),
            name: name.into().into(),
            shortcut: Value::new(None),
            is_enabled: Value::new(false),
            is_watched: Cell::new(false),
        }))
    }
    /// The key that runs it, such as `Key::Char('s').with_command()`.
    pub fn with_shortcut(self, shortcut: impl Into<KeyEvent>) -> Self {
        self.set_shortcut(Some(shortcut.into()));
        self
    }
    /// Its name.
    pub fn name(&self) -> &str {
        &self.0.name
    }
    /// The key that runs it. A binding or a part follows it. `to_string` gives the text for a
    /// menu.
    pub fn shortcut(&self) -> Option<KeyEvent> {
        self.0.shortcut.get()
    }
    /// Gives it another key, or none. This applies from the next key on, everywhere.
    pub fn set_shortcut(&self, shortcut: Option<KeyEvent>) {
        self.0.shortcut.set(shortcut);
    }
    /// Whether an element handles it now: one with [`Element::on_command`] around the focus. The
    /// window that the user used last decides.
    ///
    /// A binding or a part follows it. Before anything has read it, and outside of a frame, the
    /// answer can be older.
    pub fn is_enabled(&self) -> bool {
        if !self.0.is_watched.replace(true) {
            WATCHED.with_borrow_mut(|all| all.push(Rc::downgrade(&self.0)));
            ANY.set(true);
        }
        self.0.is_enabled.get()
    }
    /// The name with the key, such as "Save ⌘S", for a tooltip.
    pub fn hint(&self) -> impl IntoText + use<> {
        Hint(self.clone())
    }
    pub(crate) fn id(&self) -> u32 {
        self.0.id
    }
    /// Whether this key press means the command.
    fn is_key(&self, event: KeyEvent) -> bool {
        self.0
            .shortcut
            .with(|s| s.is_some_and(|s| s.is_same(event)))
    }
}
struct Hint(Command);
impl crate::seal::Sealed for Hint {}
impl IntoText for Hint {
    fn text(self) -> TextSource {
        TextSource::Bound(Rc::new(move |out: &mut Out| {
            let text = match self.0.shortcut() {
                Some(shortcut) => write!(out, "{} {shortcut}", self.0.name()),
                None => write!(out, "{}", self.0.name()),
            };
            text.expect("formatting a key works");
            Setting::Text
        }))
    }
}

/// A question or an order to the elements around the focus.
#[derive(Debug)]
pub(crate) struct Call {
    id: u32,
    runs: bool,
    /// What the closest element that knows the command said.
    is_enabled: Cell<Option<bool>>,
}

impl<V: 'static, K> Element<'_, Ui<'_, V>, K> {
    /// Runs `f` for a command while the focus is in this element. Without a focus, this has to be
    /// the outermost element of the view.
    ///
    /// The element closest to the focus gets the command, whether it comes from its shortcut or
    /// from [`Cx::run_command`]. A shortcut comes at the place of [`Element::on_key`]: an input with
    /// the focus uses its own keys first, and letters without Command or Control are text there.
    #[track_caller]
    pub fn on_command(
        self,
        command: &Command,
        f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        self.handle(command, None, f)
    }
    /// Like [`Self::on_command`], for a command that is disabled here while `condition` is false.
    /// It follows the values that it reads.
    ///
    /// A disabled command keeps its place: its key does nothing, and no element further outside
    /// gets it.
    #[track_caller]
    pub fn on_command_when(
        mut self,
        command: &Command,
        condition: impl Fn(&V) -> bool + 'static,
        f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let is_met = Rc::new(Cell::new(false));
        let (entity, result) = (self.view().clone(), is_met.clone());
        let run: Run = Rc::new(OfView {
            entity,
            f: move |view: &V, _: &mut Out| {
                result.set(condition(view));
                Setting::Nothing
            },
        });
        // Each command has a condition of its own.
        let bind = (Bound::View(run), Site::here(), Target::Nothing);
        self.node().binds.push(bind);
        self.handle(command, Some(is_met), f)
    }
    #[track_caller]
    fn handle(
        self,
        command: &Command,
        is_met: Option<Rc<Cell<bool>>>,
        f: impl Fn(&mut V, &mut Cx<'_, V>) + 'static,
    ) -> Self {
        let entity: Entity<V> = self.view().clone();
        let run = Rc::new(move |event: &EventState, runs: bool| {
            let is_enabled = is_met.as_ref().is_none_or(|is_met| is_met.get());
            if is_enabled && runs {
                entity.update_for(Some(event), |view, cx| f(view, cx));
            }
            event.stopped.set(true);
            event.prevented.set(true);
            is_enabled
        });
        let (by_key, known) = (run.clone(), command.clone());
        let id = command.id();
        self.listen(
            On::Key,
            false,
            Rc::new(move |event| {
                if known.is_key(event.key()) {
                    by_key(event, !event.key().repeat);
                }
            }),
        )
        .listen(
            On::Command,
            false,
            Rc::new(move |event| {
                let call = event.command();
                if call.id == id {
                    call.is_enabled.set(Some(run(event, call.runs)));
                }
            }),
        )
    }
}
impl<V: 'static> Element<'_, Ui<'_, V>, kinds::Button> {
    /// Makes this a button for a command, as in a toolbar. It runs the command, is disabled while
    /// nothing handles it, and its tooltip has the name and the key.
    ///
    /// A press does not take the focus, because the focus decides which element gets the command.
    #[track_caller]
    pub fn command(mut self, command: &Command) -> Self {
        self.node().style.look.focusable |= Look::KEEPS_FOCUS;
        let (runs, enabled) = (command.clone(), command.clone());
        self.on_click(move |_, cx| cx.run_command(&runs))
            .bind_disabled(move |_| !enabled.is_enabled())
            .tooltip(command.hint())
    }
}
impl<V: 'static> Cx<'_, V> {
    /// Runs a command after this listener, as its shortcut does. Nothing happens if no element
    /// around the focus handles it, or if it is disabled there.
    ///
    /// From a popup or a dialog, such as a menu or a list of all commands, it also goes to the
    /// elements around the former focus, which comes back when the popup closes.
    pub fn run_command(&mut self, command: &Command) {
        request_command(command.id());
    }
}

impl Window {
    /// Runs a command, for a menu of the system. Returns whether an element handled it.
    pub fn run_command(&mut self, command: &Command) -> bool {
        let ran = self.call_command(command.id(), true) == Some(true);
        self.run_requests();
        ran
    }
    /// Asks the elements around the focus about a command, or lets the closest one run it.
    pub(crate) fn call_command(&mut self, id: u32, runs: bool) -> Option<bool> {
        let event = EventState::new(Data::Command(Call {
            id,
            runs,
            is_enabled: Cell::new(None),
        }));
        for e in self.command_path() {
            if self.tree.is_live(e.0, e.1) && !self.tree.is_disabled(e.0) {
                self.dispatch_to(e, On::Command, &event);
                if event.stopped.get() {
                    break;
                }
            }
        }
        event.command().is_enabled.get()
    }
    /// The elements that can handle a command. From a popup, this goes on with those that had the
    /// focus before it opened, and then with those around the place where it was written.
    fn command_path(&mut self) -> Vec<Named> {
        let mut all = Vec::new();
        let mut path = self.key_path();
        let mut around = Vec::new();
        while let Some(popup) = path.first().map(|p| self.tree.popup_around(p.0)) {
            let popup = popup.and_then(|e| self.tree.popups.iter().find(|p| p.element == e));
            let Some(popup) = popup else { break };
            let end = path.iter().position(|p| p.0 == popup.element);
            all.extend(path.drain(..end.map_or(path.len(), |at| at + 1)));
            around.push(popup.holder);
            path.clone_from(&popup.before);
            path.retain(|p| self.tree.is_live(p.0, p.1));
        }
        all.extend(path);
        for holder in around {
            let parent = self.tree.links[holder as usize].parent;
            if parent != NONE {
                all.extend(self.tree.path(parent));
            }
        }
        all
    }
    /// This window got an event of the user, so its focus decides about commands from now on.
    pub(crate) fn make_active(&mut self) {
        if ACTIVE.replace(self.id) != self.id {
            self.note_commands();
        }
    }
    /// What handles commands can differ now.
    pub(crate) fn note_commands(&mut self) {
        self.commands_differ |= has_watched();
    }
    /// Finds out which commands are enabled, if something shows it.
    pub(crate) fn update_commands(&mut self) {
        self.commands_differ = false;
        if !has_watched() || ![0, self.id].contains(&ACTIVE.get()) {
            return;
        }
        let watched = WATCHED.with_borrow_mut(|all| {
            all.retain(|c| c.strong_count() > 0);
            ANY.set(!all.is_empty());
            all.iter().filter_map(Weak::upgrade).collect::<Vec<_>>()
        });
        for command in watched {
            let is_enabled = self.call_command(command.id, false) == Some(true);
            command.is_enabled.set(is_enabled);
        }
        settle_values();
        self.flush();
    }
    pub(crate) fn leave_commands(&self) {
        if ACTIVE.get() == self.id {
            ACTIVE.set(0);
        }
    }
}
