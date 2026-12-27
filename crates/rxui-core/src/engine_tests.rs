use super::*;
use crate::scene::{GlyphTexture, Kind};
use crate::{style::Ellipsis, text::Span};

const SOURCE_SANS: &[u8] = include_bytes!("../../rxui/tests/fonts/SourceSans3-Regular.otf");
const ARABIC: &[u8] = include_bytes!("../../rxui/tests/fonts/NotoSansArabic.ttf");
const COLOR: &[u8] = include_bytes!("../../rxui/tests/fonts/TestColor.ttf");

pub(crate) fn engine() -> Engine {
    let mut engine = Engine::new();
    for font in [SOURCE_SANS, ARABIC, COLOR] {
        engine.load_font(font).unwrap();
    }
    engine.set_family("Source Sans 3");
    engine
}
fn style(size: f32) -> FontStyle {
    FontStyle {
        size,
        line_height: 20.,
        weight: 400,
        ..FontStyle::default()
    }
}
fn glyphs(engine: &mut Engine, text: &str, style: &FontStyle, fit: Fit) -> ([f32; 2], Vec<Glyph>) {
    let mut out = Vec::new();
    let size = engine.glyphs(text, style, fit, 2., &mut out);
    (size, out)
}

#[test]
fn a_reused_style_index_does_not_keep_the_previous_text_shape() {
    let mut engine = engine();
    let mut font = style(16.);
    let other = FontFamily::own(0);
    engine.font_family(other, ["Noto Sans Arabic"]);
    for weight in 400..464 {
        font.weight = weight;
        glyphs(&mut engine, "111", &font, Fit::Line);
    }
    font.weight = 400;
    let regular = glyphs(&mut engine, "111", &font, Fit::Line).0;
    font.family = other;
    let changed = glyphs(&mut engine, "111", &font, Fit::Line).0;
    let mut fresh = self::engine();
    fresh.font_family(other, ["Noto Sans Arabic"]);
    let expected = glyphs(&mut fresh, "111", &font, Fit::Line).0;
    assert_ne!(regular, expected);
    assert_eq!(changed, expected);
}

#[test]
fn the_table_gives_the_glyphs_of_the_shaper() {
    let mut engine = engine();
    for text in [
        "012345",
        "123.45",
        "135.24",
        "234.51",
        "V1.23",
        "12.5 V",
        "AV To, (Office) fix",
        "a  b ",
        " x",
        "50% / 3",
    ] {
        for (size, tabular) in [(11., false), (13., true), (17.3, false)] {
            let style = FontStyle {
                tabular,
                ..style(size)
            };
            let (table, scale) = (glyphs(&mut engine, text, &style, Fit::Line), 2.);
            assert_eq!(*engine.simple.text(), *text, "the table was not used");
            let mut out = Vec::new();
            let mut pen = Pen {
                scale,
                out: &mut out,
                aligned: None,
            };
            let Engine {
                fonts,
                shaped,
                images,
                ..
            } = &mut engine;
            let size = shaped.lay_out(fonts, text, &style, None, images, Some(&mut pen));
            assert_eq!(table, (size, out), "{text:?}");
        }
    }
}

