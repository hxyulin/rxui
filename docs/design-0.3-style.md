# RXUI 0.3 style

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-core`.

This page covers the theme, density, icons, fonts, text with several styles, shadows, gradients and
borders. `tools/style_pictures.rs` draws all of it with the CPU and with Metal. In light, dark, high contrast
and compact, the two pictures differ by at most 3 of 255.

## Summary

- **One idea carries most of the page:** a style can hold a number or a name of the theme, for colors and
  for sizes. A new theme changes the table behind the names. It runs no view code.
- The presets use cool grays and blue accents. They keep the sizes, icons and color names of 0.2.
  The colors of scroll bars are new.
- **New concepts:** `Size`, `Theme`, `Icon`, `FontFamily`, `Shadow`, `Gradient` and `TextRole`.
- **One new kind of box** for the backends: the gradient. Icons and shadows of text are glyphs for them.
- **Buttons, inputs, tooltips, chosen rows and scroll bars** have the look of the theme without any code.

## Colors

```rust,ignore
use rxui::theme;

ui.column().background(theme::SURFACE).border_color(theme::BORDER).show(|ui| {
    ui.label("Connected").color(theme::SUCCESS);
    ui.label("Channel 4").color(Color::hex(0xff8800));
});
```

`theme::SURFACE` is a constant of the type `Color`, which every color has. It is the index of an entry in
the table of colors. So a style stays plain numbers, and the backends need no change.

The names are those of 0.2, in capitals: `BACKGROUND`, `SURFACE`, `RAISED`, `CONTROL`, `TEXT`,
`TEXT_MUTED`, `DIVIDER`, `ACCENT`, `DANGER`, `WARNING`, `SUCCESS` and so on. Users of 0.2 replace
`ThemeColor::Surface` by `theme::SURFACE`.

Some names say where RXUI itself uses them:

| Names | Used by |
| --- | --- |
| `CONTROL`, `CONTROL_HOVER`, `CONTROL_PRESSED`, `BORDER` | Buttons |
| `INPUT`, `INPUT_BORDER`, `CARET`, `PREEDIT`, `TEXT_MUTED` | Inputs, and their placeholder |
| `FOCUS` | Keyboard focus, links, selected tabs and segments, and the sorted column heading |
| `SELECTION`, `SELECTION_TEXT` | Selected text in inputs and labels |
| `ROW_SELECTED`, `ROW_SELECTED_INACTIVE` | Chosen rows of a list with the focus, and without it |
| `SCROLL_BAR`, `SCROLL_BAR_HELD` | The thumb of a scroll bar |
| `RAISED`, `RAISED_BORDER`, `POPOVER_SHADOW` | Tooltips |
| `SCRIM` | The window behind a dialog |

Popups, dialogs, hover cards and previews of a drag show only what the application puts into them. They have no
background of their own. `raised()` at their outermost element gives them the look of a menu.

The border of the focus of a list or a scroll area is above its content. Otherwise the rows would cover it. With
`ScrollBars::None` it is below the content, as for other elements.

### Own colors

An application gives numbers to its own colors, and each theme has a value for each number:

```rust,ignore
const TRACE: Color = theme::own_color(0);
const GRID: Color = theme::own_color(1);

