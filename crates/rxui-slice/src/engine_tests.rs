use super::*;
use crate::scene::{GlyphTexture, Kind};

const SOURCE_SANS: &[u8] = include_bytes!("../../rxui-draw/tests/fonts/SourceSans3-Regular.otf");
const ARABIC: &[u8] = include_bytes!("../../rxui-draw/tests/fonts/NotoSansArabic.ttf");
const COLOR: &[u8] = include_bytes!("../../rxui-draw/tests/fonts/TestColor.ttf");

pub(crate) fn engine() -> Engine {
    let mut engine = Engine::new();
    for font in [SOURCE_SANS, ARABIC, COLOR] {
        engine.load_font(font).unwrap();
    }
    engine.set_family("Source Sans 3");
    engine
}
fn style(size: f32) -> TextStyle {
    TextStyle {
        size,
        line_height: 20.,
        weight: 400,
        tabular: false,
    }
}
fn glyphs(engine: &mut Engine, text: &str, style: &TextStyle, fit: Fit) -> ([f32; 2], Vec<Glyph>) {
    let mut out = Vec::new();
    let size = engine.glyphs(text, style, fit, 2., &mut out);
    (size, out)
}

#[test]
fn the_table_gives_the_glyphs_of_the_shaper() {
    let mut engine = engine();
    for text in [
        "012345",
        "12.5 V",
        "AV To, (Office) fix",
        "a  b ",
        " x",
        "50% / 3",
    ] {
        for (size, tabular) in [(11., false), (13., true), (17.3, false)] {
            let style = TextStyle {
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
            let family = Some("Source Sans 3");
            let size = shaped.lay_out(fonts, family, text, &style, None, images, Some(&mut pen));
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
    lines.need(&mut engine, text, &(0..3), &[]);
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
        let style = TextStyle {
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
    let fonts = concat!(env!("CARGO_MANIFEST_DIR"), "/../rxui-draw/tests/fonts/");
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
