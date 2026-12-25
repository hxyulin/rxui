# RXUI 0.3 style

Part of the [0.3 design](design-0.3.md). Status: a design. Some claims were tried in throwaway code, see
[What was tried](#what-was-tried). Nothing here is in `crates/rxui-slice`.

This page covers the theme, density, icons, fonts, text with several styles, shadows, gradients and
borders. It ends with [the decisions for the owner](#decisions-for-the-owner).

## Summary

- **One idea carries most of the page:** a style can hold a number or a name of the theme, for colors and
  for sizes. A new theme changes the table behind the names. It runs no view code.
- **The data comes from 0.2:** its 36 colors, its sizes, its icons, its presets and `Theme::generate`.
- **New concepts:** `Size`, `Theme`, `Icon`, `FontFamily`, `Shadow` and `TextRole`. Four of them exist in
  0.2.
- **No new shader** is needed for icons, fonts, spans or text shadows. A gradient needs one.

## Colors

```rust,ignore
use rxui::theme;

ui.column().background(theme::SURFACE).border_color(theme::BORDER).show(|ui| {
    ui.text("Connected").color(theme::SUCCESS);
    ui.text("Channel 4").color(Paint::rgb(0xff8800));
});
```

`theme::SURFACE` is a constant of the type `Paint`, which the slice has. It is the index of an entry in
the table of colors. So a style stays plain numbers, and the backends need no change.

The names are those of 0.2, in capitals: `BACKGROUND`, `SURFACE`, `RAISED`, `CONTROL`, `TEXT`,
`TEXT_MUTED`, `DIVIDER`, `ACCENT`, `DANGER`, `WARNING`, `SUCCESS` and so on. Users of 0.2 replace
`ThemeColor::Surface` by `theme::SURFACE`.

| | `theme::SURFACE` | `Paint::SURFACE` |
| --- | --- | --- |
| For | Colors and sizes are in one place. `theme::` in an editor lists all names | No import for colors |
| Against | One more module | Sizes need a second place, and own colors look different |

**Recommended: `theme::SURFACE`.**

### Own colors

An application gives numbers to its own colors, and each theme has a value for each number:

```rust,ignore
const TRACE: Paint = theme::own_color(0);
const GRID: Paint = theme::own_color(1);

let light = Theme::light().own_colors([rgb(0x1f6feb), rgb(0xd0d7de)]);
let dark = Theme::dark().own_colors([rgb(0x58a6ff), rgb(0x30363d)]);
```

RXUI reserves the first 64 entries of the table for itself. A missing own color is drawn in magenta, and
debug builds name its number. A library of controls does not take numbers, because two libraries could
take the same one. It takes a `Paint` as an argument.

Names as text, like `define_color("trace", ...)` in 0.2, avoid the numbers. They need a lookup and can be
misspelled. Neither application uses them.

**Cost:** 16 bytes for each color and window. A new theme writes this table and nothing else.

## Sizes and density

This is the largest change in the page. Today a button of the slice has fixed paddings, and an
application would have to set the height and the padding of each control.

```rust,ignore
ui.button("Start");                                    // height, padding and radius of the theme
ui.button("Start").height(36.);                        // an own height
ui.row().height(theme::ROW_HEIGHT).gap(8.);            // a size of the theme
ui.text("3 errors").font_size(theme::CAPTION);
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
never has to remove a padding first.

### How it is stored

| | A. Names stay in the style | B. Names become numbers while a view is built |
| --- | --- | --- |
| A new density | Replaces the numbers of each distinct style, then lays out once | Runs all views and parts again, then lays out once |
| Bindings and lists | Not touched | Bindings with sizes need to follow the theme |
| Memory | 200 bytes more for each distinct style | None |
| Code | Each change of a style must start from the version with names | Simple |

**Recommended: A.** A name is a NaN with a number in its low bits, so a style stays plain numbers. The
core keeps each distinct style twice: with names, and with numbers for layout and painting. A window has
tens of distinct styles and thousands of elements.

The trial changed the density of a window with rows of two labels and a button. Then it compared each
place and glyph with those of a new window. They were equal, also after the way back.

| Thousand instructions | Create the window | New density | Styles |
| --- | ---: | ---: | ---: |
| 100 rows and 20 buttons | 13,700 | 1,100 | 6 |
| 6,400 rows without a virtual list | 44,000 | 27,500 | 6 |

A change of one label costs the same as before: 10,200 instructions, or 27,200 with a new width. To
create or change everything costs up to 5% more in the trial. The reason is not known.

There is one trap. A NaN is not equal to itself, so styles must be compared by their bytes. The trial
first compared numbers, and nine tests of the slice failed.

### Which windows share a theme

Docking moves elements between windows, so all windows of a thread share their styles. Therefore:

- **Sizes and fonts belong to the application.**
- **Colors belong to a window.** One window can be dark while the others are light.

Left out are themes for a part of a window, which 0.2 has as `Element::theme`. Neither application uses
them. A part with other colors can use own colors.

### Themes

```rust,ignore
App::new()
    .themes(Themes { light, dark, high_contrast })
    .density(Density::Compact);

// In a listener:
cx.set_theme_mode(ThemeMode::Dark);          // or System, Light
cx.set_density(Density::Balanced);
```

`Themes::default()` has the three presets of 0.2. `Theme::generate(seed)` makes a theme from an accent
color, as in 0.2. A theme is plain data. So hot reload and other languages can load it from a file.

Code that needs a value reads `ui.theme()`: `ui.theme().is_dark()`, `ui.theme().color(theme::TEXT)`,
`ui.theme().size(theme::ROW_HEIGHT)`. A part or a canvas that reads it runs again with a new theme.
Calculations such as "two rows high" need this too, because a name cannot be multiplied.

### Text roles

```rust,ignore
ui.text("Connections").text_role(TextRole::Heading);
```

This sets the size and the weight together. Both are names of the theme, so it costs nothing else. A
screen reader also hears a heading. The roles are those of 0.2: caption, body, subheading, heading and
title.

## Icons

```rust,ignore
ui.icon(Icon::SEARCH);
ui.icon(Icon::TRIANGLE_ALERT).size(20.).color(theme::WARNING);
ui.button("Save").leading_icon(Icon::SAVE);
ui.icon_button(Icon::X, "Close");                       // the text is for screen readers

thread_local! {
    static PROBE: Icon = Icon::from_svg_path([24., 24.], "M4 12h16M12 4v16").unwrap().stroke();
}
```

- The 56 icons of 0.2 and its parser for SVG paths move unchanged.
- An icon has the color of the text around it, and the size `ICON_SIZE`.
- `Icon` is a small number. Paths of own icons are in a list of the thread, and equal paths share one
  entry. The list only grows, so own icons belong into constants and not into a binding.
- `leading_icon` and `trailing_icon` are part of the style of a button or label, and need no element.
  They can be bound: `.leading_icon(this.is_open.map(...))`.

**Drawing:** the core draws the path into the texture for glyphs, at its physical size. Then an icon is
one glyph for all backends. It starts on a whole pixel. Drawing took 113,000 to 132,000 instructions or
12 to 16 µs for an icon, once for each size. An icon of 16 points at a scale of 2 takes 757 texels, about
as many as three digits of 14 points. The library for it, `zeno`, is already below `swash`.

At a scale of 1, a thin horizontal line can lie between two rows of pixels and look soft, as in 0.2.

**Left out:** SVG files with several colors. They are pictures, and an application can draw them into
one.

## Fonts

```rust,ignore
App::new()
    .font(include_bytes!("Inter.ttf"))
    .font(include_bytes!("JetBrainsMono.ttf"))
    .font_family(FontFamily::SANS_SERIF, "Inter")
    .font_family(FontFamily::MONOSPACE, "JetBrains Mono");

ui.text("0x7f00").monospace();
ui.text("Unsaved").italic();
ui.text("Score").font_family(BRAND);                    // const BRAND: FontFamily = FontFamily::own(0);
```

- The families of the system are the default. The first `.font(...)` turns the search for system fonts
  off, as in 0.2, which saves time and memory. `.system_fonts(true)` turns it on again.
- `.font_family(family, names)` also takes a list. The first one that exists is used. This replaces the
  code of the dashboard that chooses a font for each system.
- A family is a number in the style. Family and italics need 8 bytes for each distinct style.
- A font without an italic face is slanted, as in 0.2. The engine of the slice can do this already.
- `cx.add_font(bytes)` adds a font later. All text is measured again.

The fast path for simple text needs a table for each family. This was not tried.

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
`underline`, `strikethrough`, `color(paint)` and `link(number)`, and they can be combined:
`out.bold().color(theme::DANGER)`. All spans of a text have one size.

| | A. Writers in the closure | B. A list of spans, as in 0.2 | C. A row of labels that wraps |
| --- | --- | --- | --- |
| Bindings and rows of lists | As for each text | Needs a list and texts for each run | Many elements |
| Breaks lines like a text | Yes | Yes | No |
| New concepts | Methods of `Out` | `span()`, `rich_text()`, `Span` | None |

**Recommended: A.**

**Storage:** a text without spans is stored as before, and its place still has 24 bytes. A text with
spans is on the heap, with 12 bytes for each span. A text that did not change gives no work.

**Drawing:** cosmic-text takes styles for ranges, and each glyph tells its span. That gives the color,
because a glyph in the scene has a color of its own. A line below or through the text is a thin box. In
the trial, a text with four spans took 222,000 instructions to shape, and 191,000 without spans. Such a
text never uses the fast path. So bold text in each cell of a table should be a label of its own.

**Links:** each link is reached with Tab, and opens with Enter or a click. It has the accent color and a
line below it. Screen readers get it as a link. It has the number that the application gave it, so a text
that changes does not move the numbers. In 0.2 they were counted.

**Left out:** other sizes inside a line, pictures inside a text, and Markdown.

## Shadows

```rust,ignore
ui.column().shadow(theme::POPOVER_SHADOW);
ui.column().shadow(Shadow::new(Paint::rgba(0, 0, 0, 120)).offset(0., 3.).blur(8.));
ui.text("12 : 7").text_shadow(theme::TEXT_SHADOW);
```

`Shadow` has an offset, a blur as in CSS, a spread and a color. It is one type for boxes and for text.
Popups, dialogs and dragged tabs use `POPOVER_SHADOW` and `MODAL_SHADOW`. A theme can replace these, for
example by a hard ring with a spread of 1 and no blur.

**Boxes:** the backends have this shadow already. The offset and the spread only move and grow its box.
They need 12 bytes for each distinct style. Several shadows on one box are left out. 0.2 permits them,
and neither application needs them.

### Text above video

A sharp copy of the text, as in 0.2, does not make it readable. The copy lies at one side, and the other
sides of each letter touch the video. This is white text of 14 points on a white picture. The numbers are
the contrast directly beside the letters, and the usual minimum is 3 for large text and
4.5 for small text.

| Below the text | Middle | Worst 5% |
| --- | ---: | ---: |
| Nothing | 1.0 | 1.0 |
| Sharp copy, 2 lower, black 78%, as in the HUD today | 1.0 | 1.0 |
| Blur 2, black | 1.3 | 1.1 |
| Blur 4, black | 1.2 | 1.1 |
| Spread 1 and blur 2, black | 2.1 | 1.6 |
| **Spread 2 and blur 2, black** | **6.2** | **4.1** |
| Box behind the text, black 60% | 2.3 | 2.3 |
| Box behind the text, black 80% | 4.2 | 4.2 |
| Box behind the text, black 90% | 7.0 | 7.0 |

RXUI mixes in linear light. Therefore half transparent black is a weaker cover than in a browser. The
numbers for 32 points are a little better. The rows with 80% and 90% are calculated.

So `TEXT_SHADOW` is black with a spread of 2 and a blur of 2. It looks like an outline with soft edges. A
box with at least 80% costs less, and is the better choice for text that changes often.

**Drawing:** the core widens and blurs the picture of each glyph, and keeps the result in the texture for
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

A gradient has two colors and goes down or to the right. The only one in the two applications is of this
kind. It is one new kind of box that uses the field for the color of the border as its second color. A
border on the same element is a second box. Colors mix in linear light with premultiplied alpha.

The CPU backend calculates one color for each row or column, so a gradient down costs little more than a
plain box. This was not tried. The shaders and the CPU backend each need the new kind.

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
- **Corners:** a box in the scene has four radii already. Only the style needs them.
- Both need 12 bytes for each distinct style.
- Borders take no room in the layout, as in the slice today. In 0.2 they did.

A line as an element, `ui.divider()`, is still the best way between the children of a row or column.

## What was tried

All code is throwaway code on a copy of the slice, on an M3 Pro.

| Claim | Result |
| --- | --- |
| Names of sizes in styles, a new density, height of controls | Built. Equal to a new window. All 164 tests of the core pass |
| `.height(28.)` still compiles when the method takes a `Size` | Yes, with Rust 1.98.1 and 1.100.1 |
| Icons with `zeno` | All 56 drawn at 14, 16, 28 and 32 pixels |
| Spans with cosmic-text, 24 bytes for a text | Yes. The writers of `Out` are not built |
| Shadows of text | Calculated from real glyphs of three digits. Not drawn in RXUI, and not seen on a real video |
| Gradients, borders of one side, several radii, links, families | Not tried |

## Decisions for the owner

1. **Names:** `theme::SURFACE` as proposed, or `Paint::SURFACE`?
2. **Sizes:** should names stay in the styles (A)? Then a new density runs no view code. It costs a rule
   for the code of the core, and up to 5% when everything changes at once.
3. **Default size of text:** 0.2 has 13 points and the slice has 14. The proposal is 13.
4. **Height of controls:** one `CONTROL_HEIGHT` instead of paddings above and below?
5. **One density for all windows, and no themes for parts of a window.** Is this acceptable?
6. **Spans** through writers in the text closure, or a list as in 0.2?
7. **Text above video:** is an outline with soft edges the right look? Someone has to see it on a real
   picture first.
8. **Left out:** gradients with angles or more colors, several shadows, and one-sided borders that follow
   round corners. Is each of them unneeded in 0.3.0?
