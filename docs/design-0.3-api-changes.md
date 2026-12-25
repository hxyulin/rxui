# RXUI 0.3 API changes

This page lists how the API of `crates/rxui-slice` should change before 0.3.0. [The API](design-0.3-api.md) shows
the result. The review was on commit `c2475e0`, before the work on style, scrolling, interaction and `App` arrived.

## Verdict

**The model is good. The names and the edges are not finished.** Nothing here changes how views, values, lists or
listeners work. Most changes are names, and the compiler finds each place.

Three findings are more than names:

1. An input with an `on_change` that only reacts does not accept text, and nothing warns.
2. A struct with values in it cannot be the item of a dialog, although a form needs just that.
3. A list has a selection, but no keys and no click for it. Each application writes them again.

## How it was tested

Four programs were written in one go, as a newcomer would, from the design pages alone: a form, a list with
search, delete and undo, a settings dialog, and a monitor with a thread and a chart. Then they were
corrected until they compiled and their tests passed.

| Program | Errors at the first try | Main reasons |
| --- | ---: | --- |
| Form | 0 | One wrong query in its test |
| Settings dialog | 7 | `Paint` is not in the root, a draft with values needs `Hash` and `PartialEq`, `on_change` of a binding takes `&mut self` |
| List with undo | 8 | `ListValue::new()` needs rows, `derive_list` is not a method, no `update` for a row, `selection.set`, `Key::Character` |
| Monitor | 10 | `Paint` with colors as in `0xff4040`, `ListValue::new()` needs rows, `TestUi::new` takes no entity |

"Errors" counts compiler errors. One mistake can cause several. The author knew the design pages, so a real
newcomer will need more tries.

A second set of tests wrote typical mistakes on purpose and looked at the warnings.

| Mistake | Result today | Warning today |
| --- | --- | --- |
| `on_change` of an input that does not set the value | The input stays as it was | **None** |
| A value read once in the template of rows | Never changes | **None** |
| `cx.on_change` in `on_mount` of a view that was shown four times | It runs four times | **None** |
| `offset` in a row | Ignored | **None** |
| `border_color` without `border` | Nothing visible | **None** |
| An element between a button and its popup | The popup is at the wrong element | **None** |
| `focusable(true)` with `on_click` | Space does nothing | **None** |
| A container without `.show` | Empty | **None** |
| A plain field changed by `TestUi::update` | Old content | **None** |
| `e.key == Key::Char('d')` | Also true with Command held | **None** |
| `get()` in `build` | Never changes | Yes |
| A plain field changed in a listener | Old content | Yes |
| `cx.after(..)` without keeping the task | Does not run | From the compiler |
| `ui.keep` with the same key twice | Two states, by order | Yes |

## Must change

"Places" are occurrences of the name in the slice with its tests, in its examples, and in the ports of two
applications: a dashboard and a HUD over live video.

| | Old | New | Places |
| ---: | --- | --- | --- |
| 1 | `on_change` of inputs and controls, `TextChange` | `on_propose(\|this, text: String, cx\|)` | 5 / 6 / 2 |
| 2 | `Value`, `Derived`, `ListValue`, `Selection`, `ElementRef` cannot be compared | `PartialEq`, `Eq`, `Hash` by identity | Only additions |
| 3 | `ui.list` without a selection | `ui.list(..).selection(&selection)`, `MultiSelection` | Addition. `.select(` 42 / 7 / 3 |
| 4 | Enter in a dialog presses the button that was clicked last | Enter presses the default button | One rule |
| 5 | `scene::Paint`, `Paint::rgba(..)` | `Color` in the root, `Color::hex`, `rgb`, `rgba` | 241 / 113 / 78 |
| 6 | Public modules of the renderer and the host | A small root, and the rest in crates or `embed` | Imports |
| 7 | `popup(&open, Place { .. }, f)` | `popup(&open, f).side(..).match_width()` | `ui.popup` 24 / 2 / 1 |
| 8 | Traits `Property`, `IntoText`, `InputText` | Types `Prop<T>` and `Text` with `Into` | 36 / 0 / 2, signatures only |
| 9 | `Handler`, `ui.handler`, `cx.handler` | `Listener`, `ui.listener`, `cx.listener` | 29 / 10 / 2 |
| 10 | `paddings([l, t, r, b])`, `margins([..])` | `padding_x`, `padding_left`, … | 2 / 10 / 13 |
| 11 | `derive_list(&list, f)`, `derive_rows(&value, key)` | `list.derive_list(f)`, `value.derive_list_by(key)` | 7 / 2 / 1 |
| 12 | `ListValue::new(rows)`, no `update` for a row | `new()`, `From<Vec>`, `update(id, f)`, `take`, `retain`, `clear`, `extend` | 45 / 10 / 2 |
| 13 | Modifiers only in `KeyEvent` | `cx.modifiers()`, `on_shortcut`, `on_double_click`, `on_context_menu`, `Key::F(n)` | Additions |
| 14 | `weight(600)` | `font_weight(600)` | 2 / 5 / 15 |

