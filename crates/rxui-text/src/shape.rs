// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, src/shape.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Shapes paragraphs into words of glyphs, and breaks them into lines.
#![allow(clippy::too_many_arguments)]

use crate::fallback::FontFallbackIter;
use crate::table::{breaks_at_spaces, is_simple, is_visible_ascii, split_at_spaces};
use crate::{
    AttrsList, AttrsOwned, Ellipsize, Font, FontSystem, Instance, LayoutGlyph, LayoutLine,
};
use fontdb::Style;
use std::cmp::{max, min};
use std::collections::VecDeque;
use std::fmt;
use std::mem;
use std::ops::Range;
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;

mod ellipsis;
use ellipsis::ELLIPSIS_SPAN;

const NUM_SHAPE_PLANS: usize = 6;

/// Allocations and plans that shaping uses again.
#[derive(Default)]
pub(crate) struct ShapeBuffer {
    /// Cache for harfrust shape plans. Stores up to [`NUM_SHAPE_PLANS`] plans at once. Inserting a new one past that
    /// will remove the one that was least recently added (not least recently used).
    shape_plan_cache: VecDeque<(fontdb::ID, harfrust::ShapePlan)>,

    /// Buffer for holding unicode text.
    harfrust_buffer: Option<harfrust::UnicodeBuffer>,

    /// Temporary buffers for scripts.
    scripts: Vec<Script>,
}

/// Allocations that the layout of lines uses again.
#[derive(Default)]
pub struct LayoutBuffer {
    /// Buffers for visual lines.
    visual_lines: Vec<VisualLine>,
    cached_visual_lines: Vec<VisualLine>,
    /// The width of each word.
    widths: Vec<f32>,

    /// Buffer for sets of layout glyphs.
    glyph_sets: Vec<Vec<LayoutGlyph>>,
}

impl fmt::Debug for LayoutBuffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad("LayoutBuffer { .. }")
    }
}

fn shape_fallback(
    scratch: &mut ShapeBuffer,
    glyphs: &mut Vec<ShapeGlyph>,
    faces: &mut Vec<ShapeFace>,
    font: &Font,
    line: &str,
    attrs_list: &AttrsList,
    start_run: usize,
    end_run: usize,
    span_rtl: bool,
) -> Vec<usize> {
    let run = &line[start_run..end_run];

    let font_scale = font.metrics().units_per_em as f32;
    let ascent = font.metrics().ascent / font_scale;
    let descent = -font.metrics().descent / font_scale;

    let mut buffer = scratch.harfrust_buffer.take().unwrap_or_default();
    buffer.set_direction(if span_rtl {
        harfrust::Direction::RightToLeft
    } else {
        harfrust::Direction::LeftToRight
    });
    if run.contains('\t') {
        // Push string to buffer, replacing tabs with spaces
        //TODO: Find a way to do this with minimal allocating, calling
        // UnicodeBuffer::push_str multiple times causes issues and
        // UnicodeBuffer::add resizes the buffer with every character
        buffer.push_str(&run.replace('\t', " "));
    } else {
        buffer.push_str(run);
    }
    buffer.guess_segment_properties();

    let rtl = matches!(buffer.direction(), harfrust::Direction::RightToLeft);
    assert_eq!(rtl, span_rtl);

    let attrs = attrs_list.get_span(start_run);
    let mut rb_font_features = Vec::new();

    // Convert attrs::Feature to harfrust::Feature
    for feature in &attrs.font_features.features {
        rb_font_features.push(harfrust::Feature::new(
            harfrust::Tag::new(feature.tag.as_bytes()),
            feature.value,
            0..usize::MAX,
        ));
    }

    let language = buffer.language();
    let key = harfrust::ShapePlanKey::new(Some(buffer.script()), buffer.direction())
        .features(&rb_font_features)
        .instance(Some(font.shaper_instance()))
        .language(language.as_ref());

    let shape_plan = match scratch
        .shape_plan_cache
        .iter()
        .find(|(id, plan)| *id == font.id() && key.matches(plan))
    {
        Some((_font_id, plan)) => plan,
        None => {
            let plan = harfrust::ShapePlan::new(
                font.shaper(),
                buffer.direction(),
                Some(buffer.script()),
                buffer.language().as_ref(),
                &rb_font_features,
            );
            if scratch.shape_plan_cache.len() >= NUM_SHAPE_PLANS {
                scratch.shape_plan_cache.pop_front();
            }
            scratch.shape_plan_cache.push_back((font.id(), plan));
            &scratch
                .shape_plan_cache
                .back()
                .expect("we just pushed the shape plan")
                .1
        }
    };

    let glyph_buffer = font
        .shaper()
        .shape_with_plan(shape_plan, buffer, &rb_font_features);
    let glyph_infos = glyph_buffer.glyph_infos();
    let glyph_positions = glyph_buffer.glyph_positions();

    let mut missing = Vec::new();
    glyphs.reserve(glyph_infos.len());
    let glyph_start = glyphs.len();
    for (info, pos) in glyph_infos.iter().zip(glyph_positions.iter()) {
        let start_glyph = start_run + info.cluster as usize;

        if info.glyph_id == 0 {
            missing.push(start_glyph);
        }

        let attrs = attrs_list.get_span(start_glyph);
        let x_advance = pos.x_advance as f32 / font_scale;
        let y_advance = pos.y_advance as f32 / font_scale;
        let x_offset = pos.x_offset as f32 / font_scale;
        let y_offset = pos.y_offset as f32 / font_scale;

        let face = ShapeFace {
            font_id: font.id(),
            instance: Instance {
                weight: attrs.weight,
                ..font.instance
            },
            metadata: attrs.metadata,
            scale: f32::from_bits(attrs.scale_bits),
            fake_italic: is_fake_italic(font, attrs),
            ascent,
            descent,
        };
        glyphs.push(ShapeGlyph {
            start: start_glyph as u32,
            end: end_run as u32, // Set later
            x_advance,
            y_advance,
            x_offset,
            y_offset,
            glyph_id: info.glyph_id.try_into().expect("failed to cast glyph ID"),
            face: index_of(faces, face),
        });
    }

    // Adjust end of glyphs
    if rtl {
        for i in glyph_start + 1..glyphs.len() {
            let next_start = glyphs[i - 1].start;
            let next_end = glyphs[i - 1].end;
            let prev = &mut glyphs[i];
            if prev.start == next_start {
                prev.end = next_end;
            } else {
                prev.end = next_start;
            }
        }
    } else {
        for i in (glyph_start + 1..glyphs.len()).rev() {
            let next_start = glyphs[i].start;
            let next_end = glyphs[i].end;
            let prev = &mut glyphs[i - 1];
            if prev.start == next_start {
                prev.end = next_end;
            } else {
                prev.end = next_start;
            }
        }
    }

    // Restore the buffer to save an allocation.
    scratch.harfrust_buffer = Some(glyph_buffer.clear());

    missing
}

