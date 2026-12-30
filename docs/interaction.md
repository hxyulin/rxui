# Interaction

Every element can have listeners. A listener gets the view as `this`, and `cx` to act. In a row of a list, the row is
the second argument.

## The pointer

```rust
use rxui::*;

struct Pad {
    place: Value<[f32; 2]>,
    is_near: Value<bool>,
}

impl View for Pad {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.stack()
            .width(200.)
            .height(200.)
            .cursor(Cursor::Crosshair)
            .on_pointer_down(|this, e, cx| {
                cx.capture_pointer();
                this.place.set(e.local);
            })
            .on_pointer_move(|this, e, _| {
                if e.drag.is_some() {
                    this.place.set(e.local);
                }
            })
            .on_hover(|this, is_over, _| this.is_near.set(is_over))
            .show(|ui| {
                ui.block()
                    .width(8.)
                    .height(8.)
                    .background(theme::ACCENT)
                    .pointer_events(false)
                    .bind_translate(|this| this.place.get());
            });
    }
}
```

| Listener | Runs |
| --- | --- |
| `on_click`, `on_double_click` | After a press and a release on the element, or after its keys |
| `on_context_menu` | After the second button, or the key for menus |
| `on_pointer_down`, `on_pointer_move`, `on_pointer_up` | `position` is in the window, and `local` is in the element. `cx.element_rect()` is the place of the element in the window |
| `on_hover` | When the pointer comes and goes |
| `on_wheel` | For each step of a wheel or a touchpad |
| `on_pinch`, `on_pinch_capture` | A magnification gesture at the pointer |

- **Events go from the inside outwards.** `cx.stop_propagation()` ends this. `cx.prevent_default()` stops what RXUI
  itself would do.
- **A click on a button does not reach the row around it.** The same is true for all controls.
- **`cx.capture_pointer()`** sends all events to this element until the release, also outside of it.
  When the system interrupts a press, `on_pointer_up` receives `e.is_cancelled == true`.
  Restore the original value in that case. Commit the edit only on a normal release.
- **`pointer_events(false)`** lets the pointer go through an element.
- `disabled(..)` takes all input from an element and its content, and makes it paler. `inert(..)` does the same
  without the look.
- `tooltip("..")` shows a text after a short time. `ui.hover_card(..)` shows content for the element before it.

## Pinch to zoom

A pinch reaches the elements under the pointer. `event.position` is in logical pixels from the top left of
the window. Apply each `event.delta` once. For example, a delta of 0.25 increases the current scale by 25%.

```rust,ignore
ui.block().on_pinch(|this, event, cx| {
    this.scale.update(|scale| *scale = (*scale * (1. + event.delta)).clamp(0.1, 10.));
    cx.prevent_default();
});
```

macOS reports `PinchPhase::Began`, `Changed`, `Ended` and `Cancelled`. An embedded host can call
`pointer_moved` and then `pinch(phase, delta)`. WebCanvas receives Ctrl+wheel as `Changed` alone.
Call `cx.prevent_default()` when the view handles zoom so the browser leaves the page scale alone.

## The focus and keys

`pressable()` makes a button out of any container: it takes part in Tab, and Enter and Space click it. `focusable(true)`
only makes it take part in Tab. `tab_stop(false)` leaves an element out of Tab, and a click still gives it the focus.

```rust
use rxui::*;

struct Search {
    query: Value<String>,
    input: ElementRef,
}

impl View for Search {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(|this, cx| cx.focus(&this.input));
        ui.column()
            .on_shortcut(Key::Char('f').with_command(), |this, cx| cx.focus(&this.input))
            .on_key(|this, e, _| {
                if e.key == Key::Escape {
                    this.query.set(String::new());
                }
            })
            .show(|ui| {
                ui.text_input(&self.query).reference(&self.input);
            });
    }
}
```

The order of a key:

1. `on_key_capture`, from the outermost element inwards.
2. `on_key` of the element with the focus.
3. The control with the focus itself, such as an input that writes a letter.
4. `on_key`, shortcuts and commands of the elements around it, from the inside outwards.
5. What is left: Tab, Escape, and Enter for the default button of a dialog.

So a page with the shortcut `d` does not react while the user types in an input. `with_command()` means Command
on macOS and Control elsewhere.

