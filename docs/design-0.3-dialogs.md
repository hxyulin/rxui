# RXUI 0.3 dialogs, keys and tests

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-core`.

Two trial applications found gaps in controls and state. Two of them wrote wrong data: an edit went
into another item, and Enter on a "Discard" button wrote the changes first. This page has a rule for
each gap, and the ways that were not chosen.

## Content for one item

```rust,ignore
ui.switch(&self.mode, |this, mode, ui| ...);
ui.switch_by(&self.open, |open| open.as_ref().map(|p| p.id), |this, open, ui| ...);
```

The content belongs to a **key**. Another key gives new elements, without the focus, the caret, the
scroll offset and what `ui.keep` kept. `on_unmount` runs for the old content and `on_mount` for the
new one.

- `switch` uses the whole value as the key, so the value needs `Clone + PartialEq`. RXUI
  keeps a copy and compares it. It cannot keep the wrong elements.
- `switch_by` takes a function for the key. It is for values that change while the user works in the
  content, and for large ones. The key needs `PartialEq`. Another variant is always another key.

A mistake with the key is now visible: a key that changes too often takes the focus away. Before, a
mistake wrote into the wrong item without a sign.

| Not chosen | Why |
| --- | --- |
| `switch` stays as it was, beside `switch_by` | The short name would stay the dangerous one |
| `switch` always takes a key | `switch(&mode, \|m\| *m, ...)` repeats itself for each plain enum |
| `switch` compares hashes | Two documents with the same hash would share their state |
| Each change of the value counts as another item | A part around it that runs again could not tell a change from a repeat |

## What a value can be

`switch`, `switch_by`, `popup` and `dialog` take a reference to a `Value` or a `Derived`, for example
`&self.mode` or `&self.mode.derive(f)`. `when` and the properties can also use a function of the view;
see [reactions](design-0.3-reactions.md#computed-properties).

`popup` and `dialog` also close themselves, and only a `Value` can be written. With the others,
`on_close_request` has to do it. Without it, Escape and a press outside go on to what is below.

## Dialogs

```rust,ignore
ui.dialog(&self.review, |this, review, ui| {
    ui.column().width(560.).background(PANEL).show(|ui| {
        ui.button("Cancel").on_click(|this, _| this.review.set(None));
        ui.button("Write all").default_button().on_click(|this, _| this.write());
    });
})
.on_close_request(|this, cx| {
    if this.is_writing() {
        cx.prevent_default();
    }
});
```

A dialog is open while its value is `Some`. Its item has a key like the one of `switch`, and there is
`dialog_by`. It covers the window with a color, `backdrop`, and its content is in the middle.

**It is modal.**

- The pointer and the wheel reach nothing behind it.
- Its events end at `ui.dialog(...)`, which can have listeners such as `on_key`. The elements around
  that place get none. So a shortcut or an Enter of the page behind does not run, and a click in the
  dialog is not a click on the row that opened it. A popup is different: its events go on.
- An element around it that is disabled does not disable the dialog.

**Closing.** Escape asks the popup or dialog in front. `on_close_request` runs first, and
`cx.prevent_default()` refuses. Otherwise the value becomes `None`. Code that sets the value itself is
not asked. A press on the backdrop does nothing, because it would lose what was typed.

**Focus.**

1. What `on_mount` focuses gets the focus. If it focuses nothing, the first input does. Without an
   input, the dialog itself has it: Enter then means the default button, and Tab goes to the first
   element.
2. Tab stays inside. If the focused element goes away, rule 1 applies again without `on_mount`.
3. `cx.focus` for an element behind an open dialog waits, and the element gets the focus when the
   dialog closes. If the same listener closes the dialog, it gets the focus at once.
4. After closing, the focus returns to where it was. If that was in a menu that is gone, it returns
   to what had the focus before the menu. If the element is gone, the closest element around it that
   can have the focus gets it.

**More than one.** A dialog opens above all others, wherever it was written. A popup is above the
dialog that contains it, but below each dialog that does not. If a dialog goes, all that was opened
inside it goes too.

| Not chosen | Why |
| --- | --- |
| A popup without an anchor | The page behind would stay usable, and keys would go on to it |
| `on_close_request` returns a `bool` | Other listeners refuse with `cx.prevent_default()` |
| The listener has to close the dialog itself | The usual dialog would need a listener that only does this |
| The first button gets the focus | Enter would press "Cancel" or "Delete", whichever comes first |
| A press on the backdrop closes | It loses what was typed |

### Buttons in the order of the system

```rust,ignore
dialog_buttons().show(ui, |ui, role| match role {
    DialogButtonRole::Affirmative => { ui.button("Save").primary().default_button().on_click(..); }
    DialogButtonRole::Alternative => { ui.button("Don't save").on_click(..); }
    DialogButtonRole::Cancel => { ui.button("Cancel").on_click(..); }
});
```

macOS and GNOME have "Don't save", "Cancel", "Save" from the left. Windows and KDE have "Save", "Don't save", "Cancel".
The function writes the buttons of each role, and the control calls it in the order of the system. A role can have no
button or several ones. On Linux, `XDG_CURRENT_DESKTOP` tells KDE. A browser does not tell the system, so it has the
order of macOS. `.order(..)` chooses one.

It is a function and not a list of texts. So a button has all that `ui.button` has, such as `danger()` or
`bind_disabled`.

## Overlays

```rust,ignore
ui.overlay(|this, ui| { ui.label(&this.message); })
    .align_self(Align::End, Align::Start)
    .margin(16.);
