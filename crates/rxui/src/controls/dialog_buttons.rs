//! The buttons at the end of a dialog, in the order of the system.
use crate::{Control, Justify, Ui};
use std::fmt;

/// The order of the buttons of a dialog, from the left. See [`dialog_buttons`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogButtonOrder {
    /// "Don't save", "Cancel", "Save", as on macOS and in GNOME.
    AffirmativeLast,
    /// "Save", "Don't save", "Cancel", as on Windows and in KDE.
    AffirmativeFirst,
}
impl DialogButtonOrder {
    /// The one of the system. A desktop on Linux that is not KDE, and a browser, which does not tell
    /// the system, have the one of macOS.
    pub fn of_system() -> Self {
        if cfg!(windows) {
            return Self::AffirmativeFirst;
        }
        match std::env::var("XDG_CURRENT_DESKTOP") {
            Ok(desktop) if cfg!(target_os = "linux") => Self::of_desktop(&desktop),
            _ => Self::AffirmativeLast,
        }
    }
    /// The variable has several names if a desktop is made of another one.
    pub(crate) fn of_desktop(names: &str) -> Self {
        match names.split(':').any(|name| name == "KDE") {
            true => Self::AffirmativeFirst,
            false => Self::AffirmativeLast,
        }
    }
}

type Buttons<'f, V> = Option<Box<dyn FnOnce(&mut Ui<'_, V>) + 'f>>;
/// The buttons of a dialog, from [`dialog_buttons`].
#[must_use = "`ui.add` shows it"]
pub struct DialogButtons<'f, V: 'static> {
    order: DialogButtonOrder,
    affirmative: Buttons<'f, V>,
    alternative: Buttons<'f, V>,
    cancel: Buttons<'f, V>,
}
impl<V> fmt::Debug for DialogButtons<'_, V> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DialogButtons")
            .field("order", &self.order)
            .finish_non_exhaustive()
    }
}
/// Shows the buttons of a dialog at the right, in the order of the system.
///
/// ```
/// # use rxui::{Ui, Value, View};
/// use rxui::controls::dialog_buttons;
/// # struct Page { draft: Value<Option<String>> }
/// # impl Page { fn save(&self) {} }
/// # impl View for Page {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// ui.add(
///     dialog_buttons(ui)
///         .affirmative(|ui| {
///             ui.button("Save").primary().default_button().on_click(|this, _| this.save());
///         })
///         .cancel(|ui| {
///             ui.button("Cancel").on_click(|this, _| this.draft.set(None));
///         }),
/// );
/// #     }
/// # }
/// ```
///
/// Each function runs once and can write several buttons. `ui` only tells which view the listeners
/// get. Tab goes through the buttons in the order that is shown. Escape closes a dialog also without
/// a button.
pub fn dialog_buttons<'f, V: 'static>(_: &Ui<'_, V>) -> DialogButtons<'f, V> {
    DialogButtons {
        order: DialogButtonOrder::of_system(),
        affirmative: None,
        alternative: None,
        cancel: None,
    }
}
impl<'f, V: 'static> DialogButtons<'f, V> {
    /// Another order than the one of the system, for example for a picture or a test.
    pub fn order(mut self, order: DialogButtonOrder) -> Self {
        self.order = order;
        self
    }
    /// The button that does what the dialog is for, such as "Save".
    pub fn affirmative(mut self, f: impl FnOnce(&mut Ui<'_, V>) + 'f) -> Self {
        self.affirmative = Some(Box::new(f));
        self
    }
    /// The button that goes on in another way, such as "Don't save".
    pub fn alternative(mut self, f: impl FnOnce(&mut Ui<'_, V>) + 'f) -> Self {
        self.alternative = Some(Box::new(f));
        self
    }
    /// The button that closes the dialog and does nothing.
    pub fn cancel(mut self, f: impl FnOnce(&mut Ui<'_, V>) + 'f) -> Self {
        self.cancel = Some(Box::new(f));
        self
    }
}
impl<V: 'static> Control<V> for DialogButtons<'_, V> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let (yes, other, no) = (self.affirmative, self.alternative, self.cancel);
        let from_left = match self.order {
            DialogButtonOrder::AffirmativeLast => [other, no, yes],
            DialogButtonOrder::AffirmativeFirst => [yes, other, no],
        };
        ui.row()
            .fill_width()
            .gap(8.)
            .justify(Justify::End)
            .show(|ui| {
                for buttons in from_left.into_iter().flatten() {
                    buttons(ui);
                }
            });
    }
}