/// The place of a face in a list, which gets it if it is not one of the last.
fn index_of(faces: &mut Vec<ShapeFace>, face: ShapeFace) -> u32 {
    let recent = faces.iter().rev().take(8).position(|known| *known == face);
    let back = recent.unwrap_or_else(|| {
        faces.push(face);
        0
    });
    (faces.len() - 1 - back) as u32
}

fn shape_run(
    glyphs: &mut Vec<ShapeGlyph>,
    faces: &mut Vec<ShapeFace>,
    font_system: &mut FontSystem,
    line: &str,
    attrs_list: &AttrsList,
    start_run: usize,
    end_run: usize,
    span_rtl: bool,
) {
    // Re-use the previous script buffer if possible.
    let mut scripts = {
        let mut scripts = mem::take(&mut font_system.shape_buffer.scripts);
        scripts.clear();
        scripts
    };
    for c in line[start_run..end_run].chars() {
        match c.script() {
            Script::Common | Script::Inherited | Script::Latin | Script::Unknown => (),
            script => {
                if !scripts.contains(&script) {
                    scripts.push(script);
                }
            }
        }
    }

    log::trace!("      Run {:?}: '{}'", scripts, &line[start_run..end_run],);

    let attrs = attrs_list.get_span(start_run);

    let fonts = font_system.get_font_matches(attrs);

    let family = attrs.family();
    let mut font_iter =
        FontFallbackIter::new(font_system, &fonts, &family, &scripts, attrs.instance());

    let font = font_iter.next().expect("no default font found");

    let glyph_start = glyphs.len();
    let mut missing = {
        let scratch = font_iter.shape_caches();
        shape_fallback(
            scratch, glyphs, faces, &font, line, attrs_list, start_run, end_run, span_rtl,
        )
    };

    //TODO: improve performance!
    while !missing.is_empty() {
        let Some(font) = font_iter.next() else {
            break;
        };

        log::trace!(
            "Evaluating fallback with font '{}'",
            font_iter.face_name(font.id())
        );
        let mut fb_glyphs = Vec::new();
        let scratch = font_iter.shape_caches();
        let fb_missing = shape_fallback(
            scratch,
            &mut fb_glyphs,
            faces,
            &font,
            line,
            attrs_list,
            start_run,
            end_run,
            span_rtl,
        );

        // Insert all matching glyphs
        let mut fb_i = 0;
        while fb_i < fb_glyphs.len() {
            let start = fb_glyphs[fb_i].start;
            let end = fb_glyphs[fb_i].end;

            // Skip clusters that are not missing, or where the fallback font is missing
            if !missing.contains(&(start as usize)) || fb_missing.contains(&(start as usize)) {
                fb_i += 1;
                continue;
            }

            let mut missing_i = 0;
            while missing_i < missing.len() {
                if (start as usize..end as usize).contains(&missing[missing_i]) {
                    missing.remove(missing_i);
                } else {
                    missing_i += 1;
                }
            }

            // Find prior glyphs
            let mut i = glyph_start;
            while i < glyphs.len() {
                if glyphs[i].start >= start && glyphs[i].end <= end {
                    break;
                }
                i += 1;
            }

            // Remove prior glyphs
            while i < glyphs.len() {
                if glyphs[i].start >= start && glyphs[i].end <= end {
                    glyphs.remove(i);
                } else {
                    break;
                }
            }

            while fb_i < fb_glyphs.len() {
                if fb_glyphs[fb_i].start >= start && fb_glyphs[fb_i].end <= end {
                    let fb_glyph = fb_glyphs.remove(fb_i);
                    glyphs.insert(i, fb_glyph);
                    i += 1;
                } else {
                    break;
                }
            }
        }
    }

    // Debug missing font fallbacks
    font_iter.check_missing(&line[start_run..end_run]);

    // Restore the scripts buffer.
    font_system.shape_buffer.scripts = scripts;
}

/// Whether an upright font has to be slanted for italic text.
fn is_fake_italic(font: &Font, attrs: &AttrsOwned) -> bool {
    !font.italic_or_oblique && attrs.style != Style::Normal
}

/// A shaped glyph. Distances are in EM units.
#[derive(Clone, Debug)]
pub struct ShapeGlyph {
    /// The first byte in the paragraph of the characters that it stands for.
    pub start: u32,
    /// The byte after them.
    pub end: u32,
    /// How far the next glyph is to the right.
    pub x_advance: f32,
    /// How far the next glyph is below.
    pub y_advance: f32,
    /// Where it is drawn, to the right of its place.
    pub x_offset: f32,
    /// Where it is drawn, above its place.
    pub y_offset: f32,
    /// The number of the glyph in the font.
    pub glyph_id: u16,
    /// The place of its face in [`ShapeLine::faces`].
    pub face: u32,
}

impl ShapeGlyph {
    /// Get the width of the [`ShapeGlyph`] in pixels.
    pub fn width(&self, font_size: f32) -> f32 {
        font_size * self.x_advance
    }
}

/// What many glyphs have in common. Distances are in EM units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeFace {
    /// The font.
    pub font_id: fontdb::ID,
    /// The look of a variable font.
    pub instance: Instance,
    /// The number of the span; see [`Attrs::metadata`](crate::Attrs::metadata).
    pub metadata: usize,
    /// Size relative to the paragraph. Advances already include this factor.
    pub scale: f32,
    /// Whether the glyphs have to be slanted, because the font has no italic face.
    pub fake_italic: bool,
    /// How high the font is above the baseline.
    pub ascent: f32,
    /// How deep the font is below the baseline.
    pub descent: f32,
}