let light = Theme::light().with_own_colors([Color::hex(0x1f6feb), Color::hex(0xd0d7de)]);
let dark = Theme::dark().with_own_colors([Color::hex(0x58a6ff), Color::hex(0x30363d)]);
```

RXUI reserves the first 64 entries of the table for itself. A missing own color is drawn in magenta, and
debug builds name its number. A library of controls does not take numbers, because two libraries could
take the same one. It takes a `Color` as an argument.

`theme::ACCENT.with_alpha(0.3)` is a paler color that still follows the theme. The number is a share of the alpha that
the theme gives, and has 128 steps. What is disabled replaces only `theme::ACCENT` itself, and not a paler one.

The table takes 16 bytes for each color and window. Switching between light and dark also updates
the opacity of disabled groups.

## Sizes and density

```rust,ignore
ui.button("Start");                                    // height, padding and radius of the theme
ui.button("Start").height(36.);                        // an own height
ui.row().height(theme::ROW_HEIGHT).gap(8.);            // a size of the theme
ui.list(&self.files, theme::ROW_HEIGHT, |ui| ...);     // the rows follow the density
ui.label("3 errors").font_size(theme::CAPTION);
```

A method that takes a number takes `Size`: a number or a name of the theme. Numbers are written as
before, because `f32` becomes a `Size`. The sizes are:

| Name | Balanced | Compact | Used by |
| --- | ---: | ---: | --- |
| `BODY`, `CAPTION`, `SUBHEADING`, `HEADING`, `TITLE` | 13, 11, 15, 18, 24 | 12, 11, 14, 16, 20 | Text |
| `CONTROL_HEIGHT` | 28 | 24 | Buttons, inputs, selects |
| `CONTROL_PADDING`, `INPUT_PADDING` | 12, 10 | 8, 8 | Left and right |
| `ROW_HEIGHT`, `ROW_PADDING` | 24, 8 | 22, 6 | Lists, menus, tables |
| `RADIUS`, `RADIUS_SMALL`, `RADIUS_LARGE` | 6, 4, 8 | 5, 3, 8 | Controls, marks, panels |
| `ICON_SIZE` | 16 | 14 | Icons |

The values are those of 0.2. Its vertical paddings are gone. They were chosen so that a button became as
high as an input. One `CONTROL_HEIGHT` says this directly.

Sizes that only one control needs, like the track of a switch, are constants of that control for each
density. They are not names of the theme.

### The rule for the height of a control

**The height of a control that fits its content is at least `CONTROL_HEIGHT`.** Its text is in the
middle. So a button with two lines grows, and `.height(20.)` replaces the whole rule. An application
never has to remove a padding first. `.control_height()` gives another element the same rule.

### How it is stored

Names stay in the style, so a new density runs no view code. A name is a NaN with a number in its low bits, and
a style stays plain numbers. The core keeps each distinct style twice: with names, and with numbers for layout
and painting. A window has tens of distinct styles and thousands of elements. A new density replaces the numbers
of each distinct style, and lays out once. A list keeps its first visible row.

The code of the core has two rules:

- **A change of a style starts from the version with names.** Otherwise a name becomes a number and does not
  follow the density.
- **Each number of an application goes through `clean`.** A NaN with the bits of a name would change with the
  theme. `clean` turns every NaN into the usual one. A test gives NaNs with several bit patterns to all methods
  and bindings. This costs nothing that can be measured.

A NaN is not equal to itself, so styles are compared by their bytes.

A random test changes the theme, the density, texts, rows and popups. After each step it compares every place and
glyph with those of a new window.

**Numbers that do not follow the density:** those that code calculates. Read `ui.theme()` there.
`RowHeight::by` runs again for all rows when the sizes of the theme change, and it can return a name such as
`theme::ROW_HEIGHT`. See [rows of different heights](design-0.3-interaction.md#rows-of-different-heights).

### What it costs

The first trial cost up to 5% more when everything was created or changed. There were three reasons:

- Code for icons, spans and shadows stood in the functions that write plain text. It is now in functions of its
  own, and each distinct style has a flag for a text that draws only letters.
- The copy of a short text was no longer a part of its caller.
- A recorded element grew from 376 to 424 bytes. The list of them is copied when it grows, so it now
  grows in larger steps.

These are thousands of instructions of `tools/core_cost.rs`, the middle of three runs. "Before" is the crate
without this page.

| | Before | With style |
| --- | ---: | ---: |
| Create 400 labels | 1,681 | 1,679 |
| Create 25,600 labels | 87,225 | 86,874 |
| Change one of 400 | 10.0 | 10.0 |
| Change one of 400, with a new width | 25.7 | 25.6 |
| Change all 400 | 712 | 696 |
| Create 100 rows | 624 | 627 |
| Create 6,400 rows | 26,812 | 26,928 |
| Remove 6,400 rows | 3,078 | 3,130 |
| Bytes for each of 100 rows | 1,504 | 1,518 |
| Bytes for each of 6,400 rows | 466 | 466 |

The first list of a process varies by some percent from run to run. Removing rows costs 1.7% more, and the reason is
not known.

### Which windows share a theme

Docking moves elements between windows, so all windows of a thread share their styles. Therefore:

- **Sizes and fonts belong to the application.**
- **Colors belong to a window.** One window can be dark while the others are light.

`WindowOptions::theme` gives a window colors of its own. Left out are themes for a part of a window, which 0.2 has as
`Element::theme`. A part with other colors can use own colors.

The sizes come from the theme of the application, also in a window with a theme of its own.

### Themes

```rust,ignore
App::new()
    .themes(Themes::new(light, dark).with_high_contrast(high_contrast))
    .density(Density::Compact);

