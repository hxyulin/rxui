//! Menus shown in the window: the menu bar, menu buttons, context menus and
//! application-controlled popups. All four show one [`Menu`] through [`MenuPopover`].
//!
//! One surface holds the focus for the menu and its submenus. The highlight is a
//! path with one entry per open menu, so a submenu is open while the path is longer
//! than its parent's entry.
use super::{callback, hover_card::wrap, local, part, select::TypeAhead, separator};
use crate::commands::{MenuMark, invoke};
use crate::menus::{Entry, Run, shown_shortcut};
use crate::{
    AccessError, AccessibilityHandle, AnchorHandle, AppContext, Bounds, ClickEvent, CommandId,
    CommandInfo, DismissEvent, DismissReason, Dispatch, Element, Entity, FocusEvent, HoverEvent,
    Icon, IntoElement, Key, KeyInput, KeyboardKey, Listener, Menu, MenuBar, Overlay, OverlayAnchor,
    PointerButton, PointerInput, PopoverPlacement, SemanticAction, SemanticRole, TextRole,
    ThemeColor, ViewContext, column, label, popover, row,
};
use std::{cell::Cell, collections::HashMap, rc::Rc, time::Duration};
use taffy::prelude::{AlignItems, length};

/// Time the pointer may rest on another item on its way into an open submenu.
const AIM_DELAY: Duration = Duration::from_millis(300);
/// Padding around the items of a menu.
const INSET: f32 = 4.;

/// Highlight of one open menu.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Lit {
    #[default]
    None,
    /// The first item that can be chosen once the live commands are known.
    First,
    At(usize),
}
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Below a title of the bar, or below the menu's button.
    Title(usize),
    /// At a point of the window.
    Point([f32; 2]),
}
/// Placement-local state of one menu surface.
#[derive(Default)]
pub(crate) struct MenuState {
    open: Option<Place>,
    path: Vec<Lit>,
    /// A highlight that waits while the pointer heads for the open submenu, and the
    /// first frame time that saw it.
    pending: Option<(Vec<Lit>, Cell<Option<Duration>>)>,
    pointer: Option<[f32; 2]>,
    typed: TypeAhead,
    live: HashMap<CommandId, CommandInfo>,
}
impl MenuState {
    fn set_path(&mut self, path: Vec<Lit>) {
        self.path = path;
        self.pending = None;
    }
    /// The highlight to show. While one waits, this requests an evaluation at its
    /// deadline; otherwise it requests nothing.
    fn shown_path<T>(&self, cx: &ViewContext<'_, T>) -> Vec<Lit> {
        if let Some((path, since)) = &self.pending {
            let now = cx.frame_time();
            if since.get().is_none() && !cx.frame_fresh() {
                cx.request_animation_frame();
            } else {
                let start = since.get().unwrap_or(now);
                since.set(Some(start));
                let deadline = start.saturating_add(AIM_DELAY);
                if now >= deadline {
                    return path.clone();
                }
                cx.request_wakeup_at(deadline);
            }
        }
        if self.path.is_empty() {
            vec![Lit::None]
        } else {
            self.path.clone()
        }
    }
}
fn update(
    state: &Entity<MenuState>,
    cx: &mut AppContext<'_>,
    f: impl FnOnce(&mut MenuState),
) -> Result<Dispatch, AccessError> {
    state.try_update(cx, |s, _| {
        f(s);
        Dispatch::Handled
    })
}
fn close(state: &Entity<MenuState>, cx: &mut AppContext<'_>) -> Result<Dispatch, AccessError> {
    update(state, cx, |s| *s = MenuState::default())
}
fn open(
    state: &Entity<MenuState>,
    cx: &mut AppContext<'_>,
    place: Place,
    lit: Lit,
) -> Result<Dispatch, AccessError> {
    update(state, cx, |s| {
        s.open = Some(place);
        s.set_path(vec![lit]);
    })
}

/// What the `Ui` needs to know about the open menu that holds focus.
pub(crate) struct OpenMenu {
    /// Commands it shows, in every submenu.
    pub commands: Vec<CommandId>,
    /// Their state as shown.
    pub live: HashMap<CommandId, CommandInfo>,
    pub update: Listener<HashMap<CommandId, CommandInfo>>,
    /// Commands resolve from the menu's owner unless the focus was inside it.
    pub contextual: bool,
}

