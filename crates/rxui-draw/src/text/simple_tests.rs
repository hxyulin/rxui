//! Text without the shaper must give the same layouts as cosmic-text.

use super::{
    font_rules::{FontRules, char_index},
    *,
};

/// Fonts of the repository, then installed ones, which are skipped where they are missing.
/// `RXUI_TEST_FONTS` adds more paths, separated by commas.
fn fonts() -> Vec<(String, Vec<u8>)> {
    let bundled = [
        (
            "SourceSans3-Regular.otf",
            &include_bytes!("../../tests/fonts/SourceSans3-Regular.otf")[..],
        ),
        (
            "NotoSansArabic.ttf",
            include_bytes!("../../tests/fonts/NotoSansArabic.ttf"),
        ),
    ];
    let installed = [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
        "/System/Library/Fonts/HelveticaNeue.ttc",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Times New Roman.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
        "C:\\Windows\\Fonts\\calibri.ttf",
    ];
    let extra = std::env::var("RXUI_TEST_FONTS").unwrap_or_default();
    let paths = installed.into_iter().chain(extra.split(','));
    bundled
        .into_iter()
        .map(|(name, data)| (name.into(), data.into()))
        .chain(paths.filter_map(|path| Some((path.into(), std::fs::read(path).ok()?))))
        .collect()
}
fn load(data: &[u8]) -> (TextSystem, String) {
    let mut system = TextSystem::new();
    let family = system.load_font(data).unwrap()[0].families[0].clone();
    // For characters that the font lacks.
    let fallback = include_bytes!("../../tests/fonts/SourceSans3-Regular.otf");
    system.load_font(fallback).unwrap();
    (system, family)
}

struct Random(u64);
impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        (self.0 >> 33) as usize % limit
    }
    fn pick<T: Copy>(&mut self, values: &[T]) -> T {
        values[self.below(values.len())]
    }
    fn text(&mut self) -> String {
        // Some words hold the halves of rules over three characters, such as `1:` and `:2`.
        const WORDS: [&str; 56] = [
            "1:",
            ":2",
            "1:2",
            "!=",
            "==",
            "<!",
            "!--",
            "<!--",
            "Open",
            "file",
            "office",
            "baffle",
            "AVATAR",
            "To",
            "Yo.",
            "12:30",
            "1:2:3",
            "a:1",
            "key: value",
            "!==",
            "->",
            "|>",
            "www",
            "=>",
            "::",
            "...",
            "f(x)",
            "\"To\"",
            "well-known",
            "a/b/c",
            "$5.00",
            "100%",
            "-1",
            "(a",
            "[0]",
            "{x}",
            "it's",
            "café",
            "Ångström",
            "naïve",
            "…",
            "—",
            "“quoted”",
            "5€",
            "x²",
            "µm",
            "±3",
            "«a»",
            "e-mail",
            "U+0041",
            "C++",
            "1/2",
            "#fff",
            "@home",
            "Wi-Fi",
            "10 000",
        ];
        let mut text = String::new();
        for _ in 0..1 + self.below(6) {
            match self.below(12) {
                0..=7 => text += self.pick(&WORDS),
                8 => text.extend((0..6).map(|_| (b' ' + self.below(95) as u8) as char)),
                9 => {
                    let chars = |r: &mut Self| char::from_u32(0xa1 + r.below(95) as u32).unwrap();
                    text.extend((0..3).map(|_| chars(self)));
                }
                10 => text += self.pick(&["\t", "\n", "שלום", "e\u{301}", "日本", "\u{a0}", "🙂"]),
                _ => text += &self.below(100_000).to_string(),
            }
            text += self.pick(&[" ", " ", " ", " ", "  ", ""]);
        }
        text
    }
}

