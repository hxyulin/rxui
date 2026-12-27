// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, tests/variable_font_weight.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! A variable font is used for all of its weights.
use rxui_text::{
    Attrs, AttrsList, ShapeLine,
    fontdb::{Family, Weight},
};

mod common;

/// Variable fonts must be matched at all weights within their `wght` axis
/// range, not just the default weight they register at in fontdb, otherwise
/// they will fall back to another font despite being able to provide the
/// requested weight.
#[test]
fn variable_font_all_weights_match() {
    let mut font_system = common::font_system(&["NotoSans-Regular.ttf", "InterVariable.ttf"]);
    let mut advances = Vec::new();
    for w in [100, 200, 300, 400, 500, 575, 600, 700, 800, 900] {
        let attrs = Attrs::new()
            .family(Family::Name("Inter Variable"))
            .weight(Weight(w));
        let line = ShapeLine::new(&mut font_system, "Hello", &AttrsList::new(&attrs), 8);
        let glyphs = line.glyphs();
        assert_eq!(glyphs.len(), 5, "Weight {w}");
        for glyph in glyphs {
            let family = &font_system
                .db()
                .face(line.faces()[glyph.face as usize].font_id)
                .unwrap()
                .families[0]
                .0;
            assert_eq!(family, "Inter Variable", "Weight {w}");
            assert_eq!(line.faces()[glyph.face as usize].instance.weight, Weight(w));
        }
        advances.push(glyphs[0].x_advance);
    }
    assert!(advances.is_sorted_by(|a, b| a < b), "{advances:?}");
}
