# RXUI 0.3 controls

Part of the [0.3 design](design-0.3.md). Status: the way to write a control and the
[ready-made controls](#the-ready-made-controls) are built and tested in `crates/rxui`.

## How a control is written

```rust,ignore
ui.add(checkbox(&self.wrap, "Wrap lines"));
ui.add(slider(&self.gain).range(-12., 12.).step(0.5)).width(160.).disabled(&self.locked);
for axis in &self.axes {
    ui.add_keyed(axis.id, slider(&axis.gain));
}
```

- **A control is a struct with its settings.** A function such as `slider(...)` makes it, and methods
  change optional settings. It does not know the view.
- **`Control` is a trait with one method,** `show(self, ui)`. It creates the elements with `ui.control`,
  and `ui.keep` holds what the control remembers.
- **`ui.add(control)`** shows it and returns the builder of its first element, the outermost one. So width,
  margin, key, `disabled`, listeners and the name for assistive technology work for every control, and no
  control has to repeat them.
- **`ui.control(value, |this, ui| ...)`** creates elements whose listeners and parts get `value`, usually the
  struct of the control with what it keeps. The closure gets it too.
- **RXUI and applications use the same way.** The ready-made controls use only the public API. An
  application can copy one and change it.
- **A plain function is enough** for a piece without optional settings: `fn reading(ui, name, value)`.

```rust,ignore
pub trait Control<V: 'static> {
    fn show(self, ui: &mut Ui<'_, V>);
}
```

Labels, buttons, inputs, containers, lists and popups stay methods of `Ui`, because the core knows
them.

### The rules

- **A control has a place.** It comes from the place of the control around it and the line of `ui.add`. Keys of
  `ui.keep` belong to this place, so two selects side by side need none.
- **A key is a hash of 128 bits.** Keys often borrow, as in `.key(id.as_str())`, and to store them would mean a
  copy for each run. The start of the hash is random, so nobody can choose keys that collide. With 100,000 keys
  in one place, the chance that two share a state is about 1 to 10^28. The `Hash` of the key itself must tell
  keys apart, as a derived one does. The content of `ui.switch` and `ui.dialog` compares the item instead.
- **In a loop,** `ui.add` tells controls apart by their order. `ui.add_keyed(key, control)` lets the state follow
  the key. `.key()` after `ui.add` comes too late for that, and only names the element.
- **Mistakes are reported** once as an error with their place, and everything is still shown. A second control
  with the same key, or a second `ui.keep` with the same key and type, gets a state of its own by order. A
  control that creates no element gets an empty one.
- **What a control starts lives as long as its place:** senders, tasks and `cx.on_change` from `on_mount`. The
  struct is replaced when the part around the control runs again, and they then get the new one. A plain field
  that the control changed itself is lost then. Such state belongs into `ui.keep`.
- **What the application sets wins.** A width after `ui.add` replaces the width that the control set or bound.
  This is also true for `disabled`, so a control that disables itself does it on an element inside. Listeners
  and references add up.
- **Inserted content is a part of its own.** `ui.content(...)` makes it and `ui.insert(&slot)` shows it. It runs
  only for what it reads itself, and not when the control runs again with the same content.
- **`ui.content` follows every `cx.notify()` of its view,** because its function gets `&this` and can read any plain
  field without RXUI seeing it. `ui.content_from(select, f)` gives `f` only the result of `select`. So nothing can be
  missed, and `f` runs again only if that result differs, or a value that it reads.
- **`ui.keep`, `ui.listener` and `ui.content` take `&self`,** so they work inside of `ui.add(...)`.

The place contains the line in the source. If an edit moves a line, [hot reload](hot-reload.md) finds the control by
its order among those of the same type.

| Not chosen | Why |
| --- | --- |
| Only functions, as the design says today | A slider has eight settings. Each call would list all of them, or a struct of options |
| Each control is a typed element: `ui.slider(...)` | An application cannot add a method to `Ui` without a trait of its own. Then there are two ways |
| A view for each control | It needs an entity, and the application has to keep it |

**The close alternative** is `ui.slider(...)` for the ready-made controls, through a trait. It is
shorter and easier to find in an editor. But own controls would look different from the ready-made ones,
so this page recommends `ui.add` for all.

## Binding

A control takes `impl Into<Binding<T>>`. This is a `&Value<T>` or a `&Derived<T>`.

```rust,ignore
ui.add(checkbox(&self.wrap, "Wrap lines"));                        // writes the value
ui.add(checkbox(&self.shared, "Share")
    .on_propose(ui, |this, on, cx| this.ask_to_share(on, cx))); // only asks
```

The rule is the one of text inputs. Without `on_propose`, the control writes its value. With it, the
control only proposes, and shows its value again. A `Derived` cannot be written, so it needs `on_propose`.
Without it, a proposal is reported as an error.

`Binding` is public. `binding.get()` and `binding.propose(new)` contain the rule, so each own control follows
it. An `on_propose` runs directly after the current listener. So `get` can still have the old value after
`propose`, and **`binding.commit(&listener)`** calls a listener with the value after all answers.

Drags have two moments. `on_propose` runs for each step, and **`on_commit`** runs once at the end or after a
key. Escape during a drag proposes the value from its start and commits nothing. These two replace the
phases of 0.2, of which there were six for a slider and six for a split. A document adds one step to its
undo in `on_commit`.

To only react to a value, use `cx.on_change` of [reactions](design-0.3-reactions.md).

## Look

1. **The theme** gives colors, height, padding and radius. The [page about style](design-0.3-style.md) describes the
   names.

2. **The outermost element** takes layout and style through `ui.add(...)`.
3. **A setting,** if many applications want the difference, such as `ui.button(..).quiet()`.
4. **A copy** of the control for all else. It has 40 to 200 lines.

There are no selectors, no names for parts and no style structs for each control. With those, each
element inside of a control would become a promise.

A control reacts to hover, press and focus through styles, which run no code. The border for the focus appears
only if a key gave the focus.

## Disabled, accessibility and tests

**Disabled** comes from `disabled(&value)` on the control or on any element around it. A control needs no code
for it. It gets no input, looks paler, and Tab leaves it out.

An open popup in it closes, and so does one next to the trigger of a control. `on_close_request` still runs, but
cannot refuse. If the popup follows a derived value that nobody sets, it is hidden until the control is usable.
A dialog closes only if a control wrote it. A dialog of a view belongs to the window.

**A button with any content:** `.pressable()` on a row, column or stack. It can have the focus, and Enter and
Space click it. It keeps its look. For assistive technology it is a button, unless it has another role.

With the role of a checkbox, a switch or a radio button, only Space clicks it. Enter goes on, and presses the
default button of a dialog. The role decides, so a control needs no second setting, and a row of a list works too.

**A click ends at the control that used it.** This is the first element with a click listener that was written
inside of a control, or that is a `ui.button` or `.pressable()`. All listeners of this one element run.

- A row that selects itself no longer gets clicks on a button or a checkbox in it. Before, each of them
  needed `cx.stop_propagation()`.
- Other elements of a view with `on_click` still let a click go on.
- A button without `on_click` lets it go on too.
- `on_click_capture` runs before all this and gets each click.

**Accessibility.** A control sets the role and the state with the methods of the
[page about accessibility](design-0.3-accessibility.md):

| Control | Role and state |
| --- | --- |
| Checkbox, switch, radio | Role, `checked`, and the label inside as the name |
| Slider, number field, split | Role, number, range and step, and an action to set the number. The number field is a text input for assistive technology |
| Radio, segmented, tabs | The group has the focus and tells the active option. Each option has its role and state |
| Select, combobox, menu | Role and value. The popup next to the trigger says whether it is open. `selected` and `active` on each entry |
| Table, tree | Role, number of rows, `selected`, level and order |

`accessibility_label` after `ui.add` names the first element of the control. So a select has the trigger as its
first element and the popup beside it, without a row around both. A split and a number field have a setting
`label`, because the bar and the input are inside. A label directly before a number field names it too.

`accessibility_invalid` and `accessibility_description` after `ui.add` are for the value. So they go to the first input
inside of the control, unless its first element has a role of its own. A frame has no focus, and nobody would hear it
there. `field(..).error(..)` therefore marks the input of a number field.

**Tests** find a control by role, text or key, as a user does. `Find::role(Role::CheckBox)` needs the role that
the control sets. `t.click`, `t.key` and `t.drag(what, by)` then work for ready-made and own controls alike.

## Three controls

These are in `src/controls`. `src/tests/library.rs` of `rxui-core` tests them with pointer and keys, refusing, disabled,
rows, dialogs, small windows and a move between two windows.

**A switch** is the simple case. Its struct has a `Binding<bool>` and a label. This is it without its look:

```rust,ignore
impl<V: 'static> Control<V> for Switch {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row()
                .gap(8.)
                .pressable()
                .on_click(|this, _| this.on.propose(!this.on.get()))
                .accessibility_role(Role::Switch)
                .bind_accessibility_checked(|this| this.on.get())
                .show(|ui| {
                    ui.stack()
                        .width(28.)
                        .height(16.)
                        .bind_background(|this| match this.on.get() {
                            true => theme::ACCENT,
                            false => theme::INPUT,
                        })
                        .show(|ui| { /* the knob */ });
                    ui.label(&this.label);
                });
        });
    }
}
```

The label inside is also its name for assistive technology.

**A select** has a popup. The focus stays at the trigger, so the popup needs no key listener. `ui.keep` holds
whether it is open, the lit row, the typed letters and the task of `cx.after` that forgets them. So typing
"me" finds "Mega".

**A split** has children of the application. A drag runs one binding for each step and no content. A new size of
the window runs neither pane.

```rust,ignore
ui.add(
    split_row(
        &self.sidebar,
        ui.content(|this, ui| this.show_files(ui)),
        ui.content(|this, ui| this.show_editor(ui)),
    )
    .min(120., 240.)
    .on_commit(ui, |this, at, _| this.store(at)),
);
```

### Cost

Heap in the core for each one, from 2,000 in one window with a stand-in for text. The tool `control_cost`
measures it. The numbers on this page are from an M5 Max at `dfe152e`, with one codegen unit.

The last two columns are thousands of instructions. The last one is a frame after the value of one control
changed.

| | Bytes | Create | One change |
| --- | ---: | ---: | ---: |
| Label | 101 | 3.0 | |
| Button with a listener | 266 | 3.6 | |
| Checkbox | 1,620 | 14.2 | 15.4 |
| Switch | 1,660 | 13.9 | 18.6 |
| Disclosure | 1,173 | 10.0 | 13.5 |
| Radio, three options | 6,835 | 53 | 21.6 |
| Segmented, three options | 5,163 | 41 | 22.5 |
| Tabs, three pages | 8,487 | 90 | 18.2 |
| Select, closed, three options | 2,937 | 20.7 | 10.9 |
| Combobox, closed | 3,422 | 22.0 | 18.1 |
| Slider | 1,934 | 15.4 | 14.2 |
| Progress | 785 | 7.8 | 12.6 |
| Number field | 3,581 | 34 | 15.4 |
| Text input | 1,079 | 9.1 | 15.7 |
| Text input in a field | 1,819 | 19.4 | 15.7 |
| Callout | 884 | 13.7 | |
| Split with two labels | 4,363 | 43 | 20.4 |
| Toolbar, 10 buttons | 42,000 | 311 | 11.5 |
| Menu, closed, 10 items | 6,100 | 41 | 11.0 |
| Toasts, none | 11,100 | 55 | |
| Dock, 10 panels in 3 groups | 113,000 | 964 | 20.3 |

A change runs only the bindings of its control. A pane of a split is a part of its own. The last four are from
one control in a window of its own. The change of a dock is a title. The change of a toolbar and of an open menu is a check mark. To open the menu
costs 220 thousand instructions, and to show a toast 100.

The bytes of a checkbox are: 400 for four elements, 340 for what three of them have besides, 170 for the state
of the control, and 210 for the role and the functions for assistive technology. The rest is for one listener,
three bindings, what follows the value, and spare room in arrays that grow. Two controls of one kind never share
a state by mistake, because each place has a key of 128 bits. These keys are about 8 % of the instructions for a
new checkbox.

**A mark should change its color and not its opacity.** Each element with a changing opacity has an entry in a
table, and one change goes through the whole table. With 10,000 checkboxes in one window, a click cost 4,800
thousand instructions with an opacity, and 14.7 thousand with a color.

**It should not add or remove an icon either.** Everything after it in the scene then moves. With 2,000
checkboxes, a click cost 865 thousand instructions with an icon that comes and goes.

### In rows

In the template of a list, `ui.add` takes a function that makes the control for one row:

```rust,ignore
ui.list(&self.rows, 20., |ui| {
    ui.row().show(|ui| {
        ui.add(|_, item| checkbox(&item.on, "on"));
        ui.text(|_, item, out| out.push(&item.name));
    });
});
```

This is a short form of `ui.part(|_, item, ui| { ui.add(..); })`. Each visible row has a control of its own, with
its own `ui.keep`. This state ends when the row leaves the view, unless something goes on in it, such as an open
popup. So what has to stay belongs to the item. For properties of the control, such as a width, write `ui.part`.

10,000 rows in a window with 26 visible rows. The numbers are thousands of instructions:

| `ui.list` with | Memory | Create | A click | Scroll by 3 pixels | Scroll by a page |
| --- | ---: | ---: | ---: | ---: | ---: |
| Only a text | 42 KB | 296 | | 15.2 | 234 |
| A checkbox in a part | 171 KB | 1,212 | 15.2 | 15.1 | 934 |
| The same elements in the template | 86 KB | 703 | 13.1 | 14.8 | 543 |

The room for the border of the focus of the checkbox is outside of its place in the layout. This costs nothing
for a scroll by 3 pixels, because the core knows that it is at most 8 pixels away.

So a checkbox in each row of `ui.list` is fine today. With `ui.each`, all 10,000 rows exist. The checkbox then
takes 2.8 KB per row, and its elements in the template take 0.4 KB.

**Why the control is not in the template.** The template could contain the control once for all rows, with a
`Binding` that reads the row. This was worked through on the code and is not built, for three reasons:

1. **State.** A control runs once for the template. `ui.keep` then returns one handle, and all rows would share
   it. A lit row in one select would be lit in all of them. Each control would need a second way to keep state.
2. **Types.** A control knows the view but not the row. A `Binding` that reads the row would get it from the
   side without its type. A control in the wrong list would compile and fail when it runs.
3. **Content.** A template cannot contain parts, popups or inputs. So a checkbox would work there and a select
   would not, and the compiler could not say so.

Where the memory matters, as in `ui.each` with many rows, write the elements of the mark into the template.

### A list with a selection

```rust,ignore
ui.list(&self.rows, 28., |ui| ...).selection(&self.chosen);
```

`Selection` holds one row, and `MultiSelection` holds several. Both have `select(&row)`, `set(ids)`, `clear()`,
`get()` and `is_selected(&row)`. `MultiSelection` also has `toggle(&row)`, `active()` and `len()`.

| | `Selection` | `MultiSelection` |
| --- | --- | --- |
| Click | Selects | Selects only this row |
| Command or Control and click | Releases the selected row | Adds or releases the row |
| Shift and click | As without Shift | Selects the range from the last selected row |
| Shift and an arrow or another key | Not used | Selects the range to the next place |
| Arrows, Page Up, Page Down, Home, End | Selects | Selects only this row |
| Command or Control and these keys | Not used | Moves the active row and selects nothing |
| Command or Control and Space | Not used | Adds or releases the active row |
| Command or Control and A | Not used | Selects all |

- A click that a control in the row used selects nothing. `cx.prevent_default()` in `on_click` prevents it too.
- The list is one Tab stop. The row that a key selects scrolls into view.
- If a selected row goes away, also because a filter hides it, the next one is selected, or the last one. With
  several rows, this happens only when none is left.
- **Rows that nobody can choose,** such as headings of groups, are named in the template:
  `ui.selectable_by(|row| !row.is_heading)`. The pointer, the keys, ranges and "select all" skip them. They get no
  background under the pointer, and assistive technology offers no choice there. Up at the first row that can be
  chosen shows the headings above it. A selection by the application is not limited.
- A selected row has a fixed background, unless the template binds a background. The color is `theme::ROW_SELECTED`.
- Assistive technology learns of a list box with options, and can select a row.
- Two lists that show different rows of one source need a selection each, because each takes out rows that it
  does not have.
- `cx.reveal_row` and a selection set by the application do not move the focus.

## What is still missing

| Missing | Until then |
| --- | --- |
| A select that is as wide as its longest option | A fixed width |
| Holding a button down repeats it | `cx.after` in the control, as the number field does |
| `focusable` that follows a value | A group has the focus instead of its options, see [below](#one-tab-stop-for-several-options) |
| A role for a number field | It is a text input with a number |
| The mistake of a `field` at the input inside of a number field | It is at the group around the input |

**Debug builds check for a forgotten `cx.notify()`.** They run bindings and parts again and compare the result with
the screen. If a listener changed a plain field and nothing else happened, there was no next frame, and so no
check. Now a listener that changed something causes one. If only one listener ran since the last check, the
warning names it. The check finds what the screen shows wrong. It cannot find a changed field that nothing
shows, because Rust gives no way to compare a struct of the application. Content that reads the time or
a random number differs each time too, and gets a warning.

**They also find a `Value` that `build` reads directly and shows.** Nothing follows such a read. If the value
changes, also from another thread, the check compares the screen once. It warns only if something would look
different. `ui.keep("start", || self.count.get())` keeps the first state on purpose, and causes no warning.

Tests that count runs turn this off with `window().set_checks(false)`.

## The ready-made controls

They are in `controls`, and an application writes `use rxui::controls::*`. All take a binding for their
value. "Keeps" is what `ui.keep` holds.

| Control | Call | Notes |
| --- | --- | --- |
| Button | `ui.button("Save").primary().leading_icon(Icon::SAVE)` | Part of the core. Kinds: usual, `primary`, `quiet`, `danger` |
| Checkbox, switch | `checkbox(&on, "Wrap")`, `switch(&on, "Wi-Fi")` | `checkbox(&some_checked, ..)` also takes `Checked`, for "mixed" |
| Radio, segmented | `radio(&unit).option(Unit::Deg, "Degrees")` | One Tab stop. Arrow keys choose. `.disable(value)` for one option, `.in_row()` for a radio |
| Slider | `slider(&gain).range(0., 1.).step(0.1)` | `on_commit`. Without a step it is continuous. Any type of number |
| Select | `select(&size).option(..)` | Searches by typing. Keeps open, lit row and typed letters |
| Combobox | `combobox(&items, \|item\| item.name.clone())` with `on_choose` | Items are a `ListValue` or a derived list. `.value(&text)` shows the choice. Keeps query and lit row |
| Number field | `number_field(&size).range(6., 72.).step(0.5)` | Writes at Enter or when the focus leaves. A held button repeats. `on_commit`. Keeps the draft |
| Tabs | `tabs(&page).tab(Page::Log, "Log")` | Only the strip. The content is `ui.switch(&page, ..)` beside it. `.on_close(..)` adds buttons |
| Disclosure | `disclosure(&open, "Advanced")` | Only the header. The content is `ui.when(..)` below it |
| Split | `split_row(&position, first, second).min(120., 240.)`, `split_column(..)` | Position in pixels or as a fraction. `on_commit` |
| Field | `field("Name").help("..").error(&mistake).show(ui, \|ui\| { ui.text_input(&self.name); })` | Names and describes the control. `.beside(80.)` puts the label at the left |
| Callout | `callout(Tone::Danger, "..").title("..").action("Retry", ui, f)` | `.on_dismiss(..)` adds a button to close it |
| Progress, spinner | `progress(&part)`, `indeterminate_progress()`, `spinner()` | From 0 to 1, or without a number. A spinner draws ten times per second, and the bar without a number in each frame |
| Dialog buttons | `dialog_buttons(ui).affirmative(\|ui\| ..).cancel(\|ui\| ..)` | In the order of the system, see [Dialogs](design-0.3-dialogs.md#buttons-in-the-order-of-the-system) |
| Table | `table(&rows, 22.).column("id", "ID", Width::fixed(80.), \|_, row, out\| ..)` | See [below](#a-table) |
| Tree | `tree(&self.files, \|ui\| ..).selection(&self.chosen)` | `files` is a `TreeState`, see [below](#a-tree) |
| Toolbar | `toolbar(\|bar\| { bar.item(..); bar.menu(..); })` | What does not fit goes into a menu, see [below](#menus-and-toolbars) |
| Menu | `menu(&open, &file)`, `context_menu(&at, &file)` | `file` is a `Menu`, as for the menu bar. See [below](#menus-and-toolbars) |
| Dock | `dock(&state).empty(..).on_close(..).on_commit(..)` | `state` is a `DockState` of the application with the panels and their places. See [Docking](design-0.3-docking.md#the-dock) |
| Toasts | `toasts(&self.toasts)` | A `ListValue<Toast>` of the application, see [below](#toasts) |

Some calls differ from the first proposal:

- **The label of a combobox is a function that returns a `String`.** It was `|item, out|`. The search needs the
  text, and an application cannot read an `Out`.
- **`.items_from(&results)` is not there.** `.matcher(PassthroughMatcher)` turns the filter off, and
  `.on_query(..)` tells what to search for.
- **A `field` ends with `.show(ui, |ui| ..)`** and not with `ui.add`. Its content is a function, so it works for
  inputs, which are methods of `Ui`. With `ui`, Rust knows the type of the view in listeners of the content.
- **A menu is `ui.add(menu(..))`,** and not `ui.menu(..)`. So it is as any other control, and an application can
  copy it.
- **The selection of a tree is not in `TreeState`.** `.selection(..)` takes a `Selection` or a `MultiSelection`, as
  a table does.

A hover card is `ui.hover_card` of the core. A badge, a key cap and a separator are a few lines of
`Ui`, so they are no controls.

### One Tab stop for several options

The group of a radio, a segmented control or tabs has the focus, and its options have none. `focusable` cannot
follow a value, so moving the focus between options would run a part for each choice. Instead, the active option
draws the border of the focus itself. The group names itself with `accessibility_controls` and the option has
`bind_accessibility_active`, so a screen reader reads the option.

### Only the public API

The tool `control_pictures` compiles the sources of `src/controls` as its own code. So it does not build if
a control uses something that an application cannot use, a method included. It also draws the controls in all
themes, `data_pictures` draws the table, the tree, the toolbar, menus and toasts, and `dock_pictures` draws the
dock. `cargo test` builds all of them.

Options use the type of the application, such as an enum, and not a `Key` as in 0.2. So the application needs no
conversion, and a missing case is visible in a `match`.

Good behavior of 0.2 that stays: keys of all controls, long search by typing, commit of number fields, order of
Tab, and the overflow of toolbars. Its tests describe it.

### A table

```rust,ignore
ui.add(
    table(&self.frames, 22.)
        .column("id", "ID", Width::pixels(&self.id_width), |_, row, out| write!(out, "{:x}", row.id))
        .column("data", "Data", Width::fill(200.), |_, row, out| out.push(&row.text))
        .sort(&self.sort)
        .selection(&self.selection),
);
```

- It is a `ui.list` below a row of headers. It takes a `ListValue`, a derived list or a `LazyList`.
- **A column width is a value.** Cells follow it, so moving an edge runs one binding for each visible cell and no
  template. The application can store the widths. `Width::fixed(80.)` has no edge to drag.
- **`Width::fill(min)`** takes the room that is left. If the columns need more than the window has, the table scrolls
  sideways, and the headers follow.
- An edge can be dragged, and it has the focus for the arrow keys. `on_commit` gets the column and its width at the
  end. A `Binding` with `on_propose` can refuse or limit a width.
- **`sort` is a `Value<Option<Sort<K>>>`,** where `K` is the type of the keys of the columns. A click on a header
  changes it: up, down, and then none. The application sorts with `derive_list`. The table does not sort by itself.
  `.on_propose(..)` gets the wish instead, and `.unsorted()` turns it off for one column.
- `column_with(.., |ui| ...)` takes elements for a cell. They are in the template of the row.
- **A cell in one style is cheap:** `out.color(color).push(&row.text)`, and the same with `bold`, `italic` and
  `monospace`. With real fonts, scrolling by a page costs 13 % more than with plain cells, or 25 % in a monospace
  font. Several styles in one text cost about four times as much when a row appears.
- `selection` takes a `Selection` or a `MultiSelection`, see [above](#a-list-with-a-selection).
  `.selectable_by(|row| ..)` leaves out rows such as headings.
- `on_open` runs after a double click, and after Enter if there is a selection.
- `search_by(|row| ..)` selects a row by typing. It looks at all rows, and finds nothing in a `LazyList`.

The struct of a table has the type of the view, because its functions get the view. Rust finds the type for a
function that ignores the view, as above. A function that uses it has to name it: `|this: &Self, row, out|`. For
the same reason, `on_propose` of a control takes `ui` before the function.

10,000 rows with 8 columns, of which 26 rows are visible. The numbers are thousands of instructions:

| | Memory | Create | One cell | Select a row | Scroll by 3 pixels | Scroll by a page | Move an edge | Sort |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `ui.list` with 8 texts | 185 KB | 810 | 10.3 | 13.4 | 19.3 | 578 | | |
| Table | 440 KB | 1,651 | 10.4 | 13.5 | 20.5 | 792 | 779 | 3,346 |

The sort is mostly `sort_by_key` of the application.

`on_reorder` enables dragging headers and moving them with Alt+Left or Alt+Right.
The application keeps the order by key and reapplies it with `column_order`.

**Limits:** the bar for vertical scrolling is at the end of the
columns, so a table that scrolls sideways can hide it.

### A tree

```rust,ignore
// In the struct of the view. A node names the one around it by its key.
files: TreeState::new(&nodes, |file| file.id, |file| file.parent),

ui.add(
    tree(&self.files, |ui| {
        ui.text(|_, file, out| out.push(&file.name));
    })
    .selection(&self.chosen)
    .search_by(|file| file.name.clone()),
);
```

- The nodes are a flat `ListValue` or a derived list, in any order. Nodes with the same parent keep the order of the
  list.
- **A filter is a `derive_list` before the tree.** It has to keep the nodes around those that fit, because a node
  without its parent moves to the top. `TreeState::new` has an example.
- **`TreeState` holds which nodes are open,** by key. So this can be stored, with `open_nodes` and `replace_open`.
  `uncover(&key)` opens all nodes around one, and returns its row for `cx.reveal_row`.
- `TreeState::with_branches` also tells which nodes are branches. An empty folder or one that is not loaded yet
  then has an arrow.
- `on_propose` gets the key and whether it should open. The application can load the nodes first.
- It is a list over the open nodes, so only visible ones have elements.

| Key | Effect |
| --- | --- |
| Right | Opens a branch. At an open one, goes to its first node |
| Left | Closes a branch. Else goes to the node around it |
| Enter, double click | `on_open`. Without it, opens or closes a branch. At a leaf, Enter goes on to the dialog |
| Others | As in a [list with a selection](#a-list-with-a-selection) |

With 11,000 nodes of which 6,000 are shown, a tree takes 343 KB and 4,073 thousand instructions to create. A
selected node costs 14 thousand. To open or close a branch costs 3,841, because it looks at all nodes. This is about
one millisecond.

Assistive technology reads the level and whether a node is open. It can open and close a node without choosing it.

**Limits:** a tree has one column. With `.selectable_by(..)`, the keys cannot reach the other nodes, so they do not open
or close them either.

### Menus and toolbars

```rust,ignore
let file = Menu::new("File")
    .item(MenuItem::command(&self.save).icon(Icon::SAVE))
    .item(MenuItem::new("Grid").checked(&self.has_grid).on_click(ui, |this, _| this.toggle()))
    .heading("Recent")
    .submenu(recent);

ui.button("File").on_click(|this, _| this.is_open.set(true));
ui.add(menu(&self.is_open, &file));

ui.column().on_context_menu(|this, e, _| this.menu_at.set(Some(e.position))).show(..);
ui.add(context_menu(&self.menu_at, &file));

ui.add(toolbar(|bar| {
    bar.item(MenuItem::command(&self.save).icon(Icon::SAVE));
    bar.separator();
    bar.labeled_item(MenuItem::command(&self.run).icon(Icon::PLAY));
    bar.menu(recent);
    bar.content_or(ui.content(|this, ui| { ui.text_input(&this.query); }), MenuItem::command(&self.find));
}));
```

- **One `Menu` is enough** for the menu bar of macOS, a menu in the window and a context menu. A toolbar takes the
  same items.
- An item has a `Command` or its own listener. A command goes to the element that had the focus before the menu
  opened. The item shows the key of the command, and is disabled with it.
- `checked` and `disabled` take a value, which the item follows while the menu is open.
- A menu is next to **the element before it**, as each popup. For entries that depend on something, build it in a
  `ui.part`.
- Arrow keys, Home, End and letters move. Right and Left open and close a submenu, and Escape closes one level. A
  menu closes when the window loses the focus.
- The way of the pointer into a submenu may cross other items. They wait for 300 ms.
- The desktop host handles `MenuRole::Minimize` and `Zoom`. A browser omits both.

A toolbar is one Tab stop, and arrow keys move between its buttons. Content such as an input is a stop of its own.
Tab comes back to the button that had the focus last. A press on a button does not take the focus, so a command goes
to the editor. An item with an icon shows only the icon, and its title as a tooltip. `labeled_item` shows both.

What does not fit goes into the menu "More", from the end. Content of `bar.content(..)` always stays. That of
`bar.content_or(content, entry)` can go, and then `entry` is in the menu for it: an item or a submenu. Its item
could open a dialog with the same input.

A heading such as `.heading("Recent")` names the items below it. The keys skip it, and assistive technology reads it as a
heading. The menu bar of macOS shows it as the system does.

"More", "Dismiss" and other texts of the controls are English, unless the application [gives its
own](design-0.3-app.md#texts-of-rxui).

**Limits:** a menu has no items in a warning color. It does not choose by a press, a drag and a release.
The [controls guide](controls.md#menus-and-toolbars) covers window menus and vertical toolbars.

### Toasts

```rust,ignore
this.toasts.push(Toast::new("Deleted").tone(Tone::Success).action("Undo", cx, |this, _| this.undo()));

ui.add(toasts(&self.toasts)); // Once in a window, anywhere in it.
```

- The list belongs to the application. A toast removes itself after 5 seconds, or after `.timeout(..)`. With
  `.timeout(None)` it stays until the user closes it.
- The time of a toast stops while the pointer is over it or the focus is in it, and starts again after that.
- `.on_propose(..)` gets the row that should go, and the application removes it.
- They are at the bottom right of the window, wherever `toasts` is written, and take no room there. They are above
  popups and dialogs. `.align_self(..)` after `ui.add` chooses another corner.
- Tab reaches their buttons after the last stop of the window. A dialog keeps the focus, so above one only the
  pointer and assistive technology use them.
- Assistive technology reads each one, without a new focus.

They use `ui.overlay(|this, ui| ..)` of the core, which an application can use too. See
[Dialogs](design-0.3-dialogs.md#overlays).

## Left out

- Slots for each part of a control, and styles by name.
- Controls that keep the value of the application by themselves. `ui.keep` in the application does this.
- Date and color pickers, trees with several columns, and tables with groups of columns.
- Validation. An input has `on_propose`, and `field(..).error(&value)` shows the text.
- A combobox that always shows its results. A `ui.list` with a filter does this.

## Decisions

The first seven are built as recommended.

| | Question | Answer |
| ---: | --- | --- |
| 1 | `ui.add(slider(..))` for all, or `ui.slider(..)` for ready-made controls? | `ui.add` for all |
| 2 | Is a control a struct with a trait, and a function only for simple pieces? | Yes |
| 3 | Does a control write its value without `on_propose`? | Yes, as inputs do |
| 4 | `on_commit` in place of the phases of 0.2? | Yes |
| 5 | Is a copy the answer to "I need another look inside"? | Yes, no names for parts |
| 6 | Does a click end at the control that used it, also for `ui.button`? | Yes. It changes a rule of 0.2 |
| 7 | Is a button with content an element of its own? | No. `.pressable()` works on each container |
| 8 | May the first release need a part for a control in a row? | Recommended: yes, with `ui.add` as its short form, see [above](#in-rows) |