#[test]
fn carets_are_between_the_glyphs() {
    let mut engine = engine();
    let carets = |engine: &mut Engine, text: &str| {
        let mut out = Vec::new();
        engine.caret_lines(text, &style(14.), Fit::Line, 0., &mut out);
        assert_eq!(out.len(), 1);
        let carets = out.pop().unwrap().carets;
        carets.iter().map(|c| (c.at, c.x)).collect::<Vec<_>>()
    };
    for text in [
        "",
        "AV To, 12.5",
        "a\u{301}é b",
        "Привет, мир",
        "a\nb\u{2028}c ",
    ] {
        let got = carets(&mut engine, text);
        // The slow way: the width of all that is before.
        let mut slow = |at: usize| engine.measure(&text[..at], &style(14.), Fit::Line)[0];
        let ends = text.grapheme_indices(true).map(|c| c.0).chain([text.len()]);
        let want: Vec<_> = ends.collect();
        assert_eq!(
            got.iter().map(|c| c.0).collect::<Vec<_>>(),
            want,
            "{text:?}"
        );
        for (at, x) in got {
            // Without its neighbor, a letter has no kerning.
            assert!((x - slow(at)).abs() < 1.2, "{text:?} at {at}: {x}");
        }
    }
    // From right to left, the first caret is at the right.
    let text = "سلام";
    let width = engine.measure(text, &style(14.), Fit::Line)[0];
    let got = carets(&mut engine, text);
    assert_eq!(got.len(), 5);
    assert!(
        (got[0].1 - width).abs() < 0.01 && got[4].1.abs() < 0.01,
        "{got:?}"
    );
    assert!(got.windows(2).all(|c| c[0].1 > c[1].1), "{got:?}");
}
/// The places of all characters are between the edges of the glyphs of their line.
#[test]
fn lines_of_carets_agree_with_the_glyphs() {
    let mut engine = engine();
    let style = style(14.);
    for text in [
        "Some words that wrap, and more of them",
        "one\n\ntwo lines that are long enough\n",
        "مرحبا بالعالم في كل مكان",
        "mixed مرحبا بالعالم words and more",
        "averyveryverylongwordwithoutanybreaks",
        "",
    ] {
        for (width, share) in [(90., 0.), (90., 0.5), (90., 1.), (500., 0.)] {
            let mut lines = Vec::new();
            engine.caret_lines(text, &style, Fit::Wrap(width), share, &mut lines);
            let mut out = Vec::new();
            let size = match share > 0. {
                true => engine.aligned_glyphs(text, &style, width, share, 2., &mut out),
                false => engine.glyphs(text, &style, Fit::Wrap(width), 2., &mut out),
            };
            assert_eq!(lines.len() as f32 * 20., size[1], "{text:?}");
            // All bytes belong to one line, except the breaks.
            let mut next = 0;
            for line in &lines {
                let gap = &text[next..line.range.start];
                assert!(gap.is_empty() || gap == "\n", "{gap:?}");
                next = line.range.end;
                let last = line.carets.last().unwrap();
                assert_eq!(last.at, line.range.end);
            }
            assert_eq!(next, text.len());
            for (n, line) in lines.iter().enumerate() {
                let top = n as f32 * 20.;
                let sides = line.carets.iter().flat_map(|c| [c.x, c.end]);
                let [left, right] =
                    sides.fold([f32::MAX, f32::MIN], |s, x| [s[0].min(x), s[1].max(x)]);
                for glyph in &out {
                    let [x, y, w, h] = glyph.rect;
                    let middle = y + h / 2.;
                    if middle >= top && middle < top + 20. {
                        let is_inside = x > left - 3. && x + w < right + 3.;
                        assert!(
                            is_inside,
                            "{text:?} {width} {share}: {x} {w} {left} {right}"
                        );
                    }
                }
            }
        }
    }
}
/// A key in one paragraph must not lay out all others in the view again.
#[test]
fn an_edit_keeps_the_places_of_other_paragraphs() {
    use crate::lines::{Lines, Position, Shape};
    let mut engine = engine();
    let shape = Shape {
        style: style(14.),
        width: Some(300.),
        share: 0.,
    };
    let mut lines = Lines::default();
    let old = "one\ntwo\nthree\nfour\nfive\nsix";
    lines.update(&mut engine, old, shape);
    lines.need(&mut engine, old, &(0..6), &[0], true);
    let new = old.replace("one", "ones");
    lines.update(&mut engine, &new, shape);
    // The view is not known yet.
    lines.need(&mut engine, &new, &(0..0), &[4], false);
    let has_place = |lines: &Lines| {
        let of = |word| Position {
            at: new.find(word).unwrap(),
            is_end: false,
        };
        ["ones", "four", "six"].map(|word| lines.place(of(word)).is_some())
    };
    assert_eq!(has_place(&lines), [true; 3]);
    lines.need(&mut engine, &new, &(0..4), &[4], true);
    assert_eq!(has_place(&lines), [true, true, false]);
}
/// Every character is reached with the arrow keys, and each step goes to the side of its key.
#[test]
fn arrow_keys_go_over_the_screen() {
    use crate::lines::{Lines, Position, Shape};
    let mut engine = engine();
    let text = "ab مرحبا cd\nمرحبا\nend";
    let shape = Shape {
        style: style(14.),
        width: Some(300.),
        share: 0.,
    };
    let mut lines = Lines::default();
    lines.update(&mut engine, text, shape);
    lines.need(&mut engine, text, &(0..3), &[], true);
    let place = |at: Position| lines.place(at).unwrap();
    for to_left in [false, true] {
        for (start, end) in [(0, 16), (17, 27)] {
            // From the left end of the line to the right one, or back.
            let all = text[start..end].char_indices().map(|c| start + c.0);
            let all: Vec<_> = all.chain([end]).filter(|at| *at <= text.len()).collect();
            let x = |at: usize| place(Position { at, is_end: false }).x;
            let line = place(Position {
                at: start,
                is_end: false,
            })
            .line;
            let by = |a: &&usize, b: &&usize| x(**a).total_cmp(&x(**b));
            let first = match to_left {
                true => all.iter().max_by(by),
                false => all.iter().min_by(by),
            };
            let mut at = Position {
                at: *first.unwrap(),
                is_end: false,
            };
            for _ in 0..all.len() {
                let Some(next) = lines.beside(at, to_left) else {
                    break;
                };
                if place(next).line != line || next == at {
                    break;
                }
                let moved = place(next).x - place(at).x;
                assert!(
                    if to_left { moved < 0. } else { moved > 0. },
                    "{at:?} {next:?}"
                );
                at = next;
            }
            let edge = match to_left {
                true => all.iter().map(|at| x(*at)).fold(f32::MAX, f32::min),
                false => all.iter().map(|at| x(*at)).fold(f32::MIN, f32::max),
            };
            assert!(
                (place(at).x - edge).abs() < 0.1,
                "{to_left} {start}: {at:?}"
            );
        }
    }
    // A selection across both directions has two boxes.
    let mut bars = Vec::new();
    lines.bars(&(1..5), 0..3, 0., &mut bars);
    assert_eq!(bars.len(), 2, "{bars:?}");
}
#[test]
fn measuring_needs_no_images_and_agrees_with_the_glyphs() {
    let mut engine = engine();
    let text = "Some words that wrap, and مرحبا بالعالم among them";
    for fit in [
        Fit::Line,
        Fit::Wrap(90.),
        Fit::Ellipsis(90.),
        Fit::Ellipsis(5000.),
    ] {
        let measured = engine.measure(text, &style(14.), fit);
        assert!(engine.take_uploads().is_empty());
        assert_eq!(engine.measure(text, &style(14.), fit), measured);
        let mut fresh = self::engine();
        assert_eq!(glyphs(&mut fresh, text, &style(14.), fit).0, measured);
        assert_eq!(fresh.take_uploads().len(), 1);
    }
}

#[test]
fn text_wraps_and_breaks_lines() {
    let mut engine = engine();
    let mut height = |text, fit| engine.measure(text, &style(14.), fit)[1];
    assert_eq!(height("", Fit::Line), 20.);
    assert_eq!(height("one two", Fit::Wrap(1000.)), 20.);
    assert_eq!(height("one two", Fit::Wrap(30.)), 40.);
    assert_eq!(height("one\ntwo", Fit::Wrap(1000.)), 40.);
    assert_eq!(height("one\r\n\ntwo", Fit::Wrap(1000.)), 60.);
    // One line stays one line.
    assert_eq!(height("one\ntwo", Fit::Line), 20.);
    assert_eq!(height("one\ntwo", Fit::Ellipsis(1000.)), 20.);
    let (size, glyphs) = glyphs(&mut engine, "one two", &style(14.), Fit::Wrap(30.));
    assert!(size[0] <= 30.);
    let below = glyphs.iter().filter(|glyph| glyph.rect[1] > 20.);
    assert_eq!((glyphs.len(), below.count()), (6, 3));
}