### 1. `on_change` has two meanings

`cx.on_change` runs after a change. `on_change` of an input runs instead of it. A newcomer writes
`.on_change(|this, _, _| this.is_saved = false)` and gets an input that accepts no letter. No test of the text of
the program shows why.

`on_propose` says what happens, and `Binding::propose` already has this name. The function gets a `String` like
the one of any other control, so `TextChange` is not needed.

In debug builds, RXUI should also warn if a function got three proposals and the value never moved. A filter that
refuses letters causes this too, so the text should say "if this is on purpose, ignore it", once for each input.

| Not chosen | Why |
| --- | --- |
| `on_change` runs after the change, and `filter(f)` changes the text before | Two functions for the case of a value that lives elsewhere |
| `on_edit`, `on_input` | They also sound like something that has happened |

### 2. Handles compare by identity

The natural form of a dialog is a draft:

```rust,ignore
#[derive(Clone, PartialEq, Eq, Hash)]
struct Draft { name: Value<String>, unit: Value<Unit> }
draft: Value<Option<Draft>>,
```

Today this does not compile, because `Value` has none of the three traits. `Entity`, `Series`, `Movable` and
`WindowHandle` have them. The workaround is `dialog_by(.., |_| (), ..)`, or an entity for the draft.

**The price:** `a == b` on two values compares the handles and not the content. `Rc<T>` compares the content, so
this can surprise. The documentation of `Value` has to say it. A comparison of content would be worse: a `Hash` of a
value that changes breaks each map.

### 3. Selection of a list

`ui.list(&self.rows, 28., ..).selection(&self.selection)` does the following:

- A click chooses the row. Up, Down, Home, End, Page Up and Page Down move the choice.
- The chosen row scrolls into view.
- The list is one Tab stop.
- The row has the look of the theme, and `selected` and the right role for screen readers.
- If the chosen row goes away, the next one is chosen, or none in an empty list.

Today the application writes all of this by hand, except the scrolling itself. SwiftUI and Slint have them in the list itself. `table` and `tree` need the
same code, so it belongs into the core.

`Selection` gets `select(&row)`, `set(Option<RowId>)` and `clear()`. Today `select` takes the option.
`MultiSelection` is a type of its own, because `get` returns something else.

### 4. Enter in a dialog

The settings program has a "+" button and a default button "Save". A click on "+" gives it the focus. Enter then
presses "+" again and does not save. On macOS, a click does not give a button the focus.

**Rule:** if a button in a dialog got the focus from the pointer, Enter goes to the default button. If it got the
focus from Tab, Enter presses it. This is the state that already decides whether the focus ring is visible. Space
always presses the focused button.

### 5. `Color`

Three of four programs failed at `Paint`. It is needed in the first minute, but lies in the module `scene`. The
word also suggests a brush with a gradient, and there `Gradient` exists. Each property says `color`.

`Paint::rgb(0xff8800)` takes one number and `Paint::rgba(255, 136, 0, 255)` takes four. So `hex` gets its own name.
The change touches many lines, but it is a plain search and replace. It should be done before the style work puts
the name into more places.

### 6. What must not be public

