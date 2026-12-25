//! Themes and densities.
use super::{Test, layout::Random, logged};
use crate::{
    Density, Entity, FrameCounts, ListValue, Movable, Place, Size, TextRole, Theme,
    ThemeMode, Themes, Ui, Value, View,

    scene::Paint,
    theme,
    tree::Kind,

};
use std::cell::Cell;

/// Two themes whose sizes differ too.
fn themes() -> Themes {
    let light = Theme::light()
        .with_size(theme::BODY, 15.)
        .with_size(theme::ROW_HEIGHT, 31.)
        .own_colors([Paint::rgb(0x112233)]);
    Themes {
        light,
        dark: Theme::dark().own_colors([theme::ACCENT]),
        ..Themes::default()
    }
}

struct Inner(Value<String>);
impl View for Inner {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(theme::ROW_PADDING).show(|ui| {
            ui.label(&self.0).font_size(theme::HEADING);
            ui.button("moved");
        });
    }
}
struct Page {
    rows: ListValue<u32>,
    title: Value<String>,
    height: Value<Size>,
    open: Value<bool>,
    popup: Value<bool>,
    inner: Movable,
    inner_open: Value<bool>,
    parts: Cell<u32>,
    builds: Cell<u32>,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        self.builds.set(self.builds.get() + 1);
        ui.column().padding(theme::CONTROL_PADDING).gap(theme::ROW_PADDING).show(|ui| {
            ui.label("heading").text_role(TextRole::Title);
            ui.row().gap(4.).background(theme::own_color(0)).show(|ui| {
                ui.button("button");
                ui.text_input(&self.title).width(90.);
                ui.block().width(9.).height(&self.height).background(theme::ACCENT);
                ui.label("own size").font_size(20.).radius(theme::RADIUS);
            });
            ui.label("wraps in a narrow place").width(70.).wrap().control_height();
            ui.when(
                |this| this.open.get(),
                |this, ui| {
                    ui.row()
                        .shadow(theme::POPOVER_SHADOW)
                        .control_height()
                        .show(|ui| {
                            ui.label(&this.title);
                        });
                },
            );
            ui.when(
                |this| this.inner_open.get(),
                |this, ui| {
                    ui.movable(&this.inner);
                },
            );
            ui.part(|this, ui| {
                this.parts.set(this.parts.get() + 1);
                let is_dark = ui.theme().is_dark();
                ui.label(if is_dark { "dark" } else { "light" });
            });
            ui.canvas(|_, canvas| {
                let size = canvas.theme().size(theme::BODY);
                canvas.rect([0., 0., size, 5.], 0., theme::DANGER);
            })
            .height(8.);
            ui.popup(&self.popup, Place::default(), |this, ui| {
                ui.label(&this.title).padding(theme::INPUT_PADDING);
                ui.button("in the popup");
            });
            ui.list(&self.rows, theme::ROW_HEIGHT, |ui| {
                ui.row().gap(theme::ROW_PADDING).show(|ui| {
                    ui.text(|_, n, out| out.push(&n.to_string()));
                    ui.button("row");
                });
            })
            .height(100.);
        });
    }
}
/// Without checks, which run everything again.
fn unchecked() -> Test<Page> {
    let mut t = page();
    t.window.set_checks(false);
    t.view.peek(|p| (p.parts.set(1), p.builds.set(1)));
    t
}
fn page() -> Test<Page> {
    let inner = Entity::new(Inner(Value::new("inner".into())));
    Test::new(Page {
        rows: ListValue::new(0..200),
        title: Value::new("title".into()),
        height: Value::new(theme::CONTROL_HEIGHT),
        open: Value::new(true),
        popup: Value::new(false),
        inner: Movable::new(&inner),
        inner_open: Value::new(false),
        parts: Cell::new(0),
        builds: Cell::new(0),
    })
}