struct Row {
    info: CommandInfo,
    icon: Option<Icon>,
    danger: bool,
    act: Act,
}
enum Act {
    Run(Run),
    Submenu(Rc<Menu>),
}
enum Line {
    Row(Box<Row>),
    Separator,
    Section(String),
}
fn lines(menu: &Menu, live: &HashMap<CommandId, CommandInfo>) -> Vec<Line> {
    let line = |entry: &Entry| match entry {
        Entry::Item(item) => Line::Row(Box::new(Row {
            info: item.info(live),
            icon: item.icon.clone(),
            danger: item.danger,
            act: Act::Run(item.run.clone()),
        })),
        Entry::Submenu(menu) => Line::Row(Box::new(Row {
            info: CommandInfo {
                label: menu.title.clone(),
                enabled: !menu.entries(false).is_empty(),
                shortcuts: Vec::new(),
                mark: None,
            },
            icon: None,
            danger: false,
            act: Act::Submenu(menu.clone()),
        })),
        Entry::Section(title) => Line::Section(title.clone()),
        Entry::Separator | Entry::Role(_) => Line::Separator,
    };
    menu.entries(false).into_iter().map(line).collect()
}

/// One menu of the open path.
struct Level {
    title: String,
    lines: Vec<Line>,
    lit: Option<usize>,
    /// Window bounds of the submenu open from this menu.
    submenu: Rc<Cell<Bounds>>,
}
impl Level {
    /// The item at `index`, if it can be chosen.
    fn row(&self, index: usize) -> Option<&Row> {
        match self.lines.get(index)? {
            Line::Row(row) if row.info.enabled => Some(row),
            _ => None,
        }
    }
    /// The next item that can be chosen, wrapping. Without `from`, the first or last.
    fn step(&self, from: Option<usize>, forward: bool) -> Option<usize> {
        let n = self.lines.len();
        (1..=n)
            .map(|offset| match (from, forward) {
                (Some(from), true) => (from + offset) % n,
                (Some(from), false) => (from + n - offset) % n,
                (None, true) => offset - 1,
                (None, false) => n - offset,
            })
            .find(|i| self.row(*i).is_some())
    }
}

