//! Complete native animation example. Buttons and menus animate their state paint
//! with the theme's durations, a menu and a dialog fade in and out, the theme switch
//! crossfades, and `cx.animate` drives a drawer width and a spring-loaded meter.
//! Nothing animates, and no frames are drawn, while the window is idle.
use rxui::prelude::*;
use std::time::Duration;

struct Rename;
impl Command for Rename {}
struct Duplicate;
impl Command for Duplicate {}
struct Delete;
impl Command for Delete {}

struct Demo {
    dialog: bool,
    drawer: bool,
    level: f32,
    dark: bool,
}
impl View for Demo {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let drawer = cx.animate(
            "drawer",
            if self.drawer { 220. } else { 56. },
            Transition::Theme,
        );
        let meter = cx.animate(
            "meter",
            self.level,
            Transition::spring(Spring::new(Duration::from_millis(450), 0.55)),
        );
        let reduce = cx.reduce_motion();
        // The menu's commands; their shortcuts work while the window has focus.
        let rename = cx.command(Rename, |_, _, _| {}).label("Rename");
        let duplicate = cx.command(Duplicate, |_, _, _| {}).label("Duplicate");
        let delete = cx.command(Delete, |_, _, _| {}).label("Delete");
        let controls = column()
            .gap(12.)
            .child(label("Implicit state transitions").text_role(TextRole::Subheading))
            .child(
                row()
                    .gap(8.)
                    .child(button("Default"))
                    .child(button("Primary").variant(ButtonVariant::Primary))
                    .child(button("Quiet").variant(ButtonVariant::Quiet))
                    .child(button("Snaps").no_transition())
                    .child(
                        button("Springy")
                            .hover_style(
                                PaintStyle::new()
                                    .background(ThemeColor::Accent)
                                    .color(ThemeColor::AccentText)
                                    .radius(18.),
                            )
                            .transition(Transition::spring(Spring::new(
                                Duration::from_millis(500),
                                0.5,
                            ))),
                    ),
            )
            .child(
                row()
                    .gap(8.)
                    .child(menu_button(cx, button("Actions"), || {
                        Menu::new("Actions")
                            .item(MenuItem::from(&rename).icon(Icon::PENCIL))
                            .item(MenuItem::from(&duplicate).icon(Icon::COPY))
                            .separator()
                            .item(MenuItem::from(&delete).icon(Icon::TRASH).danger())
                    }))
                    .child(button("Open dialog").on_click(cx.listener(|s, _, _| s.dialog = true)))
                    .child(
                        button(if self.dark {
                            "Light theme"
                        } else {
                            "Dark theme"
                        })
                        .on_click(cx.listener(|s, _, cx| {
                            s.dark = !s.dark;
                            let theme = if s.dark {
                                Theme::dark()
                            } else {
                                Theme::light()
                            };
                            let _ = cx.set_theme(theme);
                        })),
                    )
                    .child(
                        button(if reduce {
                            "Reduce motion: on"
                        } else {
                            "Reduce motion: off"
                        })
                        .on_click(cx.listener(|_, _, cx| {
                            let reduce = !cx.reduce_motion();
                            cx.set_reduce_motion(reduce);
                        })),
                    ),
            )
            .child(label("Animated values").text_role(TextRole::Subheading))
            .child(
                row()
                    .gap(8.)
                    .child(
                        button(if self.drawer {
                            "Collapse drawer"
                        } else {
                            "Expand drawer"
                        })
                        .on_click(cx.listener(|s, _, _| s.drawer = !s.drawer)),
                    )
                    .child(button("Fill meter").on_click(cx.listener(|s, _, _| {
                        s.level = if s.level < 0.9 { s.level + 0.3 } else { 0.1 };
                    }))),
            )
            .child(
                stack()
                    .width(320.)
                    .height(12.)
                    .radius(6.)
                    .background(ThemeColor::Control)
                    .child(
                        column()
                            .width(320. * meter.clamp(0., 1.))
                            .fill_height()
                            .radius(6.)
                            .background(ThemeColor::Accent),
                    ),
            )
            .child(
                label("Layout never animates implicitly; the drawer and meter use cx.animate.")
                    .color(ThemeColor::TextMuted),
            );
        let mut root = row()
            .fill_width()
            .fill_height()
            .background(ThemeColor::Background)
            .on_command(rename.clone())
            .on_command(duplicate.clone())
            .on_command(delete.clone())
            .child(
                column()
                    .width(drawer)
                    .fill_height()
                    .padding(12.)
                    .gap(8.)
                    .clip()
                    .background(ThemeColor::Surface)
                    .child(label("Drawer")),
            )
            .child(column().padding(24.).gap(16.).child(controls));
        if self.dialog {
            root = root.child(
                modal(
                    column()
                        .gap(12.)
                        .child(label("Discard changes?").text_role(TextRole::Subheading))
                        .child(
                            label("The dialog fades out after closing; focus returns at once.")
                                .color(ThemeColor::TextMuted),
                        )
                        .child(
                            row()
                                .gap(8.)
                                .child(
                                    button("Cancel")
                                        .on_click(cx.listener(|s, _, _| s.dialog = false)),
                                )
                                .child(
                                    button("Discard")
                                        .variant(ButtonVariant::Danger)
                                        .on_click(cx.listener(|s, _, _| s.dialog = false)),
                                ),
                        ),
                )
                .key("dialog")
                .width(360.)
                .padding(16.)
                .accessibility_label("Discard changes")
                .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.dialog = false)),
            );
        }
        root
    }
}
fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        cx.set_keymap(
            Keymap::new()
                .bind::<Rename>(Shortcut::new(
                    KeyboardKey::Function(2),
                    Modifiers::default(),
                ))
                .bind::<Duplicate>(Shortcut::primary("d")),
        );
        let root = cx.new(|_| Demo {
            dialog: false,
            drawer: true,
            level: 0.4,
            dark: true,
        });
        cx.open_window(
            WindowOptions::new()
                .title("RXUI — animation")
                .size(860., 420.),
            root,
        )?;
        Ok(())
    })
}
