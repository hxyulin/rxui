use crate::*;

struct Measure;
impl TextMeasure for Measure {
    fn measure(&mut self, _: ElementId, r: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        Ok([r.text.chars().count() as f32 * 8., r.font_size])
    }
}

/// Parts in a column and a row.
struct Parts;
impl View for Parts {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let tones = [
            ("neutral", Tone::Neutral),
            ("accent", Tone::Accent),
            ("danger", Tone::Danger),
            ("warning", Tone::Warning),
            ("success", Tone::Success),
        ];
        column()
            .padding(10.)
            .width(300.)
            .child(label("Above").key("above"))
            .child(separator().key("across"))
            .child(separator().key("inset").horizontal().margin_x(8.))
            .child(separator().key("upright").vertical())
            .child(
                row()
                    .key("row")
                    .height(28.)
                    .child(label("Cut"))
                    .child(separator().key("between"))
                    .child(label("Find")),
            )
            .child(row().children(tones.map(|(key, tone)| badge(key).key(key).tone(tone))))
            .child(
                button(
                    row()
                        .child(label("Problems"))
                        .child(badge("3").key("count")),
                )
                .key("problems"),
            )
            .child(
                button(
                    row()
                        .child(label("Output"))
                        .child(badge("9").accessibility_hidden(true)),
                )
                .key("output"),
            )
            .child(kbd(Shortcut::new(KeyboardKey::Enter, Modifiers::default())).key("cap"))
    }
}

struct Harness {
    r: Runtime,
    ui: Ui<Parts>,
}
impl Harness {
    fn new() -> Self {
        let mut r = Runtime::new();
        let root = r.update(|cx| cx.new(|_| Parts));
        let mut ui = Ui::new(&mut r, root).unwrap();
        ui.prepare(&mut r, [400., 900.], &mut Measure).unwrap();
        Self { r, ui }
    }
    fn prepare(&mut self) {
        self.ui
            .prepare(&mut self.r, [400., 900.], &mut Measure)
            .unwrap();
    }
    fn theme(&mut self, theme: Theme) {
        self.ui.set_theme(theme).unwrap();
        self.prepare();
    }
    fn id(&self, key: &str) -> ElementId {
        let key = Key::from(key);
        self.ui.elements().find(|e| e.key == Some(&key)).unwrap().id
    }
    fn info(&self, key: &str) -> ElementInfo<'_> {
        self.ui.element(self.id(key)).unwrap()
    }
    fn bounds(&self, key: &str) -> Bounds {
        self.info(key).bounds
    }
}

#[test]
fn separators_follow_their_parent_axis_unless_fixed_and_are_unfocusable_separators() {
    let mut h = Harness::new();
    for (theme, side) in [(Theme::dark(), 16.), (Theme::light().compact(), 14.)] {
        h.theme(theme);
        // In a column: a line across the content width.
        let across = h.bounds("across");
        assert_eq!([across.x, across.width, across.height], [10., 280., 1.]);
        let above = h.bounds("above");
        assert_eq!(across.y, above.y + above.height);
        // A fixed horizontal line stretches between its margins.
        let inset = h.bounds("inset");
        assert_eq!([inset.x, inset.width, inset.height], [18., 264., 1.]);
        // A fixed vertical line in a column is icon-sized and centered.
        let upright = h.bounds("upright");
        assert_eq!([upright.width, upright.height], [1., side]);
        assert_eq!(upright.x, 10. + (280. - 1.) / 2.);
        // In a row: an icon-tall line centered on the row.
        let row = h.bounds("row");
        let between = h.bounds("between");
        assert_eq!([between.width, between.height], [1., side]);
        assert_eq!(between.y - row.y, (28. - side) / 2.);
        assert_eq!(between.x, row.x + 3. * 8.);
        let c = h.ui.theme().palette().clone();
        assert_eq!(h.info("between").background, Some(c.divider));
    }
    let node = h.ui.semantic_node(h.id("between")).unwrap();
    assert_eq!(node.role, SemanticRole::Separator);
    assert!(!node.focusable && !node.activatable);
    // Tab traversal moves between the buttons only.
    let separators = ["across", "inset", "upright", "between"].map(|k| h.id(k));
    while h.ui.focus_next(false) {
        let focused = h.ui.focused_element().unwrap();
        assert!(!separators.contains(&focused));
        if focused == h.id("output") {
            break;
        }
    }
}

#[test]
fn badges_paint_each_tone_as_a_caption_pill_in_every_preset() {
    let mut h = Harness::new();
    for theme in [Theme::dark(), Theme::light(), Theme::high_contrast()] {
        h.theme(theme.clone());
        let m = theme.sizes();
        for (key, tone) in [
            ("neutral", Tone::Neutral),
            ("accent", Tone::Accent),
            ("danger", Tone::Danger),
            ("warning", Tone::Warning),
            ("success", Tone::Success),
        ] {
            let info = h.info(key);
            assert_eq!(info.color, theme.color(tone.foreground()), "{key}");
            assert_eq!(
                info.background,
                Some(theme.color(tone.background())),
                "{key}"
            );
            assert_eq!(info.font_size, m.caption_size);
            assert_eq!(info.text_style.weight, FontWeight::MEDIUM);
            // 1 by 7 units of padding around the text.
            let text = key.len() as f32 * 8.;
            assert_eq!(
                [info.bounds.width, info.bounds.height],
                [text + 14., m.caption_size + 2.]
            );
            // The radius covers any height, so painting draws a pill.
            assert!(info.paint.radii.iter().all(|r| *r >= info.bounds.height));
        }
    }
    let theme = Theme::dark();
    assert_eq!(
        theme.color(Tone::Neutral.foreground()),
        theme.palette().text_muted
    );
    assert_eq!(
        theme.color(Tone::Accent.background()),
        theme.palette().accent_subtle
    );
    // Badges are labels: not focusable, and named into a containing button.
    let node = h.ui.semantic_node(h.id("danger")).unwrap();
    assert_eq!((node.role, node.focusable), (SemanticRole::Label, false));
    let problems = h.ui.semantic_node(h.id("problems")).unwrap();
    assert_eq!(problems.label, Some("Problems 3"));
    let output = h.ui.semantic_node(h.id("output")).unwrap();
    assert_eq!(output.label, Some("Output"));
}

