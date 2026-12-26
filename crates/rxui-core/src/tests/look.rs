//! Themes and densities.
use super::{Test, layout::Random, logged};
use crate::{
    Color, ColorScheme, Density, Entity, FrameCounts, Icon, Key, ListValue, Movable, PointerButton,
    ScrollBars, Selection, Shadow, Size, SystemState, TestUi, TextRole, Theme, ThemeMode, Themes,
    Ui, Value, View, WindowOptions, settings, theme, tree::Kind,
};
use std::cell::Cell;

#[test]
fn labels_inherit_a_color_unless_they_have_their_own() {
    struct Colors(Value<Color>);
    impl View for Colors {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().color(&self.0).show(|ui| {
                ui.row().show(|ui| {
                    ui.label("A");
                    ui.label("B").color(theme::TEXT);
                    ui.button("C");
                });
                ui.column().color(theme::WARNING).show(|ui| {
                    ui.label("D");
                });
            });
        }
    }
    let mut t = Test::new(Colors(Value::new(theme::SUCCESS)));
    let colors = |t: &Test<Colors>| {
        let shown = t.screen.shown();
        ['A', 'B', 'C', 'D'].map(|ch| shown.iter().find(|s| s.glyph == ch).unwrap().color)
    };
    assert_eq!(
        colors(&t),
        [theme::SUCCESS, theme::TEXT, theme::TEXT, theme::WARNING]
    );
    t.view.peek(|v| v.0.set(theme::ACCENT));
    t.frame();
    assert_eq!(
        colors(&t),
        [theme::ACCENT, theme::TEXT, theme::TEXT, theme::WARNING]
    );
    t.compare_with_new("a container changed its color");
}

