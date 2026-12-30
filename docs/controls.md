# Controls

Buttons and inputs are methods of `ui`. The other ready-made controls are in `rxui::controls`, and `ui.add` shows
them. The example [`gallery`](../crates/rxui/examples/gallery) shows all of them.

![The gallery](images/gallery-controls-light.png)

```rust
use rxui::{controls::*, *};

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    Degrees,
    Radians,
}

struct Settings {
    wraps: Value<bool>,
    gain: Value<f32>,
    unit: Value<Unit>,
    is_locked: Value<bool>,
}

impl View for Settings {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(16.).gap(12.).align(Align::Start).show(|ui| {
            ui.add(checkbox(&self.wraps, "Wrap long lines"));
            ui.add(slider(&self.gain).range(0., 1.).step(0.05))
                .width(200.)
                .accessibility_label("Gain")
                .disabled(&self.is_locked);
            ui.add(
                segmented(&self.unit)
                    .option(Unit::Degrees, "Degrees")
                    .option(Unit::Radians, "Radians"),
            );
            ui.button("Reset").on_click(|this, _| this.gain.set(0.5));
        });
    }
}
```

**A control has no value of its own.** It shows a value of the application, and writes to it. The functions of the
control come first, and then `ui.add` gives the builder of its outermost element. There you set the width, the
margin, `disabled`, a tooltip and other properties.

## The ready-made controls