```

An overlay shows content above everything else in the window, also above popups and dialogs that open later. Toasts are
one. It can be written anywhere in a view, and takes no room there.

- `align_self` places it in the window, and `margin` is its distance to the edges.
- The window stays usable around it, and a press on it closes no popup.
- Tab reaches it after the other elements. A dialog keeps the focus, so above one only the pointer and assistive
  technology use it.

## The order of keys

One rule holds for all controls: **the control with the focus uses its keys before the elements
around it get them.**

1. `on_key_capture`, from the outermost element inwards.
2. `on_key` of the focused element itself.
3. The control, if the key means something to it.
4. `on_key` of the elements around it, from the inside outwards.
5. What is left: Up and Down in an input, Tab, Escape, and Enter for the default button.

`cx.prevent_default()` ends this at any step. A key that step 3 used reaches no element of step 4.

| Control | Keys of step 3 |
| --- | --- |
| Button, and an element with `.pressable()` | Enter and Space |
| The same with the role of a checkbox, a switch or a radio button | Space |
| Input | Text, Backspace, Delete, Left, Right, Home, End, and the shortcuts for the clipboard and "select all". Enter, if it has `on_submit` |

- `on_submit` runs for Enter in an input. Without it, Enter goes on.
- `default_button()` marks the button that Enter presses if nothing in the dialog used the key. It
  does nothing outside of a dialog, or while it is disabled.
- A held key presses a button only once. So the Enter that opens a dialog does not accept it.
- Up and Down come late, because a list around a filter often wants them.
- An element around an input that needs its keys uses `on_key_capture`.

| Not chosen | Why |
| --- | --- |
| Only buttons go first | A page with the shortcut `d` would delete a row while the user types |
| Containers get the key too, with a mark that it was used | Each listener would have to look at the mark |
| A default button for the whole window | Enter anywhere in the window would press it |

## Rows of different kinds

```rust,ignore
ui.list(&self.items, 28., |ui| {
    ui.variant(|item| matches!(item, Item::Group(_)), |ui| {
        ui.text(|_, item, out| out.push(item.name()));
    });
    // The other rows.
    ui.row().show(|ui| ...);
});
```

`ui.variant(condition, template)` records one more template. A row uses the first variant whose
condition is true, or else what was written after them. The condition gets only the data of the row.
If the data changes to another variant, the row gets new elements.

A list without variants has one template and stores nothing more for each row.

| Not chosen | Why |
| --- | --- |
| `ui.when` for each kind in one template | Each row would have the elements and conditions of all kinds |
| A function that gives a number, and a template for each | The numbers have no meaning, and a missing one shows only when a row needs it |
| The template gets the content of its variant instead of the row | Each binding would need a second function around it |

## Properties

- `font_size`, `line_height`, `radius` and `border` take values, like `width`.
- `line_height` is a factor of the font size. The default is 10/7, which gives 20 for a size of 14. The
  result is a whole number of logical pixels, so that rows of text have equal distances.
- `text_align` works for labels, buttons and inputs. In wrapped text it applies to each line. In an
  input it applies while the text is shorter than the input.
- A row in `each` or `list` computes them from its data with `bind_font_size` and so on.

## Tests

```rust,ignore
let mut t = TestUi::new(Page::new(), [800., 600.]);
t.click("Review…");
t.key(Key::Enter);
assert!(t.find("Write all").is_disabled);
t.click(Find::role(Role::TextInput).inside(Role::Dialog));
t.write("4.1");
t.advance(Duration::from_millis(500));
assert_eq!(t.read(|page| page.value.get()), "4.1");
```

`TestUi` holds a view in a window without a screen. It is part of the crate, so applications use it.

- It finds what is visible: by text, by the placeholder of an input, by role, by key or by
  `ElementRef`.
- `find` and `click` panic if nothing or more than one element fits, and list what is there.
- `click` goes to the middle of the visible part. It panics if something else would get the click,
  such as a dialog above it.
- `write` types like a keyboard, so key listeners see each letter.
- Each action ends with the frames that follow from it.
- Texts have a fixed width per letter. `TestUi::with_engine` takes another engine.
- `open` and `close` add and remove windows, and `switch_to` says which one the other calls mean. So a
  test can move a panel between windows. Each action ends with the frames of all windows.
- `requested()` shows what the application asked the window system for, and `window_event` answers. See
  [host input](design-0.3-host-input.md#tests-of-an-application).
- `warnings()` gives what the checks of debug builds found, with the place in the code. A test can end
  with `assert_eq!(t.warnings(), [])`. In release builds, the list is empty.

From 0.2 it keeps the finite number of frames until rest, the reading of the view, and finding by key.
New are strict finding, texts and roles, because 0.2 took the first of several elements.

## What the trial showed

- The two mistakes are tests in `src/tests/traps.rs`. They fail without these rules.
- One dashboard moved to `ui.dialog_by`, `on_submit`, `ui.variant` and `TestUi`. Its invisible anchor
  and the code that moved the focus are gone. Its helpers for tests went from 233 to 69 lines.
- The dashboard closed its dialog while it still wrote. `on_close_request` now refuses that.
- Strict finding needed one change in 11 tests: "Close" was in the dialog and also behind it.
- Side by side with the version before, creating 25,600 rows costs 0.7 % more instructions, and 100
  rows 1.5 % more. A frame that changes the text of all labels costs 0.6 to 1.1 % more, about 13
  instructions for each text. A change of one value costs the same.

Limits:

- A popup does not take the focus by itself. Tab then goes on in the page, not into the popup. A menu
  for the keyboard asks for the focus in `on_mount`.
- A dialog that is written inside a popup goes when the popup closes. Write it beside the popup.
- A box with `focusable(true)` and `on_click` does not react to Space or Enter. Use a button.
- `TestUi` finds the whole text of a label, also where the screen shows an ellipsis.
- A window without room for a dialog cuts it. A long dialog needs a scroll area of its own.
