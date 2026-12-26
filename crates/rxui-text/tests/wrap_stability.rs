// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, tests/wrap_stability.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! A measured width gives the same lines again.
use rxui_text::{
    Attrs, AttrsList, Ellipsize, ShapeLine, Wrap,
    fontdb::{Family, Weight},
};

mod common;

// Test for https://github.com/pop-os/cosmic-text/issues/134
//
// Being able to get the same wrapping when feeding the measured width back into the layout
// as the new width limit is very useful for certain UI layout use cases.
#[test]
fn stable_wrap() {
    let attrs = AttrsList::new(
        &Attrs::new()
            .family(Family::Name("Fira Mono"))
            .weight(Weight::MEDIUM),
    );
    let mut font_system = common::font_system(&["FiraMono-Medium.ttf"]);
    let cases = [
        "(6)  SomewhatBoringDisplayTransform",
        "",
        " ",
        "  ",
        "   ",
        "       ",
    ];
    for text in cases.into_iter().chain(common::SCRIPTS.lines()) {
        for spaces in ["", "    ", "            "] {
            let text = format!("{text}{spaces}");
            let line = ShapeLine::new(&mut font_system, &text, &attrs, 8);
            for wrap in [Wrap::None, Wrap::Word] {
                for start in [f32::INFINITY, f32::MAX, 80., 198.2132, 20., 4., 300.] {
                    let layout = |width: f32| {
                        let width = width.is_finite().then_some(width);
                        common::lay_out(&line, 18., width, wrap, Ellipsize::None)
                    };
                    let widths = |width| layout(width).iter().map(|l| l.w).collect::<Vec<_>>();
                    let first = widths(start);
                    let widest = first.iter().copied().fold(0., f32::max);
                    assert_eq!(
                        first,
                        widths(widest.min(start)),
                        "{wrap:?} {start} {text:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn wrap_extra_line() {
    let mut font_system = common::font_system(&["Inter-Regular.ttf"]);
    let attrs = AttrsList::new(&Attrs::new().family(Family::Name("Inter")));
    let mut lines = Vec::new();
    for text in [
        "Lorem ipsum dolor sit amet, qui minim labore adipisicing",
        "",
        "weeewoooo minim sint cillum sint consectetur cupidatat.",
    ] {
        let line = ShapeLine::new(&mut font_system, text, &attrs, 8);
        lines.extend(common::lay_out(
            &line,
            14.,
            Some(50.),
            Wrap::Word,
            Ellipsize::None,
        ));
    }
    assert_eq!(lines.iter().filter(|line| line.w == 0.).count(), 1);
    assert_eq!(lines.iter().filter(|line| line.w > 50.).count(), 4);
}
