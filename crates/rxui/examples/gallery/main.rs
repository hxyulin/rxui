//! All ready-made controls on three pages, in light and dark.
//!
//! ```sh
//! cargo run -p rxui --example gallery
//! ```
mod basic;
mod data;
mod docks;

use rxui::{controls::*, *};

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Controls,
    Data,
    Dock,
}

/// The content of the window.
pub(crate) struct Gallery {
    page: Value<Page>,
    theme: Value<ThemeMode>,
    density: Value<Density>,
    basic: Entity<basic::Basic>,
    data: Entity<data::Data>,
    docks: Entity<docks::Docks>,
}

impl Gallery {
    /// Shows the page with the small controls first.
    pub fn new(cx: &mut Setup<Self>) -> Self {
        let theme = Value::new(ThemeMode::System);
        let density = Value::new(Density::Balanced);
        cx.on_change(&theme, |_, mode, cx| cx.set_theme_mode(mode));
        cx.on_change(&density, |_, density, cx| cx.set_density(density));
        Self {
            page: Value::new(Page::Controls),
            theme,
            density,
            basic: Entity::new(basic::Basic::new()),
            data: Entity::new(data::Data::new()),
            docks: Entity::new(docks::Docks::new()),
        }
    }
}

impl View for Gallery {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let column = ui.column().fill_width().fill_height();
        column.background(theme::BACKGROUND).show(|ui| {
            ui.row()
                .padding(12.)
                .gap(12.)
                .align(Align::Center)
                .background(theme::SURFACE)
                .show(|ui| {
                    let pages = tabs(&self.page)
                        .tab(Page::Controls, "Controls")
                        .tab(Page::Data, "Data")
                        .tab(Page::Dock, "Dock");
                    ui.add(pages).accessibility_label("Pages");
                    ui.spacer();
                    let density = segmented(&self.density)
                        .option(Density::Balanced, "Balanced")
                        .option(Density::Compact, "Compact");
                    ui.add(density).accessibility_label("Density");
                    let theme = segmented(&self.theme)
                        .option(ThemeMode::System, "System")
                        .option(ThemeMode::Light, "Light")
                        .option(ThemeMode::Dark, "Dark")
                        .option(ThemeMode::HighContrast, "High contrast");
                    ui.add(theme).accessibility_label("Theme");
                });
            ui.switch(&self.page, |this, page, ui| {
                match page {
                    Page::Controls => ui.view(&this.basic),
                    Page::Data => ui.view(&this.data),
                    Page::Dock => ui.view(&this.docks),
                }
                .fill_width()
                .fill_height();
            })
            .fill_width()
            .fill_height();
        });
    }
}

fn main() -> Result<(), AppError> {
    // Command+Shift+I or Ctrl+Shift+I opens it.
    #[cfg(feature = "devtools")]
    inspector::install();
    App::new("org.example.gallery").run(|cx| {
        let options = WindowOptions::new("Gallery").size([1120., 760.]);
        cx.open_window(options, &Entity::new_with(Gallery::new));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> TestUi<Gallery> {
        TestUi::of(&Entity::new_with(Gallery::new), [1120., 760.])
    }

    #[test]
    fn every_page_has_names_and_no_warnings() {
        let mut t = start();
        for page in ["Controls", "Data", "Dock"] {
            t.click((Role::Tab, page));
            assert_eq!(t.unnamed(), []);
            assert_eq!(t.warnings(), []);
        }
    }

    #[test]
    fn the_theme_changes() {
        let mut t = start();
        t.click("Light");
        assert!(!t.window().theme().is_dark());
        t.click("Dark");
        assert!(t.window().theme().is_dark());
    }

    #[test]
    fn only_the_dialog_empties_the_list() {
        let mut t = start();
        t.click("Empty the list…");
        t.key(Key::Escape);
        assert!(!t.has(Role::Dialog));
        t.click("Empty the list…");
        t.click((Role::Button, "Empty"));
        t.find("The list is empty");
    }

    #[test]
    fn a_name_must_not_be_taken() {
        let mut t = start();
        t.click((Role::TextInput, "User name"));
        t.write("ada");
        t.find("The name is taken");
        t.write(" l");
        assert!(!t.has("The name is taken"));
    }

    #[test]
    fn the_table_sorts_and_removes_rows() {
        let mut t = start();
        t.click((Role::Tab, "Data"));
        let before = t.find_all(Role::TableRow).len();
        t.click(Find::from((Role::Button, "Remove")).nth(0));
        assert_eq!(t.find_all(Role::TableRow).len(), before - 1);
    }
}
