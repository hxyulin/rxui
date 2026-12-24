//! Toolbars and toggle buttons.
use super::{Part, ToggleEvent, callback, local, menu_button, part, root_builders};
use crate::{
    Axis, ButtonVariant, Checked, ClickEvent, Dispatch, Element, Entity, Icon, IntoElement,
    Listener, Menu, MenuItem, PaintStyle, SemanticRole, ThemeColor, ViewContext, button,
    element::{ElementKind, Surface},
    row,
    ui::toolbar_dispatch::{ToolbarItem, ToolbarOverflow},
};
use taffy::prelude::AlignItems;

/// A row of controls with one Tab stop; see [`toolbar`].
#[must_use = "attach the toolbar to a parent or return it from View::view"]
pub struct Toolbar {
    root: Element,
}
root_builders!(Toolbar);

/// A row of buttons, icon buttons, toggle buttons, selects, segmented controls
/// and separators with the [`SemanticRole::Toolbar`] role.
///
/// The toolbar is one Tab stop. Tab enters it at the item focused last, or at
/// its first item (its last with Shift-Tab), and the next Tab leaves it.
/// Left and Right move focus to the previous or next item, wrapping, and Home
/// and End move it to the first and last item. Separators and disabled items
/// are skipped. A control that uses an arrow key itself, such as a segmented
/// control between its ends, keeps it.
///
/// Items are vertically centered with a 4-unit gap, and the toolbar is at
/// least [`crate::ThemeMetrics::input_height`] tall. Icon-only items need an
/// accessible name. [`Toolbar::overflow_menu`] moves items that do not fit into a menu.
///
/// ```
/// use rxui::{Icon, icon_button, prelude::*};
/// struct Editor { wrap: bool }
/// impl View for Editor {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         toolbar().accessibility_label("Editor")
///             .child(icon_button(Icon::PLUS).accessibility_label("New"))
///             .child(separator())
///             .child(toggle_button(self.wrap, Icon::TEXT_WRAP).accessibility_label("Wrap")
///                 .on_change(cx.listener(|s, e: &ToggleEvent, _| s.wrap = e.checked)))
///     }
/// }
/// ```
pub fn toolbar() -> Toolbar {
    let root = part(row(), Part::Toolbar { vertical: false })
        .gap(4.)
        .align_items(AlignItems::CENTER)
        .accessibility_role(SemanticRole::Toolbar)
        .roving_focus(Axis::Horizontal);
    Toolbar { root }
}
impl Toolbar {
    /// Appends an item in navigation order.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.root = self.root.child(child);
        self
    }
    /// Appends items in navigation order.
    pub fn children(mut self, children: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.root = self.root.children(children);
        self
    }
    /// Stacks the items in a column, horizontally centered, at least
    /// `input_height` wide. Up and Down move focus instead of Left and Right.
    pub fn vertical(mut self) -> Self {
        self.root.0.style.flex_direction = taffy::FlexDirection::Column;
        self.root = part(self.root, Part::Toolbar { vertical: true }).roving_focus(Axis::Vertical);
        self
    }
    /// Moves items that do not fit into a menu behind a "More" button at the end. Call
    /// it after adding the items. Without it, they are cut off.
    ///
    /// Buttons, icon buttons and toggle buttons move, last first, also inside a
    /// [`tooltip`](crate::tooltip). A menu item has the name, icon, checked and disabled
    /// state of its button and runs the same listener. Everything else stays: selects,
    /// segmented controls, menu buttons, text inputs and components. A separator shows
    /// only between items, in the toolbar and in the menu.
    ///
    /// The toolbar fills its parent's width, or height when vertical, which must not
    /// depend on the toolbar. An item that grows counts with its basis, its size or its
    /// minimum, whichever it starts from. Toolbars built in a loop need keys.
    ///
    /// ```
    /// use rxui::{Icon, icon_button, prelude::*};
    /// struct Editor { wrap: bool }
    /// impl View for Editor {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         toolbar().accessibility_label("Editor")
    ///             .child(icon_button(Icon::PLUS).accessibility_label("New"))
    ///             .child(toggle_button(self.wrap, Icon::TEXT_WRAP).accessibility_label("Wrap")
    ///                 .on_change(cx.listener(|s, e: &ToggleEvent, _| s.wrap = e.checked)))
    ///             .overflow_menu(cx)
    ///     }
    /// }
    /// ```
    #[track_caller]
    pub fn overflow_menu<T>(self, cx: &ViewContext<'_, T>) -> Element {
        let vertical = self.root.0.surface == Surface::Part(Part::Toolbar { vertical: true });
        let mut entries: Vec<(ToolbarItem, Option<MenuItem>)> = Vec::new();
        for child in &self.root.0.children {
            let item = menu_item(child);
            entries.push(match item {
                Some(_) => (ToolbarItem::Moves, item),
                None if child.0.surface == Surface::Part(Part::Separator) => {
                    (ToolbarItem::Separator, None)
                }
                None => (ToolbarItem::Stays, None),
            });
        }
        let items = entries.iter().map(|(item, _)| *item).collect();
        let shown: Entity<Option<usize>> = local(cx, self.root.0.key.clone());
        let publish = shown.clone();
        let more = crate::icon_button(if vertical {
            Icon::ELLIPSIS_VERTICAL
        } else {
            Icon::ELLIPSIS
        })
        .key(self.root.0.key.clone().unwrap_or_else(|| "more".into()))
        .accessibility_label("More");
        let more = menu_button(cx, more, || {
            let shown = shown.read(cx).unwrap_or(usize::MAX);
            let (mut menu, mut index) = (Menu::new("More"), 0);
            for (_, item) in entries.into_iter().filter(|e| e.0 != ToolbarItem::Stays) {
                match item {
                    Some(item) => {
                        if index >= shown {
                            menu = menu.item(item);
                        }
                        index += 1;
                    }
                    None if index > shown => menu = menu.separator(),
                    None => {}
                }
            }
            menu
        })
        .key("more");
        let mut root = self.root.child(more).flex_shrink(1.);
        root = if vertical {
            root.fill_height().min_height(0.)
        } else {
            root.fill_width().min_width(0.)
        };
        root.0.input.get_or_insert_with(Default::default).toolbar =
            Some(Box::new(ToolbarOverflow {
                axis: if vertical {
                    Axis::Vertical
                } else {
                    Axis::Horizontal
                },
                items,
                shown: callback(move |count: &usize, cx| {
                    let count = *count;
                    publish.try_update(cx, |shown, _| {
                        *shown = Some(count);
                        Dispatch::Handled
                    })
                }),
            }));
        root
    }
}
/// What a menu needs to stand in for a toolbar item, gathered from its description.
#[derive(Default)]
struct Found<'a> {
    button: Option<&'a Element>,
    /// It has a control that a menu item cannot stand in for.
    other: bool,
    icon: Option<Icon>,
    text: String,
}
impl<'a> Found<'a> {
    fn collect(&mut self, element: &'a Element) {
        let input = element.0.input.as_ref();
        if input.is_some_and(|p| p.overlay.is_some()) {
            return;
        }
        // Menu buttons, whose closed menu is not described.
        self.other |= input.is_some_and(|p| p.menu_keys.is_some());
        match &element.0.kind {
            ElementKind::Button { text, .. } => {
                let expands = element
                    .0
                    .semantics
                    .as_ref()
                    .is_some_and(|s| s.expanded.is_some());
                self.other |= expands || self.button.replace(element).is_some();
                self.text.extend(text.as_deref());
            }
            ElementKind::Label(text) => self.add_text(text),
            ElementKind::RichText(rich) => self.add_text(&rich.text),
            ElementKind::Custom(_) if self.text.is_empty() => {
                self.icon = self.icon.take().or(crate::icons::shown_icon(element));
            }
            ElementKind::TextInput { .. }
            | ElementKind::Scrollbar(_)
            | ElementKind::Splitter(_)
            | ElementKind::Component(_) => self.other = true,
            _ => {}
        }
        for child in &element.0.children {
            self.collect(child);
        }
    }
    fn add_text(&mut self, text: &str) {
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        self.text.push_str(text);
    }
}
/// The menu item for a toolbar item that is one named button.
fn menu_item(element: &Element) -> Option<MenuItem> {
    let mut found = Found::default();
    found.collect(element);
    let button = found.button.filter(|_| !found.other)?;
    let ElementKind::Button {
        listener, disabled, ..
    } = &button.0.kind
    else {
        return None;
    };
    let semantics = button.0.semantics.as_ref();
    let label = semantics.and_then(|s| s.label.as_deref());
    let label = label.unwrap_or(&found.text);
    if label.is_empty() {
        return None;
    }
    let disabled = *disabled || semantics.is_some_and(|s| s.disabled);
    let mut item = MenuItem::new(label).enabled(!disabled);
    if let Some(icon) = found.icon {
        item = item.icon(icon);
    }
    if let Some(checked) = semantics.and_then(|s| s.checked) {
        item = item.checked(checked == Checked::True);
    }
    if button.0.button_variant == ButtonVariant::Danger {
        item = item.danger();
    }
    if let Some(listener) = listener {
        item = item.on_click(listener.clone());
    }
    Some(item)
}
impl IntoElement for Toolbar {
    fn into_element(self) -> Element {
        self.root
    }
}