| Control | Call |
| --- | --- |
| Button | `ui.button("Save")`, with `primary()`, `quiet()` or `danger()`. `ui.icon_button(Icon::X, "Close")` |
| Input | `ui.text_input(&name)`, `ui.text_area(&text)`, see [Text](text.md#inputs) |
| Checkbox, switch | `checkbox(&is_on, "Wrap")`, `switch(&is_on, "Wi-Fi")`. With a `Value<Checked>`, a checkbox can be mixed |
| Choice of a few | `radio(&unit).option(..)`, `segmented(&unit).option(..)`. For options from data, `.options(all)`, also of a `select` |
| Choice of many | `select(&size).option(..)`, `combobox(&items, \|item\| item.name.clone()).on_choose(..)` |
| Number | `slider(&gain).range(0., 1.)`, `number_field(&size).range(6., 72.)` |
| Tabs | `tabs(&page).tab(Page::Log, "Log")`, or `.tabs(all)`. The content is `ui.switch(&page, ..)` below it |
| Disclosure | `disclosure(&is_open, "Advanced")`. The content is `ui.when(..)` below it |
| Split | `split_row(&position, ui.content(..), ui.content(..)).min(120., 240.)`, `split_column(..)` |
| Field | `field("Name").help("..").error(&mistake).show(ui, \|ui\| ..)` |
| Message | `callout(Tone::Danger, "..").action("Retry", ui, \|this, cx\| ..)`, `toasts(&list)` |
| Progress | `progress(&part)` from 0 to 1, `indeterminate_progress()` without a number, `spinner()` |
| Menu, toolbar | `menu_bar()`, `menu(&is_open, &file)`, `context_menu(&at, &file)`, `toolbar(\|bar\| ..)` |
| Table, tree | See [Lists](lists.md#tables) |
| Dock | See [Docking](docking.md) |

A floating-point `number_field` keeps fractions by default. The arrow keys still move by one.
Use `.decimals(2)` to display and round to two decimal places. With an explicit `.step(0.25)`,
the field infers the precision from the step and the range limits unless you set it yourself.

## Resizing panes

In 0.3.0-rc.2, add `.reset_to(SplitPosition::Fraction(0.5))`
to a two-pane split to let users restore equal sizes with a double-click or Enter.

For a scrolling stack, put a `splitter(SplitAxis::Rows, ...)` between each pair of rows.
Use `SplitAxis::Columns` for side-by-side panes. Give each divider a stable key with
`ui.add_keyed` and an accessibility label. Bind the pane sizes to the layout you store.

Save the original sizes on `SplitEvent::Begin`. Each `Drag` gives the total distance from
that starting point. To keep the total height fixed, add the distance to the first row
and subtract it from the next. Clamp the distance so both rows keep their minimum height.
For a stack that can grow, resize just the first row.

Arrow keys send incremental `Nudge` events. Save the starting sizes on the first nudge.
Record one undo step on `End` if anything changed. Restore the saved sizes on `Cancel`.
A double-click or Enter sends `Reset`.

## Buttons with custom content

In 0.3.0-rc.2, use `row_button` for an action with an icon,
a second line of text or a keyboard hint. Give it an accessible name. Keep its children
noninteractive so a click anywhere in the row runs the same action.

```rust
use rxui::*;

struct Recorder(Value<bool>);
impl View for Recorder {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .roving_focus()
            .accessibility_role(Role::Toolbar)
            .accessibility_label("Capture")
            .show(|ui| {
                ui.row_button("Record")
                    .on_click(|this, _| this.0.set(true))
                    .show(|ui| {
                        ui.label("Record");
                        ui.spacer();
                        ui.label("All channels");
                    });
                ui.button("Stop")
                    .bind_disabled(|this| !this.0.get())
                    .on_click(|this, _| this.0.set(false));
            });
    }
}
```

With `roving_focus()`, Tab enters the group once and returns to the last focused button.
Use Up and Down in a column or Left and Right in a row. The arrows wrap. Home and End
reach the first and last buttons. Enter and Space activate the focused button.
The group includes buttons and `pressable()` elements directly inside it. Disabled items and
`tab_stop(false)` are skipped. Inputs keep their own keys and Tab stops.

## Deciding about a change

With `on_propose`, a control does not write. It gives the wish to a listener, and the application sets the value or
leaves it:

```rust
use rxui::{controls::*, *};

struct Sharing {
    is_shared: Value<bool>,
    question: Value<Option<()>>,
}

impl View for Sharing {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(
            switch(&self.is_shared, "Share").on_propose(ui, |this, wants, _| match wants {
                true => this.question.set(Some(())),
                false => this.is_shared.set(false),
            }),
        );
    }
}
```

- **The listener of a control takes `ui` first.** A control does not know its view, and `ui` tells the compiler what
  `this` is. In a listener or a task, `cx` does the same.
- **`on_commit`** runs once at the end of a drag or after a key. Use it to store a value or to add a step for undo.
- To only react to a change, use [`cx.on_change`](state.md#reactions).
- A control can also show a `Derived`. It then needs `on_propose`, because nobody can write a derived value.

## Fields

Use `ui.text_input(&search).leading_icon(Icon::SEARCH).placeholder("Search")` for a search field.
The leading and trailing icons stay in place as the text scrolls. They are decorative.
Use a separate named button for an action such as clearing a field.

A `field` puts a label, a help text and a mistake around an input. A screen reader reads them with the input.

```rust
use rxui::{controls::*, *};

struct Form {
    port: Value<String>,
    mistake: Derived<Option<&'static str>>,
}

impl Form {
    fn new() -> Self {
        let port = Value::new("8080".to_string());
        let mistake = port.derive(|port| match port.parse::<u16>() {
            Ok(_) => None,
            Err(_) => Some("A number from 0 to 65535"),
        });
        Self { port, mistake }
    }
}

impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        field("Port").error(&self.mistake).show(ui, |ui| {
            ui.text_input(&self.port);
        });
    }
}
```

A field names the first element of its content. If this is a row with a slider, give the slider a name of its own
with `accessibility_label`.

## Menus and toolbars

One `Menu` works in the menu bar, below a button and at the pointer. Its items name a
[command](interaction.md#commands), or have a listener.

```rust
use rxui::{controls::*, *};

struct Page {
    save: Command,
    has_grid: Value<bool>,
    menu_at: Value<Option<[f32; 2]>>,
}

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let grid = MenuItem::new("Grid").checked(&self.has_grid);
        let file = Menu::new("File")
            .item(MenuItem::command(&self.save).icon(Icon::SAVE))
            .separator()
            .item(grid.on_click(ui, |this, _| this.has_grid.toggle()));
        ui.column()
            .fill_height()
            .on_command(&self.save, |_, _| println!("saved"))
            .on_context_menu(|this, e, _| this.menu_at.set(Some(e.position)))
            .show(|ui| {
                ui.add(toolbar(|bar| {
                    bar.item(MenuItem::command(&self.save).icon(Icon::SAVE));
                    bar.separator();
                    bar.menu(file.clone());
                }));
            });
        ui.add(context_menu(&self.menu_at, &file));
    }
}
```

- `ui.add(menu(&is_open, &file))` opens next to the element before it. Write it right after its button.
- What does not fit into a toolbar goes into the menu "More".
- `toolbar(|bar| …).vertical()` stacks the buttons. Give the toolbar a height or call `fill_height()`.
  Up and Down move between items. Right opens a menu.
- An item with an icon shows only the icon in a toolbar, and its title as a tooltip. `bar.labeled_item(..)` shows
  both.

### The menu bar

`cx.set_menus(..)` sets the [menus of the application](application.md#menus). macOS shows them at the top of the
screen. On other systems, `ui.add(menu_bar())` shows them in the window, and on macOS it shows nothing. So every view
can have it at its top.

| Key | Meaning |
| --- | --- |
| Alt alone, or F10 | Goes to the bar, and back |
| Alt and a letter | Opens the menu whose title has this letter. The bar underlines the letters while Alt is held |
| Left, Right | The menu beside it |
| Down, Enter, Space | Opens a menu |
| Escape | Closes the menu, and the focus goes back |

- Each menu gets the first letter of its title that no menu before it has. A shortcut of the application with the same
  key comes first.
- A command from the bar goes to the element that had the focus before.
- Without a focus, keys and commands go to the outermost element of the view. The bar does not count as that element.
  It can be inside the element with the handlers or directly before it. If a toolbar is between them, or the bar is in
  a row with other things, put all of it into one element with the handlers.
- While a title of the bar has the focus, other keys and shortcuts go only to the bar and the elements around it. So
  the shortcut of a command works only if one of those elements handles the command, or if its menu item has a function
  of its own.
- Items of `MenuBar::app_item`, such as "Settings…", are at the end of the first menu.
- Desktop menus offer "Minimize" and "Zoom". In the window bar, "Zoom" toggles maximization.
- A browser needs Alt and F10 itself. In a page, Tab goes to the bar.

## Toasts

```rust
use rxui::{controls::*, *};

struct Page {
    toasts: ListValue<Toast>,
}

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("Save").on_click(|this, _| {
            this.toasts.push(Toast::new("Saved").tone(Tone::Success));
        });
        ui.add(toasts(&self.toasts)); // once in a window
    }
}
```

A toast goes after 5 seconds, after `.timeout(..)`, or when the user closes it.

## Own controls

A function is enough for a piece without settings. It works in each view:

```rust
use rxui::*;

fn reading<V: 'static>(ui: &mut Ui<'_, V>, name: &str, value: &Value<String>) {
    ui.row().gap(8.).show(|ui| {
        ui.label(name).color(theme::TEXT_MUTED);
        ui.label(value);
    });
}
```

A control with settings, a value and state is a struct that implements `Control`:

```rust
use rxui::*;

struct Stepper {
    value: Binding<i32>,
    name: Text,
}

fn stepper(value: impl Into<Binding<i32>>, name: impl Into<Text>) -> Stepper {
    Stepper { value: value.into(), name: name.into() }
}

impl Stepper {
    fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, i32, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.value = self.value.on_propose(ui, f);
        self
    }
}

impl<V: 'static> Control<V> for Stepper {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row().gap(8.).align(Align::Center).show(|ui| {
                ui.label(&this.name).fill_width();
                ui.icon_button(Icon::MINUS, "Less")
                    .on_click(|this, _| this.value.propose(this.value.get() - 1));
                ui.text(|this, out| write!(out, "{}", this.value.get()));
                ui.icon_button(Icon::PLUS, "More")
                    .on_click(|this, _| this.value.propose(this.value.get() + 1));
            });
        });
    }
}
```

| Part | Meaning |
| --- | --- |
| `Binding<T>` | The value. `propose(x)` writes it, or calls the listener of `on_propose` |
| `Text`, `Prop<T>` | A text or a property that can follow a value |
| `Listener<E>` | A function of the view that a control stores. `ui.listener(f)` makes it from the function of a method such as `on_propose`, and `call(event)` runs it |
| `Listens` | What such a method takes before the function: `ui` or `cx` |
| `Content` | Elements of the view, from `ui.content(..)` or [`ui.content_from(..)`](state.md#content-for-a-part-of-a-view). `ui.insert(&content)` shows them |
| `ui.keep(key, \|\| ..)` | State that the control keeps while it is shown, such as whether it is open |

Inside of `ui.control`, `this` is the struct of the control. The ready-made controls are written in the same way with
the same public API, so you can copy [one of them](../crates/rxui/src/controls) and change it.

In a loop, use `ui.add_keyed(id, control)`. The state of the control then follows the ID and not the place.