// In a listener:
cx.set_theme_mode(ThemeMode::Dark);          // or System, Light, HighContrast
cx.set_density(Density::Balanced);
cx.set_themes(themes);

// One window with colors of its own:
cx.open_window(WindowOptions::new("Preview").theme(Theme::dark()), &preview);
```

Without a choice, the theme follows the system: light, dark or high contrast. A system that does not tell gets the
dark theme. On Linux, the first window waits for the answer for 100 ms at most. With `theme_mode(ThemeMode::Dark)`,
RXUI does not ask.

`Themes::default()` has the three presets of 0.2, and `Themes::new(light, dark)` keeps the one with high contrast. `Theme::generate(seed)` makes a theme from an accent
color, as in 0.2. `with_color`, `with_size` and `with_shadow` replace single values.

`with_accent(color)` replaces the accent and all that comes from it: its states and its text, the focus, selected text
and selected rows. `Themes::with_system_accent()` does this with the color that the user chose in the system, and
follows its changes, also with `ThemeMode::Dark`. The theme with high contrast keeps its accent. A system that tells
no color, such as a browser, leaves the accent of the theme. The color gets as dark or as light as needed for text on it,
so it can differ a little from the one of the system.

**The title bar** is light or dark as the theme of its window. In the mode `System` on macOS, it follows the
system. On Wayland, a desktop that draws title bars itself, such as KDE, chooses their colors.

Code that needs a value reads `ui.theme()`: `ui.theme().is_dark()`, `ui.theme().color(theme::TEXT)`,
`ui.theme().size(theme::ROW_HEIGHT)`. A part or a canvas that reads it runs again with a new theme.
Calculations such as "two rows high" need this too, because a name cannot be multiplied.
A color change leaves layout alone when the sizes stay the same.

### Text roles

```rust,ignore
ui.label("Connections").text_role(TextRole::Heading);
```

This sets the size and the weight together. The size is a name of the theme. Headings have the weight 600. A
screen reader also hears a heading. The roles are those of 0.2: caption, body, subheading, heading and
title.

## Buttons and inputs

```rust,ignore
ui.button("Cancel");
ui.button("Save").primary();
ui.button("Details").quiet();
ui.button("Delete").danger();
```

A button has the look of the theme by default, with colors for the pointer, a press, the focus and a disabled
one. `primary` is for the most important button, `quiet` has no box, and `danger` is for what destroys something.
An application that sets a color replaces only that color.

A disabled element multiplies its opacity by 0.72 in a light theme or 0.4 in a dark theme.
RXUI blends in linear light, so dark text on white needs more opacity to stay legible.
When a light theme uses light text on its accent, a disabled `primary` button shows `TEXT`
on `ACCENT_SUBTLE`. A dark theme with dark text on its accent uses `FOCUS` on `ACCENT_SUBTLE`.
The same colors keep check marks and switch knobs visible. A border in `ACCENT` only fades.

## Icons

```rust,ignore
ui.icon(Icon::SEARCH);
ui.icon(Icon::TRIANGLE_ALERT).size(20.).color(theme::WARNING);
ui.button("Save").leading_icon(Icon::SAVE);
ui.icon_button(Icon::X, "Close");                       // the text is for screen readers