/// What a [`toggle_button`] shows: a caption, an icon, or any element.
pub enum ToggleContent {
    /// A caption, which also names the button.
    Text(String),
    /// An icon alone, centered in a square button. The button needs an
    /// accessible name.
    Icon(Icon),
    /// Composed content, such as a label with a leading icon.
    Element(Box<Element>),
}
impl From<&str> for ToggleContent {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}
impl From<String> for ToggleContent {
    fn from(text: String) -> Self {
        Self::Text(text)
    }
}
impl From<Icon> for ToggleContent {
    fn from(icon: Icon) -> Self {
        Self::Icon(icon)
    }
}
impl From<Element> for ToggleContent {
    fn from(element: Element) -> Self {
        Self::Element(Box::new(element))
    }
}

/// Controlled toggle button builder; see [`toggle_button`].
#[must_use = "attach the toggle button to a parent or return it from View::view"]
pub struct ToggleButton {
    root: Element,
    pressed: bool,
    disabled: bool,
    change: Option<Listener<ToggleEvent>>,
}
root_builders!(ToggleButton);

/// A quiet button that stays pressed while `pressed` is true, such as a
/// formatting or view option in a toolbar.
///
/// Unpressed, it looks like a [`ButtonVariant::Quiet`] button. Pressed, it has
/// the [`ThemeColor::RowSelected`] fill with [`ThemeColor::Text`] content.
/// It is a [`SemanticRole::Button`] whose check state publishes the pressed
/// state. Clicks, Enter, Space and assistive activation propose the opposite
/// state through [`ToggleButton::on_change`].
///
/// An icon toggle is an [`crate::icon_button`]: square and
/// [`crate::ThemeMetrics::input_height`] on each side. Like an icon button, it
/// must have an accessible name; preparation fails with
/// [`crate::UiError::MissingAccessibleName`] without one.
///
/// ```
/// use rxui::{Icon, prelude::*};
/// struct Find { case: bool, words: bool }
/// impl View for Find {
///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
///         row().gap(4.)
///             .child(toggle_button(self.case, "Aa").accessibility_label("Match case")
///                 .on_change(cx.listener(|s, e: &ToggleEvent, _| s.case = e.checked)))
///             .child(toggle_button(self.words, Icon::TEXT_WRAP).accessibility_label("Wrap")
///                 .on_change(cx.listener(|s, e: &ToggleEvent, _| s.words = e.checked)))
///     }
/// }
/// ```
pub fn toggle_button(pressed: bool, content: impl Into<ToggleContent>) -> ToggleButton {
    let root = match content.into() {
        ToggleContent::Text(text) => button(text).variant(ButtonVariant::Quiet),
        ToggleContent::Icon(icon) => crate::icon_button(icon),
        ToggleContent::Element(element) => button(*element).variant(ButtonVariant::Quiet),
    };
    ToggleButton {
        root,
        pressed,
        disabled: false,
        change: None,
    }
}
impl ToggleButton {
    /// Receives the proposed next state. Without a listener the button still
    /// focuses and activates but cannot change.
    pub fn on_change(mut self, listener: Listener<ToggleEvent>) -> Self {
        Listener::append(&mut self.change, listener);
        self
    }
    /// Disables activation and removes the button from Tab traversal. A
    /// pressed button keeps its fill.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}
impl IntoElement for ToggleButton {
    fn into_element(self) -> Element {
        let mut root = self
            .root
            .disabled(self.disabled)
            .accessibility_checked(self.pressed);
        if self.pressed {
            root = root
                .background(ThemeColor::RowSelected)
                .color(ThemeColor::Text)
                .disabled_style(PaintStyle::new().color(ThemeColor::TextDisabled));
        }
        if let Some(listener) = self.change {
            let next = ToggleEvent {
                checked: !self.pressed,
            };
            root = root.on_click(listener.map(move |_: &ClickEvent| next));
        }
        root
    }
}
