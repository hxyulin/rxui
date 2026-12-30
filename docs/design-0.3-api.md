# RXUI 0.3 API

This page is the reference of the finished API. Someone who has read only this page should be able to write an
application.

The API lives in `crates/rxui`.

## The ideas

1. **State is a struct of the application.** A view is a struct that implements `View`. An `Entity` holds it.
2. **`build` runs once.** It creates elements. It does not run again when something changes.
3. **What can change is a `Value`.** An element takes the value itself, `ui.label(&self.name)`, or a function that
   reads it, `ui.text(|this, out| ..)`. Only the functions that read a value run again when it changes.
4. **Reading a value directly in `build` reads it once.** `ui.label(self.name.get())` shows the first name forever.
   Pass the value or write a function.
5. **Structure changes in few places:** `part`, `when`, `switch`, `each`, `list`, `popup` and `dialog`. Their
   functions run again when what they read changes.
6. **Listeners change the state.** They get the view as `this` and a context as `cx`. A change of a `Value` needs
   nothing more. After a change of a plain field, call `cx.notify()`. All functions that get the view as `this` then
   run again.
7. **A control never owns the value.** It shows a value of the application and writes to it. If the application
   gives it a function instead, the control only proposes, and the application decides.
8. **Handles are cheap to clone.** `Value`, `ListValue`, `Entity`, `ElementRef` and others name the same thing after
   `clone()`. Two handles are equal if they name the same thing.
9. **Lists are templates.** The function of `each` and `list` runs once for all rows. What belongs to a row comes as
   a second argument, `|this, row|`.

## A complete program

```rust,ignore
use rxui::*;

#[derive(Clone, PartialEq)]
struct Todo {
    name: String,
    is_done: bool,
}

struct Draft {
    name: Value<String>,
}

struct Tasks {
    tasks: ListValue<Todo>,
    search: Value<String>,
    shown: DerivedList<Todo>,       // the tasks that match the search
    open: Derived<usize>,           // how many are not done
    selection: Selection,
    draft: Value<Option<Entity<Draft>>>, // the dialog is open while this is `Some`
}

impl Tasks {
    fn new() -> Self {
        let tasks = ListValue::from(vec![
            Todo { name: "Water the plants".into(), is_done: false },
            Todo { name: "Read".into(), is_done: true },
        ]);
        let search = Value::new(String::new());
        let shown = tasks.derive_list({
            let search = search.clone();
            move |rows| search.with(|text| rows.retain(|task| task.name.contains(text)))
        });
        let open = tasks.derive(|rows| rows.iter().filter(|task| !task.is_done).count());
        Self { tasks, search, shown, open, selection: Selection::new(), draft: Value::new(None) }
    }

    fn add(&mut self) {
        if let Some(draft) = self.draft.take() {
            let name = draft.read(|draft| draft.name.get());
            self.tasks.push(Todo { name, is_done: false });
        }
    }
}

impl View for Tasks {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(16.).gap(8.).show(|ui| {
            ui.row().gap(8.).show(|ui| {
                ui.text_input(&self.search).placeholder("Search").fill_width();
                ui.button("Add…").on_click(|this, _| {
                    this.draft.set(Some(Entity::new(Draft { name: Value::default() })));
                });
            });
            ui.list(&self.shown, 28., |ui| {
                ui.row().gap(8.).show(|ui| {
                    ui.text(|_, task, out| out.push(&task.name)).fill_width();
                    ui.button("")
                        .bind_text(|_, task, out| out.push(if task.is_done { "Reopen" } else { "Done" }))
                        .on_click(|this, task, _| {
                            this.tasks.update(Row::id(task), |task| task.is_done = !task.is_done);
                        });
                });
            })
            .selection(&self.selection)
            .fill_height();
            ui.text(|this, out| write!(out, "{} open", this.open.get()));
        });
        ui.dialog(&self.draft, |_, draft, ui| {
            ui.column().raised().width(320.).padding(16.).gap(8.).show(|ui| {
                draft.read(|draft| {
                    ui.text_input(&draft.name).placeholder("Name");
                });
                ui.row().gap(8.).show(|ui| {
                    ui.spacer();
                    ui.button("Cancel").on_click(|this, _| this.draft.set(None));
                    ui.button("Add").default_button().on_click(|this, _| this.add());
                });
            });
        })
        .backdrop(theme::SCRIM);
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.tasks").run(|cx| {
        cx.open_window(WindowOptions::new("Tasks").size([480., 600.]), &Entity::new(Tasks::new()));
    })
}

#[test]
fn a_task_can_be_added() {
    let mut t = TestUi::new(Tasks::new(), [480., 600.]);
    t.click("Add…");
    t.write("Buy milk");
    t.key(Key::Enter);
    t.find("2 open");
}
```