#[test]
fn each_line_is_aligned_in_the_width() {
    let mut engine = engine();
    let style = style(14.);
    // The last line of each is short. Arabic starts at the right without an alignment.
    for text in [
        "One line",
        "Some words that wrap here",
        "مرحبا بالعالم مرحبا بالعالم",
    ] {
        let width = 100.;
        for share in [0., 0.5, 1.] {
            let mut out = Vec::new();
            let size = engine.aligned_glyphs(text, &style, width, share, 2., &mut out);
            assert_eq!(size, engine.measure(text, &style, Fit::Wrap(width)));
            for line in 0..(size[1] / 20.) as usize {
                let inside = out.iter().filter(|g| (g.rect[1] / 20.) as usize == line);
                let (left, right) = inside.fold((f32::MAX, 0f32), |(left, right), g| {
                    (left.min(g.rect[0]), right.max(g.rect[0] + g.rect[2]))
                });
                let free = left + width - right;
                assert!(
                    (left - free * share).abs() < 3.,
                    "{text:?}, line {line}, {share}: {left} of {free}"
                );
            }
        }
    }
}
#[test]
fn an_ellipsis_shows_as_much_as_fits() {
    let mut engine = engine();
    let style = style(14.);
    for text in [
        "A label that is too long",
        "مرحبا بالعالم مرحبا",
        "e\u{301}e\u{301}e\u{301}e\u{301}",
    ] {
        let full = engine.measure(text, &style, Fit::Line)[0];
        assert_eq!(
            engine.measure(text, &style, Fit::Ellipsis(full + 0.01))[0],
            full
        );
        let mut last = 0.;
        for width in (0..full as u32).map(|width| width as f32) {
            let shown = engine.measure(text, &style, Fit::Ellipsis(width))[0];
            assert!(shown <= width, "{text:?} at {width} is {shown} wide");
            assert!(shown >= last, "{text:?} at {width} shows less");
            last = shown;
        }
        assert!(last > full * 0.6, "{text:?} shows only {last} of {full}");
    }
    let cut = engine.measure("A label", &style, Fit::Ellipsis(30.));
    let by_hand = ["A l…", "A la…", "A lab…"].map(|t| engine.measure(t, &style, Fit::Line));
    assert!(by_hand.contains(&cut), "{cut:?} is none of {by_hand:?}");
    assert_eq!(
        engine.measure("A label", &style, Fit::Ellipsis(1.)),
        [0., 20.]
    );
}

#[test]
fn tabular_digits_have_one_width() {
    let mut engine = engine();
    let mut width = |text, tabular| {
        let style = FontStyle {
            tabular,
            ..style(14.)
        };
        engine.measure(text, &style, Fit::Line)[0]
    };
    // Default digits of this font are already equally wide, but `tnum` replaces them.
    let expected = width("0000", true);
    for text in ["1111", "4747", "9281"] {
        assert!((width(text, true) - expected).abs() < 1e-3, "{text}");
    }
}

#[test]
fn full_textures_grow_and_are_then_emptied() {
    let mut engine = engine();
    let first = engine.texture_size();
    let mut out = Vec::new();
    let mut sizes = vec![first];
    let mut step = 0;
    while engine.generation() == 0 {
        assert!(step < 400, "the textures never fill");
        out.clear();
        let style = style(400. + step as f32 * 0.25);
        engine.glyphs("MW", &style, Fit::Line, 1., &mut out);
        step += 1;
        let size = engine.texture_size();
        if *sizes.last().unwrap() != size {
            sizes.push(size);
        }
        for upload in engine.take_uploads() {
            let [x, y, w, h] = upload.rect;
            assert_eq!(upload.pixels.len() as u32, w * h);
            assert!([x, y, w, h].iter().all(|v| v % 16 == 0));
            assert!(x + w <= size && y + h <= size);
        }
    }
    assert_eq!(sizes, [512, 1024, 2048, 4096]);
    // The text that had no room was drawn into the empty texture.
    let mut again = Vec::new();
    let style = style(400. + (step - 1) as f32 * 0.25);
    engine.glyphs("MW", &style, Fit::Line, 1., &mut again);
    assert_eq!(again.len(), 2);
    assert_eq!(engine.generation(), 1);
}

#[test]
fn both_textures_can_be_uploaded_again() {
    let mut engine = engine();
    let (_, out) = glyphs(&mut engine, "a \u{1f600}", &style(20.), Fit::Line);
    assert_eq!(
        out.iter().map(|g| g.kind).collect::<Vec<_>>(),
        [Kind::Glyph, Kind::ColorGlyph]
    );
    let first = engine.take_uploads();
    let kinds: Vec<_> = first.iter().map(|upload| upload.texture).collect();
    assert_eq!(kinds, [GlyphTexture::Mask, GlyphTexture::Color]);
    assert!(engine.take_uploads().is_empty());
    engine.upload_again();
    assert_eq!(engine.take_uploads(), first);
}