**Without a focus,** a key goes only to the outermost element of the window. So put shortcuts of a page on its
outermost element. If a view has several elements at its top, only the first one gets keys. A
[menu bar](controls.md#the-menu-bar) does not count.

## Commands

A `Command` is an action with a name and a key. Buttons and menus name it, and elements say what it does.

```rust
use rxui::*;

struct Editor {
    save: Command,
    is_changed: Value<bool>,
}

impl Editor {
    fn new() -> Self {
        Self {
            save: Command::new("Save").with_shortcut(Key::Char('s').with_command()),
            is_changed: Value::new(false),
        }
    }
}

impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .on_command_when(
                &self.save,
                |this| this.is_changed.get(),
                |this, _| this.is_changed.set(false),
            )
            .show(|ui| {
                ui.button("Save").command(&self.save).tooltip(self.save.hint());
            });
    }
}
```

- The closest element around the focus that handles the command gets it. If its condition is false, the command is
  disabled there, and no other element gets it.
- A button with a command is disabled with it, and does not take the focus.
- `command.hint()` is the name with the key, for a tooltip. `command.shortcut()` is only the key.
- `cx.run_command(&command)` runs it from a listener.

## Popups

A popup is next to **the element before it**. It is open while its value is `true`.

```rust
use rxui::*;

struct Page {
    is_open: Value<bool>,
}

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("Details").on_click(|this, _| this.is_open.set(true));
        ui.popup(&self.is_open, |_, ui| {
            ui.column().raised().padding(12.).show(|ui| {
                ui.label("Last saved today");
            });
        })
        .side(Side::Below)
        .distance(4.);
    }
}
```

- **A popup has no look of its own.** `raised()` gives its content the background, the border and the shadow of the
  theme. It works for dialogs and hover cards too.
- Escape and a press outside set the value to `false`.
- If there is no room on its side, the popup takes the other one.
- A menu does not need this. See [Menus](controls.md#menus-and-toolbars).

## Dialogs

A dialog is open while its value is `Some`. It gets the content of the value.

```rust
use rxui::*;

#[derive(Clone, PartialEq)]
struct File {
    name: String,
}

struct Files {
    files: ListValue<File>,
    /// The file that the user wants to delete.
    question: Value<Option<File>>,
}

impl View for Files {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("Delete").on_click(|this, _| {
            this.question.set(this.files.get_at(0).map(|file| File::clone(&file)));
        });
        ui.dialog(&self.question, |_, file, ui| {
            ui.column().raised().width(320.).padding(20.).gap(16.).show(|ui| {
                ui.label(format!("Delete {}?", file.name)).text_role(TextRole::Heading);
                ui.row().gap(8.).show(|ui| {
                    ui.spacer();
                    ui.button("Cancel").on_click(|this, _| this.question.set(None));
                    ui.button("Delete").danger().default_button().on_click(|this, _| {
                        let file = this.question.take();
                        this.files.retain(|other| Some(other) != file.as_ref());
                    });
                });
            });
        })
        .backdrop(theme::SCRIM);
    }
}
```

- `controls::dialog_buttons(ui)` puts "Save" and "Cancel" in the order of the system.
- The window behind a dialog gets no input. `backdrop` covers it with a color.
- The first input gets the focus, Tab stays inside, and Enter presses the `default_button()`. After closing, the
  focus returns to where it was.
- Escape sets the value to `None`. `on_close_request` runs first, and `cx.prevent_default()` in it refuses. A press
  beside a dialog does not close it.
- If the content edits something, put an `Entity` with a copy into the value. The example
  [`settings`](../crates/rxui/examples/settings.rs) does it.

`ui.overlay(..)` shows content above the whole window without blocking it.

## Dragging

The dragged data can have any type. The target names the type that it takes.

```rust
use rxui::*;

struct Card(u32);

struct Board {
    done: Value<Vec<u32>>,
}

impl View for Board {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("Card 7").on_drag_start(|_, _, cx| {
            cx.start_drag(Card(7), |_, ui| {
                ui.label("Card 7");
            });
        });
        ui.column()
            .height(200.)
            .on_drop(|this, e: &DragEvent<Card>, _| this.done.update(|done| done.push(e.payload.0)))
            .show(|ui| {
                ui.text(|this, out| write!(out, "{} done", this.done.with(Vec::len)));
            });
    }
}
```

- `on_drag_over` and `on_drag_leave` show where a drop is possible. `cx.prevent_default()` in `on_drag_over` refuses.
- On macOS, X11 and Wayland, handle `DragEvent<Files>` and read `e.payload.paths`.
  On Wayland, RXUI accepts copy offers with `text/uri-list`. It skips remote URLs and malformed entries.
  The list must arrive within five seconds and fit in 1 MiB. A browser cannot supply local paths.
- Nothing can be dragged out into another application.
- A drag needs a pointer. Offer the same change in a menu too.

## Games and remote control

| Call | Meaning |
| --- | --- |
| `on_raw_key` | The place of a key on the keyboard, its press and its release |
| `window.lock_pointer()`, `on_raw_motion` | The motion of the mouse without a pointer |
| `on_window` | Changes of the focus, the lock and fullscreen |

If a window loses the focus or a listener panics, RXUI releases all held keys and gives the pointer back. RXUI
has no key that ends the lock, so the application needs one. The example [`hud`](../crates/rxui/examples/hud.rs) uses
Escape.
