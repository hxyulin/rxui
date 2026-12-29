# Style

Elements have the look of the theme without any code. An application changes single properties at an element, or
the theme for all.

![The gallery in the dark theme](images/gallery-controls-dark.png)

```rust
use rxui::*;

fn connection<V: 'static>(ui: &mut Ui<'_, V>) {
    ui.row()
        .padding(12.)
        .color(theme::SUCCESS)
        .radius(theme::RADIUS_LARGE)
        .background(theme::SURFACE)
        .border(1.)
        .border_color(theme::BORDER)
        .hover_background(theme::CONTROL_HOVER)
        .show(|ui| {
            ui.label("Connected");
            ui.label("Channel 4").color(Color::hex(0xff8800));
        });
}
```

## Colors

A container can set a default color for the labels and icons inside it. The nearest explicit `color`
wins, even when it is `theme::TEXT`. A binding on the container updates the labels together.
Buttons and inputs retain their own colors.

`theme::SURFACE` is a color like others. It gets its value from the theme, so an element follows light and dark
without code. [`theme`](https://docs.rs/rxui/0.3.0-rc.1/rxui/theme/index.html) lists all names. These are the most
important:

| Names | For |
| --- | --- |
| `BACKGROUND`, `SURFACE`, `RAISED` | The window, a panel, and a popup |
| `TEXT`, `TEXT_MUTED` | Text |
| `FOCUS` | Keyboard focus, links, selected tabs and the sorted column heading |
| `ROW_HOVER`, `ROW_SELECTED`, `ROW_SELECTED_INACTIVE` | Rows under the pointer, selected rows and selections in unfocused lists |
| `BORDER`, `DIVIDER` | Borders of controls, and lines between areas |
| `ACCENT`, `ACCENT_TEXT` | The most important thing, and text on it |
| `DANGER`, `WARNING`, `SUCCESS` | Text and icons. `DANGER_SUBTLE` and others are for backgrounds |

`color.with_alpha(0.3)` is paler and still follows the theme.

**Own colors** have numbers, and each theme has a value for each number:

```rust
use rxui::*;

const TRACE: Color = theme::own_color(0);
const GRID: Color = theme::own_color(1);

fn themes() -> Themes {
    let light = Theme::light().with_own_colors([Color::hex(0x1f6feb), Color::hex(0xd0d7de)]);
    let dark = Theme::dark().with_own_colors([Color::hex(0x58a6ff), Color::hex(0x30363d)]);
    Themes::new(light, dark)
}
```

A missing own color is drawn in magenta.

## Themes

The theme follows the system: light, dark or high contrast. An application can choose another one:

| Call | Meaning |
| --- | --- |
| `App::themes(themes)`, `cx.set_themes(themes)` | Own themes |
| `App::theme_mode(ThemeMode::Dark)`, `cx.set_theme_mode(..)` | `System`, `Light`, `Dark` or `HighContrast` |
| `App::density(Density::Compact)`, `cx.set_density(..)` | Smaller controls, rows and texts |
| `WindowOptions::theme(theme)` | Colors for one window |
| `Themes::with_system_accent()` | Takes the accent color of the system |
| `Theme::light().with_color(theme::ACCENT, color)` | Replaces one value. `with_size` does it for sizes |
| `ui.theme()` | The current theme, for a function that calculates with it |

A part of a window cannot have a theme of its own.

## Sizes

A number is in logical pixels. A name of the theme follows the density:

| Name | Balanced | Compact |
| --- | ---: | ---: |
| `BODY`, `CAPTION`, `SUBHEADING`, `HEADING`, `TITLE` | 13, 11, 15, 18, 24 | 12, 11, 14, 16, 20 |
| `CONTROL_HEIGHT`, `CONTROL_PADDING`, `INPUT_PADDING` | 28, 12, 10 | 24, 8, 8 |
| `ROW_HEIGHT`, `ROW_PADDING` | 24, 8 | 22, 6 |
| `RADIUS_SMALL`, `RADIUS`, `RADIUS_LARGE` | 4, 6, 8 | 3, 5, 8 |
| `ICON_SIZE` | 16 | 14 |

`control_height()` gives an element the height of the controls beside it.

## Borders, shadows and gradients

- `border(1.)` needs a `border_color(..)`. `border_bottom(1.)` and the others draw one side.
- `radius(6.)` rounds all corners, and `radii([..])` each one, from the top left clockwise.
- A border takes no space in the layout, and content covers it. Add padding.
- `background(Gradient::radial(center, edge))` reaches the edge color at the ellipse touching all four sides.
- `background(Gradient::down(top, bottom))` and `Gradient::right(left, right)` have two colors.
- `shadow(Shadow::new(color).offset([0., 3.]).blur(8.))` is behind an element, and `text_shadow` behind a text.
  `theme::TEXT_SHADOW` makes white text readable above a picture.
- `raised()` gives a popup or a dialog the background, the border, the corners and the shadow of the theme.
- `opacity(0.5)` applies to an element with its content, and `clip()` cuts the content at the edge, and at
  round corners.

## Icons

```rust
use rxui::*;
use std::sync::LazyLock;

static PROBE: LazyLock<Icon> = LazyLock::new(|| {
    Icon::from_svg_path([24., 24.], "M4 12h16M12 4v16").expect("the path is right")
});

fn icons<V: 'static>(ui: &mut Ui<'_, V>) {
    ui.icon(Icon::SEARCH);
    ui.icon(*PROBE).size(20.).color(theme::WARNING);
    ui.button("Save").leading_icon(Icon::SAVE);
    ui.icon_button(Icon::X, "Close"); // the name is for screen readers
}
```

An icon has one color, that of a text. Make each own icon once, because the list of icons only grows. For a picture
in several colors, use an [image](images.md).