#[test]
fn odd_input_gives_no_glyphs() {
    let mut engine = engine();
    assert_eq!(glyphs(&mut engine, "  ", &style(14.), Fit::Line).1, []);
    for size in [f32::NAN, 0., -1., f32::INFINITY] {
        assert_eq!(
            glyphs(&mut engine, "a", &style(size), Fit::Line),
            ([0.; 2], vec![])
        );
    }
    let (_, huge) = glyphs(&mut engine, "a", &style(1e30), Fit::Line);
    assert!(
        huge.iter()
            .all(|glyph| glyph.rect.iter().all(|v| v.is_finite()))
    );
    let mut empty = Engine::new();
    assert_eq!(
        glyphs(&mut empty, "a\nb", &style(14.), Fit::Wrap(9.)),
        ([0., 40.], vec![])
    );
    assert_eq!(empty.load_font(vec![1, 2, 3]), Err(InvalidFontError));
}
#[test]
fn an_icon_is_drawn_once_for_each_size_and_lies_in_its_square() {
    let mut engine = Engine::new();
    for icon in Icon::built_in().flat_map(|icon| [icon, icon.fill()]) {
        for (size, scale) in [(16., 2.), (14., 1.25), (700., 1.)] {
            let Some(glyph) = engine.icon(icon, size, scale) else {
                // Lines without an area have nothing to fill.
                assert!(icon != icon.stroke(), "{icon:?} is invisible");
                continue;
            };
            let [x, y, w, h] = glyph.rect;
            assert!(
                x >= 0. && y >= 0. && x + w <= size + 0.5 && y + h <= size + 0.5,
                "{icon:?} {:?}",
                glyph.rect
            );
            assert!(icon != icon.stroke() || w.max(h) > size / 8., "{icon:?}");
        }
    }
    // The large ones filled the texture, which may have been emptied.
    engine.icon(Icon::X, 16., 2.);
    engine.take_uploads();
    let again = engine.icon(Icon::X, 16., 2.);
    assert!(again.is_some() && engine.take_uploads().is_empty());
    for (size, scale) in [(0., 1.), (f32::NAN, 1.), (9., 0.), (9., f32::INFINITY)] {
        assert_eq!(engine.icon(Icon::X, size, scale), None);
    }
}