static PROBE: LazyLock<Icon> =
    LazyLock::new(|| Icon::from_svg_path([24., 24.], "M4 12h16M12 4v16").unwrap());
```

- The 56 icons of 0.2 and its parser for SVG paths move unchanged.
- An icon has the color of the text around it, and the size `ICON_SIZE`.
- `Icon` is a small number. Paths of own icons are in a list of the program, and equal paths share one
  entry. The list only grows, so make each icon once.
- `leading_icon` and `trailing_icon` are part of the style of a button or label, and need no element.
  They can be bound with a value, or with `bind_leading_icon`.

**Drawing:** the core draws the path into the texture for glyphs, at its physical size. Then an icon is
one glyph for all backends. It starts on a whole pixel. Drawing took 113,000 to 132,000 instructions or
12 to 16 µs for an icon, once for each size. An icon of 16 points at a scale of 2 takes 757 texels, about
as many as three digits of 14 points. The library for it, `zeno`, is already below `swash`.

At a scale of 1, a thin horizontal line can lie between two rows of pixels and look soft, as in 0.2.

**Limits:** a canvas cannot draw icons or shadows of text yet. An icon that finds no room in the texture is
missing until the next frame that writes everything.

**Left out:** SVG files with several colors. They are pictures, and an application can draw them into
one.

## Fonts

```rust,ignore
App::new()
    .font(include_bytes!("Inter.ttf"))
    .font(include_bytes!("JetBrainsMono.ttf"))
    .font_family(FontFamily::SANS_SERIF, ["Inter"])
    .font_family(FontFamily::MONOSPACE, ["JetBrains Mono"]);