/// The open menus as shown, shared by their listeners.
struct Shown {
    state: Entity<MenuState>,
    levels: Vec<Level>,
    dismiss: Option<Listener<DismissEvent>>,
    /// This menu's index in a bar and the number of menus there.
    bar: Option<(usize, usize)>,
}
impl Shown {
    fn new(
        state: Entity<MenuState>,
        menu: &Menu,
        path: Vec<Lit>,
        live: &HashMap<CommandId, CommandInfo>,
        dismiss: Option<Listener<DismissEvent>>,
        bar: Option<(usize, usize)>,
    ) -> Self {
        let mut levels = Vec::new();
        let mut push = |menu: &Menu, lit| {
            let mut level = Level {
                title: menu.title.clone(),
                lines: lines(menu, live),
                lit: None,
                submenu: Rc::default(),
            };
            level.lit = match lit {
                Lit::None => None,
                Lit::First => level.step(None, true),
                Lit::At(index) => level.row(index).map(|_| index),
            };
            let row = level.lit.and_then(|index| level.row(index));
            let submenu = row.and_then(|row| match &row.act {
                Act::Submenu(menu) => Some(menu.clone()),
                Act::Run(_) => None,
            });
            levels.push(level);
            submenu
        };
        let mut path = path.into_iter();
        let mut submenu = push(menu, path.next().unwrap_or_default());
        while let (Some(menu), Some(lit)) = (submenu.take(), path.next()) {
            submenu = push(&menu, lit);
        }
        Self {
            state,
            levels,
            dismiss,
            bar,
        }
    }
    /// The path that highlights `lit` in the menu at `level` and closes its submenus.
    fn path(&self, level: usize, lit: Option<usize>) -> Vec<Lit> {
        let shown = |lit: Option<usize>| lit.map_or(Lit::None, Lit::At);
        let parents = self.levels[..level].iter().map(|l| shown(l.lit));
        parents.chain([shown(lit)]).collect()
    }
    fn show(&self, path: Vec<Lit>, cx: &mut AppContext<'_>) -> Result<Dispatch, AccessError> {
        update(&self.state, cx, |s| s.set_path(path))
    }
    fn close(
        &self,
        reason: DismissReason,
        cx: &mut AppContext<'_>,
    ) -> Result<Dispatch, AccessError> {
        close(&self.state, cx)?;
        super::propose(self.dismiss.as_ref(), &DismissEvent { reason }, cx)?;
        Ok(Dispatch::Handled)
    }
    /// Opens the item's submenu, or closes the menu and runs the item.
    fn activate(
        &self,
        level: usize,
        index: usize,
        cx: &mut AppContext<'_>,
    ) -> Result<Dispatch, AccessError> {
        let Some(row) = self.levels[level].row(index) else {
            return Ok(Dispatch::Unchanged);
        };
        let run = match &row.act {
            Act::Submenu(_) => {
                let mut path = self.path(level, Some(index));
                path.push(Lit::First);
                return self.show(path, cx);
            }
            Act::Run(run) => run,
        };
        self.close(DismissReason::Selected, cx)?;
        match run {
            Run::Nothing => {}
            // The Ui resolves it, with focus back where the menu took it from.
            Run::Live(id) => cx.runtime.menu_command.set(Some(*id)),
            Run::Action(action) => {
                invoke(action, cx)?;
            }
            Run::Click(listener) => {
                listener.dispatch(&ClickEvent, cx)?;
            }
        }
        Ok(Dispatch::Handled)
    }
    fn key(&self, input: &KeyInput, cx: &mut AppContext<'_>) -> Result<Dispatch, AccessError> {
        let m = input.event.modifiers;
        if m.control
            || m.alt
            || m.meta
            || matches!(input.event.key, KeyboardKey::Function(_) | KeyboardKey::Alt)
        {
            return Ok(Dispatch::Unchanged);
        }
        // Whatever is behind the menu does not see its keys.
        input.prevent_default();
        input.stop_propagation();
        // A submenu the pointer opened has no highlight until a key enters it.
        let level = self.levels.iter().rposition(|l| l.lit.is_some());
        let level = level.unwrap_or(0);
        let open = &self.levels[level];
        let row = open.lit.and_then(|i| Some((i, open.row(i)?)));
        let to_menu = |forward: bool, cx: &mut AppContext<'_>| match self.bar {
            Some((index, count)) => {
                let next = if forward {
                    index + 1
                } else {
                    index + count - 1
                };
                self::open(&self.state, cx, Place::Title(next % count), Lit::First)
            }
            None => Ok(Dispatch::Unchanged),
        };
        let next = match &input.event.key {
            KeyboardKey::ArrowDown => open.step(open.lit, true),
            KeyboardKey::ArrowUp => open.step(open.lit, false),
            KeyboardKey::Home => open.step(None, true),
            KeyboardKey::End => open.step(None, false),
            KeyboardKey::ArrowRight => {
                return match row {
                    Some((index, row)) if matches!(row.act, Act::Submenu(_)) => {
                        self.activate(level, index, cx)
                    }
                    _ => to_menu(true, cx),
                };
            }
            KeyboardKey::ArrowLeft | KeyboardKey::Escape if self.levels.len() > 1 => {
                let parent = self.levels.len() - 2;
                return self.show(self.path(parent, self.levels[parent].lit), cx);
            }
            KeyboardKey::ArrowLeft => return to_menu(false, cx),
            KeyboardKey::Escape => return self.close(DismissReason::Escape, cx),
            KeyboardKey::Enter | KeyboardKey::Space => {
                return match row {
                    Some((index, _)) if !input.event.repeat => self.activate(level, index, cx),
                    _ => Ok(Dispatch::Unchanged),
                };
            }
            KeyboardKey::Character(text) if !text.trim().is_empty() => {
                self.state.try_update(cx, |s, cx| {
                    cx.unchanged();
                    s.typed.find(open.lit, text, open.lines.len(), |i, prefix| {
                        let row = open.row(i);
                        row.is_some_and(|r| r.info.label.to_lowercase().starts_with(prefix))
                    })
                })?
            }
            _ => None,
        };
        match next {
            Some(next) => self.show(self.path(level, Some(next)), cx),
            None => Ok(Dispatch::Unchanged),
        }
    }
    /// The pointer moved over a line of the menu at `level`.
    fn pointer(
        &self,
        level: usize,
        index: usize,
        position: [f32; 2],
        cx: &mut AppContext<'_>,
    ) -> Result<Dispatch, AccessError> {
        let shown = &self.levels[level];
        let row = shown.row(index);
        let mut path = self.path(level, row.map(|_| index));
        if row.is_some_and(|row| matches!(row.act, Act::Submenu(_))) {
            path.push(Lit::None);
        }
        let submenu = (self.levels.len() > level + 1).then(|| shown.submenu.get());
        let here = shown.lit == Some(index) && submenu.is_some();
        self.state.try_update(cx, |s, cx| {
            let from = s.pointer.replace(position);
            if here {
                // Back on the item whose submenu is open.
                if s.pending.take().is_none() {
                    cx.unchanged();
                    return Dispatch::Unchanged;
                }
                return Dispatch::Handled;
            }
            if s.path == path && s.pending.is_none() {
                cx.unchanged();
                return Dispatch::Unchanged;
            }
            let aiming = submenu
                .zip(from)
                .is_some_and(|(b, f)| heads_for(f, position, b));
            if !aiming {
                s.set_path(path);
            } else if s.pending.as_ref().is_some_and(|(p, _)| *p == path) {
                cx.unchanged();
                return Dispatch::Unchanged;
            } else {
                s.pending = Some((path, Cell::new(None)));
            }
            Dispatch::Handled
        })
    }
}
/// Whether a move stays inside the triangle between its start and the near side of
/// an open submenu, so crossing other items on the way there does not close it.
fn heads_for(from: [f32; 2], to: [f32; 2], submenu: Bounds) -> bool {
    let near = if submenu.x + submenu.width / 2. > from[0] {
        submenu.x
    } else {
        submenu.x + submenu.width
    };
    let (moved, distance) = (to[0] - from[0], near - from[0]);
    if moved == 0. || moved.signum() != distance.signum() || moved.abs() > distance.abs() {
        return false;
    }
    // Where this direction meets the submenu's side.
    let y = from[1] + (to[1] - from[1]) * distance / moved;
    y >= submenu.y - INSET && y <= submenu.y + submenu.height + INSET
}

