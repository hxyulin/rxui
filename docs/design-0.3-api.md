# RXUI 0.3 API

This page is the reference of the finished API. Someone who has read only this page should be able to write an
application.

It uses the names that 0.3.0 should have. Marks show how far the code is on 2026-12-26:

| Mark | Meaning |
| --- | --- |
| None | Built in `crates/rxui-slice` with this name |
| `(now: x)` | Built, but under the name or in the form `x` |
| **(new)** | Not built. The linked page or [the list of changes](design-0.3-api-changes.md) describes it |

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
use rxui::prelude::*;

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
        if let Some(draft) = self.draft.get() {
            let name = draft.read(|draft| draft.name.get());
            self.tasks.push(Todo { name, is_done: false });
        }
        self.draft.set(None);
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
            ui.column().width(320.).padding(16.).gap(8.).show(|ui| {
                draft.read(|draft| {
                    ui.text_input(&draft.name).placeholder("Name");
                });
                ui.row().gap(8.).show(|ui| {
                    ui.spacer();
                    ui.button("Cancel").on_click(|this, _| this.draft.set(None));
                    ui.button("Add").default_button().on_click(|this, _| this.add());
                });
            });
        });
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

The same program was compiled and tested with the names of today. It differs in `App`, `ListValue::from`,
`derive_list`, `ListValue::update` and `.selection`, which do not exist yet in this form.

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
| `state_property` is the look in a state | `hover_background` |
| `raw` comes from the device, before the system changes it | `on_raw_key` |
| `with` reads in place, `get` clones, `set` replaces, `update` changes in place | |
| `XRef` names something. `XHandle` acts on something | `ElementRef`, `WindowHandle` |
| Settings are methods that return `Self`, not fields | `WindowOptions::new("Log").size(..)` |
| A `bool` that is read starts with `is_` or `has_` | `is_selected` |
| A free function acts on the whole thread. Everything else is a method of what it acts on | `unlock_pointer()` |

Sizes and positions are `f32` in logical pixels. A size is `[width, height]`, a point `[x, y]`, a rectangle
`[x, y, width, height]`.

**What can grow.** Keys, pointer buttons, cursors, roles, changes of a window and errors can get more variants, so
a `match` needs a last arm for the others. Events can get more fields. `RawKeyEvent::new` and `MotionEvent::new`
create one for a host or a test. All other enums, such as `Side` and `Align`, are complete.

**What only RXUI implements.** `Source`, `ListSource`, `Property`, `IntoText`, `InputText`, `OpenState`,
`DialogState`, `Surface` and `Placed` are closed. A control can name them for what it accepts. Own types go
through a `Value` or a `Derived`, because RXUI has to know who follows them.

## Elements

`ui` is `&mut Ui<V>`. Each call adds an element after the ones before it and returns a builder.

