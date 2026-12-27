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

    fn header(&self, width: f32, ui: &mut Ui<'_, Self>) {
        ui.row()
            .fill()
            .padding_x(20.)
            .gap(16.)
            .align(Align::Center)
            .background(theme::SURFACE)
            .show(|ui| {
                ui.label("RXUI")
                    .leading_icon(Icon::LAYOUT_GRID)
                    .text_role(TextRole::Subheading)
                    .color(theme::FOCUS);
                ui.divider().width(1.).height(20.);
                let pages = tabs(&self.page)
                    .tab(Page::Controls, "Controls")
                    .tab(Page::Data, "Data")
                    .tab(Page::Dock, "Dock");
                ui.add(pages).accessibility_label("Pages");
                ui.spacer();
                let densities = [
                    (Density::Balanced, "Balanced"),
                    (Density::Compact, "Compact"),
                ];
                let themes = [
                    (ThemeMode::System, "System"),
                    (ThemeMode::Light, "Light"),
                    (ThemeMode::Dark, "Dark"),
                    (ThemeMode::HighContrast, "High contrast"),
                ];
                if width < 1000. {
                    ui.add(select(&self.density).options(densities))
                        .width(108.)
                        .accessibility_label("Density");
                    ui.add(select(&self.theme).options(themes))
                        .width(132.)
                        .accessibility_label("Theme");
                } else {
                    ui.add(segmented(&self.density).options(densities))
                        .accessibility_label("Density");
                    ui.add(segmented(&self.theme).options(themes))
                        .accessibility_label("Theme");
                }
            });
    }
}

impl View for Gallery {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let column = ui.column().fill();
        column.background(theme::BACKGROUND).show(|ui| {
            ui.sized(|this, [width, _], ui| this.header(width, ui))
                .height(56.);
            ui.divider();
            ui.switch(&self.page, |this, page, ui| {
                match page {
                    Page::Controls => ui.view(&this.basic),
                    Page::Data => ui.view(&this.data),
                    Page::Dock => ui.view(&this.docks),
                }
                .fill();
            })
            .fill();
        });
    }
}

fn main() -> Result<(), AppError> {
    // Command+Shift+I or Ctrl+Shift+I opens it.
    #[cfg(feature = "devtools")]
    inspector::install_on_demand();
    App::new("org.example.gallery").run(|cx| {
        let options = WindowOptions::new("Gallery")
            .size([1120., 760.])
            .min_size([640., 360.]);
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
    fn every_page_fits_and_has_names_at_both_densities() {
        let mut t = start();
        for density in ["Balanced", "Compact"] {
            t.click(density);
            for width in [640., 960., 1000., 1120.] {
                t.resize([width, 540.]);
                for page in ["Controls", "Data", "Dock"] {
                    t.click((Role::Tab, page));
                    let clipped = t.clipped_controls();
                    assert!(
                        clipped.is_empty(),
                        "{page} at {width} ({density}): {clipped:?}"
                    );
                    assert_eq!(t.unnamed(), []);
                    assert_eq!(t.warnings(), []);
                }
            }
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
    fn the_panel_buttons_follow_the_visible_tabs() {
        let mut t = start();
        t.click((Role::Tab, "Dock"));
        let menu = (Role::Button, "menu.rs");
        assert_eq!(t.find(menu).checked, Some(Checked::No));
        t.click(menu);
        assert_eq!(t.find(menu).checked, Some(Checked::Yes));
        t.find("pub fn show() {}");
        t.click((Role::Button, "Reset layout"));
        assert_eq!(t.find(menu).checked, Some(Checked::No));
    }

    #[test]
    fn the_table_sorts_and_removes_rows() {
        let mut t = start();
        t.click((Role::Tab, "Data"));
        let column = |name: &'static str| (Role::ColumnHeader, name);
        t.click(column("Size"));
        assert_eq!(t.find(column("Size")).value, "ascending");
        assert!(t.drag_onto(column("Size"), column("Name")));
        let size_first =
            |t: &TestUi<Gallery>| t.find(column("Size")).rect[0] < t.find(column("Name")).rect[0];
        assert!(size_first(&t));
        t.click("Reset columns");
        assert!(!size_first(&t));
        let before = t.find_all(Role::TableRow).len();
        t.click(Find::from((Role::Button, "Remove")).nth(0));
        assert_eq!(t.find_all(Role::TableRow).len(), before - 1);
    }
}
