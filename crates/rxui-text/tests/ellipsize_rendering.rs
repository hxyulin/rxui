// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, tests/ellipsize_rendering.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Lines with an ellipsis look like the pictures.
use common::DrawTestCfg;
use rxui_text::{Attrs, Ellipsize, Wrap, fontdb::Family};

mod common;

#[test]
fn test_ellipsize_ltr_end_single_line() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_ltr_end_single_line")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("The quick brown fox jumps over the lazy dog.")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::End(1))
        .canvas(180, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_ltr_end_single_line_aligned_right() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_ltr_end_single_line_aligned_right")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("The quick brown fox jumps over the lazy dog.")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::End(1))
        .at_right()
        .canvas(180, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_rtl_end_single_line() {
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("ellipsize_rtl_end_single_line")
        .font_size(22., 28.)
        .font_attrs(attrs)
        .text("توانا بود هرکه دانا بود.")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::End(1))
        .canvas(180, 55)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_mixed_end_single_line() {
    let attrs = Attrs::new().family(Family::Name("Noto Sans"));
    DrawTestCfg::new("ellipsize_mixed_end_single_line")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("Hello سلام mixed RTL/LTR world with extra words")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::End(1))
        .canvas(190, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_ltr_start_single_line() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_ltr_start_single_line")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("The quick brown fox jumps over the lazy dog.")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::Start(1))
        .canvas(180, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_ltr_middle_single_line() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_ltr_middle_single_line")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("The quick brown fox jumps over the lazy dog.")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::Middle(1))
        .canvas(180, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_ltr_end_two_lines() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_ltr_end_two_lines")
        .font_size(18., 24.)
        .font_attrs(attrs)
        .text("Pack my box with five dozen liquor jugs. Sphinx of black quartz, judge my vow.")
        .wrap(Wrap::Word)
        .ellipsize(Ellipsize::End(2))
        .canvas(200, 80)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_mixed_middle_single_line() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_mixed_middle_single_line")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("Hello سلام mixed RTL/LTR world with extra words")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::Middle(1))
        .canvas(180, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_mixed_ltr_rtl_middle_two_lines() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_mixed_ltr_rtl_middle_two_lines")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("First line is LTR خط دوم از راست به چپ")
        .wrap(Wrap::Word)
        .ellipsize(Ellipsize::Middle(2))
        .canvas(180, 80)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_mixed_rtl_ltr_middle_two_lines() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_mixed_rtl_ltr_middle_two_lines")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("خط اول از راست به چپ Second line is LTR and has more words")
        .wrap(Wrap::Word)
        .ellipsize(Ellipsize::Middle(2))
        .canvas(210, 80)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_mixed_ltr_rtl_ltr_middle_three_lines() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_mixed_ltr_rtl_ltr_middle_three_lines")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("This is some LTR text that keeps و یه مشت متن فارسیی.zippy")
        .wrap(Wrap::Word)
        .ellipsize(Ellipsize::Middle(3))
        .canvas(200, 100)
        .validate_text_rendering();
}

/// Regression rendering test: Fluent's fl!() wraps interpolated values with BiDi
/// isolation characters. With the bug, this rendered as "Workspace… 2"
/// After the fix it must render the full "Workspace 2" without ellipsis.
#[test]
fn test_ellipsize_bidi_isolates_middle_bug() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_bidi_isolates_middle_bug")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("\u{2068}Workspace\u{2069}\u{2068} \u{2069}\u{2068}2\u{2069}")
        .wrap(Wrap::Word)
        .ellipsize(Ellipsize::Middle(1))
        .canvas(220, 50)
        .validate_text_rendering();
}

#[test]
fn test_ellipsize_ltr_middle_small_buffer() {
    let attrs = Attrs::new().family(Family::Name("Inter"));
    DrawTestCfg::new("ellipsize_ltr_middle_small_buffer")
        .font_size(20., 26.)
        .font_attrs(attrs)
        .text("A/B Tester x8 Mono")
        .wrap(Wrap::None)
        .ellipsize(Ellipsize::Middle(1))
        .canvas(30, 100)
        .validate_text_rendering();
}