fn mark(row: &Row) -> Option<Element> {
    let color = match (row.info.enabled, row.danger) {
        (false, _) => ThemeColor::TextDisabled,
        (true, true) => ThemeColor::Danger,
        (true, false) => ThemeColor::Text,
    };
    match row.info.mark {
        Some(MenuMark::Check(true)) => Some(crate::icon(Icon::CHECK)),
        Some(MenuMark::Radio(true)) => Some(
            crate::icons::icon_space()
                .align_items(AlignItems::CENTER)
                .justify_content(taffy::JustifyContent::CENTER)
                .child(part(crate::row(), super::Part::RadioDot).background(color)),
        ),
        Some(MenuMark::Check(false) | MenuMark::Radio(false)) => None,
        None => row.icon.clone().map(crate::icon),
    }
}
/// The menu at `level` with its open submenu.
fn surface(
    shown: &Rc<Shown>,
    level: usize,
    anchor: OverlayAnchor,
    active: &AccessibilityHandle,
    handle: AccessibilityHandle,
) -> Overlay {
    let open = &shown.levels[level];
    let deepest = shown.levels.iter().rposition(|l| l.lit.is_some());
    let has_submenu = shown.levels.len() > level + 1;
    let (row_anchor, submenu_handle) = (AnchorHandle::new(), AccessibilityHandle::new());
    // Captions align past the marks and icons of any item.
    let column_shown = open.lines.iter().any(
        |line| matches!(line, Line::Row(row) if row.icon.is_some() || row.info.mark.is_some()),
    );
    let mut list = column().gap(1.).fill_width();
    for (index, line) in open.lines.iter().enumerate() {
        let item = match line {
            Line::Separator => separator().horizontal().margin_y(4.).into_element(),
            Line::Section(title) => label(title.as_str())
                .text_role(TextRole::Caption)
                .color(ThemeColor::TextMuted)
                .padding_x(8.)
                .padding_y(4.),
            Line::Row(item) => {
                let lit = open.lit == Some(index);
                let mut element = item_row(item, lit, column_shown);
                if lit && deepest == Some(level) {
                    element = element.accessibility_handle(active.clone());
                }
                if matches!(item.act, Act::Submenu(_)) {
                    element = element.accessibility_expanded(lit && has_submenu);
                }
                if lit && has_submenu {
                    element = element
                        .anchor_handle(row_anchor.clone())
                        .accessibility_controls(submenu_handle.clone());
                }
                let up = shown.clone();
                let act = shown.clone();
                element
                    .on_pointer_up(callback(move |input: &PointerInput, cx| {
                        if input.button != Some(PointerButton::Primary) {
                            return Ok(Dispatch::Unchanged);
                        }
                        up.activate(level, index, cx)
                    }))
                    .on_semantic_action(callback(move |action: &SemanticAction, cx| match action {
                        SemanticAction::Collapse(_) => act.show(act.path(level, Some(index)), cx),
                        _ => act.activate(level, index, cx),
                    }))
            }
        };
        let over = shown.clone();
        list = list.child(
            item.on_pointer_move(callback(move |input: &PointerInput, cx| {
                over.pointer(level, index, input.position, cx)
            })),
        );
    }
    let hover = shown.clone();
    let mut overlay = popover(anchor, list).padding(INSET).surface(|surface| {
        surface
            .min_width(160.)
            .accessibility_role(SemanticRole::Menu)
            .accessibility_label(open.title.as_str())
            .accessibility_handle(handle)
            // Items keep the menu's focus, and what is behind it sees no press.
            .on_pointer_down(callback(|input: &PointerInput, _| {
                input.prevent_default();
                input.stop_propagation();
                Ok(Dispatch::Unchanged)
            }))
            .on_hover(callback(move |event: &HoverEvent, cx| {
                let last = hover.levels.len() == level + 1;
                if event.hovered {
                    // The pointer arrived, so nothing waits for it any more.
                    let pending = hover.state.read(cx).pending.is_some();
                    if pending {
                        return update(&hover.state, cx, |s| s.pending = None);
                    }
                } else if last && hover.levels[level].lit.is_some() {
                    return hover.show(hover.path(level, None), cx);
                }
                Ok(Dispatch::Unchanged)
            }))
    });
    if has_submenu {
        let submenu = surface_of_submenu(shown, level + 1, row_anchor, active, submenu_handle);
        overlay = overlay.surface(|surface| surface.child(submenu));
    }
    overlay
}
fn surface_of_submenu(
    shown: &Rc<Shown>,
    level: usize,
    anchor: AnchorHandle,
    active: &AccessibilityHandle,
    handle: AccessibilityHandle,
) -> Overlay {
    let dismiss = shown.clone();
    let parent = level - 1;
    surface(shown, level, anchor.into(), active, handle)
        .key("submenu")
        .passive()
        .autofocus(false)
        .placement(PopoverPlacement::RightStart)
        .gap(0.)
        .placed(shown.levels[parent].submenu.clone())
        .on_dismiss(callback(move |_: &DismissEvent, cx| {
            dismiss.show(dismiss.path(parent, dismiss.levels[parent].lit), cx)
        }))
}
fn item_row(item: &Row, lit: bool, column_shown: bool) -> Element {
    let info = &item.info;
    let role = match info.mark {
        Some(MenuMark::Check(_)) => SemanticRole::MenuItemCheckBox,
        Some(MenuMark::Radio(_)) => SemanticRole::MenuItemRadio,
        None => SemanticRole::MenuItem,
    };
    let mut element = row()
        .fill_width()
        .flex_shrink(0.)
        .gap(crate::icons::ICON_GAP)
        .padding_x(8.)
        .padding_y(6.)
        .radius(4.)
        .align_items(AlignItems::CENTER)
        .accessibility_role(role)
        .accessibility_label(info.label.as_str());
    if let Some(MenuMark::Check(on) | MenuMark::Radio(on)) = info.mark {
        element = element.accessibility_checked(on);
    }
    if column_shown {
        let mark = mark(item).unwrap_or_else(crate::icons::icon_space);
        element = element.child(mark.accessibility_hidden(true));
    }
    element = element.child(
        label(info.label.as_str())
            .flex_grow(1.)
            .accessibility_hidden(true),
    );
    // With the 6-unit gap, 24 units separate caption and shortcut.
    let trail = |element: Element| {
        element
            .accessibility_hidden(true)
            .layout(|s| s.margin.left = length(18.))
    };
    if let Some(shortcut) = shown_shortcut(info) {
        let mut cap = super::kbd(shortcut.clone());
        if !info.enabled {
            cap = cap.color(ThemeColor::TextDisabled);
        }
        element = element
            .accessibility_shortcut(shortcut.label())
            .child(trail(cap));
    } else if matches!(item.act, Act::Submenu(_)) {
        element = element.child(trail(crate::icon(Icon::CHEVRON_RIGHT)));
    }
    if !info.enabled {
        return element
            .accessibility_disabled(true)
            .color(ThemeColor::TextDisabled);
    }
    if item.danger {
        element = element.color(ThemeColor::Danger);
    }
    if lit {
        element = element.background(ThemeColor::RowHover);
    }
    element
}

