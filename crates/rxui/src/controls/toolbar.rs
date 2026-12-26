//! A row or column of buttons. What does not fit goes into a menu.
use super::menu::menu;
use crate::{
    Align, Content, Control, Derived, Element, ElementRef, Icon, Key, KeyEvent, Menu, MenuEntry,
    MenuItem, Role, ScrollAxes, ScrollBars, ScrollHandle, StandardText, Ui, Value, derive, kinds,
    theme,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const GAP: f32 = 2.;
const PADDING: f32 = 4.;
/// Width of a separator with the room around it.
const LINE: f32 = 9.;

/// A row or column of buttons, from [`toolbar`].
pub struct Toolbar {
    entries: Vec<Entry>,
    vertical: bool,
}
enum Entry {
    Item {
        item: MenuItem,
        /// It shows the title beside the icon.
        has_title: bool,
    },
    Menu(Menu),
    /// With what stands for it in the menu, if it can go there.
    Content(Content, Option<MenuEntry>),
    Separator,
}
impl Entry {
    /// What decides about the width of a button.
    fn title(&self) -> &str {
        match self {
            Self::Item { item, .. } => item.title(),
            Self::Menu(menu) => menu.title(),
            Self::Content(..) | Self::Separator => "",
        }
    }
}
/// Shows the items that `f` adds, which are the same as those of a [`Menu`]. Where the room ends, the
/// last ones go into a menu "More".
///
/// An item with an icon is a button with only the icon, and its title is the tooltip. See
/// [`Toolbar::labeled_item`] for both. A press does
/// not take the keyboard focus, so a command goes to the element that has it.
///
/// Tab goes through the toolbar in one step, and the arrow keys, Home and End move in it.
///
/// ```
/// use rxui::{Icon, MenuItem, TestUi, Ui, Value, View, controls::*};
///
/// struct Page {
///     has_grid: Value<bool>,
/// }
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(toolbar(|bar| {
///             let grid = MenuItem::new("Grid").icon(Icon::LAYOUT_GRID);
///             bar.item(grid.checked(&self.has_grid).on_click(ui, |this, _| {
///                 this.has_grid.toggle();
///             }));
///             bar.separator();
///             bar.item(MenuItem::new("Export").disabled(true));
///         }));
///     }
/// }
/// let mut t = TestUi::new(Page { has_grid: Value::new(false) }, [400., 300.]);
/// t.click((rxui::Role::Button, "Grid"));
/// assert!(t.read(|page| page.has_grid.get()));
/// ```
pub fn toolbar(f: impl FnOnce(&mut Toolbar)) -> Toolbar {
    let mut bar = Toolbar {
        entries: Vec::new(),
        vertical: false,
    };
    f(&mut bar);
    bar
}
impl Toolbar {
    /// Stacks the buttons from top to bottom. Up and Down move focus.
    /// Give the toolbar a height to put excess buttons in the More menu.
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    fn axes(&self) -> ScrollAxes {
        if self.vertical {
            ScrollAxes::Vertical
        } else {
            ScrollAxes::Horizontal
        }
    }

    /// A button. One with [`MenuItem::checked`] looks pressed while it is on.
    pub fn item(&mut self, item: MenuItem) {
        self.entries.push(Entry::Item {
            item,
            has_title: false,
        });
    }
    /// The same with the icon and the title beside it, for the most important items.
    pub fn labeled_item(&mut self, item: MenuItem) {
        self.entries.push(Entry::Item {
            item,
            has_title: true,
        });
    }
    /// A button that opens a menu.
    pub fn menu(&mut self, menu: Menu) {
        self.entries.push(Entry::Menu(menu));
    }
    /// Anything else, such as an input or a select. It never goes into the menu, and Tab stops in
    /// it. See also [`Self::content_or`].
    pub fn content(&mut self, content: Content) {
        self.entries.push(Entry::Content(content, None));
    }
    /// Content that goes into the menu too when the room ends. There, `entry` stands for it: a
    /// [`MenuItem`], or a [`Menu`] with the choices of a select.
    pub fn content_or(&mut self, content: Content, entry: impl Into<MenuEntry>) {
        let entry = Some(entry.into());
        self.entries.push(Entry::Content(content, entry));
    }
    /// A line between groups.
    pub fn separator(&mut self) {
        self.entries.push(Entry::Separator);
    }
}

/// What is visible: the entries by their number, and whether there is a menu for the others.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    entries: Vec<usize>,
    has_more: bool,
}
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// It can go into the menu.
    Movable,
    Fixed,
    Line,
}
/// Leaves out what can go into the menu, from the end, until the others and the menu fit.
fn fit(shapes: &[Shape], width: impl Fn(usize) -> f32, more: f32, room: f32) -> Shown {
    let mut left: Vec<usize> = (0..shapes.len()).collect();
    let mut has_more = false;
    loop {
        // A line stands only between two others.
        let mut entries: Vec<usize> = Vec::new();
        for &at in &left {
            let is_line = |at: usize| shapes[at] == Shape::Line;
            if !is_line(at) || entries.last().is_some_and(|last| !is_line(*last)) {
                entries.push(at);
            }
        }
        if entries.last().is_some_and(|at| shapes[*at] == Shape::Line) {
            entries.pop();
        }
        let widths = entries.iter().map(|at| width(*at));
        let widths = widths.chain(has_more.then_some(more));
        let needed = widths.map(|width| width + GAP).sum::<f32>() - GAP;
        let last = left.iter().rposition(|at| shapes[*at] == Shape::Movable);
        // The room is zero before the first layout.
        match last.filter(|_| needed > room + 0.5 && room > 0.) {
            Some(last) => {
                left.remove(last);
                has_more = true;
            }
            None => return Shown { entries, has_more },
        }
    }
}

/// Where the keyboard focus is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// A button.
    Entry(usize),
    /// Inside of content, which has its own keys.
    Content(usize),
    More,
}
/// A button or content that the layout measures.
#[derive(Clone, Default)]
struct Slot {
    handle: ScrollHandle,
    element: ElementRef,
}
#[derive(Clone, Default)]
struct BarState {
    bar: ScrollHandle,
    more: Slot,
    is_open: Value<bool>,
    /// None if it is not in the toolbar.
    focused: Value<Option<Place>>,
    /// The button that had it last. Tab comes back to it.
    last: Value<Option<Place>>,
    /// Tab moves the focus to the end only to leave from there.
    leaves: Rc<Cell<bool>>,
}
struct Scope {
    set: Toolbar,
    state: BarState,
    slots: Rc<Vec<Slot>>,
    shown: Derived<Shown>,
}
impl Scope {
    fn can_focus(&self, place: Place) -> bool {
        match place {
            Place::More => true,
            Place::Entry(at) => match &self.set.entries[at] {
                Entry::Item { item, .. } => item.is_enabled(),
                Entry::Menu(_) => true,
                Entry::Content(..) | Entry::Separator => false,
            },
            Place::Content(_) => false,
        }
    }
    /// The buttons that a key can reach, from left to right.
    fn places(&self) -> Vec<Place> {
        self.shown.with(|shown| {
            let entries = shown.entries.iter().map(|at| Place::Entry(*at));
            let all = entries.chain(shown.has_more.then_some(Place::More));
            all.filter(|place| self.can_focus(*place)).collect()
        })
    }
    fn element(&self, place: Place) -> &ElementRef {
        match place {
            Place::Entry(at) | Place::Content(at) => &self.slots[at].element,
            Place::More => &self.state.more.element,
        }
    }
    /// The buttons beside this one, up to the next content.
    fn run(&self, from: Place) -> Vec<Place> {
        let shown = self.shown.get();
        let is_content = |at: &usize| matches!(self.set.entries[*at], Entry::Content(..));
        let mut run = Vec::new();
        for part in shown.entries.split(is_content) {
            run = part.iter().map(|at| Place::Entry(*at)).collect();
            if run.contains(&from) {
                break;
            }
        }
        let last = shown.entries.last().map(|at| Place::Entry(*at));
        if shown.has_more && (from == Place::More || run.last() == last.as_ref()) {
            run.push(Place::More);
        }
        run.retain(|place| self.can_focus(*place));
        run
    }
    /// Where a key moves the focus. Tab goes on from there.
    fn key(&self, e: &KeyEvent) -> Option<Place> {
        let now = self.state.focused.get()?;
        if let Place::Content(_) = now {
            return None;
        }
        if e.key == Key::Tab {
            // From an end of its buttons, Tab leaves the toolbar.
            let run = self.run(now);
            return if e.modifiers.shift {
                run.first().copied()
            } else {
                run.last().copied()
            };
        }
        let places = self.places();
        let at = places.iter().position(|place| *place == now)?;
        let next = match e.key {
            Key::Left if !self.set.vertical => at.checked_sub(1)?,
            Key::Right if !self.set.vertical => at + 1,
            Key::Up if self.set.vertical => at.checked_sub(1)?,
            Key::Down if self.set.vertical => at + 1,
            Key::Home => 0,
            Key::End => places.len() - 1,
            _ => return None,
        };
        places.get(next).copied()
    }
}
impl<V: 'static> Control<V> for Toolbar {
    fn show(self, ui: &mut Ui<'_, V>) {
        let axis = usize::from(self.vertical);
        let state = ui.keep(("state", axis), BarState::default);
        let slots = self.entries.iter().enumerate();
        // The number of entries can change, so each has its own state.
        let slots = slots.map(|(at, entry)| {
            let kept = ui.keep(("slot", axis, at), Rc::<RefCell<(String, Slot)>>::default);
            let (title, slot) = &mut *kept.borrow_mut();
            if title != entry.title() {
                // In the menu, nothing measures it again.
                slot.handle = ScrollHandle::new();
                entry.title().clone_into(title);
            }
            slot.clone()
        });
        let slots: Rc<Vec<Slot>> = Rc::new(slots.collect());
        let shapes = self.entries.iter().map(|entry| match entry {
            Entry::Item { .. } | Entry::Menu(_) | Entry::Content(_, Some(_)) => Shape::Movable,
            Entry::Content(_, None) => Shape::Fixed,
            Entry::Separator => Shape::Line,
        });
        let shapes: Vec<Shape> = shapes.collect();
        let (all, bar, more) = (slots.clone(), state.bar.clone(), state.more.handle.clone());
        let shown = derive(move || {
            let size = |handle: &ScrollHandle| handle.content_size()[axis] as f32;
            let width = |at: usize| match shapes[at] {
                Shape::Line => LINE,
                _ => size(&all[at].handle),
            };
            let room = bar.area_size()[axis] - 2. * PADDING;
            fit(&shapes, width, size(&more), room)
        });
        let scope = Scope {
            set: self,
            state,
            slots,
            shown,
        };
        ui.control(scope, |this, ui| {
            ui.scroll()
                .axes(this.set.axes())
                .bars(ScrollBars::None)
                .scroll_handle(&this.state.bar)
                .accessibility_role(Role::Toolbar)
                .on_key(|this, e, cx| {
                    let m = e.modifiers;
                    let is_plain = !(m.control || m.meta || m.alt);
                    let Some(place) = this.key(e).filter(|_| is_plain) else {
                        return;
                    };
                    let is_new = this.state.focused.get() != Some(place);
                    this.state.leaves.set(is_new && e.key == Key::Tab);
                    cx.focus(this.element(place));
                    if e.key != Key::Tab {
                        cx.prevent_default();
                    }
                })
                .on_focus(|this, inside, cx| {
                    if inside {
                        return;
                    }
                    // What had the focus can have moved into the menu, or out of it.
                    let shown = this.shown.get();
                    let last = this.places().pop();
                    match this.state.focused.get() {
                        Some(Place::Entry(at) | Place::Content(at))
                            if shown.has_more && !shown.entries.contains(&at) =>
                        {
                            cx.focus(&this.state.more.element);
                        }
                        Some(Place::More) if !shown.has_more && last.is_some() => {
                            cx.focus(this.element(last.expect("just seen")));
                        }
                        _ => this.state.focused.set(None),
                    }
                })
                .show(|ui| {
                    let line = if this.set.vertical {
                        ui.column()
                    } else {
                        ui.row()
                    };
                    line.padding(PADDING)
                        .gap(GAP)
                        .align(Align::Center)
                        .show(|ui| {
                            ui.part(entries);
                        });
                });
        });
    }
}
fn entries(this: &Scope, ui: &mut Ui<'_, Scope>) {
    let shown = this.shown.get();
    for &at in &shown.entries {
        let entry = &this.set.entries[at];
        if let Entry::Separator = entry {
            let line = ui.divider().key(at);
            let margin = (LINE - 1.) / 2.;
            if this.set.vertical {
                line.width(16.).height(1.).margin_y(margin);
            } else {
                line.width(1.).height(16.).margin_x(margin);
            }
            continue;
        }
        let slot = &this.slots[at];
        measured(ui, slot, this.set.axes())
            .key(at)
            .show(|ui| match entry {
                Entry::Item { item, has_title } => {
                    let button = item_button(ui, item, *has_title);
                    focus_stop(button, &slot.element, Place::Entry(at));
                }
                Entry::Menu(entry) => {
                    let is_open = ui.keep(("open", at), || Value::new(false));
                    menu_button(
                        ui,
                        entry,
                        Icon::CHEVRON_DOWN,
                        &is_open,
                        slot,
                        Place::Entry(at),
                    );
                }
                Entry::Content(content, _) => {
                    ui.stack()
                        .on_focus(move |this, inside, _| {
                            if inside {
                                this.state.focused.set(Some(Place::Content(at)));
                            }
                        })
                        .show(|ui| ui.insert(content));
                }
                Entry::Separator => {}
            });
    }
    if shown.has_more {
        let more = this.more(&shown);
        let state = &this.state;
        measured(ui, &state.more, this.set.axes())
            .key("more")
            .show(|ui| {
                menu_button(
                    ui,
                    &more,
                    Icon::ELLIPSIS,
                    &state.is_open,
                    &state.more,
                    Place::More,
                );
            });
    }
}
impl Scope {
    /// What does not fit.
    fn more(&self, shown: &Shown) -> Menu {
        let mut more = Menu::new(StandardText::More.get());
        for (at, entry) in self.set.entries.iter().enumerate() {
            more = match entry {
                _ if shown.entries.contains(&at) => more,
                Entry::Item { item, .. } => more.item(item.clone()),
                Entry::Menu(menu) => more.submenu(menu.clone()),
                Entry::Separator => more.separator(),
                Entry::Content(_, Some(entry)) => more.entry(entry.clone()),
                Entry::Content(_, None) => more,
            };
        }
        more
    }
}
/// The content of a scroll area has the width that it wants, and the handle tells it.
fn measured<'u, 'a>(
    ui: &'u mut Ui<'a, Scope>,
    slot: &Slot,
    axes: ScrollAxes,
) -> Element<'u, Ui<'a, Scope>, kinds::Scroll> {
    ui.scroll()
        .axes(axes)
        .bars(ScrollBars::None)
        .scroll_handle(&slot.handle)
        .accessibility_role(Role::Container)
}
type Button<'u, 'a> = Element<'u, Ui<'a, Scope>, kinds::Button>;
/// Tells the toolbar about the focus. A press leaves the focus where it is.
fn focus_stop<'u, 'a>(
    button: Button<'u, 'a>,
    element: &ElementRef,
    place: Place,
) -> Button<'u, 'a> {
    button
        .reference(element)
        .on_pointer_down(|_, _, cx| cx.prevent_default())
        .on_focus(move |this, inside, cx| {
            if !inside {
                return;
            }
            if this.state.leaves.take() {
                return this.state.focused.set(Some(place));
            }
            let last = this.state.last.get().filter(|last| *last != place);
            let comes_in = matches!(this.state.focused.get(), None | Some(Place::Content(_)));
            this.state.focused.set(Some(place));
            match last.filter(|last| comes_in && this.run(place).contains(last)) {
                Some(last) => cx.focus(this.element(last)),
                None => this.state.last.set(Some(place)),
            }
        })
}
fn item_button<'u, 'a>(
    ui: &'u mut Ui<'a, Scope>,
    item: &MenuItem,
    has_title: bool,
) -> Button<'u, 'a> {
    let icon = item.shown_icon();
    let button = match icon {
        Some(icon) if has_title => ui.button(item.title()).quiet().leading_icon(icon),
        Some(icon) => ui.icon_button(icon, item.title()),
        None => ui.button(item.title()).quiet(),
    };
    let (state, run) = (item.clone(), item.clone());
    let button = button
        .bind_disabled(move |_| !state.is_enabled())
        .on_click(move |_, cx| run.choose(cx));
    let button = match (item.as_command(), icon.filter(|_| !has_title)) {
        (Some(command), _) => button.tooltip(command.hint()),
        (None, Some(_)) => button.tooltip(item.title()),
        (None, None) => button,
    };
    if !item.has_check_mark() {
        return button;
    }
    let (look, ink, state) = (item.clone(), item.clone(), item.clone());
    button
        .pressed_background(theme::ROW_SELECTED)
        .bind_background(move |_| match look.is_checked() {
            Some(true) => theme::ROW_SELECTED,
            _ => crate::Color::NONE,
        })
        .bind_color(move |_| match ink.is_checked() {
            Some(true) => theme::FOCUS,
            _ => theme::TEXT_MUTED,
        })
        .bind_accessibility_checked(move |_| state.is_checked() == Some(true))
}
fn menu_button(
    ui: &mut Ui<'_, Scope>,
    entry: &Menu,
    icon: Icon,
    is_open: &Value<bool>,
    slot: &Slot,
    place: Place,
) {
    let button = match place {
        Place::Entry(_) | Place::Content(_) => ui.button(entry.title()).quiet().trailing_icon(icon),
        Place::More => ui.icon_button(icon, entry.title()).tooltip(entry.title()),
    };
    let (by_click, by_key, open) = (is_open.clone(), is_open.clone(), is_open.clone());
    focus_stop(button, &slot.element, place)
        .bind_background(move |_| match open.get() {
            true => theme::ROW_SELECTED,
            false => crate::Color::NONE,
        })
        .on_click(move |_, _| by_click.toggle())
        .on_key(move |this, e, cx| {
            let open = if this.set.vertical {
                Key::Right
            } else {
                Key::Down
            };
            if e.key == open && e.modifiers == crate::Modifiers::default() {
                by_key.set(true);
                cx.prevent_default();
            }
        });
    ui.add(menu(is_open, entry));
}