#[test]
fn shortcuts_format_with_macos_symbols_or_plus_separated_names() {
    let chord = |key: KeyboardKey, control, alt, shift, meta| {
        Shortcut::new(
            key,
            Modifiers {
                shift,
                control,
                alt,
                meta,
            },
        )
    };
    let c = |s: &str| KeyboardKey::Character(s.into());
    for (shortcut, mac, other) in [
        (
            chord(c("p"), false, false, true, true),
            "⇧⌘P",
            "Shift+Super+P",
        ),
        (
            chord(c("p"), true, false, true, false),
            "⌃⇧P",
            "Ctrl+Shift+P",
        ),
        // Modifiers keep the system order whatever order built them.
        (
            chord(c("k"), true, true, true, true),
            "⌃⌥⇧⌘K",
            "Ctrl+Alt+Shift+Super+K",
        ),
        (chord(c("s"), false, false, false, true), "⌘S", "Super+S"),
        (
            chord(KeyboardKey::Enter, false, false, false, true),
            "⌘↩",
            "Super+Enter",
        ),
        (
            chord(KeyboardKey::Escape, false, false, false, false),
            "⎋",
            "Esc",
        ),
        (
            chord(KeyboardKey::ArrowLeft, true, false, false, false),
            "⌃←",
            "Ctrl+Left",
        ),
        (
            chord(KeyboardKey::ArrowUp, false, true, false, false),
            "⌥↑",
            "Alt+Up",
        ),
        (
            chord(KeyboardKey::ArrowDown, false, false, true, false),
            "⇧↓",
            "Shift+Down",
        ),
        (
            chord(KeyboardKey::ArrowRight, false, false, false, false),
            "→",
            "Right",
        ),
        (
            chord(KeyboardKey::Function(2), false, false, false, false),
            "F2",
            "F2",
        ),
        (
            chord(KeyboardKey::Function(12), true, false, true, false),
            "⌃⇧F12",
            "Ctrl+Shift+F12",
        ),
        (
            chord(KeyboardKey::Delete, false, false, false, true),
            "⌘⌦",
            "Super+Del",
        ),
        (
            chord(c(" "), true, false, false, false),
            "⌃Space",
            "Ctrl+Space",
        ),
        (chord(c("+"), true, false, false, false), "⌃+", "Ctrl++"),
    ] {
        assert_eq!(shortcut.format(true), mac);
        assert_eq!(shortcut.format(false), other);
    }
    let sequence =
        chord(c("k"), false, false, false, true).then(chord(c("s"), false, false, false, false));
    assert_eq!(sequence.format(true), "⌘K S");
    assert_eq!(sequence.format(false), "Super+K S");
    // The primary modifier formats as the platform's own.
    let palette = Shortcut::primary("p").shift();
    let expected = if cfg!(target_os = "macos") {
        "⇧⌘P"
    } else {
        "Ctrl+Shift+P"
    };
    assert_eq!(palette.label(), expected);
}

#[test]
fn key_caps_are_muted_caption_text_in_a_bordered_inset() {
    let mut h = Harness::new();
    for theme in [Theme::dark(), Theme::light()] {
        h.theme(theme.clone());
        let (c, m) = (theme.palette(), theme.sizes());
        let cap = h.info("cap");
        let expected = Shortcut::new(KeyboardKey::Enter, Modifiers::default()).label();
        assert_eq!(cap.text, Some(expected.as_str()));
        assert_eq!(cap.font_size, m.caption_size);
        assert_eq!(cap.color, c.text_muted);
        assert_eq!(cap.background, Some(c.background));
        assert_eq!(cap.paint.border_color, Some(c.border));
        assert_eq!(cap.border, [1.; 4]);
        assert_eq!(cap.paint.radii, [m.radius_small; 4]);
    }
}

#[cfg(feature = "accessibility")]
#[test]
fn accesskit_publishes_separators() {
    let h = Harness::new();
    let mut cache = AccessKitTree::new();
    let update = cache.update(&h.ui, "Parts", 1.).unwrap().unwrap();
    let separators = update
        .nodes
        .iter()
        .filter(|(_, n)| n.role() == accesskit::Role::Splitter)
        .collect::<Vec<_>>();
    assert_eq!(separators.len(), 4);
    assert!(separators.iter().all(|(_, n)| {
        !n.supports_action(accesskit::Action::Focus) && n.numeric_value().is_none()
    }));
}