/// An open [`Menu`]; see [`menu_popover`].
#[must_use = "attach the menu to a parent or return it from View::view"]
pub struct MenuPopover {
    state: Entity<MenuState>,
    path: Vec<Lit>,
    live: HashMap<CommandId, CommandInfo>,
    anchor: OverlayAnchor,
    menu: Menu,
    dismiss: Option<Listener<DismissEvent>>,
    placement: PopoverPlacement,
    key: Key,
    handle: AccessibilityHandle,
    bar: Option<(usize, usize, AnchorHandle)>,
    contextual: bool,
}
impl MenuPopover {
    fn new<T>(
        cx: &ViewContext<'_, T>,
        state: Entity<MenuState>,
        anchor: impl Into<OverlayAnchor>,
        menu: Menu,
    ) -> Self {
        let (path, live) = {
            let read = state.read(cx);
            (read.shown_path(cx), read.live.clone())
        };
        Self {
            state,
            path,
            live,
            anchor: anchor.into(),
            menu,
            dismiss: None,
            placement: Default::default(),
            key: "menu".into(),
            handle: AccessibilityHandle::new(),
            bar: None,
            contextual: false,
        }
    }
    /// Receives the reason to close: [`DismissReason::Selected`] before a chosen item
    /// runs, or a popover's dismissal reasons. The application closes the menu by
    /// leaving it out.
    pub fn on_dismiss(mut self, listener: Listener<DismissEvent>) -> Self {
        self.dismiss = Some(listener);
        self
    }
    /// Preferred alignment, below the anchor by default. It flips and clamps like a
    /// popover's.
    pub fn placement(mut self, placement: PopoverPlacement) -> Self {
        self.placement = placement;
        self
    }
    /// Stable identity within the parent's sibling scope.
    pub fn key(mut self, key: impl Into<Key>) -> Self {
        self.key = key.into();
        self
    }
}
impl IntoElement for MenuPopover {
    fn into_element(self) -> Element {
        let mut commands = Vec::new();
        self.menu.commands(&mut commands);
        let bar = self.bar.as_ref().map(|(index, count, _)| (*index, *count));
        let shown = Rc::new(Shown::new(
            self.state.clone(),
            &self.menu,
            self.path,
            &self.live,
            self.dismiss,
            bar,
        ));
        let live = self.state.clone();
        let menu = OpenMenu {
            commands,
            live: self.live,
            update: callback(move |new: &HashMap<_, _>, cx| {
                update(&live, cx, |s| s.live.clone_from(new))
            }),
            contextual: self.contextual,
        };
        let active = AccessibilityHandle::new();
        let lit = shown.levels.iter().any(|l| l.lit.is_some());
        let (keys, dismiss, blurred) = (shown.clone(), shown.clone(), self.state);
        let mut overlay = surface(&shown, 0, self.anchor, &active, self.handle)
            .key(self.key)
            .placement(self.placement)
            .on_dismiss(callback(move |event: &DismissEvent, cx| {
                dismiss.close(event.reason, cx)
            }))
            .surface(|surface| {
                let mut surface = surface
                    .on_key_down(callback(move |input: &KeyInput, cx| keys.key(input, cx)))
                    // Leaving the window, or a focus request elsewhere, ends the menu.
                    .on_focus_change(callback(move |event: &FocusEvent, cx| {
                        if event.focused {
                            Ok(Dispatch::Unchanged)
                        } else {
                            close(&blurred, cx)
                        }
                    }));
                surface.input.get_or_insert_with(Default::default).menu = Some(Rc::new(menu));
                if lit {
                    surface = surface.accessibility_active_descendant(active);
                }
                surface
            });
        if let Some((_, _, bar)) = self.bar {
            overlay = overlay.through(bar);
        }
        overlay.into_element()
    }
}

