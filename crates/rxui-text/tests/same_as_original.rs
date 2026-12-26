//! Every glyph is where cosmic-text 0.19.0 has it.
use cosmic_text as original;
use rxui_text::{
    Attrs, AttrsList, Ellipsize, FeatureTag, FontFeatures, FontSystem, LayoutBuffer, ShapeLine,
    fontdb::{Database, Family, Style, Weight},
};

mod common;

/// What differs between the parts of a text: weight, slope, tabular digits and the first byte.
type Part = (u16, bool, bool, usize);

/// Whether the text starts against the direction of its paragraph.
fn starts_against(line: &original::ShapeLine) -> bool {
    let first = line.spans.first();
    first.is_some_and(|span| span.level.is_rtl() != line.rtl)
}

fn compare(db: Database, family: &str, texts: &[&str]) {
    let mut own = FontSystem::new_with_locale_and_db("en-US".into(), db.clone());
    let mut other = original::FontSystem::new_with_locale_and_db("en-US".into(), db);
    let (mut scratch, mut own_lines) = (LayoutBuffer::default(), Vec::new());
    let mut other_scratch = original::ShapeBuffer::default();
    let mut other_lines = Vec::new();
    for text in texts {
        let middle = text.char_indices().nth(text.chars().count() / 2);
        let middle = middle.map_or(0, |(at, _)| at);
        let looks: [&[Part]; 4] = [
            &[(400, false, false, 0)],
            &[(700, false, true, 0)],
            &[(400, false, false, 0), (700, true, false, middle)],
            &[(400, true, true, 0), (400, false, true, middle)],
        ];
        for parts in looks {
            let own_attrs = |&(weight, italic, tabular, start): &Part| {
                let mut features = FontFeatures::new();
                if tabular {
                    features.set(FeatureTag::new(b"tnum"), 1);
                }
                Attrs::new()
                    .family(Family::Name(family))
                    .weight(Weight(weight))
                    .style(if italic { Style::Italic } else { Style::Normal })
                    .metadata(start)
                    .font_features(features)
            };
            let other_attrs = |&(weight, italic, tabular, start): &Part| {
                let mut features = original::FontFeatures::new();
                if tabular {
                    features.set(original::FeatureTag::new(b"tnum"), 1);
                }
                original::Attrs::new()
                    .family(Family::Name(family))
                    .weight(Weight(weight))
                    .style(if italic { Style::Italic } else { Style::Normal })
                    .metadata(start)
                    .font_features(features)
            };
            let mut own_list = AttrsList::new(&own_attrs(&parts[0]));
            let mut other_list = original::AttrsList::new(&other_attrs(&parts[0]));
            for part in &parts[1..] {
                own_list.add_span(part.3..text.len(), &own_attrs(part));
                other_list.add_span(part.3..text.len(), &other_attrs(part));
            }
            let own_line =
                ShapeLine::new(&mut own, text, &own_list, 8).with_ellipsis(&mut own, &own_list);
            let shaping = original::Shaping::Advanced;
            let other_line = original::ShapeLine::new(&mut other, text, &other_list, shaping, 8);
            assert_eq!(own_line.rtl, other_line.rtl);
            for width in [None, Some(30.), Some(97.3), Some(198.2132), Some(5000.)] {
                for (wrap, size) in [(false, 13.), (true, 13.), (true, 17.3)] {
                    for ellipsis in 0..7 {
                        let lines = 1 + ellipsis / 4;
                        let limit = original::EllipsizeHeightLimit::Lines(lines);
                        let (own_ellipsis, other_ellipsis) = match ellipsis % 4 {
                            0 => (Ellipsize::None, original::Ellipsize::None),
                            1 => (Ellipsize::Start(lines), original::Ellipsize::Start(limit)),
                            2 => (Ellipsize::Middle(lines), original::Ellipsize::Middle(limit)),
                            _ => (Ellipsize::End(lines), original::Ellipsize::End(limit)),
                        };
                        let other_wrap = match wrap {
                            true => original::Wrap::Word,
                            false => original::Wrap::None,
                        };
                        // cosmic-text aligns a line at the right of a width that does not wrap it.
                        if !wrap && (lines > 1 || ellipsis == 0 && width.is_some()) {
                            continue;
                        }
                        // It loses the first word there, or its width.
                        let is_one = !wrap || ellipsis > 0 && lines == 1;
                        if is_one && starts_against(&other_line) {
                            continue;
                        }
                        own_line.layout_to_buffer(
                            &mut scratch,
                            size,
                            width,
                            own_ellipsis,
                            &mut own_lines,
                        );
                        other_line.layout_to_buffer(
                            &mut other_scratch,
                            size,
                            width,
                            other_wrap,
                            other_ellipsis,
                            None,
                            &mut other_lines,
                            None,
                            original::Hinting::Disabled,
                        );
                        let what =
                            format!("{text:?} {parts:?} {width:?} {wrap} {own_ellipsis:?} {size}");
                        assert_eq!(own_lines.len(), other_lines.len(), "{what}");
                        // The last of several lines starts with a blank there, which leaves less room.
                        let same = match lines > 1 && ellipsis % 4 > 0 && own_lines.len() == lines {
                            true => lines - 1,
                            false => own_lines.len(),
                        };
                        for (a, b) in own_lines.iter().zip(&other_lines).take(same) {
                            assert_eq!(
                                (a.w, a.max_ascent, a.max_descent, a.glyphs.len()),
                                (b.w, b.max_ascent, b.max_descent, b.glyphs.len()),
                                "{what}"
                            );
                            for (a, b) in a.glyphs.iter().zip(&b.glyphs) {
                                let is_fake =
                                    b.cache_key_flags == original::CacheKeyFlags::FAKE_ITALIC;
                                assert_eq!(
                                    (a.start, a.end, a.font_id, a.glyph_id, a.instance.weight),
                                    (b.start, b.end, b.font_id, b.glyph_id, b.font_weight),
                                    "{what}"
                                );
                                assert_eq!(
                                    [a.x, a.y, a.w, a.x_offset, a.y_offset],
                                    [b.x, b.y, b.w, b.x_offset, b.y_offset],
                                    "{what}"
                                );
                                assert_eq!(
                                    (a.level, a.metadata, a.fake_italic),
                                    (b.level, b.metadata, is_fake),
                                    "{what}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

fn texts() -> Vec<&'static str> {
    [""].into_iter().chain(common::SCRIPTS.lines()).collect()
}
#[test]
fn with_noto_sans() {
    compare(common::database(&[]), "Noto Sans", &texts());
}
#[test]
fn with_inter() {
    compare(common::database(&[]), "Inter", &texts());
}
#[test]
fn with_inter_variable() {
    compare(common::database(&[]), "Inter Variable", &texts());
}
#[test]
fn with_fira_mono() {
    compare(common::database(&[]), "Fira Mono", &texts());
}
/// Fallback asks the fonts of the system for the characters that a font lacks.
#[test]
fn with_installed_fonts() {
    let mut db = Database::new();
    db.load_system_fonts();
    let names = match cfg!(target_os = "macos") {
        true => [".SF NS", "Menlo"],
        false => ["DejaVu Sans", "Noto Sans"],
    };
    std::thread::scope(|scope| {
        for name in names {
            let db = db.clone();
            let has_name =
                |f: &&rxui_text::fontdb::FaceInfo| f.families.iter().any(|f| f.0 == name);
            if db.faces().find(has_name).is_none() {
                eprintln!("skipped {name}, which is not installed");
                continue;
            }
            for texts in texts().chunks(8).map(<[_]>::to_vec) {
                let db = db.clone();
                scope.spawn(move || compare(db, name, &texts));
            }
        }
    });
}
