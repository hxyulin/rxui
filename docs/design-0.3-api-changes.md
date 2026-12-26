# RXUI 0.3 API decisions

Part of the [0.3 design](design-0.3.md). This page says why the API of `crates/rxui` has the names and rules
that it has. [The API](design-0.3-api.md) shows the result. All changes that this page once listed are done.

## How it was tested

Four programs were written in one go, as a newcomer would: a form, a list with search, delete and undo, a settings
dialog, and a monitor with a thread and a chart. Then they were corrected until they compiled and their tests
passed. "Errors" counts messages of the compiler and wrong lines in the tests.

| Program | Errors before the changes | Errors now | What was wrong now |
| --- | ---: | ---: | --- |
| Form, `examples/sign_up.rs` | 0 and one wrong line | 0 | |
| Settings dialog, `examples/settings.rs` | 7 | 1 | The test looked for an icon button by its name without the role |
| List with undo, `examples/contacts.rs` | 8 | 1 | `Selection::derive` gives the ID itself and not a reference |
| Monitor, `examples/monitor.rs` | 10 | 0 | |

The author knew the API both times, and the second time also most of its code. So a real newcomer needs more tries.
Both mistakes are now answered on the page about the API.

## Decisions

### `on_propose`

`cx.on_change` runs after a change. The function of an input runs instead of it. It once was called `on_change` too, so
`.on_change(|this, _, _| this.is_saved = false)` made an input that accepts no letter. `on_propose` says what
happens. It gets a `String` like the function of any other control. Debug builds warn if the value never follows.

| Not chosen | Why |
| --- | --- |
| `on_change` runs after the change, and `filter(f)` changes the text before | Two functions for the case of a value that lives elsewhere |
| `on_edit`, `on_input` | They also sound like something that has happened |

### The listener of a control stands in place

```rust,ignore
ui.add(switch(&self.is_shared, "Share").on_propose(ui, |this, wants, cx| this.ask(wants, cx)));
```

A control does not know its view, so the compiler cannot find the type of `this` without help. `ui` gives it. In a
listener, a task or a `Setup`, `cx` gives it, and in a function without either, a `WeakEntity`. A listener for two
places is still one from `ui.listener(..)`, which both functions `call`.

| Not chosen | Why |
| --- | --- |
| `let ask = ui.listener(\|this, wants: bool, cx\| ..)` before the control, and `.on_propose(ask)` | It stood away from its control, needed a name, and often the type of the event |
| A control with the type of its view, `Switch<V>` | Rust still asks for `\|this: &mut Self, ..\|` in each listener |
| `ui.add(switch(..)).on_propose(\|this, wants, cx\| ..)` | Each control would take 40 bytes more. It cannot serve tabs, callouts, menus and tables, whose look depends on having a listener |

### Handles compare by identity

`a == b` on two values compares the handles and not the content. So a struct with values can be the item of a dialog:

```rust,ignore
#[derive(Clone, PartialEq)]
struct Draft { name: Value<String>, unit: Value<Unit> }
draft: Value<Option<Draft>>,
```

`Rc<T>` compares the content, so this can surprise. The documentation of `Value` says it. A comparison of content would
be worse: a `Hash` of a value that changes breaks each map.

### Enter in a dialog

If a button got the focus from the pointer, Enter goes to the default button. If it got the focus from Tab, Enter
presses it. Space always presses the focused button. So a click on "+" and then Enter saves, as on macOS.

### Names

| Name | Why not another one |
| --- | --- |
| `Color` | It was `Paint`, which three of four programs did not find. Each property says `color`. `Color::hex(0xff8800)` takes one number, `rgb` and `rgba` take three and four |
| `Listener`, `ui.listener`, `cx.listener` | One word for one idea. All of them hold their view weakly |
| `ui.popup(&open, f).side(..)` | A struct with fields breaks if one is added |
| `distance` of a popup | `gap` is the space between children |
| `font_weight` | `fill_width_weight` is another weight |
| `padding_left` and others, no list of four | The order of four numbers differs from CSS, and a wrong one compiles |
| `list.derive_list(f)` | `value.derive(f)` is a method too |
| `impl Into<Text>`, `Into<Prop<T>>` | A control can store them, like `Into<Binding<T>>` |
| `ui.scaled(size)` | "Fit" is the default size of an element |
| `c.fill_rect` and `c.rect` | The first is a surface and the second an outline, as for circles and polygons |
| `on_raw_motion` | It is the motion of the device, like `on_raw_key` |
| `LazyList` for a `RowSource` | It is a list like `ListValue`, whose rows are made when they are visible. `Rows` said nothing |
| `offset([x, y])` for poses, shadows and transforms | As for elements |
| `MenuItem::disabled` | As for elements. There is no `enabled` |
| `VideoError` | An error of `import` or `show`, and errors end with `Error` |
| `Value::toggle`, `Value::take` | Half of all changes of a `bool` were `set(!get())`. `take` is the word of `Option` and `std::mem` |
| `fill()` | `fill_width().fill_height()` stood on almost each page |
| `Image::from_rgba([w, h], pixels)` | A size is one value everywhere. Two numbers can change places. The icon of an application is an `Image` too |
| `list.get(id)`, `remove(id)`, `update(id, f)`, and `get_at(i)`, `remove_at(i)`, `set_at(i, x)` | One rule: a short name takes an ID, and `_at` takes a place. `find` and `take` said nothing about it |
| `list.remove(id)` returns an `Option`, `remove_at(i)` a row | A row can be gone when a listener runs. A wrong place is a mistake, as in `Vec` |
| `ui.when_some(&item, f)` | `when` for an `Option`. The elements stay from one item to the next, and `f` follows the item. For new elements with each item there is `switch` |
| `dialog_buttons(ui).affirmative(f).cancel(f)` | One method for each button. A `match` over the roles could forget one |
| `.options(all)`, `.tabs(all)`, `Menu::items(all)` | For a list of choices from data. They add to the single ones |
| `KeyCode::F(2)` | As `Key::F(2)` |
| `RawKeyEvent::press(code)` and `release(code)` | `new(code, true)` does not say what is true |
| `Source::with` | As on each source. `read` is the word of an `Entity` |