/// Shows `menu` at `anchor` while the application includes it, for menus whose open
/// state is application data, such as [`Dock::on_context_menu`](crate::Dock) requests.
/// Prefer [`menu_button`] and [`context_menu`], which keep that state themselves.
///
/// ```
/// use rxui::prelude::*;
/// struct Board { menu: Option<[f32; 2]>, cleared: usize }
/// impl View for Board {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let clear = cx.listener(|s, _: &ClickEvent, _| s.cleared += 1);
///         column().children(self.menu.map(|at| {
///             menu_popover(cx, at, Menu::new("Board").item(MenuItem::new("Clear").on_click(clear)))
///                 .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.menu = None))
///         }))
///     }
/// }
/// ```
#[track_caller]
pub fn menu_popover<T>(
    cx: &ViewContext<'_, T>,
    anchor: impl Into<OverlayAnchor>,
    menu: Menu,
) -> MenuPopover {
    MenuPopover::new(cx, local(cx, ()), anchor, menu)
}

/// Makes a [`button`](crate::button) open a menu below it. `menu` runs only while the
/// menu is open.
///
/// Enter, Space and Down open the menu with its first item highlighted. Up and Down
/// move the highlight and wrap, Home and End reach the ends, typing finds an item,
/// Right opens a submenu and Left closes it, Enter or Space chooses, and Escape
/// closes one menu at a time. The button's own click listener is replaced. Like
/// [`tooltip`](crate::tooltip), the wrapper takes over the button's flex-item
/// properties, and buttons built in a loop need keys.
///
/// ```
/// use rxui::prelude::*;
/// struct Clear; impl Command for Clear {}
/// struct Log { lines: Vec<String> }
/// impl View for Log {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let clear = cx.command(Clear, |s, _, _| s.lines.clear()).label("Clear");
///         menu_button(cx, button("Actions"), || Menu::new("Actions").item(&clear))
///     }
/// }
/// ```
///
/// # Panics
///
/// Panics if `button` is not a button element.
#[track_caller]
pub fn menu_button<T>(
    cx: &ViewContext<'_, T>,
    button: impl IntoElement,
    menu: impl FnOnce() -> Menu,
) -> Element {
    let mut button = button.into_element();
    let state: Entity<MenuState> = local(cx, button.key.clone());
    let shown = state.read(cx).open.is_some();
    let (anchor, handle) = (AnchorHandle::new(), AccessibilityHandle::new());
    let root = wrap(&mut button).anchor_handle(anchor.clone());
    let (click, key) = (state.clone(), state.clone());
    button = button
        .accessibility_expanded(shown)
        .on_click(callback(move |_: &ClickEvent, cx| {
            open(&click, cx, Place::Title(0), Lit::None)
        }));
    if shown {
        button = button.accessibility_controls(handle.clone());
    }
    let root = root
        .child(button)
        .on_key_down(callback(move |input: &KeyInput, cx| {
            let opens = matches!(
                input.event.key,
                KeyboardKey::Enter | KeyboardKey::Space | KeyboardKey::ArrowDown
            );
            if shown || !opens || input.event.repeat || input.event.modifiers != Default::default()
            {
                return Ok(Dispatch::Unchanged);
            }
            input.prevent_default();
            open(&key, cx, Place::Title(0), Lit::First)
        }));
    if !shown {
        return root;
    }
    let mut popup = MenuPopover::new(cx, state, anchor, menu());
    popup.handle = handle;
    root.child(popup)
}