ui.label("0x7f00").monospace();
ui.label("Unsaved").italic();
ui.label("Score").font_family(BRAND);                    // const BRAND: FontFamily = FontFamily::own(0);
```

- The families of the system are the default. The first `.font(...)` turns the installed fonts off, as in
  0.2. `.system_fonts(true)` turns them on again. This is on purpose: otherwise text without a family would have
  the font of the system, and not the one that the application added.
- An installed family is found by the name of its file. All installed fonts are only read for the first text
  with a character, a weight or a slope that the fonts so far lack. So they cost nothing before that. The
  text looks the same as if all fonts had been read at the start.
- `.font_family(family, names)` takes a list of names. The first one that exists is used. An application needs no
  code that chooses a font for each system. A name counts also when its font comes later.
- A family is a number in the style.
- A font without an italic face is slanted, as in 0.2.
- `cx.add_font(bytes)` adds a font later. All text is measured again. The font stays until the program ends.

The fast path for simple text works with every family and with italics.

## Long texts

```rust,ignore
ui.label(&self.note).fill_width().max_lines(3);
ui.label(&self.path).fill_width().ellipsis(Ellipsis::Middle);
```

A label that is too narrow for its text ends with an ellipsis. `ellipsis` moves it to the start or into the middle,
for a path. `max_lines(n)` wraps, and cuts the last line. Both also work together, and with several styles.

- `max_lines` counts the lines that are shown. If a further paragraph follows, the last line shows an ellipsis even
  if its own words fit.
- With `Start` and `Middle`, the last line has the end of the whole text. Line breaks in it are spaces.
- The ellipsis has the style of the first letter.
- Screen readers and the selection have the whole text. The place of letters that do not show is at the ellipsis.
- A button and an input have no limit of lines.

## Texts on one baseline

`ui.row().align_baseline()` puts the first line of text in each child on one line, such as a large number and its small
unit. It looks into buttons, inputs and containers. A child without a text stands on the line with its lower
edge. So an icon beside a text looks better with `.align_self(Align::Start, Align::Center)`.

Text starts at whole pixels, so two baselines can differ by half a pixel. A wrap container has no baseline, and
neither has a grid. A row without it costs nothing more.

## Text with several styles

```rust,ignore
ui.text(|this, out| {
    out.push("Saved ")?;
    write!(out.bold(), "{} files", this.count.get())?;
    out.push(" to ")?;
    out.monospace().push(&this.path)?;
    out.push(". ")?;
    out.link(OPEN).push("Open the folder")
})
.on_link(|this, link, cx| if link == OPEN { this.open_folder(cx) });
```

`out.bold()` gives a writer. What goes through it is bold. The writers are `bold`, `italic`, `monospace`,
`underline`, `strikethrough`, `color(color)` and `link(number)`, and they can be combined:
`out.bold().color(theme::DANGER)`. All spans of a text have one size.

| | A. Writers in the closure | B. A list of spans, as in 0.2 | C. A row of labels that wraps |
| --- | --- | --- | --- |
| Bindings and rows of lists | As for each text | Needs a list and texts for each run | Many elements |
| Breaks lines like a text | Yes | Yes | No |
| New concepts | Methods of `Out` | `span()`, `rich_text()`, `Span` | None |

RXUI has A. The table says why.

**Storage:** a text without spans is stored as before, and its place still has 24 bytes. A text with
spans is on the heap, with 12 bytes for each span. A text that did not change gives no work.

**Drawing:** `rxui-text` takes styles for ranges, and each glyph tells its span. That gives the color,
because a glyph in the scene has a color of its own. A line below or through the text is a thin box. In
a trial, a text with four spans took 222,000 instructions to shape, and 191,000 without spans. Such a
text never uses the fast path. So bold text in each cell of a table should be a label of its own.

**Links:** each link is reached with Tab, and opens with Enter or a click. It has the accent color and a
line below it. Screen readers get it as a link. It has the number that the application gave it, so a text
that changes does not move the numbers. In 0.2 they were counted. A click opens a link only if the press did not
select text. Rows get their row in `on_link`.

**Limits:** links open only in labels, and not in buttons. A link of a text far outside of the window has no place
until the text is drawn.

**Left out:** other sizes inside a line, pictures inside a text, and Markdown.

## Shadows

```rust,ignore
ui.column().shadow(theme::POPOVER_SHADOW);
ui.column().shadow(Shadow::new(Color::rgba(0, 0, 0, 120)).offset([0., 3.]).blur(8.));
ui.label("12 : 7").text_shadow(theme::TEXT_SHADOW);
```

`Shadow` has an offset, a blur as in CSS, a spread and a color. It is one type for boxes and for text. An
element has one shadow, so `text_shadow` replaces `shadow`. Inputs have no shadow of text. A theme can replace these, for
example by a hard ring with a spread of 1 and no blur.

**Boxes:** the backends have this shadow already. The offset and the spread only move and grow its box.
Several shadows on one box are left out.

### Text above video

A sharp copy of the text, as in 0.2, does not make it readable. The copy lies at one side, and the other
sides of each letter touch the video. `tools/style_pictures.rs` draws white text above a white picture and above a
busy one with many small boxes of random colors. The numbers are the contrast of white with the pixels directly
beside the letters: the middle and the worst 5%. The usual minimum is 3 for large text and 4.5 for small text.

| Below the text | White, 14 points | White, 32 points | Busy, 14 points | Busy, 32 points |
| --- | ---: | ---: | ---: | ---: |
| Nothing | 1.0 / 1.0 | 1.0 / 1.0 | 3.5 / 1.4 | 3.5 / 1.3 |
| Sharp copy, 2 lower, black 78% | 1.0 / 1.0 | 1.0 / 1.0 | 3.9 / 1.6 | 4.1 / 1.3 |
| **`TEXT_SHADOW`: spread 2 and blur 2, black** | **7.3 / 3.7** | **6.2 / 4.4** | **15.1 / 6.6** | **13.3 / 6.5** |
| Box behind the text, black 80% | 4.2 / 4.2 | 4.2 / 4.2 | 10.6 / 5.7 | 10.6 / 5.1 |

RXUI mixes in linear light. Therefore half transparent black is a weaker cover than in a browser. The
worst places of small text on white stay below 4.5, with the shadow and with the box. A box with black 90% reaches 7.0
by calculation. Nobody has looked at it on a real video yet.

So `TEXT_SHADOW` is black with a spread of 2 and a blur of 2. It looks like an outline with soft edges. A
box with at least 80% costs less, and is the better choice for text that changes often.

**Drawing:** the engine for text widens and blurs the picture of each glyph, and keeps the result in the texture for
glyphs. Then a shadow is a second glyph below the first one, on all backends. The shadows of a whole text
come before its letters, so no shadow covers a letter.

The layer of the video needs nothing. The CPU backend already changes the alpha of its pixels so that the
system mixes them almost as in linear light, with errors up to 18 of 255.

**Cost:** twice the glyphs for this text. A picture with a shadow needs about 3 times the texels at 32
points, and about 6 times at 14. Texts with a shadow and a changing size fill the texture fast.

## Gradients

```rust,ignore
ui.column().background(Gradient::down(top, bottom));
ui.column().background(Gradient::right(theme::SURFACE, theme::RAISED));
```

A gradient has two colors and goes down or to the right. It is one new kind of box that uses the field for the color of the border as its second color. A
border on the same element is a second box. Colors mix in linear light with premultiplied alpha.

All backends draw it: CPU, Metal, wgpu and WebGL2. The CPU calculates one color for each row or column. A half
transparent gradient to the right is drawn column by column there, which is slower. While a transition changes the
background, a gradient shows as a plain color.

**Left out:** more colors, angles, and round gradients. A canvas can draw several boxes.

## Borders and corners

```rust,ignore
ui.row().border_bottom(1.).border_color(theme::DIVIDER);
ui.row().radii([8., 8., 0., 0.]);                       // from the top left, clockwise
```

- **One side:** `border_top`, `border_right`, `border_bottom` and `border_left`. All sides share one
  color. The core draws a thin box for each side.
- **Sides with a radius:** a border on some sides ends at the straight part of the side. It does not
  follow the round corner. 0.2 does follow it. Debug builds report this combination.
- **Corners:** `radii` sets each one.
- Borders take no room in the layout, unlike in 0.2.

### Round clips

```rust,ignore
ui.stack().radius(12.).clip().show(|ui| { ui.video(&camera); });
ui.scroll().radius(8.).border(1.).show(|ui| ...);
```

An element that cuts its content cuts it at its round corners too. These are elements with `clip()`, scroll areas,
lists and canvases, if they have a radius. The cut is at the inner edge of the border, so content never covers the
border. This also holds for videos and images inside, for one round clip in another, and on all backends.

- **Without a radius nothing changes.** A window without a round clip runs the same shaders and the same loops as
  before. The core builds a table only if there is a clip whose round corner touches the visible part of it.
- **What it costs.** The CPU draws what touches a corner, and then brings back the pixels outside of it. So only the
  corners cost something. A list of a combobox, which has round corners, needs 0.05 million instructions more for a
  frame that scrolls. On a GPU, all shapes of a window with a round clip look into the table, so they take
  other pipelines. The first frame with one creates these. This took 0.2 ms with Metal and 2 ms with wgpu, and 0.19 s
  with wgpu at the first start on a computer, before the system had kept the shaders.
- **Limits.** The pointer still finds content in the part of a corner that does not show. An input cuts its text at a
  rectangle. The scroll bars are not cut. With more than 15 round clips in each other, the inner 15 count.
- **Rejected: a layer for each round clip.** It would need a texture of the size of the element, and a second pass.
- **Rejected: radii in each space.** All windows would then send and read them.

`ui.divider()` places a line between the children of a column. It builds a `ui.block()` with the theme
color `DIVIDER` and a height of 1. In a row, call `.width(1.).fill_height()` on it.

## Decisions

The owner accepted the proposals of this page:

- `theme::SURFACE`, and not `Color::SURFACE`.
- Names of sizes stay in the styles, so a new density runs no view code.
- Text has 13 points, and controls have one `CONTROL_HEIGHT`.
- One density counts for all windows. Parts of a window have no theme of their own.
- Spans come from writers in the closure of a text.
- These are left out: gradients with angles or more colors, several shadows, and borders on some sides that follow
  round corners.

One thing is open: whether an outline with soft edges is the right look above a real video. Someone has to look at
it.