/// Shapes a word, whose glyphs go to the end of `glyphs`, and their faces to `faces`.
pub(crate) fn shape_word(
    font_system: &mut FontSystem,
    line: &str,
    attrs_list: &AttrsList,
    word_range: Range<usize>,
    level: unicode_bidi::Level,
    glyphs: &mut Vec<ShapeGlyph>,
    faces: &mut Vec<ShapeFace>,
) {
    let word = &line[word_range.clone()];

    log::trace!("      Word: '{word}'");

    let span_rtl = level.is_rtl();

    // Fast path optimization: For simple ASCII words, skip expensive grapheme iteration
    let is_simple_ascii =
        word.is_ascii() && !word.chars().any(|c| c.is_ascii_control() && c != '\t');

    if is_simple_ascii && !word.is_empty() && {
        let attrs_start = attrs_list.get_span(word_range.start);
        // A word can end in the default style after an explicit span.
        (attrs_start.compatible(attrs_list.defaults())
            || attrs_list.range_at(word_range.start).end >= word_range.end)
            && attrs_list.spans_iter().all(|(other_range, other_attrs)| {
                word_range.end <= other_range.start
                    || other_range.end <= word_range.start
                    || attrs_start.compatible(other_attrs)
            })
    } {
        shape_run(
            glyphs,
            faces,
            font_system,
            line,
            attrs_list,
            word_range.start,
            word_range.end,
            span_rtl,
        );
    } else {
        // Complex text path: Full grapheme iteration and attribute processing
        let mut start_run = word_range.start;
        let mut attrs = attrs_list.defaults();
        for (egc_i, _egc) in word.grapheme_indices(true) {
            let start_egc = word_range.start + egc_i;
            let attrs_egc = attrs_list.get_span(start_egc);
            if !attrs.compatible(attrs_egc) {
                shape_run(
                    glyphs,
                    faces,
                    font_system,
                    line,
                    attrs_list,
                    start_run,
                    start_egc,
                    span_rtl,
                );

                start_run = start_egc;
                attrs = attrs_egc;
            }
        }
        if start_run < word_range.end {
            shape_run(
                glyphs,
                faces,
                font_system,
                line,
                attrs_list,
                start_run,
                word_range.end,
                span_rtl,
            );
        }
    }
}

/// The end of a word in the glyphs of its line, and whether it is a white space, which may exceed
/// the end of a line. The word before ends where this one starts.
#[derive(Clone, Copy, Debug)]
struct WordEnd(u32);
impl WordEnd {
    fn new(end: usize, blank: bool) -> Self {
        Self((end as u32) << 1 | u32::from(blank))
    }
    fn glyph(self) -> usize {
        self.0 as usize >> 1
    }
    fn blank(self) -> bool {
        self.0 & 1 != 0
    }
}

/// The width of the glyphs of a word.
fn width(glyphs: &[ShapeGlyph], font_size: f32) -> f32 {
    glyphs
        .iter()
        .fold(0., |sum, glyph| sum + glyph.width(font_size))
}

/// A part of a line in one direction.
#[derive(Clone, Debug)]
struct Span {
    /// The direction of the text, and how deep it lies in text of the other one.
    level: unicode_bidi::Level,
    /// The place of its words, which are in the direction of the line.
    words: Range<u32>,
}
impl Span {
    fn len(&self) -> usize {
        self.words.len()
    }
}

/// A shaped line (or paragraph)
#[derive(Clone, Debug, Default)]
pub struct ShapeLine {
    /// Whether the paragraph goes from right to left.
    pub rtl: bool,
    /// Its parts that go in one direction, in the order of the text.
    spans: Vec<Span>,
    /// The ends of the words, after a zero.
    words: Vec<WordEnd>,
    glyphs: Vec<ShapeGlyph>,
    faces: Vec<ShapeFace>,
    ellipsis_span: Option<Span>,
}

/// Whether a line has only characters whose direction is from left to right or that of the line, so
/// that the rules of Unicode need not be asked. Others can be so as well.
fn is_left_to_right(line: &str) -> bool {
    let is_plain =
        |c| matches!(c, '\t' | ' '..='~' | '\u{a0}'..='\u{58f}' | '\u{2010}'..='\u{2027}');
    is_visible_ascii(line) || line.chars().all(is_plain)
}

/// A [`ShapeLine`] while it is made.
struct Builder<'a> {
    font_system: &'a mut FontSystem,
    line: &'a str,
    attrs_list: &'a AttrsList,
    out: &'a mut ShapeLine,
    /// Where the style of the last word is valid.
    style: Range<usize>,
    /// The table of that style and the place of its face in the line, once a word has asked.
    table: Option<Option<(usize, u32)>>,
}

