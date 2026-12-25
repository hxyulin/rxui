//! One page with everything that `docs/design-0.3-style.md` describes.
use rxui_slice::{
    Align, Canvas, Entity, Gradient, Icon, Out, Shadow, TextRole, Ui, Value, View, scene::Color,
    theme,
};
use std::fmt::{self, Write};

pub struct Page {
    name: Value<String>,
    empty: Value<String>,
}
impl Page {
    pub fn new() -> Entity<Self> {
        Entity::new(Self {
            name: Value::new("Channel 4".to_owned()),
            empty: Value::default(),
        })
    }
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill_width()
            .fill_height()
            .padding(20.)
            .gap(14.)
            .show(|ui| {
                texts(ui);
                ui.text(|_, out| rich(out))
                    .wrap()
                    .width(700.)
                    .on_link(|_, _, _| {});
                buttons(ui);
                ui.row().gap(8.).align(Align::Center).show(|ui| {
                    ui.text_input(&self.name).width(150.);
                    ui.text_input(&self.empty).placeholder("Search").width(150.);
                    ui.text_input(&self.empty)
                        .placeholder("Disabled")
                        .width(150.)
                        .disabled(true);
                });
                icons(ui);
                boxes(ui);
                ui.row().gap(16.).show(|ui| {
                    for is_busy in [false, true] {
                        above_picture(ui, is_busy);
                    }
                });
            });
    }
}
fn texts(ui: &mut Ui<'_, Page>) {
    ui.row().gap(16.).align(Align::End).show(|ui| {
        ui.label("Title").text_role(TextRole::Title);
        ui.label("Heading").text_role(TextRole::Heading);
        ui.label("Subheading").text_role(TextRole::Subheading);
        ui.label("Body text");
        ui.label("Caption")
            .text_role(TextRole::Caption)
            .color(theme::TEXT_MUTED);
    });
}
fn rich(out: &mut Out) -> fmt::Result {
    out.push("Saved ")?;
    write!(out.bold(), "{} files", 12)?;
    out.push(" to ")?;
    out.monospace().push("~/records/0412")?;
    out.push(". ")?;
    out.link(0).push("Open the folder")?;
    out.push(" or ")?;
    out.link(1).bold().push("undo")?;
    out.push(". ")?;
    out.italic().push("Two of them are large. ")?;
    out.color(theme::WARNING).push("Less than 2 GB are free")?;
    out.push(", ")?;
    out.strikethrough().push("not 20 GB")?;
    out.push(" as ")?;
    out.underline().push("before")?;
    out.push(".")
}
fn boxes(ui: &mut Ui<'_, Page>) {
    ui.row().gap(18.).align(Align::Center).show(|ui| {
        ui.label("Popover")
            .padding(12.)
            .radius(8.)
            .background(theme::RAISED)
            .border(1.)
            .border_color(theme::BORDER)
            .shadow(theme::POPOVER_SHADOW);
        ui.label("Dialog")
            .padding(12.)
            .radius(8.)
            .background(theme::RAISED)
            .border(1.)
            .border_color(theme::BORDER)
            .shadow(theme::MODAL_SHADOW);
        ui.label("Hard ring")
            .padding(12.)
            .radius(8.)
            .background(theme::RAISED)
            .shadow(Shadow::new(theme::ACCENT).spread(1.));
        ui.label("Down")
            .padding(12.)
            .radius(8.)
            .border(1.)
            .border_color(theme::BORDER)
            .background(Gradient::down(theme::CONTROL_PRESSED, theme::SURFACE));
        ui.label("To the right")
            .padding(12.)
            .background(Gradient::right(theme::ACCENT_SUBTLE, theme::DANGER_SUBTLE));
        ui.label("Top corners")
            .padding(12.)
            .radii([10., 10., 0., 0.])
            .background(theme::SURFACE)
            .border_bottom(2.)
            .border_color(theme::ACCENT);
        ui.label("Sides")
            .padding(12.)
            .border_left(3.)
            .border_top(1.)
            .border_color(theme::WARNING);
    });
    ui.row().gap(16.).show(|ui| {
        ui.label("Usual 0123").tabular();
        ui.label("Monospace 0123").monospace();
        ui.label("Italic 0123").italic();
        ui.label("Bold 0123").font_weight(700);
    });
}
/// White text with a shadow above a bright or a busy picture.
fn above_picture(ui: &mut Ui<'_, Page>, is_busy: bool) {
    let white = Color::rgba(255, 255, 255, 255);
    ui.stack().width(340.).height(90.).clip().show(|ui| {
        ui.canvas(move |_, c: &mut Canvas| picture(c, [340., 90.], is_busy))
            .fill_width()
            .fill_height();
        ui.column().padding(10.).gap(4.).show(|ui| {
            ui.label("12 : 7")
                .font_size(32.)
                .font_weight(600)
                .color(white)
                .text_shadow(theme::TEXT_SHADOW);
            ui.label("Channel 4, 5.8 GHz")
                .leading_icon(Icon::STAR)
                .color(white)
                .text_shadow(theme::TEXT_SHADOW);
        });
    });
}
/// White, or many small boxes of random colors.
pub fn picture(c: &mut Canvas, [width, height]: [f32; 2], is_busy: bool) {
    c.fill_rect([0., 0., width, height], 0., Color::rgba(255, 255, 255, 255));
    if !is_busy {
        return;
    }
    let mut seed = 7u32;
    let mut next = |most: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 65536. * most
    };
    for _ in 0..700 {
        let rect = [
            next(width) - 6.,
            next(height) - 6.,
            2. + next(16.),
            2. + next(16.),
        ];
        let [r, g, b] = [next(255.), next(255.), next(255.)].map(|v| v as u8);
        c.fill_rect(rect, 0., Color::rgba(r, g, b, 255));
    }
}
fn buttons(ui: &mut Ui<'_, Page>) {
    for disabled in [false, true] {
        ui.row()
            .gap(8.)
            .align(Align::Center)
            .disabled(disabled)
            .show(|ui| {
                ui.button("Usual");
                ui.button("Save").primary().leading_icon(Icon::SAVE);
                ui.button("Quiet").quiet();
                ui.button("Delete").danger().leading_icon(Icon::TRASH);
                ui.button("More").trailing_icon(Icon::CHEVRON_DOWN);
                ui.icon_button(Icon::X, "Close");
                ui.icon_button(Icon::SETTINGS, "Settings");
            });
    }
}
fn icons(ui: &mut Ui<'_, Page>) {
    let all: Vec<Icon> = Icon::built_in().collect();
    ui.column().gap(6.).show(|ui| {
        for line in all.chunks(28) {
            ui.row().gap(6.).show(|ui| {
                for icon in line {
                    ui.icon(*icon);
                }
            });
        }
    });
    let states = [
        (Icon::CIRCLE_CHECK, theme::SUCCESS, "Connected"),
        (Icon::TRIANGLE_ALERT, theme::WARNING, "Weak signal"),
        (Icon::CIRCLE_X, theme::DANGER, "No connection"),
    ];
    ui.row().gap(16.).show(|ui| {
        for (icon, color, text) in states {
            ui.label(text).leading_icon(icon).color(color);
        }
        ui.icon(Icon::STAR.fill()).size(24.).color(theme::ACCENT);
    });
}