#[test]
fn families_and_italics_have_tables_of_their_own() {
    let mut engine = engine();
    let brand = FontFamily::own(0);
    let waits = FontFamily::own(1);
    engine.font_family(brand, ["Not there", "Noto Sans Arabic"]);
    engine.font_family(waits, ["Test Mono"]);
    let text = "12.5 AV To";
    let of = |family, italic| FontStyle {
        family,
        italic,
        ..style(14.)
    };
    let sans = of(FontFamily::SANS_SERIF, false);
    let slanted = of(FontFamily::SANS_SERIF, true);
    let first = glyphs(&mut engine, text, &sans, Fit::Line);
    let italic = glyphs(&mut engine, text, &slanted, Fit::Line);
    assert_eq!(*engine.simple.text(), *text, "the table was not used");
    // The same advances, but other images.
    assert_eq!(first.0, italic.0);
    assert_ne!(first.1, italic.1);
    // An unknown family looks like the usual one, and all stay apart.
    let unknown = of(waits, false);
    assert_eq!(glyphs(&mut engine, text, &unknown, Fit::Line), first);
    let other = glyphs(&mut engine, "\u{627}12", &of(brand, false), Fit::Line);
    let usual = glyphs(&mut engine, "\u{627}12", &sans, Fit::Line);
    assert_ne!(other, usual);
    for _ in 0..2 {
        assert_eq!(glyphs(&mut engine, text, &slanted, Fit::Line), italic);
        assert_eq!(glyphs(&mut engine, text, &sans, Fit::Line), first);
        assert_eq!(
            glyphs(&mut engine, "\u{627}12", &of(brand, false), Fit::Line),
            other
        );
    }
}
/// The tables of several fonts of the system give the same as the shaper.
#[test]
#[cfg(target_os = "macos")]
fn the_fonts_of_the_system_are_found_and_use_tables() {
    let mut engine = Engine::new();
    engine.load_system_fonts();
    let mono = FontStyle {
        family: FontFamily::MONOSPACE,
        ..style(14.)
    };
    for text in ["iiii", "0x7f", "WWWW"] {
        let size = engine.measure(text, &mono, Fit::Line);
        assert_eq!(*engine.simple.text(), *text, "the table was not used");
        assert_eq!(size, engine.measure("mmmm", &mono, Fit::Line));
    }
    let wide = engine.measure("WWWW", &style(14.), Fit::Line)[0];
    assert!(wide > engine.measure("iiii", &style(14.), Fit::Line)[0]);
}
/// An engine with a font of the application and the installed ones.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn with_system(font: Option<&'static [u8]>) -> Engine {
    let mut engine = Engine::new();
    engine.load_system_fonts();
    if let Some(font) = font {
        engine.load_font(font).unwrap();
        engine.set_family("Source Sans 3");
    }
    engine
}
/// The fonts and glyphs of a text, from the engine and from `rxui-text` with all fonts.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn assert_as_with_all_fonts(engine: &mut Engine, text: &str, style: &FontStyle) {
    let glyphs = |line: rxui_text::ShapeLine| -> Vec<_> {
        let font = |g: &rxui_text::ShapeGlyph| line.faces()[g.face as usize].font_id;
        (line.glyphs().iter())
            .map(|g| (font(g), g.glyph_id, g.x_advance))
            .collect()
    };
    let faces = [engine.fonts.face(style)];
    let attrs = rxui_text::AttrsList::new(&engine.fonts.attrs(style));
    let own = glyphs(engine.fonts.shape(text, &attrs, &faces, false));
    let all = engine.fonts.set(fonts::Set::All);
    let expected = glyphs(rxui_text::ShapeLine::new(all, text, &attrs, 8));
    assert_eq!(own, expected, "{text} {style:?}");
    assert!(!own.is_empty());
}
/// Small text of macOS has wider letters and more space between them.
#[test]
#[cfg(target_os = "macos")]
fn the_system_font_depends_on_the_size() {
    let mut engine = with_system(None);
    for text in ["Settings", "Быстрая лиса", &"Settings ".repeat(40)] {
        let mut width = |size| engine.measure(text, &style(size), Fit::Line)[0];
        let (small, large) = (width(13.), width(26.));
        assert!((1.8..1.98).contains(&(large / small)), "{small} {large}");
        assert_eq!(width(13.), small);
    }
    let mut other = self::engine();
    let mut width = |size| other.measure("Settings", &style(size), Fit::Line)[0];
    assert!((width(26.) / width(13.) - 2.).abs() < 1e-4);
}
#[test]
#[cfg(target_os = "macos")]
fn usual_text_does_not_read_all_fonts() {
    let mut engine = with_system(None);
    for family in [FontFamily::SANS_SERIF, FontFamily::MONOSPACE] {
        for (weight, italic) in [(400, false), (700, false), (400, true)] {
            let style = FontStyle {
                family,
                weight,
                italic,
                ..style(13.)
            };
            assert!(
                !glyphs(&mut engine, "Hello, 12 \u{b0}C\n", &style, Fit::Line)
                    .1
                    .is_empty()
            );
        }
    }
    let words = rich(&[("one ", false), ("two", true)]);
    rich_glyphs(&mut engine, &words, style(14.), Fit::Line);
    engine.font_family(FontFamily::own(0), ["Avenir Next"]);
    let named = FontStyle {
        family: FontFamily::own(0),
        ..style(13.)
    };
    let wide = engine.measure("Hello", &named, Fit::Line);
    assert_ne!(wide, engine.measure("Hello", &style(13.), Fit::Line));
    assert!(!engine.fonts.has_all());

    let mut own = with_system(Some(SOURCE_SANS));
    own.measure("Hello, 12 \u{b0}C", &style(13.), Fit::Line);
    assert!(!own.fonts.has_all());
}
#[test]
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn text_looks_as_if_all_fonts_had_been_there() {
    let texts = [
        "Hello, 12 V",
        "\u{6f22}\u{5b57}",
        "a \u{6f22} b",
        "\u{1f600} ok",
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}",
        "\u{627}\u{644}\u{633} abc",
        "\u{2713} \u{2192} \u{fe0f}",
        "\u{e000}",
        "a\tb",
    ];
    let names = match cfg!(target_os = "macos") {
        // The file of the last one has a name in Japanese.
        true => ["Avenir Next", "Menlo", "Hiragino Sans"],
        false if cfg!(windows) => ["Segoe UI", "Consolas", "Georgia"],
        false => ["DejaVu Serif", "Liberation Mono", "Nimbus Sans"],
    };
    for font in [None, Some(SOURCE_SANS)] {
        for (family, italic) in [(0, false), (0, true), (1, false), (2, false), (3, true)] {
            let mut engine = with_system(font);
            if engine.fonts.is_empty() {
                eprintln!("skipped, because no font is installed");
                return;
            }
            for (at, name) in names.iter().enumerate() {
                engine.font_family(FontFamily::own(at as u16), [*name]);
            }
            let family = match family {
                0 => FontFamily::SANS_SERIF,
                n => FontFamily::own(n - 1),
            };
            for (text, weight) in texts.iter().flat_map(|t| [400, 600, 700].map(|w| (t, w))) {
                let style = FontStyle {
                    family,
                    weight,
                    italic,
                    ..style(13.)
                };
                assert_as_with_all_fonts(&mut engine, text, &style);
            }
        }
    }
}
#[test]
#[cfg(target_os = "macos")]
fn a_missing_character_changes_no_other_text() {
    let mut engine = with_system(Some(SOURCE_SANS));
    let latin = "Hello, 12 V";
    let before = glyphs(&mut engine, latin, &style(13.), Fit::Line);
    let version = engine.fonts();
    for text in ["\u{6f22}\u{5b57}", "\u{1f600}"] {
        let (size, shown) = glyphs(&mut engine, text, &style(13.), Fit::Line);
        assert!(engine.fonts.has_all());
        assert!(size[0] > 10. && !shown.is_empty(), "{text}");
        assert_eq!(glyphs(&mut engine, text, &style(13.), Fit::Line).1, shown);
    }
    assert_eq!(engine.fonts(), version, "nothing has to be measured again");
    assert_eq!(glyphs(&mut engine, latin, &style(13.), Fit::Line), before);

    // Families that come after all fonts were read, from the system and from the application.
    let brand = FontFamily::own(0);
    engine.font_family(brand, ["Helvetica Neue"]);
    let named = FontStyle {
        family: brand,
        ..style(13.)
    };
    assert_ne!(glyphs(&mut engine, latin, &named, Fit::Line).0, before.0);
    assert_as_with_all_fonts(&mut engine, latin, &named);
    engine.load_font(COLOR).unwrap();
    engine.load_font(ARABIC).unwrap();
    engine.font_family(brand, ["Noto Sans Arabic"]);
    for text in [latin, "\u{627}\u{644}\u{633}", "\u{1f600}"] {
        assert_as_with_all_fonts(&mut engine, text, &named);
        assert_as_with_all_fonts(&mut engine, text, &style(13.));
    }
    assert_eq!(glyphs(&mut engine, latin, &style(13.), Fit::Line), before);
}
#[test]
#[cfg(target_os = "macos")]
fn a_window_stays_as_it_is_when_another_one_needs_all_fonts() {
    struct Label(crate::Value<String>);
    impl crate::View for Label {
        fn build(&self, ui: &mut crate::Ui<'_, Self>) {
            ui.label(&self.0);
        }
    }
    let mut engine = with_system(None);
    let open = |text: &str| {
        let value = crate::Value::new(text.to_owned());
        let view = crate::Entity::new(Label(value.clone()));
        (crate::Window::new(&view, [200., 100.], 1.), value, view)
    };
    let (mut one, ..) = open("hello");
    let (mut two, value, _view) = open("hello");
    for window in [&mut one, &mut two] {
        window.frame(&mut engine);
        assert!(window.scene().instances >= 5);
    }
    assert!(!engine.fonts.has_all());
    value.set("\u{6f22}\u{5b57}".to_owned());
    two.frame(&mut engine);
    assert!(engine.fonts.has_all());
    two.scene();
    assert!(!one.needs_frame() && !two.needs_frame());
    one.frame(&mut engine);
    assert!(one.scene().writes.is_empty());
}
#[test]
fn a_font_that_comes_later_counts_for_all_engines() {
    let (mut one, mut two) = (Engine::new(), Engine::new());
    let before = one.fonts();
    assert_eq!(one.measure("abc", &style(14.), Fit::Line)[0], 0.);
    assert!(add_font(vec![1, 2, 3]).is_err());
    assert_eq!(one.fonts(), before);
    add_font(SOURCE_SANS.to_vec()).unwrap();
    for engine in [&mut one, &mut two, &mut Engine::new()] {
        let now = engine.fonts();
        assert_ne!(now, before);
        assert_eq!(engine.fonts(), now);
        assert!(engine.measure("abc", &style(14.), Fit::Line)[0] > 0.);
    }
}
#[test]
fn a_window_measures_again_after_a_new_font() {
    struct Hello;
    impl crate::View for Hello {
        fn build(&self, ui: &mut crate::Ui<'_, Self>) {
            ui.row().show(|ui| {
                ui.label("hello").monospace().italic();
                ui.button("go");
            });
        }
    }
    let view = crate::Entity::new(Hello);
    let mut window = crate::Window::new(&view, [200., 100.], 1.);
    let mut engine = Engine::new();
    window.frame(&mut engine);
    let count = window.scene().instances;
    view.update(|_, cx| cx.add_font(SOURCE_SANS).unwrap());
    assert!(window.needs_frame());
    window.frame(&mut engine);
    assert!(window.scene().instances >= count + 7);
    assert!(!window.needs_frame());
}

