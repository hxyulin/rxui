# State

The state of an application is in structs. This page describes how the screen follows it.

## Values

A `Value<T>` holds something that can change. What reads it follows it.

```rust
use rxui::*;

struct Lamp {
    name: Value<String>,
    is_on: Value<bool>,
    level: Value<f32>,
}

impl View for Lamp {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().gap(8.).show(|ui| {
            ui.label(&self.name); // the value itself
            ui.text(|this, out| write!(out, "{:.0} %", this.level.get() * 100.)); // a function
            ui.button("Switch").on_click(|this, _| {
                this.is_on.toggle();
            });
            ui.block()
                .height(12.)
                .bind_background(|this| match this.is_on.get() {
                    true => theme::ACCENT,
                    false => theme::CONTROL,
                });
        });
    }
}
```

| Method | Meaning |
| --- | --- |
| `get()` | A clone of the content |
| `with(\|x\| ..)` | Reads in place, without a clone |
| `set(x)` | Replaces the content. An equal value changes nothing |
| `update(\|x\| ..)` | Changes it in place. This always counts as a change |
| `take()` | Returns the content and leaves the default one, such as `None` or an empty text |
| `toggle()` | Of a `Value<bool>`: changes `true` to `false` and back |

A clone of a `Value` is another handle for the same content. A value stays on the thread of the windows. See
[Tasks and threads](tasks.md) for data from other threads.

**`build` runs once.** What it reads directly never changes. So pass the value or a function, and not the
result of `get()`.

**Properties** come in two forms. `width(..)` takes a number or a `&Value`. `bind_width(|this| ..)` takes a
function.

## Computed values

Use a function if one element needs the result. Use `derive` if several do, or if the result has a name:

```rust
use rxui::*;

let width = Value::new(3.);
let height = Value::new(2.);
let area = (&width, &height).derive(|width, height| width * height);
let is_large = area.derive(|area| *area > 10.);

width.set(6.);
assert_eq!(area.get(), 12.);
assert!(is_large.get());
```

A `Derived` runs its followers only if its result differs. The function `derive(move || ..)` follows every value
that it reads.

## Content that comes and goes

| Call | Shows |
| --- | --- |
| `ui.when(\|this\| .., \|this, ui\| ..)` | Content while the condition is true |
| `ui.when_some(&value, \|this, item, ui\| ..)` | Content while an `Option` has something in it, such as an error |
| `ui.switch(&value, \|this, item, ui\| ..)` | Content for the current item, such as the page of a tab |
| `ui.switch_by(&value, \|item\| key, ..)` | The same. New content appears only if the key changes |
| `ui.part(\|this, ui\| ..)` | Whatever the function creates. It runs again when something that it read changes |
| `ui.each(&list, \|ui\| ..)`, `ui.list(..)` | A row for each item, see [Lists](lists.md) |

```rust
use rxui::*;

#[derive(Clone, PartialEq)]
enum Page {
    Files,
    Settings,
}

struct Window {
    page: Value<Page>,
    error: Value<Option<String>>,
}

impl View for Window {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().show(|ui| {
            ui.switch(&self.page, |_, page, ui| match page {
                Page::Files => {
                    ui.label("Files");
                }
                Page::Settings => {
                    ui.label("Settings");
                }
            });
            ui.when_some(&self.error, |_, error, ui| {
                ui.label(error).color(theme::DANGER);
            });
        });
    }
}
```

- New content of `switch` starts without the focus, the scroll offset and the text selection of the old one. So
  an edit cannot get into the wrong item.
- The elements of `when_some` stay if one `Some` follows another, and only what differs changes. So the focus and the
  caret stay. After `None`, all of it is new. If each item needs elements of its own, use `switch` or `switch_by`.
- A `part` runs its whole function again, and then changes only the elements that differ. The others keep their focus,
  their scroll offset and a drag that is going on. Use values for what changes often, because they run no such function.
- `ui.on_mount(|this, cx| ..)` runs when the content around it appears, and `ui.on_unmount(..)` when it goes.

## Plain fields

A field that is no `Value` can change too. Then call `cx.notify()`. All functions that get the view as
`this` run again, and only what differs changes on the screen.

```rust
use rxui::*;

struct Log {
    lines: Vec<String>,
}

impl View for Log {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "{} lines", this.lines.len()));
        ui.button("Clear").on_click(|this, cx| {
            this.lines.clear();
            cx.notify();
        });
    }
}
```

`cx.notify()` looks at all elements of the view. For something that changes in each frame, a `Value` is better.

### Content for a part of a view

`ui.part` and `ui.content` run again after each `cx.notify()`, because RXUI cannot see which plain fields they read.
For content that needs little of a large view, such as a dock panel, name what it needs with `ui.content_from`:

```rust
use rxui::*;

struct Workspace {
    signal: Option<u32>,
    has_dialog: bool,
}

impl View for Workspace {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let details = ui.content_from(
            |this| this.signal,
            |signal, ui| {
                ui.label(match signal {
                    Some(id) => format!("Signal {id}"),
                    None => "Nothing selected".to_owned(),
                });
                ui.button("Close").on_click(|this, cx| {
                    this.signal = None;
                    cx.notify();
                });
            },
        );
        ui.insert(&details);
    }
}
```

- The first function runs after each `cx.notify()`, so keep it cheap. Return a tuple if the content needs several fields.
- The second one runs again only if the result differs, or if a `Value` that it reads changes. It does not get the
  view, so it cannot miss a change. Listeners and bindings inside get the view as always.
- Debug builds run each part a second time to find mistakes. So count runs in a release build.

A parent can listen for a child's explicit `cx.notify()` calls with
`cx.observe(&child, |parent, child, cx| { /* read the child here */ })`.
It runs once for a batch of notifications before the next frame's bindings.
The subscription ends when either entity goes away. To stop it on a page switch, keep
the task from `.into_task()` and drop it then. For a specific `Value`, use `cx.on_change`.
Debug builds log a warning if the call is missing.

## Entities

An `Entity<T>` holds a struct that several places share: a view, or a document that two windows show.

```rust
use rxui::*;

struct Document {
    text: Value<String>,
}

let document = Entity::new(Document { text: Value::default() });
document.update(|document, _cx| document.text.set("Hello".into()));
assert_eq!(document.read(|document| document.text.get()), "Hello");
```

- `ui.view(&entity)` shows an entity inside of another view. The view is as large as its outermost element.
- `entity.downgrade()` gives a handle that does not keep the entity alive.
- `cx.listener(|this, event, cx| ..)` makes a function that another view can call. A child tells its parent
  about a choice this way. The example [`command_palette`](../crates/rxui/examples/command_palette.rs) does it.

## Reactions

To do something after a change, such as storing a setting, use `cx.on_change`. It belongs into
`Entity::new_with`, which gives a context before the struct exists:

```rust
use rxui::*;

struct Search {
    query: Value<String>,
    count: Value<usize>,
}

impl Search {
    fn new(cx: &mut Setup<Self>) -> Self {
        let query = Value::new(String::new());
        cx.on_change(&query, |this, query, _cx| this.count.set(query.len()));
        Self { query, count: Value::new(0) }
    }
}

let search = Entity::new_with(Search::new);
```

- A reaction does not run for the first value.
- Several changes before a frame count as one, and the reaction gets the newest value.
- It ends with its entity. It also runs while no window shows the view.
- If each single change matters, use a [sender](tasks.md#messages).