### What the root contains

`use rxui::*` brings all that an application needs, and nothing of the engine. There is no second list of names in a
prelude, because it would differ from the root sooner or later.

| Module | Content |
| --- | --- |
| `theme`, `video` | More for applications |
| `embed` | RXUI in another program, and what hosts, tools and measurements need |
| `render` | The scene, the engine for text and the backends |
| `web` | The host for browsers |
| `kinds` | The types of elements, which applications do not write |

[The crates](design-0.3.md#crates) plan the same split.

### Removed

`Value::modify` is the same as `get` and `set`. `cx.sender_with_limit` had no use, because 65,536 messages were always
enough. `TextChange` is a `String`.

## What looks odd and stays

| Looks odd | Why it stays |
| --- | --- |
| `ui.label(text)` and `ui.text(f)` | Rust cannot infer the types of a closure if the same method also takes values. The rule is short: a text you have, or a text you write |
| `cx.window()` returns an `Option` | A message from another thread has no window |
| `unlock_pointer()` is a free function | A panic hook has no handle |
| A popup belongs to the element before it | A `reference` for each popup would be more to write. The rule is the same for `tooltip` and `hover_card` |
| `reference(&r)` and `ElementRef` | `ref` is a keyword |
| `accessibility_role` is long | It is rare, and it is easy to find |
| `when`, `switch` and `part` | Each keeps something else alive. One method could not say when content is new |
| `switch`, `dialog` and `set` need `PartialEq` | They find out what is new. With handles that compare, structs can derive it |
| `set` compares and `update` does not | `update` has no old value to compare with |
| `[f32; 4]` for a rectangle | Four types for sizes and points would need conversions in each canvas |
| `ui.keep` returns the plain value | A `Value` inside is the usual case. Then it can be followed |
| `add_keyed(key, control)` next to `.key(..)` | The key must be known before the control creates its state |
| `cx.prevent_default()` for refusing | One word for all events. A return value would be needed in each listener |
| `Row::id(&row)` instead of `row.id()` | `Row<T>` acts like `T`, and `T` often has its own `id` |
| `Element<U, kinds::Input>` | The type gives each kind its own methods. Applications do not write it |
| `insert(i, x)`, `insert_row(i, row)` and `move_row(from, to)` of a list have no `_at` | There is no form with an ID, and `Vec::insert` takes a place too |
| `cx.reveal`, not `scroll_to` | `ScrollHandle` moves to a place, and `reveal` moves only if something is not visible |
| `cx.on_change` returns a `Reaction` and no `Task` | Dropping a `Task` ends it. Most reactions live as long as their entity |

## Other frameworks

The comparison is from their documentation. Nothing was compiled.

| Task | RXUI | Others | Taken over |
| --- | --- | --- | --- |
| List with selection | `ui.list(&rows, 28., ..).selection(&sel)` | SwiftUI: `List(rows, selection: $sel)`. Slint: `current-item` of `StandardListView`. GPUI: `uniform_list(id, count, f)`, selection by hand. egui: by hand | Selection with keys in the list |
| Two-way binding | `ui.text_input(&self.name)` | SwiftUI: `TextField("Name", text: $name)`. Slint: `text <=> root.name`. Leptos: `bind:value=name`. egui: `&mut name`. GPUI: none | Nothing. Equal or shorter |
| Dialog | `ui.dialog(&self.draft, ..)` | SwiftUI: `.sheet(item: $draft)`. egui: `Modal::show` and `should_close()`. GPUI: `window.prompt(..)` gives the answer later | The item as state is the form of SwiftUI. Handles compare by identity for it |
| Order of dialog buttons | By hand | Slint: `StandardButton` with a kind, in the order of the system | A control `dialog_buttons`, after 0.3.0 |
| Own control | A struct with `Control` | SwiftUI: a `View`. GPUI: `RenderOnce`. egui: a function that returns a `Widget` | Nothing. The shape is the same |

SwiftUI needs an `Identifiable` item and Leptos a `key` in `<For>`. RXUI gives rows an ID by itself. This is one thing
less to learn.