/// A text with spans, from pairs of a text and whether it is bold.
fn rich(parts: &[(&str, bool)]) -> crate::words::Words {
    let mut out = crate::Out::default();
    for (text, bold) in parts {
        match bold {
            true => out.bold().push(text).unwrap(),
            false => out.push(text).unwrap(),
        }
    }
    out.words()
}
fn rich_glyphs(
    engine: &mut Engine,
    words: &crate::words::Words,
    style: FontStyle,
    fit: Fit,
) -> ([f32; 2], Vec<Glyph>, Vec<TextPart>) {
    let (mut glyphs, mut parts) = (Vec::new(), Vec::new());
    let text = RichText {
        text: words.as_str(),
        spans: words.spans(),
        style,
        fit,
        share: None,
    };
    let size = engine.rich_glyphs(&text, 2., &mut glyphs, &mut parts);
    assert_eq!(size, engine.measure_rich(&text));
    assert_eq!(parts.last().map_or(0, |p| p.glyphs), glyphs.len());
    (size, glyphs, parts)
}
#[test]
fn spans_that_change_no_letters_give_the_glyphs_of_plain_text() {
    let mut engine = engine();
    let text = "A longer text with several words, and \u{627}\u{644}\u{633} too\nsecond\n\nlast";
    let mut out = crate::Out::default();
    out.push(&text[..9]).unwrap();
    out.link(1).push(&text[9..20]).unwrap();
    out.underline().push(&text[20..60]).unwrap();
    out.push(&text[60..]).unwrap();
    for fit in [
        Fit::Line,
        Fit::Wrap(120.),
        Fit::Ellipsis(150.),
        Fit::Ellipsis(2000.),
    ] {
        let mut plain = Vec::new();
        let size = engine.glyphs(text, &style(14.), fit, 2., &mut plain);
        let (own, mut glyphs, _) = rich_glyphs(&mut engine, &out.words(), style(14.), fit);
        assert!((own[0] - size[0]).abs() < 1., "{fit:?}: {own:?} {size:?}");
        assert_eq!(own[1], size[1], "{fit:?}");
        assert_eq!(glyphs.len(), plain.len(), "{fit:?}");
        // Parts of one word can be shaped in another order.
        let order = |g: &Glyph| (g.rect[1] as i32 / 20, (g.rect[0] * 64.) as i32);
        glyphs.sort_by_key(order);
        plain.sort_by_key(order);
        for (a, b) in glyphs.iter().zip(&plain) {
            assert!((a.rect[0] - b.rect[0]).abs() <= 0.51, "{fit:?} {a:?} {b:?}");
        }
    }
}
#[test]
fn parts_lie_side_by_side_and_an_ellipsis_keeps_the_spans() {
    let mut engine = engine();
    let words = rich(&[("one ", false), ("two", true), (" three", false)]);
    let (size, _, parts) = rich_glyphs(&mut engine, &words, style(14.), Fit::Line);
    let spans: Vec<_> = parts.iter().map(|p| p.span).collect();
    assert_eq!(spans, [0, 1, 2]);
    for pair in parts.windows(2) {
        let end = pair[0].rect[0] + pair[0].rect[2];
        assert!((end - pair[1].rect[0]).abs() < 0.01, "{pair:?}");
    }
    // Any width shows as much as fits.
    for width in 0..size[0] as u32 {
        let fit = Fit::Ellipsis(width as f32);
        let (cut, ..) = rich_glyphs(&mut engine, &words, style(14.), fit);
        assert!(cut[0] <= width as f32 + 0.3, "{cut:?} {width}");
        assert!(
            cut[0] == 0. || cut[0] > width as f32 - 14.,
            "{cut:?} {width}"
        );
    }
}
/// Each line has another size, so the lines share no image.
struct Headlines(crate::Value<u32>);
impl crate::View for Headlines {
    fn build(&self, ui: &mut crate::Ui<'_, Self>) {
        ui.part(|this, ui| {
            for n in 0..this.0.get() {
                ui.label("MWMW").font_size(200. + n as f32);
            }
        });
        ui.label("Q").font_size(256.);
    }
}
#[test]
fn glyphs_without_room_come_back() {
    crate::tests::logged();
    let mut engine = engine();
    let lines = crate::Value::new(1);
    let view = crate::Entity::new(Headlines(lines.clone()));
    let mut window = crate::Window::new(&view, [2000., 200_000.], 2.);
    let mut glyphs = |lines: Option<u32>| {
        if let Some(n) = lines {
            view.read(|view| view.0.set(n));
        }
        window.frame(&mut engine);
        engine.take_uploads();
        window.scene();
        assert!(!window.needs_frame());
        let live = window.tree.scene.data.iter();
        live.filter(|i| i.space_kind >> 24 == Kind::Glyph as u32)
            .count()
    };
    assert_eq!(glyphs(None), 5);
    // Not all of them fit, and one warning says so.
    assert!(glyphs(Some(120)) < 120 * 4);
    assert!(glyphs(Some(119)) < 119 * 4);
    assert_eq!(crate::tests::logged().len(), 1);
    // Nothing stays blank once there is room.
    assert_eq!(glyphs(Some(3)), 13);
}