/// Gives `target` a context menu. `menu` runs only while the menu is open.
///
/// A secondary press opens it at the pointer. Shift+F10 and the Menu key open it at
/// the focused element inside the target, with its first item highlighted. The menu
/// behaves like a [`menu_button`]'s. Its commands resolve from the target outward, or
/// from the focused element when that is inside the target. The innermost of nested
/// targets wins. Like [`tooltip`](crate::tooltip), the wrapper takes over the
/// target's flex-item properties, and targets built in a loop need keys.
///
/// ```
/// use rxui::{prelude::*, standard_commands::*};
/// struct Log { text: String }
/// impl View for Log {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         context_menu(cx, label(&self.text).selectable(true), || {
///             Menu::new("Log").command::<Copy>("Copy").command::<SelectAll>("Select All")
///         })
///     }
/// }
/// ```
#[track_caller]
pub fn context_menu<T>(
    cx: &ViewContext<'_, T>,
    target: impl IntoElement,
    menu: impl FnOnce() -> Menu,
) -> Element {
    let mut target = target.into_element();
    let state: Entity<MenuState> = local(cx, target.key.clone());
    let at = match state.read(cx).open {
        Some(Place::Point(at)) => Some(at),
        _ => None,
    };
    let root = wrap(&mut target).child(target);
    let (press, key) = (state.clone(), state.clone());
    let root = root
        .on_pointer_down(callback(move |input: &PointerInput, cx| {
            // A press outside the open menu arrives here as well, wherever it was.
            if input.button != Some(PointerButton::Secondary)
                || !input.bounds.contains(input.position)
            {
                return Ok(Dispatch::Unchanged);
            }
            input.prevent_default();
            input.stop_propagation();
            open(&press, cx, Place::Point(input.position), Lit::None)
        }))
        .on_key_down(callback(move |input: &KeyInput, cx| {
            let m = input.event.modifiers;
            let shift = crate::Modifiers {
                shift: true,
                ..Default::default()
            };
            let opens = match input.event.key {
                KeyboardKey::ContextMenu => m == Default::default(),
                KeyboardKey::Function(10) => m == shift,
                _ => false,
            };
            if at.is_some() || !opens {
                return Ok(Dispatch::Unchanged);
            }
            input.prevent_default();
            input.stop_propagation();
            let b = input.target_bounds;
            open(&key, cx, Place::Point([b.x, b.y + b.height]), Lit::First)
        }));
    let Some(at) = at else {
        return root;
    };
    let mut popup = MenuPopover::new(cx, state, at, menu());
    popup.contextual = true;
    root.child(popup)
}