/// Two themes whose sizes differ too.
fn themes() -> Themes {
    let light = Theme::light()
        .with_size(theme::BODY, 15.)
        .with_size(theme::ROW_HEIGHT, 31.)
        .with_own_colors([Color::hex(0x112233)]);
    Themes::new(light, Theme::dark().with_own_colors([theme::ACCENT]))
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
        ui.column()
            .padding(theme::CONTROL_PADDING)
            .gap(theme::ROW_PADDING)
            .show(|ui| {
                ui.label("heading").text_role(TextRole::Title);
                ui.row().gap(4.).background(theme::own_color(0)).show(|ui| {
                    ui.button("button");
                    ui.text_input(&self.title).width(90.);
                    ui.block()
                        .width(9.)
                        .height(&self.height)
                        .background(theme::ACCENT);
                    ui.label("own size").font_size(20.).radius(theme::RADIUS);
                });
                ui.label("wraps in a narrow place")
                    .width(70.)
                    .wrap()
                    .control_height();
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
                    canvas.fill_rect([0., 0., size, 5.], 0., theme::DANGER);
                })
                .height(8.);
                ui.popup(&self.popup, |this, ui| {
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
        rows: ListValue::from_iter(0..200),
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
    let FrameCounts {
        laid_out, parts, ..
    } = t.frame();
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
    assert_eq!((counts.parts, counts.canvases, counts.bindings), (1, 1, 0));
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
    assert_eq!(
        t.window.scene().background,
        Theme::light().color(theme::BACKGROUND)
    );
    assert!(t.screen.text().contains("light"));
    t.window.set_background(Color::rgb(255, 0, 0));
    t.frame();
    assert_eq!(t.window.scene().background, [1., 0., 0., 1.]);
    t.window.set_theme(None);
    t.frame();
    assert!(t.screen.text().contains("dark"));
}
#[test]
fn a_missing_color_is_reported_once() {
    struct Wrong;
    impl View for Wrong {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .width(9.)
                .height(9.)
                .background(theme::own_color(7));
            ui.block()
                .width(9.)
                .height(9.)
                .background(theme::own_color(7));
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
fn text_follows_the_size_that_the_user_wants() {
    theme::set_theme_mode(ThemeMode::System);
    let size = |name: Size| theme::sizes(|all, _| name.resolve(all));
    let names = [theme::BODY, theme::CONTROL_HEIGHT, theme::RADIUS];
    let usual = names.map(size);
    let tell = |text_percent| {
        settings::set_system(SystemState {
            text_percent,
            ..SystemState::default()
        });
        // This is what the windows see in their next frame.
        theme::set_system(&settings::value().now());
    };
    tell(150);
    assert_eq!(names.map(size), [19.5, 42., usual[2]]);
    tell(100);
    assert_eq!(names.map(size), usual);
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
                        settings::set_system(SystemState {
                            high_contrast: r.below(2) == 0,
                            text_percent: [100, 150][r.below(2) as usize],
                            ..SystemState::default()
                        });
                    }
                    5 => p.open.toggle(),
                    6 => p.popup.toggle(),
                    7 => p.title.set("t".repeat(r.below(30) as usize)),
                    8 => p
                        .height
                        .set([theme::CONTROL_HEIGHT, Size::new(17.)][r.below(2) as usize]),
                    9 => {
                        p.rows.insert(r.below(5) as usize, step);
                    }
                    _ => cx.notify(),
                });
            }
            t.frame();
            // A setting of the system shows one frame later.
            if t.window.needs_frame() {
                t.frame();
            }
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

/// A number for each property that takes one, also through bindings.
struct Broken {
    number: Value<f32>,
}
impl View for Broken {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let n = self.number.get();
        let shadow = Shadow::new(theme::DANGER).offset([n, n]).blur(n).spread(n);
        ui.column()
            .gap(n)
            .padding(n)
            .margin(n)
            .shadow(shadow)
            .show(|ui| {
                ui.label("a")
                    .width(n)
                    .height(n)
                    .font_size(n)
                    .line_height(n)
                    .radius(n)
                    .border(n);
                ui.label("b")
                    .width_fraction(n)
                    .height_fraction(n)
                    .offset([n; 2])
                    .icon_size(n);
                ui.label("c")
                    .opacity(n)
                    .translate([n; 2])
                    .min_width(n)
                    .max_height(n);
                ui.label("d")
                    .fill_width_weight(n)
                    .width(Size::new(n))
                    .fill_height_weight(n);
                ui.label("e").width(&self.number).opacity(&self.number);
                ui.label("f")
                    .bind_width(|this| this.number.get())
                    .bind_height(|this| this.number.get())
                    .bind_radius(|this| this.number.get())
                    .bind_border(|this| this.number.get())
                    .bind_font_size(|this| this.number.get())
                    .bind_line_height(|this| this.number.get())
                    .bind_opacity(|this| this.number.get())
                    .bind_translate(|this| [this.number.get(); 2])
                    .bind_offset(|this| [this.number.get(); 2]);
                ui.label("g").bind_width_fraction(|this| this.number.get());
                ui.scaled([n; 2]);
            });
    }
}
#[test]
fn a_nan_of_the_application_is_never_the_name_of_a_size() {
    let body = theme::BODY.0.to_bits();
    let zero = std::hint::black_box(0f32);
    let mut t = Test::new(Broken {
        number: Value::new(1.),
    });
    let patterns = [f32::NAN, -f32::NAN, zero / zero, -(zero / zero)].map(f32::to_bits);
    let names = (0..256).map(|n| body & !0xff | n).step_by(5);
    for bits in patterns
        .into_iter()
        .chain(names)
        .chain([body, 0xffff_ffff, 0x7f80_0001])
    {
        for number in [3., f32::from_bits(bits)] {
            t.view.peek(|v| v.number.set(number));
            // The checks of `Test::frame` compare numbers.
            t.window.frame(&mut t.engine);
        }
        for e in t.elements() {
            let style = *t.window.tree.named_style(e);
            let usual = crate::style::Style::DEFAULT;
            let words = bytemuck::cast_slice::<_, u32>(std::slice::from_ref(&style));
            let known = bytemuck::cast_slice::<_, u32>(std::slice::from_ref(&usual));
            for (at, (word, known)) in words.iter().zip(known).enumerate() {
                let is_name = Size(f32::from_bits(*word)).number().is_some();
                assert!(
                    !is_name || word == known,
                    "{bits:x} is a name in word {at} of {e}"
                );
            }
        }
    }
}