#[test]
fn a_font_file_gives_the_same_as_its_bytes() {
    let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../rxui/tests/fonts/");
    let mut mapped = Engine::new();
    mapped
        .load_font_file(format!("{fonts}SourceSans3-Regular.otf"))
        .unwrap();
    mapped.set_family("Source Sans 3");
    let text = "12.5 V in AV To";
    let of_file = glyphs(&mut mapped, text, &style(13.), Fit::Line);
    let of_bytes = glyphs(&mut engine(), text, &style(13.), Fit::Line);
    assert_eq!(of_file.0, of_bytes.0);
    assert_eq!(of_file.1.len(), of_bytes.1.len());
    assert!(
        mapped
            .load_font_file(format!("{fonts}missing.otf"))
            .is_err()
    );
    let after = glyphs(&mut mapped, text, &style(13.), Fit::Line);
    assert_eq!(after.0, of_file.0, "the engine did not stay as it was");
}

/// The letters of the places of a text that are drawn, line by line.
fn limited(
    engine: &mut Engine,
    text: &str,
    width: f32,
    lines: u32,
    ellipsis: Ellipsis,
) -> Vec<String> {
    let fit = Fit::Lines {
        width,
        lines,
        ellipsis,
    };
    let style = style(14.);
    let size = engine.measure(text, &style, fit);
    assert!(size[0] <= width, "{text:?} {size:?}");
    let mut glyphs = Vec::new();
    assert_eq!(engine.glyphs(text, &style, fit, 1., &mut glyphs), size);
    let mut out = Vec::new();
    engine.caret_lines(text, &style, fit, 0., &mut out);
    assert_eq!(out.len() as f32 * style.line_height, size[1], "{text:?}");
    assert_eq!(out.last().map(|l| l.range.end), Some(text.len()));
    let shown = |line: &CaretLine| {
        let wide = line.carets.windows(2).filter(|c| c[0].x != c[0].end);
        wide.map(|c| &text[c[0].at..c[1].at]).collect::<String>()
    };
    out.iter().map(shown).collect()
}
#[test]
fn a_text_with_a_limit_of_lines_is_cut_at_one_place() {
    let mut engine = engine();
    let path = "/home/somebody/projects/framework/src/engine/shaped.rs";
    let wide = limited(&mut engine, path, 1000., 1, Ellipsis::Middle);
    assert_eq!(wide, [path]);
    let [start, middle, end] = [Ellipsis::Start, Ellipsis::Middle, Ellipsis::End]
        .map(|at| limited(&mut engine, path, 200., 1, at).remove(0));
    assert!(
        start.len() < path.len() && path.ends_with(&start),
        "{start}"
    );
    assert!(end.len() < path.len() && path.starts_with(&end), "{end}");
    let common = path.bytes().zip(middle.bytes()).take_while(|(a, b)| a == b);
    let (head, tail) = middle.split_at(common.count());
    assert!(
        head.len() > 5 && tail.len() > 5 && path.ends_with(tail),
        "{middle}"
    );

    let text = "Some words that need three lines or more in a narrow column, and then some.";
    let mut all = Vec::new();
    engine.caret_lines(text, &style(14.), Fit::Wrap(150.), 0., &mut all);
    assert!(all.len() > 3);
    assert_eq!(limited(&mut engine, text, 150., 3, Ellipsis::End).len(), 3);
    // No line starts with the blank at which the text broke, not even the one with the ellipsis.
    let mut whole = Vec::new();
    engine.glyphs(text, &style(14.), Fit::Wrap(150.), 1., &mut whole);
    for lines in 2..4 {
        let fit = Fit::Lines {
            width: 150.,
            lines,
            ellipsis: Ellipsis::End,
        };
        let mut cut = Vec::new();
        engine.glyphs(text, &style(14.), fit, 1., &mut cut);
        let top = |glyphs: &[Glyph]| glyphs.iter().map(|g| g.rect[1]).fold(0., f32::max);
        let last = |glyphs: &[Glyph], from: f32| {
            let low = glyphs.iter().filter(|g| g.rect[1] >= from);
            low.map(|g| g.rect[0]).fold(f32::MAX, f32::min)
        };
        let line = style(14.).line_height * (lines - 1) as f32;
        assert!(top(&cut) > line);
        let until: Vec<_> = (whole
            .iter()
            .filter(|g| g.rect[1] < line + style(14.).line_height))
        .copied()
        .collect();
        assert_eq!(last(&cut, line), last(&until, line), "{lines}");
    }
    let many = limited(&mut engine, text, 150., 50, Ellipsis::End);
    assert_eq!(many.len(), all.len());
}
#[test]
fn an_ellipsis_tells_that_more_paragraphs_follow() {
    let mut engine = engine();
    let two = Fit::Lines {
        width: 300.,
        lines: 2,
        ellipsis: Ellipsis::End,
    };
    let style = style(14.);
    let count = |engine: &mut Engine, text: &str| {
        let mut glyphs = Vec::new();
        engine.glyphs(text, &style, two, 1., &mut glyphs);
        glyphs.len()
    };
    assert_eq!(count(&mut engine, "one\ntwo"), 6);
    assert_eq!(count(&mut engine, "one\ntwo\nthree"), 7);
    assert_eq!(count(&mut engine, "one\n\nthree"), 4);
    assert_eq!(
        limited(&mut engine, "one\ntwo\nthree", 300., 2, Ellipsis::End)[0],
        "one"
    );
    // The last line shows the end of the whole text.
    let last = limited(
        &mut engine,
        "one\ntwo\r\nthree\u{2028}four",
        60.,
        2,
        Ellipsis::Start,
    );
    assert!(last[1].ends_with("four"), "{last:?}");
    // Nothing panics where only the ellipsis fits, or not even that.
    for width in [0., 1., 8., 14.] {
        for at in [Ellipsis::Start, Ellipsis::Middle, Ellipsis::End] {
            for text in ["", "\n", "a", "ab\ncd\n\n", "é̀x́ and שלום", "🙂🙂🙂\n🙂"]
            {
                for lines in 1..4 {
                    let fit = Fit::Lines {
                        width,
                        lines,
                        ellipsis: at,
                    };
                    let size = engine.measure(text, &style, fit);
                    let mut out = Vec::new();
                    engine.caret_lines(text, &style, fit, 0.5, &mut out);
                    assert_eq!(
                        size[1],
                        out.len() as f32 * style.line_height,
                        "{text:?} {fit:?}"
                    );
                }
            }
        }
    }
}
#[test]
fn spans_stay_with_their_letters_in_a_cut_text() {
    let mut engine = engine();
    let text = "first\nsecond\nthird";
    let spans = [5, 12, 14].map(|end| Span::default().with_end(end));
    let rich = RichText {
        text,
        spans: &spans,
        style: style(14.),
        fit: Fit::Lines {
            width: 300.,
            lines: 2,
            ellipsis: Ellipsis::End,
        },
        share: Some(1.),
    };
    let (mut glyphs, mut parts) = (Vec::new(), Vec::new());
    let size = engine.rich_glyphs(&rich, 1., &mut glyphs, &mut parts);
    assert_eq!(glyphs.len(), "firstsecond…".chars().count());
    assert!(size[1] == 2. * rich.style.line_height);
    let last = parts.last().unwrap();
    assert!((last.rect[0] + last.rect[2] - 300.).abs() < 0.5, "{last:?}");
}
#[test]
fn a_baseline_is_where_the_letters_stand() {
    let mut engine = engine();
    let bottom = |engine: &mut Engine, size: f32, fit: Fit| {
        let text = "xx\nxx";
        let rich = RichText {
            text,
            spans: &[],
            style: style(size),
            fit,
            share: None,
        };
        let baseline = engine.baseline(&rich);
        let (_, glyphs) = glyphs(engine, text, &style(size), fit);
        let [_, y, _, height] = glyphs[0].rect;
        (baseline, y + height)
    };
    for size in [9., 14., 31.] {
        for fit in [Fit::Line, Fit::Wrap(200.)] {
            let (baseline, bottom) = bottom(&mut engine, size, fit);
            assert!(
                (baseline - bottom).abs() <= 1.,
                "{size}: {baseline} {bottom}"
            );
        }
    }
}

