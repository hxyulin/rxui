# Accessibility

RXUI tells screen readers about labels, buttons, inputs, lists, popups, dialogs and the ready-made controls without
any code. An application adds what RXUI cannot know:

- names for icons, pictures and lists,
- roles and states of its own controls,
- the parts of a drawing.

```rust
use rxui::*;

struct Player {
    is_muted: Value<bool>,
    songs: ListValue<String>,
    note: Value<String>,
}

impl View for Player {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.icon_button(Icon::X, "Close");
        ui.row()
            .pressable()
            .on_click(|this, _| this.is_muted.toggle())
            .accessibility_role(Role::Switch)
            .bind_accessibility_checked(|this| this.is_muted.get())
            .show(|ui| {
                ui.label("Mute");
            });
        ui.list(&self.songs, 24., |ui| {
            ui.text(|_, song, out| out.push(song));
        })
        .height(200.)
        .accessibility_label("Songs");
        ui.label(&self.note).accessibility_live(Live::Polite);
    }
}
```

| Property | Meaning |
| --- | --- |
| `accessibility_role(Role::Switch)` | What it is. The keys follow the role: Space switches, and Enter does not |
| `accessibility_label(..)`, `accessibility_description(..)` | Its name, and more about it |
| `accessibility_value(..)`, `accessibility_number(value, [min, max], step)` | Its value |
| `accessibility_checked`, `_selected`, `_expanded`, `_invalid`, `_hidden` | Its state |
| `accessibility_live(Live::Polite)` | A screen reader says the text when it changes. It belongs to the label itself |
| `accessibility_items(..)` | The parts of a [drawing](drawing.md#clicks) |
| `on_text(..)`, `text_context(..)` | The lines, the caret and the selection of [an editor](editors.md) |

**Names that RXUI finds.** A button has the name of its text, and a container with `on_click` that of the labels in
it. An input has the name of the label directly before it, or of its [field](controls.md#fields). An image without a
label counts as decoration.

**Keys.** Everything that the pointer can do needs a way with keys. Use `pressable()` for what can be clicked, and
offer a menu for what can be dragged.

## Tests

`t.unnamed()` lists visible elements that need a name and have none:

```rust
use rxui::*;

struct Page;

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.icon_button(Icon::X, "Close");
    }
}

let mut t = TestUi::new(Page, [200., 100.]);
t.click((Role::Button, "Close"));
assert_eq!(t.unnamed(), []);
```

### Check Linux accessibility through AT-SPI

This test starts a virtual KWin session and a private accessibility bus. It finds the counter by
process ID, activates More and Less through AT-SPI, and checks the value after each action.
It needs KWin, D-Bus, `gdbus`, AT-SPI 2 and Python with PyGObject and the AT-SPI bindings.
Set `AT_SPI_LIBEXECDIR` if the AT-SPI daemons live outside `/usr/lib`.

```sh
cargo build -p rxui --example counter
sh crates/rxui/tests/atspi.sh
```

## Limits

- The tests read the tree as a screen reader does. A person has used VoiceOver only for a short time, and no
  other screen reader yet.
- On macOS, VoiceOver does not hear the number of rows and the place of a row.
- On macOS and Linux, a screen reader does not hear whether something is expanded.
- Assistive technology does not learn of selected text in labels.