/// A menu bar inside the window, for platforms without a native one and for windows
/// that draw their own title bar. It takes the same [`MenuBar`] as
/// `Application::menu_bar`; the application menu is left out.
///
/// A press on a title opens its menu, and moving over the other titles then switches
/// between them. F10 opens the first menu, as does pressing and releasing Alt alone
/// except on macOS; both also close it. Left and Right move between the menus, and
/// otherwise the keys are those of a [`menu_button`]. The bar never takes focus:
/// commands resolve from the element that had it, and closing a menu returns there.
///
/// ```
/// use rxui::{prelude::*, standard_commands::*};
/// struct Window;
/// impl View for Window {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         let menus = MenuBar::new()
///             .menu(Menu::new("File").command::<CloseWindow>("Close Window"))
///             .menu(Menu::new("Edit").command::<Copy>("Copy").command::<Paste>("Paste"));
///         column().child(menu_bar(cx, menus)).child(text_input("Text"))
///     }
/// }
/// ```
#[track_caller]
pub fn menu_bar<T>(cx: &ViewContext<'_, T>, bar: MenuBar) -> Element {
    let state: Entity<MenuState> = local(cx, ());
    let count = bar.menus.len();
    let shown = match state.read(cx).open {
        Some(Place::Title(index)) if index < count => Some(index),
        _ => None,
    };
    let anchor = AnchorHandle::new();
    let key = state.clone();
    let mut root = row()
        .accessibility_role(SemanticRole::MenuBar)
        .anchor_handle(anchor.clone());
    if count > 0 {
        root.input.get_or_insert_with(Default::default).menu_bar =
            Some(callback(move |_: &ClickEvent, cx| match shown {
                Some(_) => close(&key, cx),
                None => open(&key, cx, Place::Title(0), Lit::First),
            }));
    }
    let mut popup = None;
    for (index, menu) in bar.menus.into_iter().enumerate() {
        let here = shown == Some(index);
        let (press, hover, act) = (state.clone(), state.clone(), state.clone());
        let mut title = row()
            .key(index)
            .padding_x(8.)
            .padding_y(4.)
            .list_row(here)
            .child(label(menu.title.as_str()).accessibility_hidden(true))
            .accessibility_role(SemanticRole::MenuItem)
            .accessibility_label(menu.title.as_str())
            .accessibility_expanded(here)
            .on_pointer_down(callback(move |input: &PointerInput, cx| {
                if input.button != Some(PointerButton::Primary) {
                    return Ok(Dispatch::Unchanged);
                }
                // The focus stays where commands resolve from.
                input.prevent_default();
                input.stop_propagation();
                if here {
                    close(&press, cx)
                } else {
                    open(&press, cx, Place::Title(index), Lit::None)
                }
            }))
            .on_hover(callback(move |event: &HoverEvent, cx| {
                if event.hovered && shown.is_some() && !here {
                    open(&hover, cx, Place::Title(index), Lit::None)
                } else {
                    Ok(Dispatch::Unchanged)
                }
            }))
            .on_semantic_action(callback(move |_: &SemanticAction, cx| {
                if here {
                    close(&act, cx)
                } else {
                    open(&act, cx, Place::Title(index), Lit::First)
                }
            }));
        if here {
            let at = AnchorHandle::new();
            let mut menu = MenuPopover::new(cx, state.clone(), at.clone(), menu);
            menu.bar = Some((index, count, anchor.clone()));
            title = title
                .anchor_handle(at)
                .accessibility_controls(menu.handle.clone());
            popup = Some(menu);
        }
        root = root.child(title);
    }
    root.children(popup)
}