#[test]
fn a_theme_writes_only_colors_and_runs_only_what_reads_it() {
    let mut t = unchecked();
    let mode = |t: &Test<Page>, mode| t.view.update(|_, cx| cx.set_theme_mode(mode));
    mode(&t, ThemeMode::Light);
    let FrameCounts { laid_out, parts, .. } = t.frame();
    // The part that shows the name of the theme, whose label has another width.
    assert!(laid_out < 6 && parts == 1, "{laid_out} {parts}");
    assert_eq!(t.view.peek(|p| (p.parts.get(), p.builds.get())), (2, 1));
    assert!(t.screen.text().contains("light"));
    let background = Theme::light().color(theme::BACKGROUND);
    assert_eq!(t.window.scene().background, background);
    mode(&t, ThemeMode::Light);
    assert!(!t.window.needs_frame());

    // A window without such a part writes nothing but the colors.
    struct Plain;
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("button");
        }
    }
    let mut t = Test::new(Plain);
    t.view.update(|_, cx| cx.set_theme_mode(ThemeMode::Dark));
    assert!(t.window.needs_frame());
    let counts = t.frame();
    assert_eq!((counts.laid_out, counts.instances, counts.texts), (0, 0, 0));
    t.compare_with_new("dark");
}
#[test]
fn a_density_lays_out_without_running_views() {
    let mut t = unchecked();
    theme::set_themes(Themes::default());
    t.frame();
    t.view.peek(|p| p.builds.set(1));
    let button = |t: &Test<Page>| t.rect(t.find("button"));
    let input = |t: &Test<Page>| t.rect(t.kind(Kind::Input))[3];
    assert_eq!((button(&t)[3], input(&t)), (28., 28.));
    let one = t.rect(t.find("wraps in a narrow place"))[3];
    t.view.update(|_, cx| cx.set_density(Density::Compact));
    let counts = t.frame();
    assert_eq!((button(&t)[3], input(&t)), (24., 24.));
    assert!(one > t.rect(t.find("wraps in a narrow place"))[3]);
    // The canvas and the part read the theme, and the canvas also gets another size.
    assert_eq!((counts.parts, counts.canvases, counts.bindings), (1, 2, 0));
    assert_eq!(t.view.peek(|p| p.builds.get()), 1);
    t.compare_with_new("compact");
}
#[test]
fn a_list_keeps_its_first_row_when_rows_get_lower() {
    let mut t = page();
    theme::set_themes(Themes::default());
    t.frame();
    let list = t.kind(Kind::List);
    let [x, y, ..] = t.rect(list);
    t.window.pointer_moved([x + 5., y + 5.]);
    t.window.wheel([0., 40. * 24.]);
    t.frame();
    let first = |t: &Test<Page>| {
        let extra = t.window.tree.extra(list).unwrap();
        extra.scroll[1] / t.window.tree.style(list).layout.row_height
    };
    assert_eq!(first(&t), 40.);
    t.view.update(|_, cx| cx.set_density(Density::Compact));
    t.frame();
    assert_eq!(first(&t), 40.);
}
#[test]
fn a_movable_that_was_hidden_shows_the_current_look() {
    let open = |t: &Test<Page>, on| t.view.peek(|p| p.inner_open.set(on));
    for shown in [false, true] {
        theme::set_themes(themes());
        theme::set_density(Density::Balanced);
        let mut t = page();
        open(&t, true);
        t.frame();
        open(&t, shown);
        t.frame();
        t.view.update(|_, cx| cx.set_density(Density::Compact));
        t.frame();
        t.view.update(|_, cx| cx.set_theme_mode(ThemeMode::Light));
        t.frame();
        open(&t, true);
        t.frame();
        let mut new = page();
        open(&new, true);
        new.frame();
        assert_eq!(t.screen.shown(), new.screen.shown());
        assert_eq!(t.screen.colors, new.screen.colors);
        theme::set_theme_mode(ThemeMode::Dark);
    }
}
#[test]
fn a_window_can_have_colors_of_its_own() {
    let mut t = page();
    t.window.set_theme(Theme::light());
    t.frame();
    assert_eq!(t.window.scene().background, Theme::light().color(theme::BACKGROUND));
    assert!(t.screen.text().contains("light"));
    t.window.set_colors([1., 0., 0., 1.], &[[0., 1., 0., 1.]]);
    t.frame();
    assert_eq!(t.window.scene().background, [1., 0., 0., 1.]);
    assert_eq!(t.screen.colors[0], [0., 1., 0., 1.]);
    t.window.set_theme(None);
    t.frame();
    assert!(t.screen.text().contains("dark"));
}
#[test]
fn a_missing_color_is_reported_once() {
    struct Wrong;
    impl View for Wrong {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block().width(9.).height(9.).background(theme::own_color(7));
            ui.block().width(9.).height(9.).background(theme::own_color(7));
        }
    }
    logged();
    let mut t = Test::new(Wrong);
    t.window.invalidate_scene();
    t.frame();
    let text = "the theme has no value for `theme::own_color(7)`, so it is magenta";
    assert_eq!(logged(), [text]);
}
#[test]
fn any_order_of_changes_looks_like_a_new_window() {
    for seed in 0..80 {
        let r = &mut Random(seed * 13 + 3);
        theme::set_themes(themes());
        theme::set_theme_mode(ThemeMode::Dark);
        theme::set_density(Density::Balanced);
        let mut t = page();
        logged();
        let styles = t.window.tree.styles.len();
        for step in 0..40 {
            let mut done = String::new();
            for _ in 0..=r.below(3) {
                let what = r.below(11);
                done += &format!(" {what}");
                t.view.update(|p, cx| match what {
                    0 | 1 => cx.set_density([Density::Balanced, Density::Compact][what as usize]),
                    2 => cx.set_theme_mode(ThemeMode::Light),
                    3 => cx.set_theme_mode(ThemeMode::Dark),
                    4 => {
                        cx.set_theme_mode(ThemeMode::System);
                        theme::set_system(None, r.below(2) == 0);
                    },
                    5 => p.open.update(|o| *o = !*o),
                    6 => p.popup.update(|o| *o = !*o),
                    7 => p.title.set("t".repeat(r.below(30) as usize)),
                    8 => p.height.set([theme::CONTROL_HEIGHT, Size::new(17.)][r.below(2) as usize]),
                    9 => {
                        p.rows.insert(r.below(5) as usize, step);
                    }
                    _ => cx.notify(),
                });
            }
            t.frame();
            let what = format!("seed {seed}, step {step}, changes{done}");
            t.compare_with_new(&what);
            let shown = t.screen.shown();
            t.window.invalidate_scene();
            t.frame();
            assert_eq!(shown, t.screen.shown(), "{what}");
        }
        assert_eq!(logged(), [""; 0], "seed {seed}");
        assert!(t.window.tree.styles.len() < styles + 20);
    }
}
