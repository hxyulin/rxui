//! Panels in tabs and splits that the user arranges.
mod area;
mod arrange;
mod layout;
mod state;
mod strip;

pub use layout::{DockLayout, DockLayoutError, DockNode, DockWindow};
pub use state::{DockPanel, DockState, DockTarget};

use crate::{Content, Control, Cx, Listens, Menu, MenuItem, Ui};
use area::{AreaView, Settings};
use std::rc::Rc;

/// Panels in tabs and splits, from [`dock`].
pub struct Dock(Settings);
/// Shows the panels of a [`DockState`]. It fills its room.
///
/// Keep the state and panel registrations across builds. Create them in the view's constructor
/// or in [`Ui::keep`] when the panel uses [`Ui::content`]. Recreating the state on each build
/// resets the layout and can keep the dock from settling.
///
/// The user drags a tab to another place in its strip, into other tabs, to a side of them, or out of
/// the window, which gives it a window of its own. A preview shows the new place, and Escape ends the
/// drag. The bars between the panels keep least sizes. If there is no room for those, the dock
/// scrolls. Tabs without room are in a menu at the end of their strip.
///
/// | Key | Where | What it does |
/// | --- | --- | --- |
/// | Left, Right, Home, End | tabs | shows another tab |
/// | Delete, Backspace | tabs | closes the panel |
/// | Alt with an arrow | tabs | moves the panel along the tabs, and into the ones beside them |
/// | the key for a menu, Shift+F10 | tabs | opens the menu of the tab |
/// | Control+Tab, Control+PageDown | in a panel too | shows the next tab |
/// | Control+Shift+Tab, Control+PageUp | in a panel too | shows the tab before |
/// | F6, Shift+F6 | in a panel too | goes to the next tabs, or to those before |
/// | the arrows, Escape during a drag | a bar | moves the bar, or brings it back |
///
/// A click with the middle button closes a panel, and a double click on a tab shows it in all of the
/// room of the dock.
///
/// ```
/// use rxui::{Entity, TestUi, Ui, View, controls::*};
///
/// struct Text(&'static str);
/// impl View for Text {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.label(self.0);
///     }
/// }
/// struct Shell {
///     dock: DockState,
/// }
/// impl View for Shell {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.add(dock(&self.dock));
///     }
/// }
/// let state = DockState::new(DockNode::row(
///     SplitPosition::Pixels(200.),
///     DockNode::tabs(["files", "search"]),
///     DockNode::tabs(["editor"]),
/// ));
/// state.add("files", DockPanel::new("Files", &Entity::new(Text("src"))));
/// state.add("search", DockPanel::new("Search", &Entity::new(Text("Nothing found"))));
/// state.add("editor", DockPanel::new("main.rs", &Entity::new(Text("fn main() {}"))).closable(false));
///
/// let mut t = TestUi::new(Shell { dock: state.clone() }, [800., 600.]);
/// t.click("Search");
/// assert!(t.has("Nothing found"));
/// // To store it, and to show it again at the next start:
/// let text = state.layout().to_string();
/// state.set_layout(&text.parse().unwrap_or_default());
/// ```
///
/// # Windows
///
/// The dock opens the windows of its panels when it appears, and closes them when it goes. So an
/// application whose main window closes can end. If the user closes the window of a panel, the panel
/// comes home. A [command](crate::Command) that nothing in such a window handles
/// goes to the elements around the dock, unless a dialog covers them. Other keys stay in their window.
///
/// - On Wayland, the application does not know where its windows are. A new one opens where the
///   compositor wants, and a stored layout brings back only its size.
/// - In a browser there are no other windows. The panels of windows in a stored layout come home,
///   and nothing offers a new window.
///
/// A panel that is not [`detachable`](DockPanel::detachable) stays in the main window.
pub fn dock(state: &DockState) -> Dock {
    Dock(Settings {
        state: state.clone(),
        least: [96., 72.],
        divider: 1.,
        tab_height: crate::theme::CONTROL_HEIGHT,
        empty: None,
        menu: None,
        actions: None,
        tab_content: None,
        close: None,
        commit: None,
    })
}
impl Dock {
    /// What shows when no panel is open, from [`Ui::content`]. A panel can be dropped there.
    pub fn empty(mut self, content: Content) -> Self {
        self.0.empty = Some(content);
        self
    }
    /// The least width and height of a panel with its tabs, 96 by 72 by default.
    pub fn min_size(mut self, size: [f32; 2]) -> Self {
        self.0.least = size.map(|v| v.max(1.));
        self
    }
    /// Width of vertical dividers and height of horizontal ones in logical pixels.
    /// Defaults to one. The pointer can grab a divider from three pixels on either side.
    pub fn divider_size(mut self, size: f32) -> Self {
        if size.is_finite() {
            self.0.divider = size.max(0.);
        }
        self
    }
    /// Height of this dock's tab strips, including their actions. Defaults to
    /// [the theme's control height](crate::theme::CONTROL_HEIGHT).
    pub fn tab_height(mut self, height: impl Into<crate::Size>) -> Self {
        self.0.tab_height = height.into();
        self
    }
    /// Changes the menu of a tab. `f` gets the name of the panel and the usual menu, and returns the
    /// one that shows, for example with other items. One without entries does not show. Other languages
    /// come from [`Cx::set_texts`](crate::Cx::set_texts).
    pub fn tab_menu(mut self, f: impl Fn(&str, Menu) -> Menu + 'static) -> Self {
        self.0.menu = Some(Rc::new(f));
        self
    }
    /// Custom controls for the active panel, between the tab overflow menu and
    /// [`Self::tab_actions`]. Return `None` for panels without controls.
    ///
    /// Build the content with [`Ui::content`]. Its elements share a row with the
    /// scrolling tabs. Use a horizontal scroll area for a wide toolbar and
    /// [`Self::tab_height`] to give it enough height. Switching panels unmounts
    /// these controls, so keep persistent state in the view.
    pub fn tab_content(mut self, f: impl Fn(&str) -> Option<Content> + 'static) -> Self {
        self.0.tab_content = Some(Rc::new(f));
        self
    }
    /// Buttons at the end of the strip for the panel that shows there. An item with an icon is a
    /// button with only that, and its title is the name.
    pub fn tab_actions(mut self, f: impl Fn(&str) -> Vec<MenuItem> + 'static) -> Self {
        self.0.actions = Some(Rc::new(f));
        self
    }
    /// Gets the name of a panel that the user wants to close. The application calls
    /// [`DockState::close`] or [`DockState::remove`], or asks first. Without this, the panel closes
    /// and keeps its state for [`DockState::open`].
    pub fn on_close<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, String, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.0.close = Some(ui.listener(f));
        self
    }
    /// Gets the layout after the user changed it: once at the end of a drag, and after a click or a
    /// key. The system does not tell when a window moves, so an application that stores the layout
    /// also reads [`DockState::layout`] at its end.
    pub fn on_commit<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, DockLayout, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.0.commit = Some(ui.listener(f));
        self
    }
}
impl<V: 'static> Control<V> for Dock {
    fn show(self, ui: &mut Ui<'_, V>) {
        let area = self.0.state.main().clone();
        let key = (
            self.0.state.address(),
            self.0.least.map(f32::to_bits),
            self.0.divider.to_bits(),
        );
        let parts = ui.keep(key, || area::Parts::new(&self.0, &area));
        ui.control(AreaView::new(Rc::new(self.0), area, parts), |this, ui| {
            this.show(ui);
        });
    }
}