| Call | Creates |
| --- | --- |
| `ui.row()`, `ui.column()` | Children side by side, or below each other. `.show(\|ui\| ..)` adds the children |
| `ui.stack()` | Children above each other. `.show(..)` |
| `ui.scroll()` | A column that scrolls. `.show(..)` |
| `ui.wrap()`, `ui.grid()` | Lines that wrap, and tracks **(new)** |
| `ui.scaled([w, h])` | A picture of a fixed size, scaled to the space. `.show(..)` (now: `fit`) |
| `ui.block()` | A box without children |
| `ui.spacer()` | Empty space that fills |
| `ui.divider()` | A line between children **(new)** |
| `ui.label(text)` | A text you have: a string, a number, a `&Value` or a `&Derived` |
| `ui.text(\|this, out\| ..)` | A text you write. `out.push(&str)`, `out.number(value, decimals)`, `write!(out, ..)` |
| `ui.button(text)` | A button |
| `ui.icon(Icon::SAVE)`, `ui.icon_button(icon, name)` | An icon, and a button with one. The name is for screen readers **(new)** |
| `ui.text_input(&value)` | One line of text that writes to the value |
| `ui.text_input_with(\|this, out\| ..)` | One line of text that only proposes. Needs `on_propose` |
| `ui.text_area(&value)` | Several lines. `min_lines`, `max_lines` **(new)** |
| `ui.canvas(\|this, c\| ..)` | A picture that you draw. See [Drawing](#drawing) |
| `ui.video(&stream)` | A live video |
| `ui.view(&entity)` | Another view |
| `ui.movable(&movable)` | A view that can move between places and windows and keeps its elements |
| `ui.add(control)` | A control. See [Controls](#controls) |

### Structure that changes

| Call | Shows |
| --- | --- |
| `ui.part(\|this, ui\| ..)` | What the function creates. All of it runs again when something that it read changes |
| `ui.when(\|this\| bool, \|this, ui\| ..)` | The content while the condition is true |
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
| `shrink_width()`, `shrink_height()` | | As large as the content, but at most the space that is left (now: `shrink` for the width) |
| `min_width(n)`, `max_width(n)`, `min_height(n)`, `max_height(n)` | | Limits |
| `padding(n)`, `padding_x`, `padding_y`, `padding_left`, `padding_top`, `padding_right`, `padding_bottom` | | Space inside (now: `padding` and `paddings([l, t, r, b])`) |
| `margin(n)` and the same six | | Space outside (now: `margin` and `margins([..])`) |
| `gap(n)`, `align(Align)`, `justify(Justify)` | | For row, column and scroll: space between children, their place across, and along |
| `align_self(x, y)` | | The place of this element in its parent |
| `offset([x, y])` | Yes | The place in a `stack`. Lays out again |
| `translate([x, y])` | Yes | Moves only the picture. Cheap, for animations |

**Without a size,** text and buttons are as large as their content. A container in a column takes its width, and one in
a row takes its height. Along the direction it is as large as its content. `align(Align::Start)` turns this off.

`Align` is `Start`, `Center`, `End`. `Justify` also has `SpaceBetween`.

### Look

| Property | Live | Meaning |
| --- | :---: | --- |
| `background(color)` | Yes | Also takes a `Gradient` **(new)** |
| `color(color)` | Yes | Of text and icons |
| `border(n)`, `border_color(color)` | Yes | Both are needed |
| `border_top(n)`, … | | One side **(new)** |
| `radius(n)` | Yes | `radii([..])` for each corner **(new)** |
| `opacity(f)` | Yes | Of the element with its content |
| `shadow(shadow)` | | `Shadow::new(color).offset(x, y).blur(n)` (now: `shadow(blur, color)`) |
| `hover_background`, `pressed_background`, `focus_border_color` | | The look in a state (now: `focus_border`) |
| `clip()` | | Cuts the content at the edge |
| `cursor(Cursor::Hand)` | | The pointer above the element |

### Text

For labels, texts, buttons and inputs.

| Property | Live | Meaning |
| --- | :---: | --- |
| `font_size(n)`, `line_height(n)` | Yes | |
| `font_weight(600)` | | (now: `weight`) |
| `text_role(TextRole::Heading)` | | Size, weight and role for screen readers together **(new)** |
| `italic()`, `monospace()`, `font_family(f)` | | **(new)** |
| `tabular()` | | Digits of the same width |
| `text_align(Align)`, `wrap()` | | |
| `selectable()` | | The user can select and copy. Also on a container **(new)** |
| `bind_text(\|this, out\| ..)` | | For a button: a text that you write |
| `placeholder("..")`, `password()` | | For an input. `password` is **new** |

Several styles in one text: `out.bold().push(..)`, `out.color(c)`, `out.monospace()`, and `out.link(id)` with
`.on_link(|this, id, cx| ..)` **(new)**.

### Behavior

| Property | Live | Meaning |
| --- | :---: | --- |
| `disabled(bool)` | Yes | For the element and all inside: no input, and a paler look |
| `inert(bool)` | Yes | The same without the look **(new)** |
| `focusable(bool)` | | Takes part in Tab |
| `pressable()` | | Focusable, and Enter and Space click it |
| `pointer_events(false)` | | The pointer goes through |
| `default_button()` | | For a button in a dialog: Enter presses it |
| `reference(&element_ref)` | | Names the element for `cx.focus`, `cx.reveal` and tests |
| `key(key)` | | A name for tests and tools |
| `tooltip("..")` | Yes | **(new)** |

### Color and theme

| Entry | Meaning |
| --- | --- |
| `Color::hex(0xff8800)`, `Color::rgb(r, g, b)`, `Color::rgba(r, g, b, a)`, `.with_alpha(f)` | An own color, with numbers from 0 to 255 (now: `scene::Paint`, `Paint::rgba`) |
| `Color::NONE` | Nothing is drawn |
| `theme::SURFACE`, `theme::TEXT_MUTED`, `theme::SUCCESS`, … | Colors of the theme. They follow light and dark **(new)** |
| `theme::ROW_HEIGHT`, `theme::CAPTION`, … | Sizes of the theme. They follow the density **(new)** |
| `Theme::light()`, `Theme::dark()`, `.with_color(name, color)`, `.with_size(..)`, `.own_colors([..])` | Own themes **(new)** |
| `cx.set_theme_mode(ThemeMode::Dark)`, `cx.set_density(Density::Compact)` | From a listener **(new)** |

[Style](design-0.3-style.md) has the full lists.

## Events

Each listener gets `this` first and `cx` last. In a row, `row` comes second: `|this, row, cx|`, `|this, row, e, cx|`.

| Listener | Function | Runs |
| --- | --- | --- |
| `on_click` | `\|this, cx\|` | Press and release on the element, or its keys |
| `on_double_click` | `\|this, cx\|` | **(new)** |
| `on_context_menu` | `\|this, e: &PointerEvent, cx\|` | The second button, or the key for it **(new)** |
| `on_pointer_down`, `on_pointer_move`, `on_pointer_up` | `\|this, e: &PointerEvent, cx\|` | `position`, `local` (in the element), `drag`, `button`, `target` (in a canvas) |
| `on_wheel` | `\|this, e: &WheelEvent, cx\|` | `position`, `delta` |
| `on_hover` | `\|this, is_over: bool, cx\|` | The pointer comes or goes (now: `&bool`) |
| `on_focus` | `\|this, is_focused: bool, cx\|` | The focus comes or goes (now: `&bool`) |
| `on_key` | `\|this, e: &KeyEvent, cx\|` | A key, with `key`, `modifiers`, `is_repeat` (now: `repeat`) |
| `on_shortcut` | `(Key::Char('s').with_command(), \|this, cx\| ..)` | Exactly this key with exactly these modifiers **(new)** |
| `on_raw_key` | `\|this, e: &RawKeyEvent, cx\|` | The place on the keyboard, `code`, `is_pressed`, `is_repeat` (now: `pressed`, `repeat`) |
| `on_raw_motion` | `\|this, e: &MotionEvent, cx\|` | Motion while the pointer is locked (now: `on_motion`) |
| `on_window` | `\|this, e: &WindowEvent, cx\|` | Focus, lock, fullscreen, and `CloseRequest` **(new)** (now: `WindowChange`) |
| `on_propose` | `\|this, text: String, cx\|` | For an input: the user wants this text. See [Two ways to edit](#two-ways-to-edit) (now: `on_change`, `TextChange`) |
| `on_submit` | `\|this, cx\|` | For an input: Enter |
| `on_close_request` | `\|this, cx\|` | For a popup or dialog: the user wants to close it |
| `on_drag_start`, `on_drag_over`, `on_drag_leave`, `on_drag_end`, `on_drop` | | Dragging with data, also files. See [Interaction](design-0.3-interaction.md#dragging-with-data) **(new)** |

`on_click`, `on_pointer_down`, `on_wheel` and `on_key` also exist as `on_x_capture`. These run from the outside inwards,
before the others.

**Events go from the inside outwards.** `cx.stop_propagation()` ends this. `cx.prevent_default()` stops what RXUI itself
would do, such as closing a dialog.

`Modifiers` has `shift`, `control`, `alt`, `meta`, and `command()`, which is Command on macOS and Control elsewhere.
`cx.modifiers()` gives them in each listener **(new)**.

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
| `Entity::new_with(\|cx\| state)` | The same. `cx` can add `on_change`, `sender` and `listener` before the state exists. `Entity::new_with(Tasks::new)` works with `fn new(cx: &mut Setup<Self>) -> Self` (now: `Entity::build`) |
| `.read(\|state\| ..)`, `.update(\|state, cx\| ..)` | |
| `.downgrade()`, `WeakEntity::upgrade()` | A handle that does not keep it alive |
| `cx.entity()`, `ui.entity()` | The entity of this view |
| `cx.notify()` | A plain field has changed. Bindings, parts, conditions and functions of rows run again, in all windows |

## Lists

| Entry | Meaning |
| --- | --- |
| `ListValue::new()`, `ListValue::from(vec)`, `.collect()` | A list with an ID for each row (now: `new(rows)`) |
| `.push(x)`, `.insert(i, x)`, `.extend(rows)` | `extend` is **new** |
| `.set(i, x)`, `.update(id, \|x\| ..)` | Changes one row (`update` is **new**) |
| `.remove(i)`, `.take(id)`, `.retain(\|x\| ..)`, `.clear()`, `.move_row(from, to)` | (`take`, `retain` and `clear` are **new**) |
| `.replace(rows, \|x\| key)` | All rows. Those with the same key keep their ID and elements |
| `.len()`, `.is_empty()`, `.get(i)`, `.with(\|rows\| ..)`, `.find(id)`, `.position(id)` | `i` is the index, `id` is a `RowId`. `find` gives the row, `position` its index |
| `.derive_list(\|rows: &mut Vec<Row<T>>\| ..)` | A `DerivedList` that is filtered or sorted. It keeps IDs (now: the function `derive_list(&list, ..)`) |
| `value.derive_list_by(\|x\| key)` | A list from a `Value<Vec<T>>` (now: the function `derive_rows`) |
| `Row<T>`, `Row::id(&row)` | A row acts like its data. Its `RowId` stays the same when the list changes |

**The template.** In `ui.each(&list, |ui| ..)` and `ui.list(..)`, `ui` is a `RowUi`. It has the containers, `label`,
`button`, `scaled` and `video` of `Ui`. Functions get the row:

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
| `ui.list(..).selection(&selection)` | A click and the arrow keys choose, the row stays visible, and it has the look and the role of a selected row **(new)** |
| `.get()`, `.is_selected(&row)` | |
| `.select(&row)`, `.set(Option<RowId>)`, `.clear()` | (now: `select(Option<RowId>)`) |
| `MultiSelection` | Several rows, with Shift and Command **(new)** |

A removed row does not stay selected **(new)**.

### Scrolling

| Entry | Meaning |
| --- | --- |
| `cx.reveal(&element_ref)` | Scrolls until the element is visible |
| `cx.reveal_row(&list_ref, row_id)` | The same for a row that may have no elements (now: takes the index) |
| `.scroll_handle(&self.log)` with a `ScrollHandle` | `offset()`, `area_size()`, `content_size()`, `set_offset(at)`, `scroll_to_end()`, `is_at_end()` **(new)** |
| `.axes(ScrollAxes::Both)`, `.bars(ScrollBars::Always)`, `.stay_at_end(true)` | **(new)** |
| `RowHeight::by(\|x\| ..)`, `RowHeight::measured(40.)` | In place of the row height **(new)** |
| `RowSource`, `Rows` | Rows that are not in memory **(new)** |

## Controls

A control is a struct with its settings. A function makes it, and `ui.add` shows it. Width, `disabled` and other
properties work after `ui.add(..)`.

```rust,ignore
ui.add(checkbox(&self.wrap, "Wrap lines"));
ui.add(slider(&self.gain).range(-12., 12.).step(0.5)).width(160.);
```

| Control | Call | |
| --- | --- | --- |
| Button | `ui.button("Save").primary().leading_icon(Icon::SAVE)`, `quiet()`, `danger()` | Kinds and icons are **new** |
| Checkbox, switch | `checkbox(&on, "Wrap")`, `switch(&on, "Wi-Fi")` | **(new)** |
| Radio, segmented | `radio(&unit).option(Unit::Deg, "Degrees")`, `segmented(..)` | **(new)** |
| Slider | `slider(&gain).range(0., 1.).step(0.1)` | **(new)** |
| Select, combobox | `select(&size).option(..)`, `combobox(&items, \|item, out\| ..)` | **(new)** |
| Number field | `number_field(&size).range(6., 72.)` | **(new)** |
| Tabs | `tabs(&page).tab(Page::Log, "Log")`. The content is `ui.switch(&page, ..)` | **(new)** |
| Split | `split_row(&position, first, second)` | **(new)** |
| Table, tree | `table(&rows, 22.).column(..).sort(&sort).selection(&selection)`, `tree(&nodes, \|ui\| ..)` | **(new)** |
| Menu | `ui.menu(&open, &menu)`, `ui.context_menu(&menu)` | **(new)** |
| Others | `toolbar`, `toasts`, `field`, `callout` | **(new)** |

[Controls](design-0.3-controls.md#the-ready-made-controls) describes them. Examples of a select and a slider exist in
`crates/rxui-slice/examples`, not in the library.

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
| `.on_propose(listener)` of the control | Replaces writing by a listener. The control stores it with `binding.on_propose(listener)` (now: `on_change`) |
| `Prop<T>`, `Text` | A property or a text that the control stores and passes on. A value, a `&Value` or a `&Derived` (now: the traits `Property`, `IntoText`) |
| `Listener<E>`, `ui.listener(\|this, event, cx\| ..)`, `cx.listener(..)` | A function of the view that a control can store and `call`. It does not keep the view alive (now: `Handler`, `handler`) |
| `Content`, `ui.content(\|this, ui\| ..)`, `ui.insert(&content)` | Elements of the application inside a control (now: `Slot`) |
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
| `ui.popup(&open, \|this, ui\| ..)` | Shows the content next to **the element before it**, while the `Value<bool>` is true (now: has a `Place` as second argument) |
| `.side(Side)`, `.align(Align)`, `.distance(n)`, `.match_width()` | Its place. If there is no room, it takes the other side (now: fields of `Place`) |
| `ui.hover_card(\|this, ui\| ..)` | The same while the pointer is on the element before it **(new)** |
| `ui.dialog(&item, \|this, item, ui\| ..)` | A modal dialog while the `Value<Option<T>>` is `Some`. The item needs `Clone + PartialEq`. An `Entity` has this |
| `ui.dialog_by(&item, \|item\| key, ..)` | The same with a key |
| `.backdrop(color)` | The color behind a dialog |
| `.on_close_request(\|this, cx\| ..)` | Runs before Escape or a press outside closes. `cx.prevent_default()` refuses |

Without settings, a popup is directly below and starts at the same edge.

RXUI closes a popup by setting the value to `false`, and a dialog by setting it to `None`. Escape closes the one in
front. A press outside closes a popup, but not a dialog.

A dialog gives the focus to its first input and takes it back at the end. Tab stays inside. Enter presses the
`default_button()`.

## Focus and keys

| Entry | Meaning |
| --- | --- |
| `cx.focus(&element_ref)`, `cx.blur()` | Moves the focus |
| `Key` | `Char('s')`, `Enter`, `Escape`, `Tab`, `Backspace`, `Delete`, `Left`, `Right`, `Up`, `Down`, `Home`, `End`, `PageUp`, `PageDown`, `F(5)` **(new)** |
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
| `c.size()` | The size of the element |
| `c.line(a, b, stroke)`, `c.polyline(points, stroke)`, `c.arc(center, radius, angles, stroke)` | Lines |
| `c.rect(rect, radius, stroke)`, `c.circle(center, radius, stroke)`, `c.polygon(points, stroke)` | Outlines (`rect` and `polygon` in this form are **new**) |
| `c.fill_rect(rect, radius, color)`, `c.fill_circle(center, radius, color)`, `c.fill_polygon(points, color)` | Surfaces (now: `rect`, `disk`, `polygon`) |
| `c.text(at, text, TextStyle::new(12., color))` | A short text. `TextStyle` has `align(x, y)`, `font_weight`, `tabular` (now: `Lettering`) |
| `c.series(&series, &plot, stroke)` | A curve with many samples |
| `c.transformed(transform, \|c\| ..)` | The content moved, turned or scaled (now: `with`) |
| `c.target(id, \|c\| ..)` | A part that the pointer finds. `PointerEvent::target` has the ID |
| `Stroke::new(width, color)`, `.flat()` | A line with round ends, or flat ones |
| `Transform::offset(x, y)`, `rotation(radians)`, `scale(factor)`, `a * b` | |

A `Series` holds the newest samples: `Series::new(size)`, `push`, `extend`, `clear`, `range`. A
`Plot::new(rect, value_range)` turns samples into places: `from_right()`, `samples(first..last)`, `point`, `sample_at`. One line
has at most `Canvas::MAX_POINTS` points (now: `MOST_POINTS`, 256). `series` has no such limit.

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

## Application and windows

| Entry | Meaning |
| --- | --- |
| `App::new(id).run(\|cx\| ..)` | Starts the application **(new)** (now: `Host::new`) |
| `.icon`, `.font`, `.font_family`, `.themes`, `.theme_mode`, `.density`, `.rendering`, `.keep_running` | Settings of `App`. See [Application](design-0.3-app.md#what-belongs-to-app) **(new)** |
| `cx.open_window(options, &entity)` | Opens a window. Returns a `WindowHandle` **(new)** |
| `WindowOptions::new(title)` | The title can be a `&Value`. `size`, `min_size`, `max_size`, `background`, `fullscreen`, `resizable`, `video` (now: a struct with fields) |
| `cx.window()` | The `WindowHandle` of this listener. `None` if no window shows the view, as in a message from another thread |
| `window.focus()`, `close()`, `request_close()`, `is_open()` | **(new)** |
| `window.set_fullscreen(bool)`, `is_fullscreen()`, `has_focus()` | |
| `window.lock_pointer()`, `unlock_pointer()`, `pointer_lock()`, `set_cursor_hidden(bool)` | |
| `unlock_pointer()` | A free function, for a panic hook |
| `cx.request_quit()`, `cx.quit()` | With and without asking the windows **(new)** |
| `cx.write_clipboard(&text)`, `cx.read_clipboard(\|this, text: Option<String>, cx\| ..)` | **(new)** |
| `ui.system()`, `cx.system()` | Values such as `color_scheme` and `reduce_motion` **(new)** |
| `cx.capture_pointer()`, `cx.element_rect()` | In a listener: keeps the pointer, and the place of the element |

To ask before closing, listen for `WindowEvent::CloseRequest` and call `cx.prevent_default()`.

In a browser, `web::WebCanvas::new("element-id").font(..).spawn(|| entity)` starts the same view.

## Tasks and threads

| Entry | Meaning |
| --- | --- |
| `cx.after(time, \|this, cx\| ..)` | One call later. Returns a `Task` |
| `cx.spawn(future, \|this, result, cx\| ..)` | Asynchronous work on another thread **(new)** |
| `cx.spawn_blocking(\|\| .., \|this, result, cx\| ..)` | Files and long computations **(new)** |
| `cx.spawn_local(future, ..)` | For futures that are not `Send` **(new)** |
| `Task` | Dropping it ends the task. Store it, or call `.detach()` to leave it to the entity |
| `cx.sender(\|this, message, cx\| ..)` | A `Sender` for other threads. Each message arrives in order. `send` fails if the queue is full, the view is gone, or something called `close()` |
| `value.writer()` | For other threads if only the newest value counts |

An `Entity`, a `Value` and the other handles stay on the thread of the windows. Only `Writer` and `Sender` go to others.

## Tests

`TestUi` runs a view without a window.

| Entry | Meaning |
| --- | --- |
| `TestUi::new(state, [w, h])`, `TestUi::of(&entity, size)` | |
| `click(x)`, `double_click(x)`, `click_at(point)`, `hover(x)`, `drag(..)`, `scroll(..)` | |
| `write("text")`, `key(Key::Enter)` | To the element with the focus |
| `find(x)`, `find_all(x)`, `has(x)`, `texts()` | `find` fails if there is not exactly one. It returns `text`, `role`, `name`, `value`, `rect`, … |
| `"Save"`, `Role::Dialog`, `(Role::Button, "Save")`, `&element_ref` | What to look for. `Find::containing(..)`, `Find::key(..)`, `.inside(x)`, `.nth(i)` for more |
| `focused()`, `unnamed()`, `warnings()` | The focus, elements without a name for screen readers, and warnings of debug builds |
| `advance(time)`, `settle()`, `frame()`, `resize(size)` | Time and frames |
| `read(\|state\| ..)`, `update(\|state, cx\| ..)`, `view()` | The state |
| `open(&entity, size)`, `close(id)`, `windows()`, `switch_to(id)` | Several windows (now: `select`) |
| `window_event(event)`, `wishes()` | What the system reports, and what the view asked of it (now: `window_changed`) |

An input is found by its name: `t.click((Role::TextInput, "Search"))`.

## Mistakes that are easy to make

| Mistake | What you see | Do this |
| --- | --- | --- |
| `ui.label(self.name.get())` | Never changes. Warning in debug builds | `ui.label(&self.name)` |
| Reading a value or a field in a template of rows | Never changes. Warning in debug builds | Read it in a function with `\|this, row\|` |
| `on_propose` that does not set the value | The input does not accept text | Set the value, or use `cx.on_change` |
| A plain field changes without `cx.notify()` | Old content. Warning in debug builds | A `Value`, or `cx.notify()` |
| `cx.after(..);` without keeping the task | Nothing runs. The compiler warns | Store the `Task`, or `.detach()` |
| `cx.on_change` in `on_mount` | It runs once more for each time the view was shown | `Entity::new_with` |
| `border_color` without `border` | No border | Set both |
| An element between a popup and its button | The popup is at the wrong element | Write the popup right after its button |
| `offset` outside a `stack` | Nothing | `translate`, or a `stack` |
| `focusable(true)` with `on_click` | Space and Enter do nothing | `pressable()` |
| More than 256 elements, parts and views inside of each other, or a view that shows itself | A panic that says so | Rows with an indent for deep data |

## Not designed in detail

These have a place in the plan, but no final names:

- Animations: `value.animate_to(x, spring)` and `.transition(..)`.
- Commands: actions with a name and a key, for menus and native menus. `on_shortcut` is for a single key without a menu.
- The macro `ui!`, a shorter form of the same calls. See [Templates](design-0.3-templates.md#the-macro).
- RXUI in another wgpu program: `rxui::embed`. See [Application](design-0.3-app.md#rxui-in-another-wgpu-program).