/// The same text twice. An empty span changes nothing, but keeps the second away from the
/// tables.
fn buffers(random: &mut Random, text: &str, style: &TextStyle) -> [TextBuffer; 2] {
    let align = random.pick(&[
        TextAlign::Start,
        TextAlign::Start,
        TextAlign::End,
        TextAlign::Left,
        TextAlign::Right,
        TextAlign::Center,
        TextAlign::Justified,
    ]);
    let wrap = random.pick(&[
        TextWrap::None,
        TextWrap::Word,
        TextWrap::Glyph,
        TextWrap::WordOrGlyph,
    ]);
    let minimum = random.pick(&[
        None,
        Some(TextLineMetrics {
            ascent: 14.,
            descent: 3.,
            height: 30.,
        }),
    ]);
    [Vec::new(), vec![TextSpan::new(0..0)]].map(|spans| {
        let mut buffer = TextBuffer::new();
        buffer.set_rich_text(text, style.clone(), spans).unwrap();
        buffer.set_align(align);
        buffer.set_wrap(wrap);
        buffer.set_minimum_line_metrics(minimum).unwrap();
        buffer
    })
}

#[test]
fn layouts_equal_those_of_cosmic_text() {
    let compare = |(name, data): (String, Vec<u8>)| {
        let (mut system, family) = load(&data);
        let mut random = Random(7);
        let mut simple = 0;
        for round in 0..1500 {
            let text = random.text();
            let mut style = TextStyle::new()
                .family(&*family)
                .font_size(random.pick(&[9., 13., 14.5, 16., 31.7]))
                .line_height(random.pick(&[4., 18., 22.3, 40.]))
                .weight(random.pick(&[400, 400, 700, 250]))
                .slant(random.pick(&[FontSlant::Normal, FontSlant::Normal, FontSlant::Italic]));
            match random.below(8) {
                0 => style = style.feature(*b"tnum", 1),
                1 => style = style.feature(*b"liga", 0),
                2 => style = style.feature(*b"kern", 0),
                _ => {}
            }
            let [mut fast, mut full] = buffers(&mut random, &text, &style);
            // Also a width that just holds the text, which must not break it.
            let natural = full.measure(&mut system, None).unwrap()[0];
            let some = random.below(300) as f32;
            for width in [
                None,
                Some(0.),
                Some(some),
                Some(natural),
                Some(natural * 0.7),
            ] {
                let what = || format!("{name} {round} {text:?} {width:?} {style:?}");
                for buffer in [&mut fast, &mut full] {
                    buffer.set_width(random.pick(&[None, width])).unwrap();
                }
                assert_eq!(
                    fast.measure(&mut system, width).unwrap(),
                    full.measure(&mut system, width).unwrap(),
                    "{}",
                    what()
                );
                assert_eq!(
                    fast.first_baseline(&mut system, width).unwrap(),
                    full.first_baseline(&mut system, width).unwrap(),
                    "{}",
                    what()
                );
                for buffer in [&mut fast, &mut full] {
                    buffer.set_width(width).unwrap();
                }
                let [fast, full] = [&mut fast, &mut full].map(|b| b.layout(&mut system).unwrap());
                // Everything in a layout, down to the sign of a zero.
                assert_eq!(format!("{fast:?}"), format!("{full:?}"), "{}", what());
            }
            simple += usize::from(fast.is_simple());
            assert!(!full.is_simple());
        }
        assert!(simple > 700, "{name}: only {simple} texts were simple");
    };
    std::thread::scope(|scope| {
        for font in fonts() {
            scope.spawn(|| compare(font));
        }
    });
}