struct Chosen {
    rows: ListValue<u32>,
    selection: Selection,
}
impl View for Chosen {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("before");
        ui.list(&self.rows, theme::ROW_HEIGHT, |ui| {
            ui.row().hover_background(theme::ROW_HOVER).show(|ui| {
                ui.text(|_, n, out| out.push(&n.to_string()));
            });
        })
        .selection(&self.selection)
        .height(100.);
    }
}
#[test]
fn a_chosen_row_shows_whether_its_list_has_the_focus() {
    let view = Chosen {
        rows: ListValue::from_iter(0..50),
        selection: Selection::new(),
    };
    view.selection.select(&view.rows.get_at(1).unwrap());
    let mut t = Test::new(view);
    t.frame();
    let list = t.rect(t.kind(Kind::List));
    // The place of the chosen row and of the border of the focus in the order of drawing.
    let look = |t: &Test<Chosen>| {
        let shown = t.screen.shown();
        let row = |color| shown.iter().position(|s| s.color == color);
        let ring = |s: &super::Shown| s.kind == 1 && s.color == Color::NONE && s.rect == list;
        (
            row(theme::ROW_SELECTED),
            row(theme::ROW_SELECTED_INACTIVE),
            shown.iter().rposition(ring),
        )
    };
    assert!(matches!(look(&t), (None, Some(_), None)), "{:?}", look(&t));
    t.window.key_pressed(Key::Tab);
    t.window.key_pressed(Key::Tab);
    t.frame();
    // The rows do not cover the border.
    let (row, _, ring) = look(&t);
    assert!(row.is_some() && row < ring, "{:?}", look(&t));
    assert_eq!(look(&t).1, None);
    t.window.key_pressed(Key::Tab);
    t.frame();
    assert!(matches!(look(&t), (None, Some(_), None)), "{:?}", look(&t));
}
#[test]
fn a_scroll_bar_and_selected_text_have_colors_of_the_theme() {
    struct Text;
    impl View for Text {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text(|_, out| {
                out.push("ab")?;
                out.bold().push("cd")?;
                out.link(0).push("ef")
            })
            .leading_icon(Icon::STAR)
            .on_link(|_, _, _| {})
            .selectable();
            ui.scroll().height(50.).bars(ScrollBars::Always).show(|ui| {
                ui.block().height(500.);
            });
        }
    }
    let mut t = Test::new(Text);
    t.frame();
    let has = |t: &Test<Text>, color| t.screen.shown().iter().any(|s| s.color == color);
    assert!(has(&t, theme::SCROLL_BAR) && !has(&t, theme::SELECTION));
    let [x, y, width, height] = t.rect(t.kind(Kind::Label));
    t.window.pointer_moved([x + width - 0.5, y + height / 2.]);
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_moved([x, y + height / 2.]);
    t.frame();
    assert_eq!(t.window.selected_text().as_deref(), Some("abcdef"));
    assert!(has(&t, theme::SELECTION));
    let shown = t.screen.shown();
    let letters: Vec<_> = shown.iter().filter(|s| s.kind == 3).collect();
    // The icon is a picture among the letters and keeps its color.
    let selected = letters.iter().filter(|s| s.color == theme::SELECTION_TEXT);
    assert_eq!(selected.map(|s| s.glyph).collect::<String>(), "abcdef");
}
#[test]
fn a_window_follows_the_system_until_the_application_chooses() {
    struct Plain;
    impl View for Plain {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.label("text");
        }
    }
    let state = |scheme, high_contrast| SystemState {
        color_scheme: Some(scheme),
        high_contrast,
        ..SystemState::default()
    };
    let mut t = TestUi::new(Plain, [200., 100.]);
    // `Themes` of a test have other sizes, so only colors are compared.
    let background = |t: &mut TestUi<Plain>| t.window().scene().background;
    let of = |theme: Theme| theme.color(theme::BACKGROUND);
    assert_eq!(background(&mut t), of(Theme::dark()));
    t.set_system(state(ColorScheme::Light, false));
    assert_eq!(background(&mut t), of(Theme::light()));
    t.set_system(state(ColorScheme::Light, true));
    assert_eq!(background(&mut t), of(Theme::high_contrast()));
    // The accent of the system reaches a window that is open.
    let teal = Color::hex(0x10a37f);
    t.update(|_, cx| cx.set_themes(Themes::default().with_system_accent()));
    let accented = SystemState {
        accent_color: Some(teal),
        ..state(ColorScheme::Light, false)
    };
    t.set_system(accented);
    t.settle();
    let accent = theme::ACCENT.theme_index().unwrap() as usize;
    let shown = t.window().tree.theme.color(theme::ACCENT);
    assert_eq!(shown, Theme::light().with_accent(teal).color(theme::ACCENT));
    assert_eq!(t.window().colors[accent], shown);
    t.set_system(state(ColorScheme::Light, true));
    // The title bar follows the system by itself.
    assert_eq!(t.requested().color_scheme, None);
    t.update(|_, cx| cx.set_theme_mode(ThemeMode::Dark));
    assert_eq!(background(&mut t), of(Theme::dark()));
    assert_eq!(t.requested().color_scheme, Some(ColorScheme::Dark));
    t.set_system(state(ColorScheme::Light, false));
    assert_eq!(background(&mut t), of(Theme::dark()));
    // The window looks the same, but a later change of the system must not reach the title bar.
    t.update(|_, cx| cx.set_theme_mode(ThemeMode::Light));
    assert_eq!(background(&mut t), of(Theme::light()));
    assert_eq!(t.requested().color_scheme, Some(ColorScheme::Light));
    t.update(|_, cx| cx.set_theme_mode(ThemeMode::HighContrast));
    assert_eq!(background(&mut t), of(Theme::high_contrast()));
    assert_eq!(t.requested().color_scheme, Some(ColorScheme::Dark));
    t.update(|_, cx| cx.set_theme_mode(ThemeMode::System));
    assert_eq!(background(&mut t), of(Theme::light()));
    assert_eq!(t.requested().color_scheme, None);
    // A window can have colors of its own.
    let options = WindowOptions::new("dark").theme(Theme::dark());
    let other = Entity::new(Plain);
    t.update(|_, cx| {
        cx.open_window(options, &other);
    });
    let id = *t.windows().last().unwrap();
    t.switch_to(id);
    assert_eq!(background(&mut t), of(Theme::dark()));
    assert_eq!(t.requested().color_scheme, Some(ColorScheme::Dark));
}
