//! The buttons at the end of a dialog, in the order of the system.
use crate::{Control, Element, Justify, Ui, kinds};

/// What a button does to its dialog. See [`dialog_buttons`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DialogButtonRole {
    /// Does what the dialog is for, such as "Save".
    Affirmative,
    /// Goes on in another way, such as "Don't save".
    Alternative,
    /// Closes the dialog and does nothing.
    Cancel,
}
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
    /// The roles from the left.
    pub const fn roles(self) -> [DialogButtonRole; 3] {
        use DialogButtonRole::{Affirmative, Alternative, Cancel};
        match self {
            Self::AffirmativeLast => [Alternative, Cancel, Affirmative],
            Self::AffirmativeFirst => [Affirmative, Alternative, Cancel],
        }
    }
}

/// The buttons of a dialog, from [`dialog_buttons`].
#[derive(Clone, Copy, Debug)]
#[must_use = "`show` gives it its buttons"]
pub struct DialogButtons(DialogButtonOrder);
/// Shows the buttons of a dialog at the right, in the order of the system.
///
/// ```
/// # use rxui::{Ui, Value, View};
/// use rxui::controls::{DialogButtonRole, dialog_buttons};
/// # struct Page { draft: Value<Option<String>> }
/// # impl Page { fn save(&self) {} }
/// # impl View for Page {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// dialog_buttons().show(ui, |ui, role| match role {
///     DialogButtonRole::Affirmative => {
///         ui.button("Save").primary().default_button().on_click(|this, _| this.save());
///     }
///     DialogButtonRole::Alternative => {}
///     DialogButtonRole::Cancel => {
///         ui.button("Cancel").on_click(|this, _| this.draft.set(None));
///     }
/// });
/// #     }
/// # }
/// ```
///
/// Tab goes through them in the order that is shown. Escape closes a dialog also without a button.
pub fn dialog_buttons() -> DialogButtons {
    DialogButtons(DialogButtonOrder::of_system())
}
impl DialogButtons {
    /// Another order than the one of the system, for example for a picture or a test.
    pub fn order(mut self, order: DialogButtonOrder) -> Self {
        self.0 = order;
        self
    }
    /// Shows them. `buttons` runs once for each role and writes the buttons that have it, which can
    /// be none or several. As [`Ui::add`], this gives the builder of the whole.
    #[track_caller]
    pub fn show<'u, 'a, V: 'static>(
        self,
        ui: &'u mut Ui<'a, V>,
        buttons: impl FnMut(&mut Ui<'_, V>, DialogButtonRole),
    ) -> Element<'u, Ui<'a, V>, kinds::Control> {
        ui.add(Filled(self.0, buttons))
    }
}
struct Filled<F>(DialogButtonOrder, F);
impl<V: 'static, F: FnMut(&mut Ui<'_, V>, DialogButtonRole)> Control<V> for Filled<F> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let Self(order, mut buttons) = self;
        ui.row()
            .fill_width()
            .gap(8.)
            .justify(Justify::End)
            .show(|ui| {
                for role in order.roles() {
                    buttons(ui, role);
                }
            });
    }
}