impl Builder<'_> {
    /// The table for all of a word from left to right, and the place of its face.
    fn table(&mut self, range: &Range<usize>) -> Option<(usize, u32)> {
        if !self.style.contains(&range.start) {
            self.style = self.attrs_list.range_at(range.start);
            self.table = None;
        }
        if range.end > self.style.end {
            return None;
        }
        if self.table.is_none() {
            // To read the rules of a font takes time, which text in other scripts does not need.
            let first = self.line[range.clone()].chars().next()?;
            if first == ' ' || !is_simple(first.encode_utf8(&mut [0; 4])) {
                return None;
            }
            let attrs = self.attrs_list.get_span(range.start);
            let found = self.font_system.table_of(attrs);
            let faces = &mut self.out.faces;
            self.table = Some(found.map(|(table, face)| (table, index_of(faces, face))));
        }
        self.table?
    }
    fn push_word(&mut self, range: Range<usize>, level: unicode_bidi::Level, blank: bool) {
        let table = match level.is_rtl() {
            true => None,
            false => self.table(&range),
        };
        let (word, start) = (&self.line[range.clone()], self.out.glyphs.len());
        let is_known = table.is_some_and(|(table, face)| {
            let table = self.font_system.tables.get(table);
            table.push(word, range.start, face, &mut self.out.glyphs)
        });
        if !is_known {
            shape_word(
                self.font_system,
                self.line,
                self.attrs_list,
                range,
                level,
                &mut self.out.glyphs,
                &mut self.out.faces,
            );
            if let Some((table, _)) = table {
                let table = self.font_system.tables.get(table);
                table.learn(word, &self.out.glyphs[start..], &self.out.faces);
            }
        }
        let end = WordEnd::new(self.out.glyphs.len(), blank);
        self.out.words.push(end);
    }
    /// Whether the font draws two characters as a ligature (e.g. "|>" or "!="), or in another way
    /// than each of them.
    fn is_ligature(&mut self, at: usize, c1: char, c2: char) -> bool {
        let attrs = self.attrs_list.get_span(at);
        if let Some((table, _)) = self.font_system.table_of(attrs)
            && !self.font_system.tables.get(table).joins(c1, c2)
        {
            return false;
        }
        let probe_text = format!("{c1}{c2}");
        let fonts = self.font_system.get_font_matches(attrs);
        let family = attrs.family();

        let mut font_iter =
            FontFallbackIter::new(self.font_system, &fonts, &family, &[], attrs.instance());

        let Some(font) = font_iter.next() else {
            return false;
        };
        let (mut glyphs, mut faces) = (Vec::new(), Vec::new());
        let scratch = font_iter.shape_caches();
        shape_fallback(
            scratch,
            &mut glyphs,
            &mut faces,
            &font,
            &probe_text,
            self.attrs_list,
            0,
            probe_text.len(),
            false,
        );

        // With fewer glyphs than characters, it is a ligature (e.g. -> becoming 1 arrow). With the
        // same number, they might be contextual alternates (e.g. |> becoming 2 special glyphs).
        // Then a glyph is not the one that the font has for its character alone.
        let charmap = font.as_swash().charmap();
        glyphs.len() < 2
            || glyphs.len() == 2
                && (glyphs[0].glyph_id, glyphs[1].glyph_id) != (charmap.map(c1), charmap.map(c2))
    }
    /// Shapes all parts of a line that may have both directions.
    fn push_paragraphs(&mut self) {
        let bidi = unicode_bidi::BidiInfo::new(self.line, None);
        let rtl = if bidi.paragraphs.is_empty() {
            false
        } else {
            bidi.paragraphs[0].level.is_rtl()
        };

        log::trace!("Line {}: '{}'", if rtl { "RTL" } else { "LTR" }, self.line);

        self.out.rtl = rtl;

        for para_info in &bidi.paragraphs {
            let line_rtl = para_info.level.is_rtl();
            assert_eq!(line_rtl, rtl);

            let line_range = para_info.range.clone();
            let levels = ShapeLine::adjust_levels(&unicode_bidi::Paragraph::new(&bidi, para_info));

            // Find consecutive level runs. We use this to create Spans.
            // Each span is a set of characters with equal levels.
            let mut start = line_range.start;
            let mut run_level = levels[start];

            for (i, &new_level) in levels
                .iter()
                .enumerate()
                .take(line_range.end)
                .skip(start + 1)
            {
                if new_level != run_level {
                    // End of the previous run, start of a new one.
                    self.push_span(start..i, run_level);
                    start = i;
                    run_level = new_level;
                }
            }
            self.push_span(start..line_range.end, run_level);
        }
    }
    /// Shape a span into a set of words.
    fn push_span(&mut self, span_range: Range<usize>, level: unicode_bidi::Level) {
        let span = &self.line[span_range.clone()];

        log::trace!(
            "  Span {}: '{}'",
            if level.is_rtl() { "RTL" } else { "LTR" },
            span
        );

        let first_word = self.out.words.len();
        let first_glyph = self.out.glyphs.len();
        if breaks_at_spaces(span) {
            for (word, blank) in split_at_spaces(span) {
                let range = span_range.start + word.start..span_range.start + word.end;
                self.push_word(range, level, blank);
            }
        } else {
            self.push_words(span_range, level);
        }

        // Put the glyphs of each word in the direction of the line, and the words as well.
        let against = self.out.rtl != level.is_rtl();
        if against {
            self.out.glyphs[first_glyph..].reverse();
            // Each word ends now where it started, as seen from the other end.
            let (first, last) = (first_glyph, self.out.glyphs.len());
            let blanks: Vec<bool> = self.out.words[first_word..]
                .iter()
                .map(|w| w.blank())
                .collect();
            let mut ends: Vec<usize> = self.out.words[first_word - 1..]
                .iter()
                .map(|w| w.glyph())
                .collect();
            ends.pop();
            let mirrored = ends.into_iter().zip(blanks).rev();
            for (word, (start, blank)) in self.out.words[first_word..].iter_mut().zip(mirrored) {
                *word = WordEnd::new(first + last - start, blank);
            }
        }
        // The first step turned the glyphs around as well.
        if self.out.rtl != against {
            for ends in self.out.words[first_word - 1..].windows(2) {
                self.out.glyphs[ends[0].glyph()..ends[1].glyph()].reverse();
            }
        }
        self.out.spans.push(Span {
            level,
            words: first_word as u32 - 1..self.out.words.len() as u32 - 1,
        });
    }
    /// Shapes the parts of a span between the places where Unicode lets it break.
    fn push_words(&mut self, span_range: Range<usize>, level: unicode_bidi::Level) {
        let span = &self.line[span_range.clone()];
        let mut start_word = 0;
        for (end_lb, _) in unicode_linebreak::linebreaks(span) {
            // Check if this break opportunity splits a likely ligature (e.g. "|>" or "!=")
            if end_lb > 0 && end_lb < span.len() {
                let pre_char = span[..end_lb].chars().last();
                let post_char = span[end_lb..].chars().next();
                // Only probe if both are punctuation (optimization for coding ligatures)
                if let (Some(c1), Some(c2)) = (pre_char, post_char)
                    && c1.is_ascii_punctuation()
                    && c2.is_ascii_punctuation()
                    && self.is_ligature(span_range.start + end_lb, c1, c2)
                {
                    continue;
                }
            }

            let mut start_lb = end_lb;
            for (i, c) in span[start_word..end_lb].char_indices().rev() {
                // TODO: Not all whitespace characters are linebreakable, e.g. 00A0 (No-break
                // space)
                // https://www.unicode.org/reports/tr14/#GL
                // https://www.unicode.org/Public/UCD/latest/ucd/PropList.txt
                if c.is_whitespace() {
                    start_lb = start_word + i;
                } else {
                    break;
                }
            }
            if start_word < start_lb {
                self.push_word(
                    (span_range.start + start_word)..(span_range.start + start_lb),
                    level,
                    false,
                );
            }
            if start_lb < end_lb {
                for (i, c) in span[start_lb..end_lb].char_indices() {
                    // assert!(c.is_whitespace());
                    self.push_word(
                        (span_range.start + start_lb + i)
                            ..(span_range.start + start_lb + i + c.len_utf8()),
                        level,
                        true,
                    );
                }
            }
            start_word = end_lb;
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct WordGlyphPos {
    word: usize,
    glyph: usize,
}

impl WordGlyphPos {
    const ZERO: Self = Self { word: 0, glyph: 0 };
    fn new(word: usize, glyph: usize) -> Self {
        Self { word, glyph }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct SpanWordGlyphPos {
    span: usize,
    word: usize,
    glyph: usize,
}

impl SpanWordGlyphPos {
    const ZERO: Self = Self {
        span: 0,
        word: 0,
        glyph: 0,
    };
    fn word_glyph_pos(&self) -> WordGlyphPos {
        WordGlyphPos {
            word: self.word,
            glyph: self.glyph,
        }
    }
    fn with_wordglyph(span: usize, wordglyph: WordGlyphPos) -> Self {
        Self {
            span,
            word: wordglyph.word,
            glyph: wordglyph.glyph,
        }
    }
}

// Visual Line Ranges
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct VlRange {
    span: usize,
    start: WordGlyphPos,
    end: WordGlyphPos,
    level: unicode_bidi::Level,
}

impl Default for VlRange {
    fn default() -> Self {
        Self {
            span: Default::default(),
            start: Default::default(),
            end: Default::default(),
            level: unicode_bidi::Level::ltr(),
        }
    }
}

#[derive(Default, Debug)]
struct VisualLine {
    ranges: Vec<VlRange>,
    w: f32,
    ellipsized: bool,
    /// Byte range (start, end) of the original line text that was replaced by the ellipsis.
    /// Only set when `ellipsized` is true.
    elided_byte_range: Option<(usize, usize)>,
}

impl VisualLine {
    fn clear(&mut self) {
        self.ranges.clear();
        self.w = 0.;
        self.ellipsized = false;
        self.elided_byte_range = None;
    }
}

impl ShapeLine {
    /// Shape a line into a set of spans. If [`unicode_bidi::BidiInfo`] detects multiple paragraphs,
    /// they will be joined. A tab reaches to the next multiple of `tab_width` spaces.
    ///
    /// [`Self::with_ellipsis`] prepares it for lines that end with an ellipsis.
    ///
    /// # Panics
    ///
    /// Will panic if `line` contains multiple paragraphs that do not have matching direction
    pub fn new(
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        tab_width: u16,
    ) -> Self {
        let mut out = Self::default();
        out.shape(font_system, line, attrs_list, tab_width);
        // Lines are kept for long.
        out.spans.shrink_to_fit();
        out.words.shrink_to_fit();
        out.glyphs.shrink_to_fit();
        out.faces.shrink_to_fit();
        out
    }

    /// Same as [`Self::new`], with the memory of this line.
    ///
    /// # Panics
    ///
    /// As [`Self::new`].
    pub fn shape(
        &mut self,
        font_system: &mut FontSystem,
        line: &str,
        attrs_list: &AttrsList,
        tab_width: u16,
    ) {
        self.rtl = false;
        self.spans.clear();
        self.words.clear();
        self.words.push(WordEnd::new(0, false));
        self.glyphs.clear();
        self.glyphs.reserve(line.len());
        self.faces.clear();
        self.ellipsis_span = None;
        if line.is_empty() {
            return;
        }
        font_system.tables.limit();
        // A single plain word, such as a changing reading, needs neither the
        // paragraph builder nor a search for breaks and style changes.
        if attrs_list.spans_iter().next().is_none()
            && let Some(latin) = crate::table::ascii_word(line)
            && let Some((table, face)) = font_system.table_of(attrs_list.defaults())
            && font_system
                .tables
                .get(table)
                .push_ascii(line, latin, &mut self.glyphs)
        {
            self.faces.push(face);
            self.scale_advances(0);
            self.words.push(WordEnd::new(self.glyphs.len(), false));
            self.spans.push(Span {
                level: unicode_bidi::Level::ltr(),
                words: 0..1,
            });
            return;
        }
        let mut out = Builder {
            font_system,
            line,
            attrs_list,
            out: self,
            style: 0..0,
            table: None,
        };
        if is_left_to_right(line) {
            out.push_span(0..line.len(), unicode_bidi::Level::ltr());
        } else {
            out.push_paragraphs();
        }
        self.scale_advances(0);
        self.set_tabs(line, tab_width);
    }
    // Use paragraph ems for advances, including table-shaped words. Offsets
    // and face metrics stay in the glyph's own ems.
    fn scale_advances(&mut self, start: usize) {
        if self.faces.iter().any(|face| face.scale != 1.) {
            for glyph in &mut self.glyphs[start..] {
                let scale = self.faces[glyph.face as usize].scale;
                glyph.x_advance *= scale;
                glyph.y_advance *= scale;
            }
        }
    }

    /// Adjust for tabs
    fn set_tabs(&mut self, line: &str, tab_width: u16) {
        if line.contains('\t') {
            let mut x = 0.0;
            for glyph in &mut self.glyphs {
                if line.get(glyph.start as usize..glyph.end as usize) == Some("\t") {
                    // Tabs are shaped as spaces, so they will always have the x_advance of a space.
                    let tab_x_advance = f32::from(tab_width) * glyph.x_advance;
                    let tab_stop = ((x / tab_x_advance).floor() + 1.0) * tab_x_advance;
                    glyph.x_advance = tab_stop - x;
                }
                x += glyph.x_advance;
            }
        }
    }

    /// All glyphs, without those of the ellipsis. A line from right to left has them in this order.
    pub fn glyphs(&self) -> &[ShapeGlyph] {
        let words = self.spans.last().map_or(0, |span| span.words.end);
        &self.glyphs[..self.words[words as usize].glyph()]
    }
    /// The faces of the glyphs, and perhaps others.
    pub fn faces(&self) -> &[ShapeFace] {
        &self.faces
    }
    /// The words of a line from left to right, and whether each is a white space. A line can break
    /// between them.
    pub fn words(&self) -> impl Iterator<Item = (&[ShapeGlyph], bool)> {
        let ends = self.words.windows(2);
        ends.map(|ends| {
            (
                &self.glyphs[ends[0].glyph()..ends[1].glyph()],
                ends[1].blank(),
            )
        })
    }
    /// The number of parts between which the line can break, with each white space for itself.
    pub fn word_count(&self) -> usize {
        self.spans.iter().map(Span::len).sum()
    }
    /// The glyphs of a word of a span, in the direction of the line.
    fn word(&self, span: &Span, i: usize) -> &[ShapeGlyph] {
        let i = span.words.start as usize + i;
        &self.glyphs[self.words[i].glyph()..self.words[i + 1].glyph()]
    }

    // A modified version of first part of unicode_bidi::bidi_info::visual_run
    fn adjust_levels(para: &unicode_bidi::Paragraph) -> Vec<unicode_bidi::Level> {
        use unicode_bidi::BidiClass::{B, BN, FSI, LRE, LRI, LRO, PDF, PDI, RLE, RLI, RLO, S, WS};
        let text = para.info.text;
        let levels = &para.info.levels;
        let original_classes = &para.info.original_classes;

        let mut levels = levels.clone();
        let line_classes = &original_classes[..];
        let line_levels = &mut levels[..];

        // Reset some whitespace chars to paragraph level.
        // <http://www.unicode.org/reports/tr9/#L1>
        let mut reset_from: Option<usize> = Some(0);
        let mut reset_to: Option<usize> = None;
        for (i, c) in text.char_indices() {
            match line_classes[i] {
                // Ignored by X9
                RLE | LRE | RLO | LRO | PDF | BN => {}
                // Segment separator, Paragraph separator
                B | S => {
                    assert_eq!(reset_to, None);
                    reset_to = Some(i + c.len_utf8());
                    if reset_from.is_none() {
                        reset_from = Some(i);
                    }
                }
                // Whitespace, isolate formatting
                WS | FSI | LRI | RLI | PDI => {
                    if reset_from.is_none() {
                        reset_from = Some(i);
                    }
                }
                _ => {
                    reset_from = None;
                }
            }
            if let (Some(from), Some(to)) = (reset_from, reset_to) {
                for level in &mut line_levels[from..to] {
                    *level = para.para.level;
                }
                reset_from = None;
                reset_to = None;
            }
        }
        if let Some(from) = reset_from {
            for level in &mut line_levels[from..] {
                *level = para.para.level;
            }
        }
        levels
    }

    // A modified version of second part of unicode_bidi::bidi_info::visual run
    fn reorder(&self, line_range: &[VlRange]) -> Vec<Range<usize>> {
        let line: Vec<unicode_bidi::Level> = line_range.iter().map(|range| range.level).collect();
        let count = line.len();
        if count == 0 {
            return Vec::new();
        }

        // Each VlRange is its own element for L2 reordering.
        // Using individual elements (not grouped runs) ensures that reversal
        // correctly reorders elements even when consecutive ranges share a level.
        let mut elements: Vec<Range<usize>> = (0..count).map(|i| i..i + 1).collect();

        let mut min_level = line[0];
        let mut max_level = line[0];
        for &level in &line[1..] {
            min_level = min(min_level, level);
            max_level = max(max_level, level);
        }

        // Re-order the odd runs.
        // <http://www.unicode.org/reports/tr9/#L2>

        // Stop at the lowest *odd* level.
        min_level = min_level.new_lowest_ge_rtl().expect("Level error");

        while max_level >= min_level {
            // Look for the start of a sequence of consecutive elements at max_level or higher.
            let mut seq_start = 0;
            while seq_start < count {
                if line[elements[seq_start].start] < max_level {
                    seq_start += 1;
                    continue;
                }

                // Found the start of a sequence. Now find the end.
                let mut seq_end = seq_start + 1;
                while seq_end < count {
                    if line[elements[seq_end].start] < max_level {
                        break;
                    }
                    seq_end += 1;
                }

                // Reverse the individual elements within this sequence.
                elements[seq_start..seq_end].reverse();

                seq_start = seq_end;
            }
            max_level
                .lower(1)
                .expect("Lowering embedding level below zero");
        }

        elements
    }

    #[inline]
    fn add_to_visual_line(
        &self,
        vl: &mut VisualLine,
        span_index: usize,
        start: WordGlyphPos,
        end: WordGlyphPos,
        width: f32,
    ) {
        if end == start {
            return;
        }

        vl.ranges.push(VlRange {
            span: span_index,
            start,
            end,
            level: self.spans[span_index].level,
        });
        vl.w += width;
    }

    /// Returns the span for a given span index, handling the ellipsis sentinel.
    fn span(&self, span_index: usize) -> &Span {
        if span_index == ELLIPSIS_SPAN {
            self.ellipsis_span.as_ref().expect("ellipsis_span not set")
        } else {
            &self.spans[span_index]
        }
    }
    /// The words of a range, with those glyphs that belong to it.
    fn words_of<'a>(&'a self, range: &VlRange) -> impl Iterator<Item = &'a [ShapeGlyph]> + use<'a> {
        let (span, start, end) = (self.span(range.span), range.start, range.end);
        // If ending_glyph is not 0 we need to include glyphs from the ending_word
        (start.word..end.word + usize::from(end.glyph != 0)).map(move |i| {
            let glyphs = self.word(span, i);
            let last = if i == end.word {
                end.glyph
            } else {
                glyphs.len()
            };
            let first = if i == start.word { start.glyph } else { 0 };
            &glyphs[first..last]
        })
    }

    /// Fills the visual lines of the buffer.
    fn break_lines(
        &self,
        scratch: &mut LayoutBuffer,
        font_size: f32,
        width_opt: Option<f32>,
        ellipsize: Ellipsize,
    ) {
        // For each visual line a list of  (span index,  and range of words in that span)
        // Note that a BiDi visual line could have multiple spans or parts of them
        let LayoutBuffer {
            visual_lines,
            cached_visual_lines,
            widths,
            ..
        } = scratch;
        cached_visual_lines.extend(visual_lines.drain(..).map(|mut l| {
            l.clear();
            l
        }));

        widths.clear();
        let mut start = 0;
        widths.extend(self.words[1..].iter().map(|end| {
            let glyphs = &self.glyphs[start..end.glyph()];
            start = end.glyph();
            width(glyphs, font_size)
        }));
        // The width of a word, and whether it is a white space.
        let word = |span: &Span, i: usize| {
            let i = span.words.start as usize + i;
            (widths[i], self.words[i + 1].blank())
        };

        // This would keep the maximum number of spans that would fit on a visual line
        // If one span is too large, this variable will hold the range of words inside that span
        // that fits on a line.
        let mut current_visual_line = cached_visual_lines.pop().unwrap_or_default();

        {
            let max_width = width_opt.unwrap_or(f32::INFINITY);
            let max_line_count_opt = match ellipsize {
                Ellipsize::Start(lines) | Ellipsize::Middle(lines) | Ellipsize::End(lines) => {
                    Some(lines.max(1))
                }
                Ellipsize::None => None,
            };
            // Fills the last line with all that follows, if this is the last one.
            let try_ellipsize_last_line = |total_line_count: usize,
                                           current_visual_line: &mut VisualLine,
                                           start_opt: Option<SpanWordGlyphPos>|
             -> bool {
                match (max_line_count_opt, width_opt) {
                    (Some(count), Some(width)) if count == total_line_count + 1 => {
                        self.layout_ellipsis(
                            current_visual_line,
                            font_size,
                            start_opt,
                            width,
                            ellipsize,
                        );
                        true
                    }
                    _ => false,
                }
            };

            if !try_ellipsize_last_line(0, &mut current_visual_line, None) {
                'outer: for (span_index, span) in self.spans.iter().enumerate() {
                    let mut word_range_width = 0.;
                    let mut width_before_last_blank = 0.;

                    // Create the word ranges that fits in a visual line
                    if self.rtl != span.level.is_rtl() {
                        // incongruent directions
                        let mut fitting_start = WordGlyphPos::new(span.len(), 0);
                        for i in (0..span.len()).rev() {
                            let (word_width, blank) = word(span, i);
                            // Addition in the same order used to compute the final width, so that
                            // relayouts with that width as the `line_width` will produce the same
                            // wrapping results.
                            if current_visual_line.w + (word_range_width + word_width) <= max_width
                                // Include one blank word over the width limit since it won't be
                                // counted in the final width
                                || (blank
                                    && (current_visual_line.w + word_range_width) <= max_width)
                            {
                                // fits
                                if blank {
                                    width_before_last_blank = word_range_width;
                                }
                                word_range_width += word_width;
                            } else {
                                // If we had a previous range, commit that line before the next word.
                                if word_range_width > 0. {
                                    // Current word causing a wrap is not whitespace, so we ignore the
                                    // previous word if it's a whitespace
                                    let trailing_blank = i + 1 < span.len() && word(span, i + 1).1;

                                    if trailing_blank {
                                        self.add_to_visual_line(
                                            &mut current_visual_line,
                                            span_index,
                                            WordGlyphPos::new(i + 2, 0),
                                            fitting_start,
                                            width_before_last_blank,
                                        );
                                    } else {
                                        self.add_to_visual_line(
                                            &mut current_visual_line,
                                            span_index,
                                            WordGlyphPos::new(i + 1, 0),
                                            fitting_start,
                                            word_range_width,
                                        );
                                    }
                                }

                                // This fixes a bug that a long first word at the boundary of
                                // was overflowing
                                if !current_visual_line.ranges.is_empty() {
                                    visual_lines.push(current_visual_line);
                                    current_visual_line =
                                        cached_visual_lines.pop().unwrap_or_default();

                                    let start = if blank { i } else { i + 1 };
                                    if try_ellipsize_last_line(
                                        visual_lines.len(),
                                        &mut current_visual_line,
                                        Some(SpanWordGlyphPos::with_wordglyph(
                                            span_index,
                                            WordGlyphPos::new(start, 0),
                                        )),
                                    ) {
                                        break 'outer;
                                    }
                                }

                                if blank {
                                    word_range_width = 0.;
                                    fitting_start = WordGlyphPos::new(i, 0);
                                } else {
                                    word_range_width = word_width;
                                    fitting_start = WordGlyphPos::new(i + 1, 0);
                                }
                            }
                        }
                        self.add_to_visual_line(
                            &mut current_visual_line,
                            span_index,
                            WordGlyphPos::new(0, 0),
                            fitting_start,
                            word_range_width,
                        );
                    } else {
                        // congruent direction
                        let mut fitting_start = WordGlyphPos::ZERO;
                        for i in 0..span.len() {
                            let (word_width, blank) = word(span, i);
                            if current_visual_line.w + (word_range_width + word_width) <= max_width
                                // Include one blank word over the width limit since it won't be
                                // counted in the final width.
                                || (blank
                                    && (current_visual_line.w + word_range_width) <= max_width)
                            {
                                // fits
                                if blank {
                                    width_before_last_blank = word_range_width;
                                }
                                word_range_width += word_width;
                            } else {
                                // If we had a previous range, commit that line before the next word.
                                let trailing_blank = i > 0 && word(span, i - 1).1;
                                if word_range_width > 0. {
                                    // Current word causing a wrap is not whitespace, so we ignore the
                                    // previous word if it's a whitespace.
                                    if trailing_blank {
                                        self.add_to_visual_line(
                                            &mut current_visual_line,
                                            span_index,
                                            fitting_start,
                                            WordGlyphPos::new(i - 1, 0),
                                            width_before_last_blank,
                                        );
                                    } else {
                                        self.add_to_visual_line(
                                            &mut current_visual_line,
                                            span_index,
                                            fitting_start,
                                            WordGlyphPos::new(i, 0),
                                            word_range_width,
                                        );
                                    }
                                }

                                if !current_visual_line.ranges.is_empty() {
                                    visual_lines.push(current_visual_line);
                                    current_visual_line =
                                        cached_visual_lines.pop().unwrap_or_default();

                                    // Like all other lines, it starts after the blank.
                                    let start = if blank { i + 1 } else { i };
                                    if try_ellipsize_last_line(
                                        visual_lines.len(),
                                        &mut current_visual_line,
                                        Some(SpanWordGlyphPos::with_wordglyph(
                                            span_index,
                                            WordGlyphPos::new(start, 0),
                                        )),
                                    ) {
                                        break 'outer;
                                    }
                                }

                                if blank {
                                    word_range_width = 0.;
                                    fitting_start = WordGlyphPos::new(i + 1, 0);
                                } else {
                                    word_range_width = word_width;
                                    fitting_start = WordGlyphPos::new(i, 0);
                                }
                            }
                        }
                        self.add_to_visual_line(
                            &mut current_visual_line,
                            span_index,
                            fitting_start,
                            WordGlyphPos::new(span.len(), 0),
                            word_range_width,
                        );
                    }
                }
            }
        }

        if current_visual_line.ranges.is_empty() {
            current_visual_line.clear();
            cached_visual_lines.push(current_visual_line);
        } else {
            visual_lines.push(current_visual_line);
        }
    }

    /// The width of the widest line and the number of lines that [`Self::layout_to_buffer`] makes.
    pub fn measure(
        &self,
        scratch: &mut LayoutBuffer,
        font_size: f32,
        width_opt: Option<f32>,
        ellipsize: Ellipsize,
    ) -> (f32, usize) {
        self.break_lines(scratch, font_size, width_opt, ellipsize);
        let lines = &scratch.visual_lines;
        let widest = lines.iter().fold(0., |width: f32, line| width.max(line.w));
        (widest, lines.len().max(1))
    }

    /// Breaks the paragraph into lines, which replace those in `layout_lines`.
    ///
    /// Without a width, nothing wraps, and nothing is cut. A line from right to left ends at the width, or at the width
    /// of the widest line if there is none.
    pub fn layout_to_buffer(
        &self,
        scratch: &mut LayoutBuffer,
        font_size: f32,
        width_opt: Option<f32>,
        ellipsize: Ellipsize,
        layout_lines: &mut Vec<LayoutLine>,
    ) {
        self.break_lines(scratch, font_size, width_opt, ellipsize);
        let visual_lines = &scratch.visual_lines;

        // Cache glyph sets in reverse order so they will ideally be reused in exactly the same lines.
        let mut cached_glyph_sets = mem::take(&mut scratch.glyph_sets);
        cached_glyph_sets.clear();
        cached_glyph_sets.extend(layout_lines.drain(..).rev().map(|mut v| {
            v.glyphs.clear();
            v.glyphs
        }));

        // Create the LayoutLines using the ranges inside visual lines
        let line_width = width_opt.unwrap_or_else(|| {
            let mut width: f32 = 0.0;
            for visual_line in visual_lines {
                width = width.max(visual_line.w);
            }
            width
        });

        let start_x = if self.rtl { line_width } else { 0.0 };

        for visual_line in visual_lines {
            let new_order = match visual_line.ranges.len() {
                1 => Vec::new(),
                _ => self.reorder(&visual_line.ranges),
            };

            let mut glyphs = cached_glyph_sets.pop().unwrap_or_default();
            let mut x = start_x;
            let mut y = 0.;
            let mut max_ascent: f32 = 0.;
            let mut max_descent: f32 = 0.;

            let mut process_range = |range: Range<usize>| {
                for r in &visual_line.ranges[range] {
                    let is_ellipsis = r.span == ELLIPSIS_SPAN;
                    for word in self.words_of(r) {
                        for glyph in word {
                            let face = &self.faces[glyph.face as usize];
                            let x_advance = glyph.width(font_size);
                            if self.rtl {
                                x -= x_advance;
                            }
                            let y_advance = font_size * glyph.y_advance;
                            let font_size = font_size * face.scale;
                            let mut layout_glyph = LayoutGlyph {
                                start: glyph.start as usize,
                                end: glyph.end as usize,
                                font_size,
                                font_id: face.font_id,
                                instance: face.instance,
                                glyph_id: glyph.glyph_id,
                                x,
                                y,
                                w: x_advance,
                                level: r.level,
                                x_offset: glyph.x_offset,
                                y_offset: glyph.y_offset,
                                metadata: face.metadata,
                                fake_italic: face.fake_italic,
                            };
                            // Fix ellipsis glyph indices: point both start and
                            // end to the elision boundary so that hit-detection
                            // places the cursor at the seam between visible and
                            // elided text instead of selecting invisible content.
                            if let Some((elided_start, elided_end)) =
                                visual_line.elided_byte_range.filter(|_| is_ellipsis)
                            {
                                // Use the boundary closest to the visible
                                // content that is adjacent to this ellipsis:
                                //   Start:  …|visible  → boundary = elided_end
                                //   End:    visible|…  → boundary = elided_start
                                //   Middle: vis|…|vis  → boundary = elided_start
                                let boundary = if elided_start == 0 {
                                    elided_end
                                } else {
                                    elided_start
                                };
                                layout_glyph.start = boundary;
                                layout_glyph.end = boundary;
                            }
                            glyphs.push(layout_glyph);

                            if !self.rtl {
                                x += x_advance;
                            }
                            y += y_advance;
                            max_ascent = max_ascent.max(font_size * face.ascent);
                            max_descent = max_descent.max(font_size * face.descent);
                        }
                    }
                }
            };

            if new_order.is_empty() {
                process_range(0..visual_line.ranges.len());
            } else if self.rtl {
                for range in new_order.into_iter().rev() {
                    process_range(range);
                }
            } else {
                /* LTR */
                for range in new_order {
                    process_range(range);
                }
            }

            layout_lines.push(LayoutLine {
                w: visual_line.w,
                max_ascent,
                max_descent,
                glyphs,
            });
        }

        // This is used to create a visual line for empty lines (e.g. lines with only a <CR>)
        if layout_lines.is_empty() {
            layout_lines.push(LayoutLine {
                w: 0.0,
                max_ascent: 0.0,
                max_descent: 0.0,
                glyphs: Vec::default(),
            });
        }

        // Prevent reallocations.
        scratch.glyph_sets = cached_glyph_sets;
    }
}