#[test]
fn a_buffer_can_change_between_simple_and_other_text() {
    let (mut system, family) = load(include_bytes!("../../tests/fonts/SourceSans3-Regular.otf"));
    let mut random = Random(3);
    let mut edited = TextBuffer::new();
    let mut seen = [0; 2];
    for round in 0..600 {
        let text = random.text();
        let style = TextStyle::new()
            .family(&*family)
            .font_size(random.pick(&[13., 16.]));
        let shaping = random.pick(&[
            TextShaping::Advanced,
            TextShaping::Advanced,
            TextShaping::Basic,
        ]);
        let align = random.pick(&[TextAlign::Start, TextAlign::End]);
        let width = random.pick(&[None, Some(60.), Some(400.)]);
        let mut fresh = TextBuffer::new();
        fresh
            .set_rich_text(&text, style.clone(), vec![TextSpan::new(0..0)])
            .unwrap();
        // A change that keeps the text reaches the backend buffer in its own way.
        if random.below(4) == 0 {
            fresh
                .set_rich_text(edited.text(), style.clone(), vec![TextSpan::new(0..0)])
                .unwrap();
            edited.set_style(style).unwrap();
        } else {
            edited.set_text(&text, style).unwrap();
        }
        for buffer in [&mut edited, &mut fresh] {
            buffer.set_shaping(shaping);
            buffer.set_align(align);
            buffer.set_width(width).unwrap();
        }
        if random.below(40) == 0 {
            // New fonts empty the tables.
            system
                .load_font(include_bytes!("../../tests/fonts/NotoSansArabic.ttf"))
                .unwrap();
        }
        let visible = [0.0..10., 10.0..50.][random.below(2)].clone();
        let mut layout = |buffer: &mut TextBuffer, viewport: bool| {
            let layout = if viewport {
                buffer.layout_viewport(&mut system, visible.clone())
            } else {
                buffer.layout(&mut system)
            };
            format!("{:?}", layout.unwrap())
        };
        for viewport in [random.below(2) == 0, random.below(2) == 0] {
            let what = format!("{round} {:?}", edited.text());
            assert_eq!(
                layout(&mut edited, viewport),
                layout(&mut fresh, viewport),
                "{what}"
            );
        }
        seen[usize::from(edited.is_simple())] += 1;
    }
    assert!(seen.iter().all(|&count| count > 100), "{seen:?}");
}

#[test]
fn font_rules_name_the_neighbors_that_need_the_shaper() {
    let rules = |data: &[u8]| {
        let (mut system, _) = load(data);
        let (id, weight) = {
            let face = system.backend.db().faces().next().unwrap();
            (face.id, face.weight)
        };
        let font = system.backend.get_font(id, weight).unwrap();
        FontRules::new(&font, 0, &[])
    };
    let joins = |rules: &FontRules, pair: &str| {
        let mut chars = pair.chars().map(|c| char_index(c).unwrap());
        rules.joins(chars.next().unwrap(), chars.next().unwrap())
    };
    let source = rules(include_bytes!("../../tests/fonts/SourceSans3-Regular.otf"));
    let ascii = || (' '..='~').map(String::from);
    let joined: Vec<_> = ascii()
        .flat_map(|a| ascii().map(move |b| a.clone() + &b))
        .filter(|pair| joins(&source, pair))
        .collect();
    // Its ligatures are ff, ft and longer ones that start with these. Kerning needs no entry.
    assert_eq!(joined, ["ff", "ft"]);
    // San Francisco raises a colon between two digits.
    if let Ok(data) = std::fs::read("/System/Library/Fonts/SFNS.ttf") {
        let system = rules(&data);
        assert!(joins(&system, "1:") || joins(&system, ":1"));
        assert!(!joins(&system, "y:") && !joins(&system, ": "));
    }
}

#[test]
fn faces_with_a_table_are_limited() {
    let (mut system, family) = load(include_bytes!("../../tests/fonts/SourceSans3-Regular.otf"));
    for weight in 1..=100 {
        let style = TextStyle::new().family(&*family).weight(weight);
        let mut buffer = TextBuffer::new();
        buffer.set_text("label", style).unwrap();
        buffer.layout(&mut system).unwrap();
        assert!(buffer.is_simple());
    }
    assert_eq!(system.simple.face_count(), 32);
}
