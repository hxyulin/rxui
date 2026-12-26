# Text

`rxui-text` shapes paragraphs and breaks them into lines. It is a trimmed copy of cosmic-text 0.19.0 with
3,500 instead of 11,800 lines, and 1,000 lines for the table below. `crates/rxui-text/CHANGES.md` lists what is different and what is left out.
HarfRust shapes, swash draws glyphs, and fontdb finds fonts, as before.

## From a text to glyphs

1. A `ShapeLine` holds a paragraph without its size and width. It has one list of glyphs, a list of
   their fonts, and four bytes for each word.
2. Words are split in one place. Text with only letters, digits and spaces of ASCII breaks at its spaces.
   Other text asks the rules of Unicode.
3. A word in Latin letters takes its glyphs from a table. The shaper fills it the first time that two
   characters are next to each other. If the font has a rule for two neighbors, such as a ligature, the shaper
   gets the word each time.
4. `ShapeLine::measure` gives the size of the text for a width. `ShapeLine::layout_to_buffer` makes the
   glyphs, which only text on the screen needs.

The engine keeps 4,096 paragraphs. It keeps only the last short text, because the table is fast enough.

## Cost

Thousands of instructions on macOS with the system font, from the example `text_cost`. A page has 100
paragraphs of about 50 words. The old numbers are with cosmic-text itself.

| | cosmic-text | `rxui-text` |
| --- | ---: | ---: |
| New page, Latin | 122,105 | 26,138 |
| New page, Cyrillic and Greek | 143,908 | 97,700 |
| New width of the page, Latin | 7,367 | 3,498 |
| New width of the page, Cyrillic and Greek | 6,974 | 1,947 |
| One changed paragraph, Latin | 1,135 | 167 |
| One changed paragraph, Cyrillic and Greek | 1,306 | 824 |
| New label with 16 characters | 3.3 | 4.3 |
| Memory of a paragraph with 258 characters | 60,719 bytes | 9,276 bytes |

## Compared with cosmic-text

The tests compare each glyph with cosmic-text for all their fonts and scripts. One thing differs on purpose:
cosmic-text loses the first word of a line that starts against the direction of its paragraph, if the
line does not wrap or ends with an ellipsis.