`use rxui::*` brings all names of this page, and nothing that only a host or a renderer needs. The program is an
example of the crate, `examples/tasks.rs`. The [README](../README.md#documents) lists the others. Their tests run with
`cargo test -p rxui --all-features`.

## Naming rules

| Rule | Example |
| --- | --- |
| Arguments of a function come in the order view, row, what happened, context | `\|this, row, event, cx\|` |
| The context has the name of what it does: `cx` acts, `ui` creates elements, `out` writes text, `c` draws | |
| Events are structs and come by reference. A new value comes by value | `\|this, e: &PointerEvent, cx\|`, `\|this, is_over: bool, cx\|` |
| A property takes a value, a `&Value` or a `&Derived`. `bind_x` takes a function for the same property | `width(&self.w)`, `bind_width(\|this\| ..)` |
| `on_x` adds a listener. Listeners add up | `on_click` |
| `on_change` runs after a change. `on_propose` runs instead of a change. `on_commit` runs at the end of an edit | |
| `x_by` takes a function for a key. `x_keyed` takes a key | `switch_by`, `add_keyed` |
| `x_with` takes a function in place of a value | `text_input_with` |
| `with_x` makes a changed copy | `Theme::dark().with_color(..)`, `Key::Enter.with_command()` |
| `state_property` is the look in a state | `hover_background` |
| `raw` comes from the device, before the system changes it | `on_raw_key` |
| `with` reads in place, `get` clones, `set` replaces, `update` changes in place | |
| `XRef` names something. `XHandle` acts on something | `ElementRef`, `WindowHandle` |
| Settings are methods that return `Self`, not fields. `cx.set_x` changes the same setting later | `App::theme_mode(..)`, `cx.set_theme_mode(..)` |
| A `bool` that is read starts with `is_` or `has_` | `is_selected` |
| A free function acts on the whole thread. Everything else is a method of what it acts on | `unlock_pointer()` |
| `AnyX` is a closed trait for all kinds of X | `AnyList` is what `ui.list` takes |
| What takes several types has a type of its own with `From` | `Text`, `Prop<T>`, `Background`, `Binding<T>` |

Sizes and positions are `f32` in logical pixels. A size is `[width, height]`, a point `[x, y]`, a rectangle
`[x, y, width, height]`.

**What can grow.** Keys, pointer buttons, cursors, roles, changes of a window and errors can get more variants, so
a `match` needs a last arm for the others. Events can get more fields. `RawKeyEvent::press`, `RawKeyEvent::release`
and `MotionEvent::new` create one for a host or a test. `Rendering`, `Density`, `ThemeMode`, `ImageFit`, `Justify`,
`TextRole`, `ScrollBars` and `Tone` can get more variants too. All other enums, such as `Side` and `Align`, are
complete.

**What only RXUI implements.** `Source`, `Sources`, `AnyList`, `StoredList`, `AnySelection`, `OpenState`,
`DialogState`, `AnyUi` and `Listens` are closed. A control can name them for what it accepts. Own types go through a `Value` or a
`Derived`, because RXUI has to know who follows them.

## Elements

`ui` is `&mut Ui<V>`. Each call adds an element after the ones before it and returns a builder.

| Call | Creates |
| --- | --- |
| `ui.row()`, `ui.column()` | Children side by side, or below each other. `.show(\|ui\| ..)` adds the children |
| `ui.wrap()` | Children side by side, in as many lines as they need, such as tags. `.show(..)` |
| `ui.grid(columns)` | Equal columns in row order. Use `.gap_x(..)` and `.gap_y(..)` |
| `ui.divider()` | A line one logical pixel high. Use `.width(1.).fill_height()` in a row |
| `ui.stack()` | Children above each other. `.show(..)` |
| `ui.scroll()` | A column that scrolls. `.show(..)` |
| `ui.scaled([w, h])` | A picture of a fixed size, scaled to the space. `.show(..)` |
| `ui.block()` | A box without children |
| `ui.image(&image)` | An [image or desktop wgpu viewport](images.md) |
| `ui.spacer()` | Empty space that fills |
| `ui.label(text)` | A text you have: a string, `format_args!(..)`, a `&Value` or a `&Derived`. For a number, use `ui.text` |
| `ui.text(\|this, out\| ..)` | A text you write. `out.push(&str)`, `out.number(value, decimals)`, `write!(out, ..)` |
| `ui.button(text)` | A button |
| `ui.icon(Icon::SAVE)`, `ui.icon_button(icon, name)` | An icon, and a button with one. The name is for screen readers |
| `ui.text_input(&value)` | One line of text that writes to the value |
| `ui.text_input_with(\|this, out\| ..)` | One line of text that only proposes. Needs `on_propose` |
| `ui.text_area(&value)` | Several lines. `min_lines(n)`, `max_lines(n)`, `submit_with_enter()` |
| `ui.canvas(\|this, c\| ..)` | A picture that you draw. See [Drawing](#drawing) |
| `ui.image(&image)` | A picture in full color: an `Image`, or a `Value` or `Derived` of one or of an `Option`. `.fit(ImageFit::Contain)`, `Cover` or `Fill`. `bind_image(\|this\| ..)`. See [Images](design-0.3-images.md) |
| `ui.video(&stream)` | A live video |
| `ui.view(&entity)` | Another view |
| `ui.movable(&movable)` | A view that can move between places and windows and keeps its elements |
| `ui.add(control)` | A control. See [Controls](#controls) |

### Structure that changes

| Call | Shows |
| --- | --- |
| `ui.part(\|this, ui\| ..)` | What the function creates. All of it runs again when something that it read changes |
| `ui.when(\|this\| bool, \|this, ui\| ..)` | The content while the condition is true |
| `ui.when_some(&value, \|this, item, ui\| ..)` | The content while an `Option` has an item. The elements stay for the next item, and are new after `None` |
| `ui.switch(&value, \|this, item, ui\| ..)` | Content for the current item. New content if the item changes. The item needs `Clone + PartialEq` |
| `ui.switch_by(&value, \|item\| key, \|this, item, ui\| ..)` | The same, but new content only if the key changes |
| `ui.sized(\|this, size, ui\| ..)` | Content that depends on the space it has. Many levels inside of each other can take more than one frame. If the content changes this space again and again, RXUI logs it and stops |
| `ui.each(&list, \|ui\| ..)` | A row for each item. See [Lists](#lists) |
| `ui.list(&list, row_height, \|ui\| ..)` | The same, but only the visible rows exist. It scrolls |
| `ui.popup(..)`, `ui.dialog(..)` | See [Popups and dialogs](#popups-and-dialogs) |

`ui.on_mount(|this, cx| ..)` and `ui.on_unmount(..)` run when this content appears and goes. `ui.window_size()` is a
value with the size of the window.

## Properties

Each property is a method of the builder. *Live* properties take a value, a `&Value` or a `&Derived`, and have
`bind_x(|this| ..)`. In a row it is `bind_x(|this, row| ..)`. The others are fixed when the element is created.

### Size and place

| Property | Live | Meaning |
| --- | :---: | --- |
| `width(n)`, `height(n)` | Yes | A fixed size |
| `width_fraction(f)`, `height_fraction(f)` | Yes | A part of the space |
| `fill_width()`, `fill_height()` | | All the space that is left |
| `fill_width_weight(w)`, `fill_height_weight(w)` | | The space that is left, shared by weight |
| `align_baseline()` | | For a row: the first lines of text in its children stand on one line, also in buttons, inputs and containers. An icon or an image stands on the line |
| `shrink_width()`, `shrink_height()` | | As large as the content, but at most the space that is left |
| `min_width(n)`, `max_width(n)`, `min_height(n)`, `max_height(n)` | | Limits |
| `padding(n)`, `padding_x`, `padding_y`, `padding_left`, `padding_top`, `padding_right`, `padding_bottom` | | Space inside |
| `margin(n)` and the same six | | Space outside |
| `gap(n)`, `align(Align)`, `justify(Justify)` | | For row, column, wrap and scroll: space between children, their place across, and along |
| `gap_x(n)`, `gap_y(n)` | | For wrap: space between the children of a line, and between lines |
| `align_self(x, y)` | | The place of this element in its parent |
| `offset([x, y])` | Yes | The place in a `stack`. Lays out again |
| `translate([x, y])` | Yes | Moves only the picture. Cheap, for animations |

**Without a size,** text and buttons are as large as their content. A container in a column takes its width, and one in
a row takes its height. Along the direction it is as large as its content. `align(Align::Start)` turns this off.

`Align` is `Start`, `Center`, `End`. `Justify` also has `SpaceBetween`.

### Look

| Property | Live | Meaning |
| --- | :---: | --- |
| `background(color)` | Yes | Also takes a `Gradient::down(top, bottom)` or `Gradient::right(left, right)` |
| `color(color)` | Yes | Of a text or an icon. On a container it does not reach the texts inside |
| `border(n)`, `border_color(color)` | Yes | Both are needed |
| `border_top(n)`, `border_right`, `border_bottom`, `border_left` | | One side. The others then have none |
| `radius(n)` | Yes | `radii([..])` for each corner |
| `opacity(f)` | Yes | Of the element with its content |
| `shadow(shadow)`, `text_shadow(shadow)` | | `Shadow::new(color).offset([x, y]).blur(n).spread(n)`, or `theme::POPOVER_SHADOW` |
| `hover_background`, `pressed_background`, `focus_border_color` | | The look in a state |
| `raised()` | | The background, border, corners and shadow of a popup or a dialog, which have no look of their own |
| `clip()` | | Cuts the content at the edge, and at round corners |
| `cursor(Cursor::Hand)` | | The pointer above the element |

### Text

For labels, texts, buttons and inputs.

| Property | Live | Meaning |
| --- | :---: | --- |
| `font_size(n)`, `line_height(n)` | Yes | |
| `font_weight(600)` | | 400 is normal, and 700 is bold |
| `text_role(TextRole::Heading)` | | Size, weight and role for screen readers together |
| `italic()`, `monospace()`, `font_family(f)` | | |
| `tabular()` | | Digits of the same width |
| `text_align(Align)`, `wrap()` | | Without a width, a text with `wrap()` is at most as wide as the space that is left |
| `max_lines(n)` | | For a label: wraps in at most `n` lines, and the last one ends with an ellipsis if there is more |
| `ellipsis(Ellipsis)` | | For a label: where its last or only line is cut: `End`, `Start` or `Middle`. `Middle` is for paths |
| `selectable()` | | The user can select and copy. Also on a container |
| `bind_text(\|this, out\| ..)` | | For a button: a text that you write |
| `placeholder("..")`, `password()` | | For an input |
| `selected_range(&value)` | | For an input: reads and sets the selection, as a `Value<Range<usize>>` in bytes |
| `leading_icon(icon)`, `trailing_icon(icon)`, `icon_size(n)` | Yes | For labels and buttons |

Several styles in one text: `out.bold().push(..)`, `out.color(c)`, `out.monospace()`, and `out.link(id)` with
`.on_link(|this, id, cx| ..)`.

### Behavior

| Property | Live | Meaning |
| --- | :---: | --- |
| `disabled(bool)` | Yes | For the element and all inside: no input, and a paler look |
| `inert(bool)` | Yes | The same without the look |
| `focusable(bool)` | | Can have the focus, and Tab stops there |
| `tab_stop(false)` | | Tab goes past it. A click, `cx.focus` and screen readers still give it the focus |
| `pressable()` | | Focusable, and Enter and Space click it |
| `pointer_events(false)` | | The pointer goes through |
| `default_button()` | | For a button in a dialog: Enter presses it |
| `reference(&element_ref)` | | Names the element for `cx.focus`, `cx.reveal` and tests. One from `ElementRef::measured()` also tells [its place](design-0.3-interaction.md#the-place-of-an-element) |
| `key(key)` | | A name for tests and tools |
| `tooltip("..")` | Yes | |

### Color and theme

| Entry | Meaning |
| --- | --- |
| `Color::hex(0xff8800)`, `Color::rgb(r, g, b)`, `Color::rgba(r, g, b, a)` | An own color, with numbers from 0 to 255 |
| `color.with_alpha(0.5)` | Also for a color of the theme, which it still follows |
| `Color::NONE` | Nothing is drawn |
| `theme::SURFACE`, `theme::TEXT_MUTED`, `theme::SUCCESS`, … | Colors of the theme. They follow light and dark |
| `theme::ROW_HEIGHT`, `theme::CAPTION`, … | Sizes of the theme. They follow the density |
| `Theme::light()`, `Theme::dark()`, `.with_color(name, color)`, `.with_size(..)`, `.with_own_colors([..])` | Own themes. `theme::own_color(0)` is the first own color |
| `theme.with_accent(color)` | The same theme with another accent, its states, its text, the focus and selections |
| `Themes::new(light, dark)`, `.with_high_contrast(theme)`, `.with_system_accent()` | For `App::themes` and `cx.set_themes` |
| `cx.set_theme_mode(ThemeMode::Dark)`, `cx.set_density(Density::Compact)` | From a listener. The modes are `System`, `Light`, `Dark` and `HighContrast` |

[Style](design-0.3-style.md) has the full lists.

## Events

Each listener gets `this` first and `cx` last. In a row, `row` comes second: `|this, row, cx|`, `|this, row, e, cx|`.

| Listener | Function | Runs |
| --- | --- | --- |
| `on_click` | `\|this, cx\|` | Press and release on the element, or its keys |
| `on_double_click` | `\|this, cx\|` | |
| `on_context_menu` | `\|this, e: &PointerEvent, cx\|` | The second button, or the key for it |
| `on_pointer_down`, `on_pointer_move`, `on_pointer_up` | `\|this, e: &PointerEvent, cx\|` | `position`, `local` (in the element), `drag`, `button`, `target` (in a canvas) |
| `on_wheel` | `\|this, e: &WheelEvent, cx\|` | `position`, `delta`, `phase` |
| `on_pinch` | `\|this, e: &PinchEvent, cx\|` | `position`, `delta`, `phase`, `modifiers` |
| `on_hover` | `\|this, is_over: bool, cx\|` | The pointer comes or goes |
| `on_focus` | `\|this, is_focused: bool, cx\|` | The focus comes or goes |
| `on_key` | `\|this, e: &KeyEvent, cx\|` | A key, with `key`, `modifiers`, `is_repeat` |
| `on_shortcut` | `(Key::Char('s').with_command(), \|this, cx\| ..)` | Exactly this key with exactly these modifiers |
| `on_raw_key` | `\|this, e: &RawKeyEvent, cx\|` | The place on the keyboard, `code`, `is_pressed`, `is_repeat` |
| `on_raw_motion` | `\|this, e: &MotionEvent, cx\|` | Motion while the pointer is locked |
| `on_window` | `\|this, e: &WindowEvent, cx\|` | `Focus(bool)`, `Lock(PointerLock)`, `LockRefused`, `Fullscreen(bool)` |
| `on_propose` | `\|this, text: String, cx\|` | For an input: the user wants this text. See [Two ways to edit](#two-ways-to-edit) |
| `on_submit` | `\|this, cx\|` | For an input: Enter |
| `on_close_request` | `\|this, cx\|` | For a popup or dialog: the user wants to close it |
| `on_command`, `on_command_when` | `(&command, \|this, cx\| ..)` | A [command](#commands-and-menus) from a key, a button or a menu |
| `on_link` | `\|this, id: u32, cx\|` | A link in a text |
| `on_drag_start`, `on_drag_end` | `\|this, e: &PointerEvent, cx\|`, `\|this, was_taken: bool, cx\|` | The first calls `cx.start_drag(data, \|this, ui\| ..)` |
| `on_drag_over::<T>`, `on_drop::<T>`, `on_drag_leave` | `\|this, e: &DragEvent<T>, cx\|`, the last one `\|this, cx\|` | Dragging with data, also files. See [Interaction](design-0.3-interaction.md#dragging-with-data) |
| `on_drop_outside::<T>` | `\|this, e: &DragEvent<T>, cx\|` | At the source: a release outside of all windows |

`on_click`, `on_pointer_down`, `on_wheel`, `on_pinch` and `on_key` also exist as `on_x_capture`. These run from the outside inwards,
before the others.

**Events go from the inside outwards.** `cx.stop_propagation()` ends this. `cx.prevent_default()` stops what RXUI itself
would do, such as closing a dialog.

`Modifiers` has `shift`, `control`, `alt`, `meta`, and `command()`, which is Command on macOS and Control elsewhere.
`cx.modifiers()` gives them in each listener.

### Two ways to edit

```rust,ignore
ui.text_input(&self.name);                       // writes to the value

ui.text_input(&self.speed)                       // proposes, and the application decides
    .on_propose(|this, text, _| {
        if text.chars().all(|c| c.is_ascii_digit()) {
            this.speed.set(text);
        }
    });
```

With `on_propose`, the text changes only if the function sets the value. To react to a change, use
`cx.on_change(&self.name, ..)`. All controls work the same way.

## Values and reactions

| Entry | Meaning |
| --- | --- |
| `Value::new(x)`, `Value::default()` | A value that others can follow |
| `.get()`, `.with(\|x\| ..)` | Reads a clone, or in place |
| `.set(x)` | Replaces it. An equal value changes nothing. Needs `PartialEq` |
| `.update(\|x\| ..)` | Changes it in place. Always counts as a change |
| `.derive(\|x\| ..)` | A `Derived` that follows. Also of a `Derived`, `ListValue`, `DerivedList`, `Selection` |
| `(&a, &b).derive(\|a, b\| ..)` | The same for up to four sources |
| `derive(move \|\| ..)` | The same for all values that the function reads |
| `.writer()` | A `Writer` for other threads. Only the newest value counts |
| `cx.on_change(&value, \|this, new, cx\| ..)` | Runs after a change, until the entity ends. Belongs into `Entity::new_with`, not into `on_mount`. Returns a `Reaction`, whose `into_task()` gives a `Task` to end it earlier |

**Which text do I use?** A value: `ui.label(&self.name)`. Something calculated: `ui.text(|this, out| ..)`. The same
result in several places: `derive`.

### Entities

| Entry | Meaning |
| --- | --- |
| `Entity::new(state)` | Holds the state of a view, or anything that others share |
| `Entity::new_with(\|cx\| state)` | The same. `cx` can add `on_change`, `sender` and `listener` before the state exists. `Entity::new_with(Tasks::new)` works with `fn new(cx: &mut Setup<Self>) -> Self` |
| `.read(\|state\| ..)`, `.update(\|state, cx\| ..)` | |
| `.downgrade()`, `WeakEntity::upgrade()` | A handle that does not keep it alive |
| `cx.entity()`, `ui.entity()` | The entity of this view |
| `cx.notify()` | A plain field has changed. Bindings, parts, conditions and functions of rows run again, in all windows |

## Lists

| Entry | Meaning |
| --- | --- |
| `ListValue::new()`, `ListValue::from(vec)`, `.collect()` | A list with an ID for each row  |
| `.push(x)`, `.insert(i, x)`, `.extend(rows)` | `push` and `insert` return the `RowId` |
| `.update(id, \|x\| ..)`, `.set_at(i, x)` | Changes one row. `update` returns `None` if it is gone |
| `.remove(id)`, `.remove_at(i)` | Return the row, or `None` if the ID is gone. `.insert_row(i, row)` puts it back with its ID, for undo |
| `.retain(\|x\| ..)`, `.clear()`, `.move_row(from, to)` | |
| `.replace(rows, \|x\| key)` | All rows. Those with the same key keep their ID and elements |
| `.len()`, `.is_empty()`, `.get(id)`, `.get_at(i)`, `.with(\|rows\| ..)`, `.position(id)` | A short name takes a `RowId`, and `_at` takes a place. `position` gives the place of a row |
| `.derive_list(\|rows: &mut Vec<Row<T>>\| ..)` | A `DerivedList` that is filtered or sorted. It keeps IDs |
| `value.derive_list_by(\|x\| key)` | A list from a `Value<Vec<T>>` |
| `Row<T>`, `Row::id(&row)` | A row acts like its data. Its `RowId` stays the same when the list changes |

**The template.** In `ui.each(&list, |ui| ..)` and `ui.list(..)`, `ui` is a `RowUi`. It has the containers, `label`,
`button`, `scaled`, `image` and `video` of `Ui`. Functions get the row:

| Call | Shows |
| --- | --- |
| `ui.text(\|this, row, out\| ..)` | A text for the row |
| `ui.when(\|this, row\| bool, \|this, row, ui\| ..)` | Content for some rows |
| `ui.variant(\|item\| bool, \|ui\| ..)` | Another template for some rows |
| `ui.part(\|this, row, ui\| ..)` | Anything else, such as an input or a control. `ui` is a full `Ui`, for each row |

A template runs once, so `let color = self.color.get()` in it gives all rows the first color. Read it in a function.

`ui.each_by(&value, |x| key, |ui| ..)` takes a value with a `Vec`.

### Selection

| Entry | Meaning |
| --- | --- |
| `Selection::new()` | At most one row |
| `ui.list(..).selection(&selection)` | A click and the arrow keys choose, the row stays visible, and it has the look and the role of a selected row |
| `.get()`, `.is_selected(&row)` | `get` gives an `Option<RowId>`. `list.get(id)` gives the row |
| `.select(&row)`, `.set(Option<RowId>)`, `.clear()` | |
| `.derive(\|id\| ..)` | A `Derived` that follows. The function gets the `Option<RowId>` itself, not a reference |
| `MultiSelection` | Several rows, with Shift and Command |
| `ui.selectable_by(\|row\| !row.is_heading)` | In the template of the rows: the user can choose only these. `.selectable_by(..)` of a table and a tree does the same |

A removed row does not stay selected.

### Scrolling

| Entry | Meaning |
| --- | --- |
| `cx.reveal(&element_ref)` | Scrolls until the element is visible |
| `cx.reveal_row(&list_ref, row_id)` | The same for a row that may have no elements |
| `.scroll_handle(&self.log)` with a `ScrollHandle` | `offset()`, `area_size()`, `content_size()`, `set_offset(at)`, `scroll_to_end()`, `is_at_end()` |
| `.axes(ScrollAxes::Both)`, `.bars(ScrollBars::Always)`, `.stay_at_end(true)` | |
| `RowHeight::by(\|x\| ..)`, `RowHeight::measured(40.)` | In place of the row height. Both also take sizes of the theme, such as `theme::ROW_HEIGHT` |
| `LazyList::new(source)` with a `RowSource` | Rows that are not in memory. `.update(..)` tells that they changed |

## Controls

A control is a struct with its settings. A function makes it, and `ui.add` shows it. Width, `disabled` and other
properties work after `ui.add(..)`.

```rust,ignore
ui.add(checkbox(&self.wrap, "Wrap lines"));
ui.add(stepper(&self.count, "Count")).width(160.);
```

Buttons and text inputs are methods of `ui`. `ui.button(..)` can be `primary()`, `quiet()` or `danger()`. See
[Ready-made controls](#ready-made-controls) for the others.

Option labels for `select`, `radio`, `segmented` and `tabs` accept `Into<Text>`.
Pass a `&Value<String>` to keep a label live. The selected label and type-ahead search follow changes.
`combobox` also accepts reactive text for `empty_text`.

### Own controls

```rust,ignore
struct Stepper {
    value: Binding<i32>,
    name: Text,
}

fn stepper(value: impl Into<Binding<i32>>, name: impl Into<Text>) -> Stepper {
    Stepper { value: value.into(), name: name.into() }
}

impl<V: 'static> Control<V> for Stepper {
    fn show(self, ui: &mut Ui<'_, V>) {
        ui.control(self, |this, ui| {
            ui.row().gap(4.).show(|ui| {
                ui.label(&this.name);
                ui.button("-").on_click(|this, _| this.value.propose(this.value.get() - 1));
                ui.button("+").on_click(|this, _| this.value.propose(this.value.get() + 1));
            });
        });
    }
}
```

| Entry | Meaning |
| --- | --- |
| `Control<V>` | The trait. Its one method is `show(self, ui)` |
| `ui.control(state, \|this, ui\| ..)` | Elements whose functions get the state of the control as `this` |
| `Binding<T>` | The value of a control. `From<&Value<T>>` writes, `From<&Derived<T>>` only shows. `get`, `with`, `propose(x)`, `commit(&listener)` |
| `.on_propose(ui, \|this, x, cx\| ..)` of the control | Replaces writing by a listener. The control stores it with `binding.on_propose(ui, f)` |
| `Prop<T>`, `Text` | A property or a text that the control stores and passes on. A value, a `&Value` or a `&Derived`. `get` reads it |
| `Listener<E>`, `ui.listener(\|this, event, cx\| ..)`, `cx.listener(..)` | A function of the view that a control can store and `call`. It does not keep the view alive |
| `Listens` | What gives a listener its view: `Ui`, `Cx`, `Setup` or `WeakEntity`. A method of a control takes it before the function |
| `Content`, `ui.content(\|this, ui\| ..)`, `ui.insert(&content)` | Elements of the application inside a control |
| `ui.content_from(\|this\| key, \|key, ui\| ..)` | The same, but it runs again only if `key` differs, or a value that it reads |
| `ui.keep(key, \|\| init)` | State that the control keeps while it is shown. Two keys with the same `Hash` are the same key |
| `ui.add_keyed(key, control)` | In a loop: the state of the control follows the key |

## Popups and dialogs

```rust,ignore
ui.button("Unit").on_click(|this, _| this.is_open.set(true));
ui.popup(&self.is_open, |this, ui| { .. }).side(Side::Below).match_width();

ui.dialog(&self.review, |this, review, ui| { .. });
```

| Entry | Meaning |
| --- | --- |
| `ui.overlay(\|this, ui\| ..)` | Above all of the window, also above dialogs. `align_self` and `margin` place it. See [Dialogs](design-0.3-dialogs.md#overlays) |
| `ui.popup(&open, \|this, ui\| ..)` | Shows the content next to **the element before it**, while the `Value<bool>` is true |
| `.side(Side)`, `.align(Align)`, `.distance(n)`, `.match_width()` | Its place. If there is no room, it takes the other side |
| `ui.hover_card(\|this, ui\| ..)` | The same while the pointer is on the element before it |
| `ui.dialog(&item, \|this, item, ui\| ..)` | A modal dialog while the `Value<Option<T>>` is `Some`. The item needs `Clone + PartialEq`. An `Entity` has this |
| `ui.dialog_by(&item, \|item\| key, ..)` | The same with a key |
| `.backdrop(color)` | The color behind a dialog |
| `.on_close_request(\|this, cx\| ..)` | Runs before Escape or a press outside closes. `cx.prevent_default()` refuses |

`.at([x, y])` puts it at a point of the window. Without settings, a popup is directly below and starts at the same edge.

RXUI closes a popup by setting the value to `false`, and a dialog by setting it to `None`. Escape closes the one in
front. A press outside closes a popup, but not a dialog.

A dialog gives the focus to its first input and takes it back at the end. Tab stays inside. Enter presses the
`default_button()`.

## Focus and keys

| Entry | Meaning |
| --- | --- |
| `cx.focus(&element_ref)`, `cx.blur()` | Moves the focus |
| `Key` | `Char('s')`, `Enter`, `Escape`, `Tab`, `Backspace`, `Delete`, `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`, `F(5)`, `Menu` |
| `.with_command()`, `.with_shift()` | A key with modifiers, for shortcuts and tests |
| `KeyCode` | A place on the keyboard, for `on_raw_key` |

The order of a key: `on_key_capture` from the outside inwards, then `on_key` of the focused element, then the control
itself, then `on_key` of the elements around it. What is left does Tab, Escape and the default button. So a shortcut
`d` of a page does not run while the user types in an input.

`e.key == Key::Char('d')` in `on_key` is also true with Command. Use `on_shortcut`.

## Drawing

`ui.canvas(|this, c| ..)` runs again when something that it read changes. The origin is the top left of the element.

| Entry | Draws |
| --- | --- |
| `ui.canvas_layers().layer(draw).layer(overlay)` | [Independently retained drawings with shared pointer targets](drawing.md#retained-layers) |
| `c.clipped(rect, \|c\| ..)` | Nested bounds for drawing and picking |
| `c.fill_gradient(rect, radius, gradient)` | A linear or radial gradient |
| `c.fill_gradient_stops(rect, radius, gradient, stops)` | More colors between the endpoints |
| `CanvasPath::from_svg(data)` | Parse SVG path data into reusable contours |
| `c.fill_paths(&contours, color)` | Even-odd fill of all contours together |
| `c.stroke_dashed(&path, stroke, pattern, offset)` | Alternating dash and gap lengths |
| `c.clipped_path(&path, \|c\| ..)` | An even-odd clip for drawing and picking |
| `c.textured_mesh(&image, &vertices, &indices)` | Triangles using `TextureVertex::new(position, uv)` |
| `c.mesh(&vertices, &indices)` | Triangles using `MeshVertex::new(position, color)` |
| `c.size()` | The size of the element |
| `c.line(a, b, stroke)`, `c.polyline(points, stroke)`, `c.arc(center, radius, angles, stroke)` | Lines |
| `CanvasPath::new(start)`, `line_to`, `quadratic_to`, `cubic_to`, `close` | A reusable contour |
| `c.stroke_path(&path, stroke)`, `c.fill_path(&path, color)` | [Curved outlines and fills](drawing.md#curves) |
| `c.rect(rect, radius, stroke)`, `c.circle(center, radius, stroke)`, `c.polygon(points, stroke)` | Outlines |
| `c.fill_rect(rect, radius, color)`, `c.fill_circle(center, radius, color)`, `c.fill_polygon(points, color)` | Surfaces |
| `c.image(&image, rect, radius)` | An `Image` that fills the rectangle |
| `c.text(at, text, TextStyle::new(12., color))` | A short text. `TextStyle` has `align(x, y)`, `font_weight`, `tabular` |
| `c.series(&series, &plot, stroke)` | A curve with many samples |
| `c.transformed(transform, \|c\| ..)` | The content moved, turned or scaled |
| `c.target(id, \|c\| ..)` | A part that the pointer finds. `PointerEvent::target` has the ID |
| `Stroke::new(width, color)`, `.flat()` | A line with round ends, or flat ones |
| `stroke.join(StrokeJoin::Bevel)`, `stroke.join(StrokeJoin::Miter(4.))` | Cut or pointed corners |
| `stroke.preserve_points()` | Skip subpixel reduction for long round strokes |
| `Transform::offset([x, y])`, `rotation(radians)`, `scale(factor)`, `a * b` | |

A `Series` holds the newest samples: `Series::new(capacity)`, `push`, `extend`, `clear`, `range`. A
`Plot::new(rect, value_range)` turns samples into places: `from_right()`, `samples(first..last)`, `point`, `sample_at`. A contour
with more than `Canvas::MAX_POINTS` points after reduction uses triangle tessellation.

## Accessibility

Labels, buttons, inputs, lists and dialogs are known to screen readers without work. For an own control:

| Property | Live | |
| --- | :---: | --- |
| `accessibility_role(Role)` | | |
| `accessibility_label(text)`, `_description`, `_value` | Yes | |
| `accessibility_checked(Checked)`, `_selected`, `_expanded`, `_active`, `_hidden`, `_invalid` | Yes | |
| `accessibility_number(value, [min, max], step)`, `_level(n)`, `_live(Live)`, `_modal(bool)` | | |
| `accessibility_controls(&reference)`, `_labelled_by(&reference)` | | |
| `accessibility_items(\|this, items\| ..)` | | Parts of a canvas: `items.add(id, role, rect).label(..)` |
| `on_accessibility_press`, `on_accessibility_change` | | `\|this, id: u32, cx\|`, `\|this, value: f32, cx\|` |
| `on_accessibility_expand` | | `\|this, is_open: bool, cx\|`. Without it, the element gets a click |

## Application and windows

| Entry | Meaning |
| --- | --- |
| `App::new(id).run(\|cx\| ..)` | Starts the application |
| `App::run_single(\|launch, cx\| ..)` | Receives the initial and subsequent launches on the UI thread |
| `App::on_open_files(\|paths, cx\| ..)` | Receives document paths from Finder and the Dock |
| `.icon`, `.font`, `.font_file`, `.font_family`, `.system_fonts`, `.closing_shortcuts`, `.texts`, `.themes`, `.theme_mode`, `.density`, `.rendering`, `.keep_running` | Settings of `App`. See [Application](design-0.3-app.md#what-belongs-to-app) |
| `cx.open_window(options, &entity)` | Opens a window. Returns a `WindowHandle` |
| `WindowOptions::new(title)` | The title can be a `&Value`. `size`, `min_size`, `max_size`, `background`, `fullscreen`, `resizable`, `frame`, `always_on_top`, `saved_as(name)`, `commands_from(&element)`, `theme`, `video` |
| `cx.window()` | The `WindowHandle` of this listener. `None` if no window shows the view, as in a message from another thread |
| `window.focus()`, `close()`, `request_close()`, `is_open()` | |
| `window.position()` | Where the window is. `None` on Wayland and in a browser. It follows no value |
| `window.set_fullscreen(bool)`, `is_fullscreen()`, `has_focus()` | |
| `window.lock_pointer()`, `unlock_pointer()`, `pointer_lock()`, `set_cursor_hidden(bool)` | |
| `unlock_pointer()` | A free function, for a panic hook |
| `cx.request_quit()`, `cx.quit()` | With and without asking the windows |
| `cx.write_clipboard(&text)`, `cx.read_clipboard(\|this, text: Option<String>, cx\| ..)` | |
| `cx.write_clipboard_image(&image)`, `cx.read_clipboard_image()` | Desktop images |
| `cx.write_clipboard_files(&paths)`, `cx.read_clipboard_files()` | Desktop file references |
| `ui.system()`, `cx.system()` | Values such as `color_scheme` and `reduce_motion` |
| `cx.capture_pointer()`, `cx.element_rect()` | In a listener: keeps the pointer, and the place of the element |

To ask before a window closes or the application quits, a view adds
`cx.on_close_request(|this, request, cx| ..)` in `Entity::new_with`. `cx.prevent_default()` refuses, and
`request.repeat()` asks again later.

| Files | |
| --- | --- |
| `cx.pick_file(dialog, \|this, path, cx\| ..)`, `pick_files`, `pick_folder`, `save_file` | The dialogs of the system |
| `cx.open_url("https://..")`, `cx.open_file(path)`, `cx.reveal_file(path)` | Another program opens it, or the file manager shows it |
| `FileDialog::new().title(..).folder(..).file_name(..).filter(..)` | What they show |

### Commands and menus

| Entry | Meaning |
| --- | --- |
| `Command::new("Save").with_shortcut(Key::Char('s').with_command())` | An action with a name and a key |
| `.on_command(&command, \|this, cx\| ..)` | An element does it. The one with the focus and those around it come first. Without a focus, only the outermost element of a view gets commands |
| `.on_command_when(&command, \|this\| bool, ..)` | The same while the condition is true. Else the command is disabled |
| `ui.button("Save").command(&command)` | Runs it, and is disabled with it |
| `command.hint()`, `command.shortcut()` | The name with the key, for a tooltip, and only the key |
| `cx.set_menus(MenuBar::standard().menu(Menu::new("View").item(MenuItem::command(&zoom))))` | The menu bar of macOS |
| `MenuItem::new(title).on_click(ui, \|this, cx\| ..)` | An item without a command |
| `Menu::new("View").heading("Panels")` | A heading above the next items |
| `cx.set_texts(\|text\| ..)`, `App::texts(..)` | Own texts for "More", "Dismiss" and the standard menus. See [Texts of RXUI](design-0.3-app.md#texts-of-rxui) |
| `.checked(&value)`, `.disabled(&value)`, `.icon(Icon::SAVE)` | Of an item. The first two also take a `bool`. Only menus in the window and toolbars show the icon |
| `menu.entries()`, `item.choose(cx)` and others | To show a menu in an own control |

In a browser, `web::WebCanvas::new("element-id").font(..).spawn(|| entity)` starts the same view.

## Tasks and threads

| Entry | Meaning |
| --- | --- |
| `cx.after(time, \|this, cx\| ..)` | One call later. Returns a `Task` |
| `cx.spawn(future, \|this, result, cx\| ..)` | Asynchronous work on another thread |
| `cx.spawn_blocking(\|\| .., \|this, result, cx\| ..)` | Files and long computations |
| `cx.spawn_local(future, ..)` | For futures that are not `Send` |
| `Task` | Dropping it ends the task. Store it, or call `.detach()` to leave it to the entity |
| `cx.sender(\|this, message, cx\| ..)` | A `Sender` for other threads. Each message arrives in order. `send` fails if the queue is full, the view is gone, or something called `close()` |
| `value.writer()` | For other threads if only the newest value counts |

An `Entity`, a `Value` and the other handles stay on the thread of the windows. Only `Writer` and `Sender` go to others.

## Tests

`TestUi` runs a view without a window.

| Entry | Meaning |
| --- | --- |
| `t.clipped_controls()` | Controls that scrolling cannot reveal fully |
| `TestUi::new(state, [w, h])`, `TestUi::of(&entity, size)` | |
| `click(x)`, `double_click(x)`, `click_at(point)`, `hover(x)`, `drag(..)`, `scroll(..)` | |
| `write("text")`, `key(Key::Enter)` | To the element with the focus |
| `find(x)`, `find_all(x)`, `has(x)`, `texts()` | `find` fails if there is not exactly one. It returns `text`, `role`, `name`, `value`, `rect`, … |
| `"Save"`, `Role::Dialog`, `(Role::Button, "Save")`, `&element_ref` | What to look for. `Find::containing(..)`, `Find::key(..)`, `.inside(x)`, `.nth(i)` for more |
| `focused()`, `unnamed()`, `warnings()` | The focus, elements without a name for screen readers, and warnings of debug builds |
| `advance(time)`, `settle()`, `frame()`, `resize(size)`, `finish_tasks()` | Time, frames, and tasks of other threads |
| `read(\|state\| ..)`, `update(\|state, cx\| ..)`, `view()` | The state |
| `open(&entity, size)`, `close(id)`, `windows()`, `switch_to(id)` | Several windows |
| `picture(scale)` | The pixels of the window |
| `clipboard()`, `copy(text)`, `file_dialog()`, `choose_files(paths)`, `opened()`, `drop_files(paths, x)`, `choose_menu(title)`, `set_system(state)` | The system, without a real one |
| `request_close()`, `request_quit()`, `has_quit()` | |
| `window_event(event)`, `requested()` | What the system reports, and what the view asked of it |
| `raw_key(event)`, `raw_motion(event)` | Input for `on_raw_key` and `on_raw_motion` |
| `scroll_in(x, phase, delta)` | A step of a touchpad gesture |

A string finds visible text, and only the text itself. An input, an icon button and all else with a name for
screen readers need the role too: `t.click((Role::TextInput, "Search"))`, `t.click((Role::Button, "More"))`.

## Mistakes that are easy to make

| Mistake | What you see | Do this |
| --- | --- | --- |
| `ui.label(self.name.get())` | Never changes. Warning in debug builds | `ui.label(&self.name)` |
| Reading a value or a field in a template of rows | Never changes. Warning in debug builds | Read it in a function with `\|this, row\|` |
| `on_propose` that does not set the value | The input does not accept text. Warning in debug builds after the third time | Set the value, or use `cx.on_change` |
| A plain field changes without `cx.notify()` | Old content. Warning in debug builds | A `Value`, or `cx.notify()` |
| `cx.after(..);` without keeping the task | Nothing runs. The compiler warns | Store the `Task`, or `.detach()` |
| `cx.on_change` in `on_mount` | It runs once more for each time the view was shown. Warning in debug builds | `Entity::new_with` |
| `border_color` without `border` | No border. Warning in debug builds | Set both |
| An element between a popup and its button | The popup is at the wrong element | Write the popup right after its button |
| `on_command`, `on_shortcut` or `on_key` on an element inside of the view | Nothing happens while nothing has the focus. Warning in debug builds for a command | Put it on the outermost element of the view, or give the focus to something inside with `cx.focus` |
| `.on_click(Self::save)` for `fn save(&self, ..)` | "Type mismatch in function arguments", because a listener gets `&mut self` | `.on_click(\|this, cx\| this.save(cx))` |
| A listener inside of the function for a `tree` or a `table` | "Type annotations needed". Rust does not know the view there | Name it: `\|this, row, cx\|` |
| `offset` outside a `stack` | Nothing. Warning in debug builds | `translate`, or a `stack` |
| `fill_height()` directly in `ui.scroll()` | As high as the content, which is nothing for a block. Warning in debug builds | A height |
| `ui.popup` before its button | The popup belongs to what is around it. Warning in debug builds if that fills the window | Write the popup right after its button |
| `ui.text_input(&derived)` without `on_propose` | Typing does nothing. Warning in debug builds | `on_propose`, or `ui.label(..).selectable()` |
| One `ElementRef` for two elements | `cx.focus` finds only one of them. Warning in debug builds if both are written in the same place | One for each |
| `focusable(true)` with `on_click` | Space and Enter do nothing. Warning in debug builds | `pressable()` |
| `ui.row();` without `.show(..)` | Nothing. Warning in debug builds | `ui.row().show(\|ui\| ..)` |
| More than 256 elements, parts and views inside of each other, or a view that shows itself | A panic that says so | Rows with an indent for deep data |

## Movement

| Entry | Meaning |
| --- | --- |
| `value.animate_to(x, Spring::default())` | Moves a `Value` with a number or an array of numbers. `set` ends it |
| `Spring::new(response, damping)` | The time that a movement takes about, and how it ends. With 1 it does not swing |
| `.transition(spring)` | Colors, opacity and `translate` of this element move to their new values |
| `.enter_from(pose)`, `.exit_to(pose)` | How the element looks before it enters and after it leaves |
| `Pose::FADED`, `Pose::offset([x, y])`, `.with_offset([x, y])` | Invisible, at another place, or both |

With `reduce_motion` in the system, all of this happens at once.

## For hosts and renderers

An application does not need these modules.

| Module | For |
| --- | --- |
| `rxui::video` | `video::stream()` gives a `VideoStream` for `ui.video(&stream)` and a `VideoWriter` for the thread of a camera |
| `rxui::embed` | A view inside of another program: `Embedded` and `Painter`. See [Application](design-0.3-app.md#rxui-in-another-program) |
| `rxui::render` | Fonts and backends for `embed` and custom renderers |
| `rxui::render::wgpu` | Matching wgpu types for [`Image::from_wgpu`](images.md#a-wgpu-viewport-inside-a-desktop-window) with the `wgpu` feature |
| `rxui::web` | `WebCanvas`, in a browser |

## Ready-made controls

These are in `rxui::controls`. `ui.add(..)` shows one and gives its builder. All take a `Binding` and
have `on_propose`. [Controls](design-0.3-controls.md#the-ready-made-controls) describes them.

| What | Calls |
| --- | --- |
| Checkbox, switch | `checkbox(&on, "Wrap")`, `switch(&on, "Wi-Fi")` |
| Radio, segmented | `radio(&unit).option(Unit::Deg, "Degrees")`, `segmented(..)`. `.options(all)` takes them from data |
| Slider, number field | `slider(&gain).range(0., 1.).step(0.1)`, `number_field(&size).range(6., 72.)` |
| Select, combobox | `select(&size).option(..)`, `.options(all)`, `combobox(&items, \|item\| item.name.clone())` |
| Tabs, disclosure | `tabs(&page).tab(Page::Log, "Log")`, `disclosure(&open, "Advanced")` |
| Split | `split_row(&position, first, second)`, `split_column(..)` |
| Table | `table(&rows, 22.).column(key, "Name", Width::fill(80.), \|_, row, out\| ..).sort(&sort).selection(&selection)` |
| Reorderable columns | `.column_order(&order).on_reorder(ui, handler)` after defining the columns |
| Tree | `tree(&state, \|ui\| ..).selection(&selection)`, with `TreeState::new(&nodes, key, parent)`. `nodes` can be a derived list |
| Menu | `menu(&is_open, &menu)`, `context_menu(&at, &menu)` with a `Value<Option<[f32; 2]>>` |
| Toolbar | `toolbar(\|bar\| { bar.item(item); bar.labeled_item(item); bar.menu(menu); bar.separator(); bar.content(content); bar.content_or(content, item); })` |
| Vertical toolbar | `toolbar(…).vertical()` |
| Dock | `dock(&state)` with `DockState::new(DockNode::row(position, DockNode::tabs(["files"]), ..))` and `state.add("files", DockPanel::new("Files", &view))` |
| Toasts | `toasts(&list)` with `Toast::new("Saved").tone(..).action("Undo", cx, \|this, cx\| ..).timeout(..)` |
| Field, callout | `field("Name").error(&mistake).show(ui, \|ui\| ..)`, `callout(Tone::Danger, "..")` |
| Progress, spinner | `progress(&part)`, `indeterminate_progress()`, `spinner()` |
| Buttons of a dialog | `ui.add(dialog_buttons(ui).affirmative(\|ui\| ..).alternative(\|ui\| ..).cancel(\|ui\| ..))` |

## Possible additions

The macro `ui!` is a shorter form of the same calls and is not decided. See
[Templates](design-0.3-templates.md#the-macro).