#[test]
fn mixed_sizes_and_weights_reach_shaping_paint_and_caret_positions() {
    use crate::{Out, TextLine, TextStyle, theme};
    let mut engine = engine();
    let style = TextStyle::new(16., theme::TEXT);
    let single = TextLine::lay_out(&mut engine, style, |o| o.push("M")).width();
    for (scale, weight) in [(2., 575), (0.5, 575), (0.5, 825), (2., 575)] {
        let write = |o: &mut Out| {
            o.push("M")?;
            o.font_scale(scale).font_weight(weight).push("M")?;
            o.push("M")
        };
        let line = TextLine::lay_out(&mut engine, style, write);
        assert_eq!(line.height(), 20. * scale.max(1.));
        assert!((line.x(1) - single).abs() < 0.01);
        assert!((line.width() - single * (2. + scale)).abs() < 0.01);
        assert_eq!(line.position(line.x(2)), 2);
        let mut out = Out::default();
        write(&mut out).unwrap();
        let words = out.words();
        let spans = words.spans();
        assert_eq!(spans[1].font_weight(), Some(weight));
        assert_eq!(spans[1].style_in(&style.font(1.)).weight, weight);
        let (size, glyphs, _) = rich_glyphs(&mut engine, &words, style.font(1.), Fit::Line);
        assert_eq!(size[0], line.width());
        assert_eq!(glyphs.len(), 3);
        assert_eq!(glyphs[0].rect[3], glyphs[2].rect[3]);
        assert_eq!(glyphs[1].rect[3] > glyphs[0].rect[3], scale > 1.);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn intermediate_weights_keep_the_system_monospace_family() {
    let mut engine = with_system(None);
    for weight in [350, 575, 750] {
        let font = FontStyle {
            family: FontFamily::MONOSPACE,
            weight,
            ..style(16.)
        };
        let wide = engine.measure("WWWW", &font, Fit::Line)[0];
        let narrow = engine.measure("iiii", &font, Fit::Line)[0];
        assert!(wide > 0.);
        assert_eq!(wide, narrow);
    }
}
