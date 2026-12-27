# Differences from cosmic-text

This crate is a copy of parts of [cosmic-text](https://github.com/pop-os/cosmic-text) 0.19.0, commit
`c24886c2471e5606587c46090cd25dbbf209186b`. Its authors license it under MIT or Apache-2.0, and the
license files here are theirs. Each file names the file that it comes from.

The first commit of this crate has the source as it was published. Compare with that to see every
change.

## Left out

- The editor: `edit`, `buffer`, `buffer_line`, `cursor`, `bidi_para` and `cached`.
- Drawing: `render`, `swash` and `glyph_cache`. RXUI draws glyphs itself.
- Shaping without fallback (`Shaping::Basic`), and the cache for shaped runs.
- Colors, underlines, letter spacing, and a line height for each span.
  Relative font sizes scale advances before tab stops and line breaking.
- Wrapping inside of words (`Wrap::Glyph`, `Wrap::WordOrGlyph`), alignment, justified lines, glyphs on whole
  pixels, and glyphs that are made as wide as those of a monospace font.
- The search for a monospace font that has a character, which was off by default.
- Lists of fallback fonts from the application, and the search for the language of the system.
- An ellipsis for a height instead of a number of lines.
- `no_std`.
- The packages `bitflags`, `linebender_resource_handle`, `rangemap`, `smol_str` and `sys-locale`.

## Changed

- `ShapeLine::new` does not shape an ellipsis for each paragraph. `ShapeLine::with_ellipsis` does it.
- `AttrsList::add_span` takes the spans in the order of the text.
- `ShapeBuffer` is split. The part for lines is `LayoutBuffer`.
- There is no `Wrap`. Text without a width goes the same way as text that wraps, and `Ellipsize::End(1)` cuts
  one line. cosmic-text has a second way for that, which loses the first word of a line that starts
  against the direction of its paragraph, such as the number in "123 45 مرحبا". Its lines with an ellipsis
  have the same fault, or a width that is too small. Both are gone.
- If the last of several lines has an ellipsis, it starts after the blank at which the text broke, as all other
  lines do. In cosmic-text it starts with the blank.
- A paragraph has one list of glyphs instead of an allocation for each word (`ShapeLine::glyphs`).
- `ShapeLine::measure` gives the size of a text without making glyphs.
- `table.rs` and `table/font_rules.rs` are new. Words in Latin letters take their glyphs from a table that the
  shaper fills. Text with only characters from left to right skips the rules for both directions, and simple
  text skips the rules for line breaks. A single plain ASCII word with known pairs also skips the
  paragraph builder. A missing pair still goes through the regular shaper.
- A style can have an `optical_size`. Fonts with a table `trak`, such as the system font of macOS, then look
  as wide as the system draws them. Other fonts ignore it.
- `FontSystem::set_db` keeps the fonts open that both databases have.
- `FontSystem` finds the fonts of a style without copying the name of the family.
- A slanted glyph has a field `fake_italic` instead of flags.

## Tests

- The pictures are those of cosmic-text, except `ellipsize_ltr_end_two_lines`, which has the blank there. The tests for what is left out are gone.
- `same_as_original` compares every glyph with cosmic-text itself, except where that has a fault above.
- The sample texts are new. Some of those in cosmic-text come from Wikipedia and Wiktionary, which have
  another license.
- The fonts in `fonts` are under the SIL Open Font License 1.1, which is next to them.

## Looking at new versions

The maintainers of cosmic-text do not accept content that an AI has made. Do not send them changes,
issues or comments from this crate. Their fixes to `shape.rs`, `font` and `attrs.rs` are worth reading at
each release.
