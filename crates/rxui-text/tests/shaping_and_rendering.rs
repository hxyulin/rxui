// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, tests/shaping_and_rendering.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Text in several scripts looks like the pictures.
use common::DrawTestCfg;
use rxui_text::{Attrs, AttrsList, Ellipsize, ShapeLine, fontdb::Family};

mod common;

#[test]
fn test_hebrew_word_rendering() {
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("a_hebrew_word")
        .font_size(36., 40.)
        .font_attrs(attrs)
        .text("בדיקה")
        .canvas(120, 60)
        .validate_text_rendering();
}

#[test]
fn test_hebrew_paragraph_rendering() {
    let paragraph = "השועל החום המהיר קופץ מעל הכלב העצלן";
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("a_hebrew_paragraph")
        .font_size(36., 40.)
        .font_attrs(attrs)
        .text(paragraph)
        .canvas(400, 110)
        .validate_text_rendering();
}

#[test]
fn test_english_mixed_with_hebrew_paragraph_rendering() {
    let paragraph = "Many computer programs fail to display bidirectional text correctly. For example, this page is mostly LTR English script, and here is the RTL Hebrew name Sarah: שרה, spelled sin (ש) on the right, resh (ר) in the middle, and heh (ה) on the left.";
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("some_english_mixed_with_hebrew")
        .font_size(16., 20.)
        .font_attrs(attrs)
        .text(paragraph)
        .canvas(400, 120)
        .validate_text_rendering();
}

#[test]
fn test_arabic_word_rendering() {
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("an_arabic_word")
        .font_size(36., 40.)
        .font_attrs(attrs)
        .text("خالصة")
        .canvas(120, 60)
        .validate_text_rendering();
}

#[test]
fn test_arabic_paragraph_rendering() {
    let paragraph = "الثعلب البني السريع يقفز فوق الكلب الكسول";
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("an_arabic_paragraph")
        .font_size(36., 40.)
        .font_attrs(attrs)
        .text(paragraph)
        .canvas(400, 110)
        .validate_text_rendering();
}

#[test]
fn test_english_mixed_with_arabic_paragraph_rendering() {
    let paragraph = "I like to render اللغة العربية in Rust!";
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("some_english_mixed_with_arabic")
        .font_size(36., 40.)
        .font_attrs(attrs)
        .text(paragraph)
        .canvas(400, 110)
        .validate_text_rendering();
}

#[test]
fn test_ligature_segmentation() {
    let mut font_system = common::font_system(&["Inter-Regular.ttf"]);
    let attrs = AttrsList::new(&Attrs::new().family(Family::Name("Inter")));
    // Inter-Regular HAS a contextual alternate for |> and != (changing the glyph ID), and a
    // ligature for ->, so our probe detects it and keeps them together. It does not have a
    // ++ ligature.
    for (text, words) in [("|>", 1), ("->", 1), ("!=", 1), ("++", 2)] {
        let line = ShapeLine::new(&mut font_system, text, &attrs, 8);
        assert_eq!(line.word_count(), words, "{text}");
    }
}

/// Not in cosmic-text, which loses the number or its width.
#[test]
fn a_number_at_the_start_of_a_line_from_right_to_left_stays() {
    let mut fonts = common::font_system(&[]);
    let attrs = AttrsList::new(&Attrs::new().family(Family::Name("Noto Sans")));
    for text in [
        "123 45 مرحبا بالعالم",
        "45.6 % من النص",
        "2024 שלום (עולם) abc",
    ] {
        let line = ShapeLine::new(&mut fonts, text, &attrs, 8).with_ellipsis(&mut fonts, &attrs);
        assert!(line.rtl);
        let all = common::lay_out(&line, 14., None, Ellipsize::None);
        assert_eq!(all.len(), 1);
        assert!(all[0].glyphs.iter().any(|glyph| glyph.start == 0), "{text}");
        let width = all[0].w;
        for narrow in [Ellipsize::Start(1), Ellipsize::Middle(1), Ellipsize::End(1)] {
            let whole = common::lay_out(&line, 14., Some(width + 0.1), narrow);
            assert!((whole[0].w - width).abs() < 0.001);
            assert_eq!(whole[0].glyphs.len(), all[0].glyphs.len());
            for part in 1..20 {
                let room = width * part as f32 / 20.;
                let cut = common::lay_out(&line, 14., Some(room), narrow);
                let drawn: f32 = cut[0].glyphs.iter().map(|glyph| glyph.w).sum();
                assert!((drawn - cut[0].w).abs() < 0.01, "{text} {narrow:?} {room}");
                // The first half of a middle one does not know how wide the ellipsis is.
                let half = if narrow == Ellipsize::Middle(1) {
                    room / 2.
                } else {
                    0.
                };
                assert!(cut[0].w <= room.max(14. + half), "{text} {narrow:?} {room}");
                let starts = cut[0].glyphs.iter().any(|glyph| glyph.start == 0);
                assert!(
                    starts || narrow == Ellipsize::Start(1) || room < 45.,
                    "{text} {room}"
                );
            }
        }
    }
}

#[test]
fn run_scales_apply_to_cached_words_tabs_and_line_breaks() {
    let mut fonts = common::font_system(&["FiraMono-Medium.ttf"]);
    let attrs = Attrs::new().family(Family::Name("Fira Mono"));
    let single = ShapeLine::new(&mut fonts, "W", &AttrsList::new(&attrs), 4);
    let cell = single.glyphs()[0].width(16.);
    let large = attrs.clone().font_scale(2.);
    let word = ShapeLine::new(&mut fonts, "WWW", &AttrsList::new(&large), 4);
    let laid = common::lay_out(&word, 16., None, Ellipsize::None);
    assert!((laid[0].w - cell * 6.).abs() < 0.01);
    assert_eq!(laid[0].glyphs[0].font_size, 32.);
    let mut spans = AttrsList::new(&attrs);
    spans.add_span(0..1, &large);
    let line = ShapeLine::new(&mut fonts, "W\tW", &spans, 4);
    let laid = common::lay_out(&line, 16., None, Ellipsize::None);
    assert!((laid[0].glyphs[2].x - cell * 4.).abs() < 0.01);
    let line = ShapeLine::new(&mut fonts, "W W", &spans, 4);
    let laid = common::lay_out(&line, 16., Some(cell * 3.5), Ellipsize::None);
    assert_eq!(laid.len(), 2);
    assert_eq!(laid[1].glyphs[0].font_size, 16.);
}
