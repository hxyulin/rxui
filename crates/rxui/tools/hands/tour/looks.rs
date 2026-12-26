//! The themes, the density, and the system that switches to dark.
use super::{Check, Checks, here, open_settings};
use rxui::{
    Align, ColorScheme, Cx, Density, Entity, Icon, TextRole, ThemeMode, Ui, Value, View, theme,
};

const MODES: [ThemeMode; 4] = [
    ThemeMode::System,
    ThemeMode::Light,
    ThemeMode::Dark,
    ThemeMode::HighContrast,
];
fn name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "System",
        ThemeMode::Light => "Light",
        ThemeMode::Dark => "Dark",
        ThemeMode::HighContrast => "High contrast",
    }
}
pub struct Looks {
    mode: Value<ThemeMode>,
    density: Value<Density>,
    tried: Vec<ThemeMode>,
    name: Value<String>,
    colors: Check,
    sizes: Check,
    system: Check,
    title: Check,
}
impl Looks {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let page = Self {
            mode: Value::new(ThemeMode::System),
            density: Value::new(Density::Balanced),
            tried: Vec::new(),
            name: Value::new("Channel 4".into()),
            colors: checks.seen(
                "colors",
                "Press “Light”, “Dark” and “High contrast”. Texts, icons and shadows look right in each.",
            ),
            sizes: checks.seen(
                "sizes",
                here(
                    "Press “Compact”. Everything gets a little smaller, and nothing is cut.",
                    "Press “Compact”. Everything gets a little smaller, and nothing is cut. Then change the text size in the settings under “Accessibility”. The texts here follow.",
                ),
            ),
            system: checks.seen(
                "system",
                here(
                    "Press “System”, then “Settings”. Switch the Mac between light and dark there. This window follows at once.",
                    "Press “System”, then “Settings”. Switch between light and dark there, and choose another accent color. This window follows at once.",
                ),
            ),
            title: checks.judged("title", "The title bar has the colors of the window, also with “Light” and “Dark”."),
        };
        let page = Entity::new(page);
        page.update(|_, cx| {
            let scheme = cx.system().color_scheme;
            cx.on_change(&scheme, |this: &mut Self, scheme, _| {
                if this.mode.get() == ThemeMode::System {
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
    fn choose(&mut self, mode: ThemeMode, cx: &mut Cx<'_, Self>) {
        self.mode.set(mode);
        cx.set_theme_mode(mode);
        if mode != ThemeMode::System && !self.tried.contains(&mode) {
            self.tried.push(mode);
        }
        if self.tried.len() == MODES.len() - 1 {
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
            cx.set_theme_mode(ThemeMode::System);
            cx.set_density(Density::Balanced);
        });
        ui.column().fill_width().fill_height().gap(18.).show(|ui| {
            ui.row().gap(6.).show(|ui| {
                for mode in MODES {
                    let color = self.mode.derive(move |now| chosen(*now == mode));
                    ui.button(name(mode))
                        .key(mode)
                        .border_color(color)
                        .on_click(move |this, cx| this.choose(mode, cx));
                }
                ui.button("Settings")
                    .quiet()
                    .leading_icon(Icon::SETTINGS)
                    .on_click(|_, _| open_settings(here("Appearance", "colors")));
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
fn chosen(is_chosen: bool) -> rxui::Color {
    match is_chosen {
        true => theme::ACCENT,
        false => theme::BORDER,
    }
}