| Today | Where it belongs |
| --- | --- |
| `scene`, `text`, `engine`, `cpu`, `metal`, `webgpu` | The crates of the core and the renderers. An application never names them |
| `Window`, `Windows`, `FrameCounts`, `set_waker` | The core, for hosts and tools |
| `host::{Host, Renderer, Target, Report, Stopper, Refresh, Tester}` | The host crate, behind `App` |
| `host::Canvas`, `host::Source` | They collide with `Canvas` and `Source` of the root. Rename them in the host |
| `host::{VideoStream, VideoWriter, Picture, ..}` | `rxui::video` |
| `host::Graphics` | One name with the web: `Rendering` |
| `Source::read`, `ListSource`, `OpenState`, `Surface` | Sealed traits with hidden methods |

[The crates](design-0.3.md#crates) already plan this split. The two ports only use the parts that `App`,
`rxui::video` and `Rendering` cover.

### 7. Popup

`ui.popup(&open, Place::default(), f)` has an argument that most calls do not need. Fields of a struct break if one
is added. Methods of the builder fit the rest of the API. `hover_card` should have the same form from the start:
`ui.hover_card(f).side(Side::Right)`.

`gap` of `Place` becomes `distance`, because `gap` is the space between children.

### 8. Text and properties as types

A control that takes a text must store it and pass it on. `impl IntoText` only works in the call itself.
`impl Into<Text>` and `impl Into<Prop<T>>` can be stored, and look like `impl Into<Binding<T>>`, which controls
already use. A small test showed that literals such as `36.`, strings, `&Value` and `&Derived` still infer.

### 9. Listener

`on_click` and others are called listeners on all pages. `Handler` is the same idea with a second name. GPUI
also has `cx.listener`.

`ui.handler` holds the view strongly and `cx.handler` weakly. Both should be weak. Otherwise a control that is
stored in the view keeps the view alive.

### 10. Four numbers

`paddings([l, t, r, b])` has another order than CSS, which starts at the top. A wrong order compiles.
Version 0.2 has `padding_x` and `padding_left`, and both ports use it that way.

### 11. to 14.

- **`derive_list`:** `value.derive(..)` is a method, so everyone looks for `list.derive_list(..)`. The compiler even
  suggests `derive`, which is wrong. Methods also exist on `DerivedList`, which allows a filter after a sort.
- **`ListValue`:** a listener in a row has the `RowId` and wants to change this row. Today that takes `position`,
  `get`, a clone and `set`. `take(id)` gives the removed row. For undo, `insert` should accept the removed `Row`
  and keep its ID.
- **Modifiers:** the dashboard of 0.2 reads Shift in nine places, some of them in clicks and drags. It has about 50
  shortcuts.
- **`font_weight`:** `fill_width_weight` is another weight. Version 0.2 has this name.

## Should change

| Old | New | Reason | Places |
| --- | --- | --- | --- |
| `Entity::build(f)`, `cx.new_entity` | `Entity::new_with(f)` | `View::build` is something else. One way to make an entity | 4 / 0 / 0 |
| `Slot`, `ui.content(f)` | `Content`, `ui.content(f)` | One name for one thing | 14 / 4 / 0 |
| `shrink()` | `shrink_width()` | `shrink_height` exists | 5 / 0 / 0 |
| `focus_border(color)` | `focus_border_color(color)` | `border` is a width | 6 / 0 / 0 |
| `shadow(blur, color)` | `shadow(Shadow)` | The style work needs it anyway | 5 / 3 / 1 |
| `Lettering` | `TextStyle` | Nobody looks for the old word | 9 / 4 / 5 |
| `c.disk`, `c.rect`, `c.polygon` | `c.fill_circle`, `c.fill_rect`, `c.fill_polygon` | `circle` is an outline and `rect` is filled. Outlines get the short names | 12 / 8 / 8 |
| `Canvas::with` | `Canvas::transformed` | `with` reads a value elsewhere | 3 / 6 / 1 |
| `MOST_POINTS` | `Canvas::MAX_POINTS` | A constant of the canvas, and `max` as in `max_width` | 6 / 0 / 0 |
| `on_motion` | `on_raw_motion` | It is the motion of the device, like `on_raw_key` | 2 / 1 / 1 |
| `on_hover(&bool)`, `on_focus(&bool)` | `bool` | Plain values come by value | 7 / 4 / 1 |
| `KeyEvent::repeat`, `RawKeyEvent::pressed` | `is_repeat`, `is_pressed` | The rule for `bool` | At most 84 / 7 / 15 |
| `ui.fit(size)` | `ui.scaled(size)` | "Fit" is also the default size of an element | 7 / 1 / 2 |
| `Value::modify` | Removed | The same as `get` and `set` | 5 / 0 / 4 |
| `cx.sender_with_limit` | Removed | 65,536 messages were enough in all uses | 3 / 0 / 0 |
| `cx.reveal_row(&list, index)` | `RowId` | An index is wrong after a sort | 5 / 1 / 0 |
| `WindowOptions { .. }` | Methods, title `impl Into<Text>` | A new field breaks nobody | 3 / 4 / 2 |
| `WindowChange`, `TestUi::window_changed` | `WindowEvent`, `window_event` | A request to close is not a change | 47 / 7 / 18 |
| `TestUi::select` | `switch_to` | `select` is a control and a method of `Selection` | Few |
| `Binding::on_change(&mut self, ..)` | `on_propose(self, ..) -> Self` | Settings return `Self` | Few |
| `WebCanvas::family` | `font_family` | As in `App` | Few |
| Trait `Values` | `Sources`, in the prelude | `(&a, &b).derive(..)` must work without an import | 11 / 0 / 1 |
| `Surface` | `AnyUi` | "Surface" is a color of the theme and a target of the renderer | 80 / 0 / 2 |
| `accessibility_checked(bool)` | `Checked`, with `From<bool>` | A tree with checkboxes needs "mixed" | Few |

Two missing pieces of tests:

- `TestUi` should write a picture of the view, for a look and for comparisons.
- `(Role::TextInput, "Name")` is the way to find an input. The message of a failed `find` should suggest it if a label
  with this text exists.

### New warnings in debug builds

Each has a cheap check. All of them came from the tests above.

1. An input or control proposes, and its value never follows.
2. A template of rows reads a value outside of a function.
3. The same `cx.on_change` or `cx.sender` is added again from `on_mount`.
4. `offset` on an element whose parent is not a `stack`.
5. `border_color` without `border`.
6. `on_click` with `focusable(true)`, but neither `pressable()` nor a key listener.
7. A container that was dropped without `.show`, except `block`. `#[must_use]` does not help, because an empty
   `row` with a background is legal. The check has to leave out those with a size or a background.
8. A plain field that `TestUi::update` changed without `cx.notify()`.

A popup at the wrong element cannot be found, because the anchor may be on purpose.

## Leave as it is

| Looks odd | Why it stays |
| --- | --- |
| `ui.label(text)` and `ui.text(f)` | Rust cannot infer the types of a closure if the same method also takes values. The rule is short: a text you have, or a text you write |
| `cx.window()` returns an `Option` | A message from another thread has no window |
| `unlock_pointer()` is a free function | A panic hook has no handle |
| A popup belongs to the element before it | A `reference` for each popup would be more to write. The rule is the same for `tooltip` and `hover_card` |
| `reference(&r)` and `ElementRef` | `ref` is a keyword |
| `accessibility_role` is long | It is rare, and it is easy to find |
| `when`, `switch` and `part` | Each keeps something else alive. One method could not say when content is new |
| `switch` and `dialog` need `Hash`, `set` needs `PartialEq` | They find out what is new. With handles that compare, structs can derive it |
| `set` compares and `update` does not | `update` has no old value to compare with |
| `[f32; 4]` for a rectangle | Four types for sizes and points would need conversions in each canvas |
| `ui.keep` returns the plain value | A `Value` inside is the usual case. Then it can be followed |
| `add_keyed(key, control)` next to `.key(..)` | The key must be known before the control creates its state |
| `cx.prevent_default()` for refusing | One word for all events. A return value would be needed in each listener |
| `Row::id(&row)` instead of `row.id()` | `Row<T>` acts like `T`, and `T` often has its own `id` |
| `Element<U, kinds::Input>` | The type gives each kind its own methods. Applications do not write it |
| `set(index, x)` next to `update(id, f)` | The types differ, so a mix does not compile |

## What is missing against 0.2 and the ports

| Missing | Where it belongs |
| --- | --- |
| Shortcuts, double click, context menu, modifiers of a click | [Must change](#must-change), 13 |
| Selection of several rows | [Must change](#must-change), 3 |
| `App`, clipboard, closing and quitting | In work |
| Scroll handle, rows of different heights, staying at the end | In work |
| Theme, icons, text roles | In work |
| Tooltip, tasks with a result, dragging with data | In work |
| Animations, commands, `wrap`, `grid` | Named, not designed. The dashboard has commands with a fixed keymap and a native menu, so these need a page first |

Hardly needed: `modify`, `sender_with_limit`, `fill_height_weight`, `accessibility_level`. The first two go. The others
cost nothing and complete a group.

## Other frameworks

The comparison is from their documentation. Nothing was compiled.

| Task | RXUI after the changes | Others | Taken over |
| --- | --- | --- | --- |
| List with selection | `ui.list(&rows, 28., ..).selection(&sel)` | SwiftUI: `List(rows, selection: $sel)`. Slint: `current-item` of `StandardListView`. GPUI: `uniform_list(id, count, f)`, selection by hand. egui: by hand | Selection with keys in the list |
| Two-way binding | `ui.text_input(&self.name)` | SwiftUI: `TextField("Name", text: $name)`. Slint: `text <=> root.name`. Leptos: `bind:value=name`. egui: `&mut name`. GPUI: none | Nothing. Equal or shorter |
| Dialog | `ui.dialog(&self.draft, ..)` | SwiftUI: `.sheet(item: $draft)`. egui: `Modal::show` and `should_close()`. GPUI: `window.prompt(..)` gives the answer later | The item as state is the form of SwiftUI. Identity comes with change 2 |
| Order of dialog buttons | By hand | Slint: `StandardButton` with a kind, in the order of the system | A control `dialog_buttons`, after 0.3.0 |
| Own control | A struct with `Control` | SwiftUI: a `View`. GPUI: `RenderOnce`. egui: a function that returns a `Widget` | Nothing. The shape is the same |

SwiftUI needs an `Identifiable` item and Leptos a `key` in `<For>`. RXUI gives rows an ID by itself. This is one thing
less to learn.

## For work that is going on

These points touch names that other branches are adding.

| Page or branch | Point |
| --- | --- |
| All | `value.map(..)` is gone. Samples on the pages about the application and style still use it. It is `derive`. `ui.when` takes a function |
| Style | `ui.text("..")` in the samples must be `ui.label("..")`. `Color::hex` instead of `Paint::rgb(0x..)`. `font_weight` |
| Style | `set_themes`, `set_theme_mode` and `set_density` are free functions. Applications should get them on `cx` and `App` only |
| Style, controls | One name for the icon of a button: `leading_icon` |
| Application | `cx.new(Monitor::load)` must be `Entity::new(..)` or `Entity::new_with(..)` |
| Application | `TestUi::window_changed` must follow `WindowEvent`. `set_clipboard` is for hosts and must not be in the root |
| Scrolling | `ScrollHandle`, not `Scroll`, which sounds like the container. `ScrollAxes`, `ScrollBars`, `area_size()`, `content_size()`, `scroll_to_end()` |
| Scrolling | `RowSource::Item`, not `RowSource::Row`, because `Row<T>` exists |
| Interaction | `hover_card(f)` without a `Place` |
| Controls | `on_propose`, `Listener`, `Into<Text>`, `Into<Prop<T>>` |

## Order of work

1. Names that the work above uses: 5, 7, 8, 9, 14. Each is a search and replace.
2. Behavior: 1 with its warning, 2, 4.
3. Additions: 3, 11, 12, 13.
4. The rest of the names in one commit, before the first published version.
5. 6, together with the split into crates.

## Questions for the owner

| | Question | Recommendation |
| ---: | --- | --- |
| 1 | `Color` instead of `Paint`? | Yes. It touches about 430 lines, but newcomers need it first |
| 2 | `on_propose` as the name for "the application decides"? | Yes. The word is unusual, and that is useful: nobody takes it for "has changed" |
| 3 | Does `==` on two `Value` handles compare identity? | Yes. Without it a draft of values does not fit a dialog |
| 4 | Does Enter go to the default button after a click on another button? | Yes, as on macOS. Tab still moves Enter |
| 5 | How much of keys and commands is part of 0.3.0? | `on_shortcut` and the selection of lists now. Commands together with menus, because the dashboard uses both. Keys that the user can change later, because no port has them |
