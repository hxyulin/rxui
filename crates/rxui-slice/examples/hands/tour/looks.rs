//! The themes, the density, and the system that switches to dark.
use super::{Check, Checks, open_settings};
use rxui_slice::{
    Align, ColorScheme, Cx, Density, Entity, Icon, TextRole, Theme, ThemeMode, Themes, Ui, Value,
    View, theme,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Look {
    System,
    Light,
    Dark,
    HighContrast,
}
impl Look {
    const ALL: [Self; 4] = [Self::System, Self::Light, Self::Dark, Self::HighContrast];
    fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::HighContrast => "High contrast",
        }
    }
}
pub struct Looks {
    look: Value<Look>,
    density: Value<Density>,
    tried: Vec<Look>,
    name: Value<String>,
    colors: Check,
    sizes: Check,
    system: Check,
    title: Check,
}
impl Looks {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let page = Self {
            look: Value::new(Look::System),
            density: Value::new(Density::Balanced),
            tried: Vec::new(),
            name: Value::new("Channel 4".into()),
            colors: checks.seen(
                "colors",
                "Press “Light”, “Dark” and “High contrast”. Texts, icons and shadows look right in each.",
            ),
            sizes: checks.seen(
                "sizes",
                "Press “Compact”. Everything gets a little smaller, and nothing is cut.",
            ),
            system: checks.seen(
                "system",
                "Press “System”, then “Settings”. Switch the Mac between light and dark there. This window follows at once.",
            ),
            title: checks.judged("title", "With “System”, the title bar has the colors of the window."),
        };
        let page = Entity::new(page);
        page.update(|_, cx| {
            let scheme = cx.system().color_scheme;
            cx.on_change(&scheme, |this: &mut Self, scheme, _| {
                if this.look.get() == Look::System {
                    this.system.see(match scheme {
                        Some(ColorScheme::Dark) => "the system became dark",
                        _ => "the system became light",
                    });
                }
            });
        });
        page
    }
    pub fn checks(&self) -> Vec<Check> {
        [&self.colors, &self.sizes, &self.system, &self.title]
            .map(Check::clone)
            .to_vec()
    }
    fn choose(&mut self, look: Look, cx: &mut Cx<'_, Self>) {
        self.look.set(look);
        set(look, cx);
        if look != Look::System && !self.tried.contains(&look) {
            self.tried.push(look);
        }
        if self.tried.len() == Look::ALL.len() - 1 {
            self.colors.see("all three were visible");
        }
    }
    fn choose_density(&mut self, density: Density, cx: &mut Cx<'_, Self>) {
        self.density.set(density);
        cx.set_density(density);
        if density == Density::Compact {
            self.sizes.see("the small sizes were visible");
        }
    }
}
fn set(look: Look, cx: &mut Cx<'_, Looks>) {
    // High contrast has no mode of its own, because it follows the system.
    cx.set_themes(match look {
        Look::HighContrast => Themes {
            light: Theme::high_contrast(),
            ..Themes::default()
        },
        _ => Themes::default(),
    });
    cx.set_theme_mode(match look {
        Look::System => ThemeMode::System,
        Look::Dark => ThemeMode::Dark,
        Look::Light | Look::HighContrast => ThemeMode::Light,
    });
}
fn samples(ui: &mut Ui<'_, Looks>, name: &Value<String>) {
    ui.row().gap(16.).align(Align::End).show(|ui| {
        ui.label("Title").text_role(TextRole::Title);
        ui.label("Heading").text_role(TextRole::Heading);
        ui.label("Body text");
        ui.label("Caption")
            .text_role(TextRole::Caption)
            .color(theme::TEXT_MUTED);
        ui.label("0x7f00").monospace();
        ui.label("Italic").italic();
    });
    for is_disabled in [false, true] {
        ui.row().gap(8.).disabled(is_disabled).show(|ui| {
            ui.button("Save").leading_icon(Icon::SAVE);
            ui.button("Delete").danger().leading_icon(Icon::TRASH);
            ui.button("More").quiet().trailing_icon(Icon::CHEVRON_DOWN);
            ui.text_input(name).accessibility_label("Name").width(150.);
        });
    }
    ui.row().gap(16.).show(|ui| {
        for (icon, color, text) in [
            (Icon::CIRCLE_CHECK, theme::SUCCESS, "Connected"),
            (Icon::TRIANGLE_ALERT, theme::WARNING, "Weak signal"),
            (Icon::CIRCLE_X, theme::DANGER, "No connection"),
        ] {
            ui.label(text).leading_icon(icon).color(color);
        }
    });
    ui.row().gap(12.).show(|ui| {
        for icon in [
            Icon::SEARCH,
            Icon::SETTINGS,
            Icon::FOLDER_OPEN,
            Icon::LOCK,
            Icon::GIT_BRANCH,
            Icon::BUG,
            Icon::HOUSE,
            Icon::STAR.fill(),
        ] {
            ui.icon(icon).size(20.);
        }
    });
    ui.row().gap(32.).margin_left(8.).margin_top(4.).show(|ui| {
        for (text, shadow) in [
            ("Popup", theme::POPOVER_SHADOW),
            ("Dialog", theme::MODAL_SHADOW),
        ] {
            ui.label(text)
                .padding_x(28.)
                .padding_y(18.)
                .radius(theme::RADIUS_LARGE)
                .background(theme::RAISED)
                .border(1.)
                .border_color(theme::RAISED_BORDER)
                .shadow(shadow);
        }
    });
}
impl View for Looks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_unmount(|_, cx| {
            set(Look::System, cx);
            cx.set_density(Density::Balanced);
        });
        ui.column().fill_width().fill_height().gap(18.).show(|ui| {
            ui.row().gap(6.).show(|ui| {
                for look in Look::ALL {
                    let color = self.look.derive(move |now| chosen(*now == look));
                    ui.button(look.name())
                        .key(look)
                        .border_color(color)
                        .on_click(move |this, cx| this.choose(look, cx));
                }
                ui.button("Settings")
                    .quiet()
                    .leading_icon(Icon::SETTINGS)
                    .on_click(|_, _| open_settings("Appearance"));
            });
            ui.row().gap(6.).show(|ui| {
                for (density, name) in [
                    (Density::Balanced, "Balanced"),
                    (Density::Compact, "Compact"),
                ] {
                    let color = self.density.derive(move |now| chosen(*now == density));
                    ui.button(name)
                        .key(name)
                        .border_color(color)
                        .on_click(move |this, cx| this.choose_density(density, cx));
                }
            });
            ui.block()
                .fill_width()
                .height(1.)
                .background(theme::DIVIDER);
            samples(ui, &self.name);
        });
    }
}
fn chosen(is_chosen: bool) -> rxui_slice::Color {
    match is_chosen {
        true => theme::ACCENT,
        false => theme::BORDER,
    }
}
