# Text

| Call | For |
| --- | --- |
| `ui.label("Name")`, `ui.label(&self.name)` | A text that you have, or a value with one |
| `ui.text(\|this, out\| ..)` | A text that you write, with numbers or several styles |

```rust
use rxui::*;

struct Report {
    count: Value<usize>,
    path: Value<String>,
}

const OPEN: u32 = 0;

impl View for Report {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("Report").text_role(TextRole::Heading);
        ui.text(|this, out| {
            out.push("Saved ")?;
            write!(out.bold(), "{} files", this.count.get())?;
            out.push(" to ")?;
            out.monospace().push(&this.path.get())?;
            out.push(". ")?;
            out.link(OPEN).push("Open the folder")
        })
        .wrap()
        .on_link(|this, link, cx| {
            if link == OPEN {
                cx.reveal_file(this.path.get());
            }
        });
    }
}
```

Combine `bold`, `italic`, `monospace`, `underline`, `strikethrough`, `color`, `link`, `font_weight` and `font_scale`.
For example, `out.font_scale(1.5).font_weight(575).push("Heading")` uses 24 px letters in a 16 px text.
Variable fonts can supply intermediate weights. Static fonts use the closest available face in the family.
Canvas lines grow to fit larger letters. For paragraphs, set a line height that fits the largest span.
All parts of a text have the same size.

## Properties

| Property | Meaning |
| --- | --- |
| `text_role(TextRole::Heading)` | The size and weight of a heading. Screen readers hear a heading too |
| `font_size(n)`, `font_weight(700)`, `italic()`, `monospace()` | |
| `color(color)` | Of this text. A color on a container does not reach the texts inside |
| `tabular()` | Digits of the same width, for numbers that change |
| `wrap()` | Breaks lines at the width of the text. Without it, a text has one line, also if it contains `\n` |
| `max_lines(3)` | Of a label: breaks lines, and ends the last one with an ellipsis if there is more |
| `ellipsis(Ellipsis::Middle)` | Of a label: where the ellipsis is. `Start` and `Middle` suit paths |
| `text_align(Align::End)` | In a text that is wider than its content |
| `selectable()` | The user can select and copy. On a container, one selection goes through all labels in it |

A text without `wrap()` ends with an ellipsis if there is not enough room.

## Inputs

```rust
use rxui::*;

struct Account {
    name: Value<String>,
    password: Value<String>,
    port: Value<String>,
    notes: Value<String>,
}

impl View for Account {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().gap(8.).show(|ui| {
            ui.text_input(&self.name).placeholder("Name");
            ui.text_input(&self.password).placeholder("Password").password();
            ui.text_input(&self.port)
                .placeholder("Port")
                .on_propose(|this, text, _| {
                    if text.chars().all(|c| c.is_ascii_digit()) {
                        this.port.set(text);
                    }
                });
            ui.text_area(&self.notes).min_lines(4).max_lines(12);
        });
    }
}
```

- **An input writes into its value.** With `on_propose`, it gives each edit to the listener, and shows only what the
  listener sets.
- **`on_submit`** runs for Enter in an input. In a text area, it runs for Command or Control with Enter, and
  `submit_with_enter()` changes this for a chat.
- **`selected_range(&value)`** reads and sets the selection, in bytes of the text.
- Each input has undo and redo for 128 steps. If the application sets another text, the steps end.
- A text area suits notes up to about 1 MB. Each edit copies its whole text. For code and long documents, write
  [an editor of your own](editors.md).
- An input shows no icon. Put one beside it in a row.
- An input has one style. For several styles, write [an editor of your own](editors.md).

To name an input, use a label directly before it or a [field](controls.md#fields).

## Fonts

RXUI uses the fonts of the system. An application can bring its own:

```rust,ignore
App::new("org.example.editor")
    .font(include_bytes!("Inter.ttf"))
    .font(include_bytes!("JetBrainsMono.ttf"))
    .font_family(FontFamily::SANS_SERIF, ["Inter"])
    .font_family(FontFamily::MONOSPACE, ["JetBrains Mono"])
    .run(|cx| { /* .. */ })
```

- The first `font` turns the installed fonts off, so the text looks the same on each computer.
  `system_fonts(true)` turns them on again.
- `font_family` takes several names, and the first font that exists counts.
- `const BRAND: FontFamily = FontFamily::own(0);` names a family of the application, for `.font_family(BRAND)` at a
  text.
- `cx.add_font(bytes)` adds a font while the application runs.
