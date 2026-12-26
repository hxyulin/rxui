# Layout

Containers place their children. Sizes and positions are in logical pixels.

| Container | Places its children |
| --- | --- |
| `ui.row()` | Side by side |
| `ui.column()` | Below each other |
| `ui.wrap()` | Side by side, in as many lines as they need, such as tags |
| `ui.grid(3)` | Three equal columns in row order. Each row is as high as its tallest child |
| `ui.divider()` | A horizontal line. Use `.width(1.).fill_height()` for a vertical one |
| `ui.stack()` | Above each other |
| `ui.scroll()` | Below each other, and scrolls |
| `ui.scaled([w, h])` | As a picture of a fixed size that is scaled to the space |

```rust
use rxui::*;

struct Editor {
    name: Value<String>,
    text: Value<String>,
}

impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(16.).gap(12.).show(|ui| {
            ui.row().gap(8.).align(Align::Center).show(|ui| {
                ui.label("Name");
                ui.text_input(&self.name).fill_width();
            });
            ui.text_area(&self.text).fill_height();
            ui.row().gap(8.).show(|ui| {
                ui.spacer();
                ui.button("Cancel");
                ui.button("Save").primary();
            });
        });
    }
}
```

## The size of an element

1. Text, buttons and icons are as large as their content.
2. A container is as large as its content along its direction. A column in a column takes the whole width, and a row
   in a row takes the whole height.
3. `fill_width()` and `fill_height()` take the space that is left. Several of them share it, and
   `fill_width_weight(2.)` takes two shares. `fill()` does both.
4. `width(..)` and `height(..)` set a fixed size. `min_width`, `max_width`, `min_height` and `max_height` limit it.

| You want | Write |
| --- | --- |
| Children that keep their own width in a column | `align(Align::Start)` at the column |
| One child in the middle of a column | `align_self(Align::Center, Align::Start)` at the child |
| Texts of different sizes on one line | `align_baseline()` at the row |
| Space between two groups | `ui.spacer()` between them, or `justify(Justify::SpaceBetween)` |
| A part of the space | `width_fraction(0.3)` |
| An element that shrinks if there is less room | `shrink_width()` |
| An element that takes the space up to a limit | `fill_width().max_width(300.)` |
| A text at the right end of a column | `align_self(Align::End, Align::Start)`. `text_align` needs a text with a width |

**The two directions.** In a row, `align` is the place across, from top to bottom, and `justify` is the place
along. In a column, it is the other way round.

**Padding, margin and border.** `padding` is the space inside of an element, and `margin` the space outside. A border
takes no space. A child covers it, unless there is padding.

**A view** has the size of its outermost element. Give that element `fill()` if the view should fill the window.

## Above each other

```rust
use rxui::*;

fn avatar<V: 'static>(ui: &mut Ui<'_, V>, count: &Derived<String>) {
    ui.stack().width(48.).height(48.).show(|ui| {
        ui.block()
            .fill()
            .radius(24.)
            .background(theme::ACCENT);
        ui.label(count).align_self(Align::End, Align::Start);
        ui.icon(Icon::CIRCLE_CHECK).offset([32., 32.]);
    });
}
```

`align_self(x, y)` places a child of a stack at an edge or in the middle. `offset([x, y])` moves it from there. Both
take part in the layout. `translate([x, y])` only moves the picture of an element, works everywhere, and
is cheap in an [animation](animation.md).

Content of `ui.when`, `ui.part` and `ui.view` is a group. To place it in a stack, put it into a container with
`align_self`.

## Grids

`ui.grid(3).fill_width().gap_x(12.).gap_y(8.)` makes three equal columns, including on a short last row.
Only the space left after padding and gaps is divided. Use `fill_width()` on an item to fill its cell.
Without a width limit the widest item sets the column width. A count of zero gives one column.
Use `ui.wrap()` when the number of items per row should depend on their widths.

## Scrolling

`ui.scroll()` is a column that scrolls. It needs a limit for its height: `fill_height()`, a height, or a container
that gives it one.

Its children have no end to fill in the direction in which it scrolls. A child with `fill_height()` is as high as its
content there, and debug builds warn about it.

```rust
use rxui::*;

struct Log {
    text: Value<String>,
    place: ScrollHandle,
}

impl View for Log {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().show(|ui| {
            ui.scroll()
                .scroll_handle(&self.place)
                .stay_at_end(true)
                .fill_height()
                .show(|ui| {
                    ui.label(&self.text).wrap();
                });
            ui.button("Newest")
                .bind_disabled(|this| this.place.is_at_end())
                .on_click(|this, _| this.place.scroll_to_end());
        });
    }
}
```

| Call | Meaning |
| --- | --- |
| `axes(ScrollAxes::Both)` | Scrolls sideways too |
| `bars(ScrollBars::Always)` | Bars that are always visible, with a place of their own. The default is thin bars above the content |
| `scroll_handle(&handle)` | Reads and sets the offset |
| `stay_at_end(true)` | New content at the end stays visible while the end is visible |
| `cx.reveal(&element_ref)` | Scrolls until this element is visible |

Inside of the area, there is no limit for the height. So `fill_height()` gives a child nothing. To give children a share
of the visible height, put `ui.sized` around the area and set their heights.

The first step of a wheel gesture chooses the area that moves. The gesture stays there until it ends, also at the end
of the area. For many rows, use `ui.list`, see [Lists](lists.md).

## Content that depends on the space

`ui.window_size()` is the size of the window. Read it in a function, such as that of `ui.part`, which then follows it.
`ui.sized` gives the space at its place:

```rust
use rxui::*;

fn panel<V: 'static>(ui: &mut Ui<'_, V>) {
    ui.sized(|_, [width, _], ui| match width < 400. {
        true => {
            ui.label("Narrow");
        }
        false => {
            ui.label("A page with room for a second column");
        }
    })
    .fill_width();
}
```

Its function runs again with each new size. The size must not depend on the content, or RXUI logs an error and
stops the repetition.
