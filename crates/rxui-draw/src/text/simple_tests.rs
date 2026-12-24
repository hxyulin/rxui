//! Text without the shaper must give the same layouts as cosmic-text.

use super::{
    font_rules::{FontRules, char_index},
    *,
};
use std::sync::Arc;

const SOURCE_SANS: &[u8] = include_bytes!("../../tests/fonts/SourceSans3-Regular.otf");

/// Fonts of the repository, then installed ones, which are skipped where they are missing.
/// `RXUI_TEST_FONTS` adds more paths, separated by commas.
fn fonts() -> Vec<(String, Vec<u8>)> {
    let bundled = [
        ("SourceSans3-Regular.otf", SOURCE_SANS),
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
    system.load_font(SOURCE_SANS).unwrap();
    (system, family)
}

fn first_font(system: &mut TextSystem) -> Arc<cosmic::Font> {
    let face = system.backend.db().faces().next().unwrap();
    let (id, weight) = (face.id, face.weight);
    system.backend.get_font(id, weight).unwrap()
}
fn rules(data: &[u8]) -> FontRules {
    FontRules::new(&first_font(&mut load(data).0), 0, &[])
}

/// Source Sans with some tables replaced.
fn font_with(tables: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let read = |at: usize| u32::from_be_bytes(SOURCE_SANS[at..at + 4].try_into().unwrap());
    let mut font = SOURCE_SANS[..12].to_vec();
    let mut data = Vec::new();
    let count = usize::from(SOURCE_SANS[5]);
    for record in (0..count).map(|i| 12 + 16 * i) {
        let tag = &SOURCE_SANS[record..record + 4];
        let old = read(record + 8) as usize..(read(record + 8) + read(record + 12)) as usize;
        let new = tables.iter().find(|(t, _)| t[..] == *tag);
        let table = new.map_or(&SOURCE_SANS[old], |(_, table)| table);
        font.extend_from_slice(&SOURCE_SANS[record..record + 8]);
        font.extend(((12 + 16 * count + data.len()) as u32).to_be_bytes());
        font.extend((table.len() as u32).to_be_bytes());
        data.extend_from_slice(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    font.extend(data);
    font
}
fn table(tag: &[u8; 4]) -> Vec<u8> {
    let font = cosmic::skrifa::FontRef::new(SOURCE_SANS).unwrap();
    let data = font.table_data(cosmic::skrifa::Tag::new(tag)).unwrap();
    data.as_bytes().to_vec()
}
fn words(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}
/// A `GSUB` or `GPOS` table with one lookup, which a feature uses for all scripts.
fn layout_table(feature: &[u8; 4], lookup: &[u16]) -> Vec<u8> {
    let mut table = words(&[1, 0, 10, 30, 44, 1]);
    table.extend(b"DFLT");
    table.extend(words(&[8, 4, 0, 0, 0xffff, 1, 0, 1]));
    table.extend(feature);
    table.extend(words(&[8, 0, 1, 0, 1, 4]));
    table.extend(words(lookup));
    table
}
fn glyph(c: char) -> u16 {
    let font = first_font(&mut load(SOURCE_SANS).0);
    font.as_swash().charmap().map(c)
}
/// The layout of a text on its own, and of the same text with cosmic-text only.
fn both(
    system: &mut TextSystem,
    text: &str,
    style: &TextStyle,
    change: impl Fn(&mut TextBuffer),
) -> ([String; 2], bool) {
    let mut simple = false;
    let layouts = [vec![TextSpan::new(0..0)], Vec::new()].map(|spans| {
        let mut buffer = TextBuffer::new();
        buffer.set_rich_text(text, style.clone(), spans).unwrap();
        change(&mut buffer);
        let measured = buffer.measure(system, None).unwrap();
        let layout = buffer.layout(system).unwrap();
        simple = buffer.is_simple();
        format!("{measured:?} {layout:?}")
    });
    (layouts, simple)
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
    let (mut system, family) = load(SOURCE_SANS);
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
    let joins = |rules: &FontRules, pair: &str| {
        let mut chars = pair.chars().map(|c| char_index(c).unwrap());
        rules.joins(chars.next().unwrap(), chars.next().unwrap())
    };
    let source = rules(SOURCE_SANS);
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
    let (mut system, family) = load(SOURCE_SANS);
    for weight in 1..=100 {
        let style = TextStyle::new().family(&*family).weight(weight);
        let mut buffer = TextBuffer::new();
        buffer.set_text("label", style).unwrap();
        buffer.layout(&mut system).unwrap();
        assert!(buffer.is_simple());
    }
    assert_eq!(system.simple.face_count(), 32);
}

#[test]
fn hostile_fonts_do_not_block() {
    // Each glyph turns into the next one, through 60,000 glyphs.
    let single = [1, 0, 1, 8, 1, 6, 1, 2, 1, 1, 60_000, 0];
    let chain = font_with(&[(b"GSUB", layout_table(b"liga", &single))]);
    // The same 30,000 ligatures, 30,000 times.
    let many = 30_000;
    let mut ligature = vec![4, 0, many];
    ligature.extend((0..many).map(|_| 6 + 2 * many));
    ligature.extend([1, 8 + 2 + 2 * many + 6, 1, 8, many]);
    ligature.extend((0..many).map(|_| 2 + 2 * many));
    ligature.extend([1, 2, glyph('b'), 1, 1, glyph('a')]);
    let repeated = font_with(&[(b"GSUB", layout_table(b"liga", &ligature))]);
    for font in [&chain, &repeated] {
        let rules = rules(font);
        assert!((' '..='~').all(|c| rules.blocks(char_index(c).unwrap())));
    }
    let (mut system, family) = load(&chain);
    let style = TextStyle::new().family(&*family);
    let ([full, fast], simple) = both(&mut system, "abc", &style, |_| {});
    assert_eq!(full, fast);
    assert!(simple);
}

#[test]
fn monospace_text_uses_the_font_of_cosmic_text() {
    // Both lack `é` but can compose it. The first is narrower and also lacks `~`, so only
    // the second stands for the generic family.
    let font = |units_per_em: u16, last: char, family: &[u8; 6]| {
        let mut cmap = words(&[0, 1, 3, 10, 0, 12, 12, 0, 0, 16 + 12 * 96, 0, 0, 0, 96]);
        for c in (' '..='~').chain(['\u{301}']) {
            let id = if c > last && c <= '~' { 0 } else { glyph(c) };
            let c = c as u16;
            cmap.extend(words(&[0, c, 0, c, 0, id]));
        }
        let mut head = table(b"head");
        head[18..20].copy_from_slice(&units_per_em.to_be_bytes());
        let mut post = table(b"post");
        post[15] = 1;
        let wide = |name: &[u8; 6]| name.iter().flat_map(|&b| [0, b]).collect::<Vec<_>>();
        let mut name = table(b"name");
        while let Some(at) = name.windows(12).position(|w| w == wide(b"Source")) {
            name[at..at + 12].copy_from_slice(&wide(family));
        }
        font_with(&[
            (b"cmap", cmap),
            (b"head", head),
            (b"post", post),
            (b"name", name),
        ])
    };
    let mut system = TextSystem::new();
    system.load_font(&font(800, '}', b"Narrow")).unwrap();
    system.load_font(&font(1000, '~', b"Second")).unwrap();
    let style = TextStyle::new().family(FontFamily::Monospace);
    for (text, expected) in [("cafe", true), ("café", false)] {
        let ([full, fast], simple) = both(&mut system, text, &style, |_| {});
        assert_eq!(full, fast, "{text}");
        assert_eq!(simple, expected, "{text}");
    }
}

#[test]
fn rules_outlive_the_tables_of_a_style() {
    let (mut system, family) = load(SOURCE_SANS);
    let mut use_features = |range: std::ops::Range<u32>| {
        for value in range {
            let style = TextStyle::new().family(&*family).feature(*b"kern", value);
            let mut buffer = TextBuffer::new();
            buffer.set_text("label", style).unwrap();
            buffer.layout(&mut system).unwrap();
        }
        (system.simple.face_count(), system.simple.rules())
    };
    let (faces, first) = use_features(0..40);
    assert_eq!((faces, first.len()), (32, 40));
    let (_, second) = use_features(0..40);
    assert!(first.iter().zip(&second).all(|(a, b)| Arc::ptr_eq(a, b)));
    let (faces, rules) = use_features(0..200);
    assert_eq!((faces, rules.len()), (32, 128));
}

#[test]
fn a_line_can_have_a_negative_width() {
    let l = glyph('l');
    let kerning = [
        2,
        0,
        1,
        8,
        1,
        18,
        4,
        0,
        1,
        12,
        1,
        l,
        -400i16 as u16,
        1,
        1,
        l,
    ];
    let font = font_with(&[(b"GPOS", layout_table(b"kern", &kerning))]);
    let (mut system, family) = load(&font);
    let style = TextStyle::new().family(&*family);
    for align in [
        TextAlign::Start,
        TextAlign::Center,
        TextAlign::Right,
        TextAlign::Justified,
    ] {
        for width in [None, Some(0.), Some(50.)] {
            let ([full, fast], simple) = both(&mut system, "llllllllllll", &style, |buffer| {
                buffer.set_align(align);
                buffer.set_width(width).unwrap();
            });
            assert!(simple);
            assert_eq!(full, fast, "{align:?} {width:?}");
        }
    }
    let mut buffer = TextBuffer::new();
    buffer.set_text("llllllllllll", style).unwrap();
    assert!(buffer.layout(&mut system).unwrap().lines[0].width < 0.);
}
