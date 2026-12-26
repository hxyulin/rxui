//! The texts that RXUI itself shows, which an application can translate.
use crate::{
    entity::Cx,
    menu,
    record::{Setting, Text, TextSource},
    value::Value,
    words::Out,
};
use std::rc::Rc;

macro_rules! texts {
    ($($(#[$doc:meta])+ $name:ident $english:literal,)*) => {
        /// A text that RXUI itself shows, in controls and in the menus of macOS. They are English
        /// until [`App::texts`](crate::App::texts) or [`Cx::set_texts`] gives others.
        ///
        /// A control of an application can show one too: `ui.button(StandardText::Dismiss)`.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum StandardText {
            $($(#[$doc])+ $name,)*
        }
        impl StandardText {
            /// All of them, for a test of a translation.
            pub const ALL: &[Self] = &[$(Self::$name),*];
            /// The text without a translation.
            pub fn english(self) -> &'static str {
                match self {
                    $(Self::$name => $english,)*
                }
            }
        }
    };
}
texts! {
    /// The button of a toolbar for what does not fit.
    More "More",
    /// The button that closes a toast or a callout.
    Dismiss "Dismiss",
    /// The button that closes a tab.
    Close "Close",
    /// The button of a dock for the tabs that do not fit.
    AllTabs "All tabs",
    /// The mark for changes at a tab of a dock, for assistive technology.
    Modified "Modified",
    /// In the menu of a tab of a dock.
    SplitLeft "Split left",
    /// In the menu of a tab of a dock.
    SplitRight "Split right",
    /// In the menu of a tab of a dock.
    SplitUp "Split up",
    /// In the menu of a tab of a dock.
    SplitDown "Split down",
    /// In the menu of a tab of a dock.
    ToMainWindow "Move to the main window",
    /// In the menu of a tab of a dock.
    ToNewWindow "Move to a new window",
    /// In the menu of a tab of a dock.
    Maximize "Maximize",
    /// In the menu of a tab of a dock that shows one panel in full size.
    Restore "Restore",
    /// The name of a spinner for assistive technology.
    Loading "Loading",
    /// A combobox without a result.
    NoResults "No results",
    /// The title of [`Menu::edit`](crate::Menu::edit).
    Edit "Edit",
    /// [`MenuRole::Undo`](crate::MenuRole::Undo).
    Undo "Undo",
    /// [`MenuRole::Redo`](crate::MenuRole::Redo).
    Redo "Redo",
    /// [`MenuRole::Cut`](crate::MenuRole::Cut).
    Cut "Cut",
    /// [`MenuRole::Copy`](crate::MenuRole::Copy).
    Copy "Copy",
    /// [`MenuRole::Paste`](crate::MenuRole::Paste).
    Paste "Paste",
    /// [`MenuRole::SelectAll`](crate::MenuRole::SelectAll).
    SelectAll "Select All",
    /// The title of [`Menu::window`](crate::Menu::window).
    Window "Window",
    /// [`MenuRole::CloseWindow`](crate::MenuRole::CloseWindow).
    CloseWindow "Close Window",
    /// [`MenuRole::Minimize`](crate::MenuRole::Minimize).
    Minimize "Minimize",
    /// [`MenuRole::Zoom`](crate::MenuRole::Zoom).
    Zoom "Zoom",
    /// In the first menu of macOS. `{name}` is the name of the application.
    About "About {name}",
    /// In the first menu of macOS.
    Services "Services",
    /// In the first menu of macOS. `{name}` is the name of the application.
    Hide "Hide {name}",
    /// In the first menu of macOS.
    HideOthers "Hide Others",
    /// In the first menu of macOS.
    ShowAll "Show All",
    /// In the first menu of macOS. `{name}` is the name of the application.
    Quit "Quit {name}",
}

#[derive(Clone)]
struct Translate(Rc<dyn Fn(StandardText) -> String>);
impl PartialEq for Translate {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
thread_local! {
    static TEXTS: Value<Option<Translate>> = Value::new(None);
}
fn texts() -> Value<Option<Translate>> {
    TEXTS.with(Clone::clone)
}
/// Sets the texts of this thread.
pub(crate) fn set_texts<S: Into<String>>(f: impl Fn(StandardText) -> S + 'static) {
    texts().set(Some(Translate(Rc::new(move |text| f(text).into()))));
    menu::show_again();
}
/// Forgets the texts of an earlier test.
pub(crate) fn forget() {
    texts().set(None);
}
impl StandardText {
    /// The text as the user sees it now. A binding or a part follows it.
    pub fn get(self) -> String {
        texts().with(|texts| match texts {
            Some(texts) => texts.0(self),
            None => self.english().to_owned(),
        })
    }
}
impl From<StandardText> for Text {
    /// It follows [`Cx::set_texts`].
    fn from(text: StandardText) -> Self {
        Self(TextSource::Bound(Rc::new(move |out: &mut Out| {
            texts()
                .with(|texts| match texts {
                    Some(texts) => out.push(&texts.0(text)),
                    None => out.push(text.english()),
                })
                .expect("a text can always grow");
            Setting::Text
        })))
    }
}

impl<V: 'static> Cx<'_, V> {
    /// Gives the texts that RXUI itself shows in another language, such as "Dismiss" at a toast.
    /// `f` returns the text for each [`StandardText`], or its [`StandardText::english`].
    ///
    /// Controls follow at once, and so do the standard menus of macOS. The titles of a
    /// [`Menu`](crate::Menu) that exists already stay, so set the own menus again.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{StandardText, TestUi, Ui, View};
    ///
    /// struct Page;
    /// impl View for Page {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.on_mount(|_, cx| {
    ///             cx.set_texts(|text| match text {
    ///                 StandardText::Dismiss => "Schließen",
    ///                 other => other.english(),
    ///             });
    ///         });
    ///         ui.button(StandardText::Dismiss);
    ///     }
    /// }
    /// let mut t = TestUi::new(Page, [400., 300.]);
    /// assert!(t.has("Schließen"));
    /// ```
    pub fn set_texts<S: Into<String>>(&mut self, f: impl Fn(StandardText) -> S + 'static) {
        set_texts(f);
    }
}

#[cfg(test)]
mod tests {
    use crate::{Entity, Menu, MenuRole, StandardText};

    #[test]
    fn menus_have_the_texts_of_the_application() {
        Entity::new(()).update(|(), cx| {
            cx.set_texts(|text| match text {
                StandardText::Edit => "Bearbeiten".to_owned(),
                other => format!("<{}>", other.english()),
            });
        });
        assert_eq!(Menu::edit().title(), "Bearbeiten");
        assert_eq!(MenuRole::SelectAll.title(), "<Select All>");
        super::forget();
        assert_eq!(MenuRole::SelectAll.title(), "Select All");
        assert_eq!(StandardText::ALL.len(), 32);
    }
}
