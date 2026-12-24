# RXUI guide

This guide builds an application in the order in which you meet the parts: a window, state,
layout, controls, lists, styling, commands, more windows, background work and tests. Each
section has one example and a link to the page with the details.

RXUI needs Rust 1.98.1 or newer. Add it with the `native` feature, which opens windows on
macOS, Windows and Linux:

```toml
[dependencies]
rxui = { version = "0.2", features = ["native"] }
```

The examples in this guide import `rxui::prelude::*`. It has the names that most
applications use.

## A window with a view

A view is a struct that describes the UI for its current state. `Application` runs the
event loop and opens windows:

```rust
use rxui::prelude::*;

struct Hello { name: String }

impl View for Hello {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().padding(24.).gap(12.)
            .child(label(format!("Hello, {}", self.name)))
            .child(button("Continue"))
    }
}

fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        let hello = cx.new(|_| Hello { name: "Ada".into() });
        cx.open_window(WindowOptions::new().title("Hello").size(480., 320.), hello)?;
        Ok(())
    })
}
```

`cx.new` stores the struct in the runtime and returns an `Entity<Hello>`, a handle to it.
`column`, `label` and `button` return elements, and builder methods configure them. Sizes
are logical pixels, so a window looks the same at every display scale.

RXUI calls `view` again when the state that it read has changed. It compares the new
description with the old one, and keeps focus, scroll positions and prepared text of the
elements that stayed.

More: [application](application.md) and [how views are kept](declarative-core.md).

## State and listeners

A listener changes the state. `cx.listener` connects a closure to the view that creates it,
and passes it the current state:

```rust
use rxui::prelude::*;

struct Counter { value: i32 }

impl View for Counter {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        row().padding(24.).gap(12.)
            .child(label(format!("Count: {}", self.value)))
            .child(button("Increase").key("increase")
                .on_click(cx.listener(|this, _, _| this.value += 1)))
    }
}
```

After the listener returns, RXUI evaluates every view that read the changed entity. You do
not send a notification.

- **Shared state.** Clone an `Entity<T>` to give several views the same data. Read it with
  `entity.read(cx)` and change it with `entity.update(cx, |value, cx| ...)`. A view that
  reads it in `view` follows its changes.
- **Child views.** Pass an `Entity` of another view to `.child(...)`. It is evaluated on its
  own, so an expensive part of a window does not run when its neighbor changes.
- **Local state.** `cx.use_state(|_| false)` keeps a value for one place in one window, such
  as whether a section is open.
- **Keys.** Give the children of a changing list a `.key(id)`, so that each one keeps its
  state when the order changes.

More: [views, identity and hosting](declarative-core.md) and
[listeners and input](interaction.md).

## Layout

Rows and columns use flexbox. `stack` puts its children on top of each other:

```rust
use rxui::prelude::*;

struct Workspace { files: ScrollHandle }

impl View for Workspace {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        row().fill_width().fill_height()
            .child(scroll_area(column().padding(8.).child(label("Files")))
                .handle(self.files.clone())
                .width(200.))
            .child(column().flex_grow(1.).flex_basis(0.).min_width(0.).padding(16.).gap(8.)
                .child(row().fill_width()
                    .child(label("main.rs"))
                    .child(button("Close").margin_left_auto()))
                .child(label("The editor takes the space that the sidebar leaves.")))
    }
}
```

`fill_width` means the full width of the parent. Use `flex_grow(1.)` with `flex_basis(0.)`
for the space that siblings leave. A scroll area needs a parent of limited size, otherwise
it grows to its content and has nothing to scroll.

`split_row` and `split_column` add a divider that the user can drag, and
[docking](docking.md) arranges panels in tabs and splits. `cx.window_size()` and
`cx.container_width(...)` choose content by the space there is.

More: [layout](layout.md) and [scroll areas and
splits](interaction.md#scroll-references-and-visible-controls).

## Controls

The application owns every value. A control shows the value it is given and proposes a new
one through `on_change`. Store the proposal to accept it, or ignore it to refuse:

```rust
use rxui::prelude::*;

struct Settings { name: String, wrap: bool, zoom: f32 }

impl View for Settings {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().padding(24.).gap(12.).width(320.)
            .child(field("Name", text_input(self.name.clone())
                .on_change(cx.listener(|s, e: &TextChangeEvent, _| s.name = e.value.clone()))))
            .child(checkbox(self.wrap, "Wrap lines")
                .on_change(cx.listener(|s, e: &ToggleEvent, _| s.wrap = e.checked)))
            .child(slider(self.zoom).range(50., 200.).step(10.)
                .accessibility_label("Zoom")
                .on_change(cx.listener(|s, e: &SliderEvent, _| s.zoom = e.value)))
            .child(tooltip(cx, button("Reset").leading_icon(Icon::ROTATE_CCW)
                .on_click(cx.listener(|s, _, _| s.zoom = 100.)), "Set the zoom to 100%"))
    }
}
```

A closure needs the event type, such as `e: &ToggleEvent`, when it reads a field of the
event.

Buttons and check boxes take their accessible name from their caption, and `field` names the
control in it. Give other controls an `.accessibility_label(...)`.

More: [standard controls](controls.md), [forms and feedback](forms-and-feedback.md),
[text input](text-input.md), [rich text and links](rich-text.md), [icons](icons.md) and
[accessibility](semantics.md).

## Lists and tables

`list_view` shows rows that can be selected and opened, and builds only the visible ones:

```rust
use rxui::prelude::*;

struct Files { names: Vec<String>, selection: ListSelection, opened: Option<Key> }

impl View for Files {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        list_view(cx)
            .accessibility_label("Files")
            .height(240.)
            .selection(&self.selection)
            .items(self.names.len(), |i| ListItem::new(i, &self.names[i]).icon(Icon::FILE))
            .on_change(cx.listener(|s, e: &ListSelectionEvent, _| {
                s.selection = e.selection.clone();
            }))
            .on_open(cx.listener(|s, e: &OpenEvent, _| s.opened = Some(e.key.clone())))
    }
}
```

Create the selection with `ListSelection::new(SelectionMode::Single)` or `Multiple`. The
arrow keys, type-ahead and range selection work without more code.

| To show | Use |
| --- | --- |
| Rows under a header, sorted and resized by column | [`table`](tables.md) |
| A hierarchy | [`virtual_tree`](virtual-trees.md) |
| Results that follow a query | [`combobox`](search-and-lists.md#combobox) |
| Rows with your own content or different heights | [`virtual_list` and `variable_list`](virtual-lists.md) |

More: [search and lists](search-and-lists.md).

## Styling

Colors, sizes and fonts come from a theme. Applications follow the light or dark appearance
and the accent color of the system by default. Use theme tokens, so that your own elements
follow it too:

```rust
use rxui::prelude::*;

struct Card { active: bool }

impl View for Card {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let width = cx.animate("width", if self.active { 320. } else { 240. }, Transition::Theme);
        column().width(width).padding(16.).gap(4.)
            .background(ThemeColor::Surface)
            .border(1., ThemeColor::Border)
            .radius(8.)
            .child(label("Motor").text_role(TextRole::Heading))
            .child(label("3 warnings").color(ThemeColor::TextMuted))
            .child(button("Stop").variant(ButtonVariant::Danger))
    }
}
```

`Application::theme(Theme::dark())` fixes a theme, and `Theme::compact` makes one denser.
`.theme(...)` on an element changes it for everything inside. Text color, font and size are
inherited; backgrounds, borders and sizes are not.

Hover, press and theme changes animate by themselves. `cx.animate` moves any other value.

More: [styling](styling.md), [fonts](fonts.md), [animation](animation.md),
[images](images.md) and [group opacity](compositing.md).

## Commands and menus

A command is a type that names an action. Buttons, menu items and keys can all run it:

```rust
use rxui::{AppContext, prelude::*};

struct Save;
impl Command for Save {}

struct Document { text: String, saved: bool }

impl View for Document {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let save = cx.command(Save, |s, _, _| s.saved = true)
            .label("Save")
            .enabled(!self.saved);
        column().padding(16.).gap(8.)
            .on_command(save.clone())
            .child(row().gap(8.)
                .child(save.button())
                .child(menu_button(cx, button("File"), || Menu::new("File").item(&save))))
            .child(text_area(self.text.clone()).accessibility_label("Text")
                .on_change(cx.listener(|s, e: &TextChangeEvent, _| {
                    s.text = e.value.clone();
                    s.saved = false;
                })))
    }
}

fn bind_keys(cx: &mut AppContext<'_>) {
    cx.set_keymap(Keymap::new().bind::<Save>(Shortcut::primary("s")));
}
```

Call `bind_keys` in the closure given to `Application::run`. `Shortcut::primary` is Command
on macOS and Control elsewhere. The button and the menu item show the caption and the state
of the command, and the menu item shows its shortcut.

`popover` and `modal` show your own content above the window. They are part of the view
while they are open, so the application owns the open state.

More: [overlays and commands](overlays-and-commands.md),
[native menu bars](native-menus.md) and [focus and tabs](focus-and-tabs.md).

## Several windows

Any listener can open a window. Two windows can show the same data:

```rust
use rxui::prelude::*;

struct Project { title: String }

struct Editor { project: Entity<Project> }

impl View for Editor {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let title = self.project.read(cx).title.clone();
        column().padding(16.).gap(8.)
            .child(label(title))
            .child(button("New window").on_click(cx.listener(|s, _, cx| {
                let project = s.project.clone();
                let editor = cx.new(|_| Editor { project });
                if let Err(error) = cx.open_window(WindowOptions::new().title("Editor"), editor) {
                    eprintln!("cannot open a window: {error}");
                }
            })))
    }
}
```

Each window has its own `Editor`, and all of them follow the one `Project`. Focus, scroll
positions and text selections belong to a window, even if two windows show the same entity.

`cx.window()` returns the window of the current event. Its `WindowHandle` changes the title,
size and state. The application ends when its last window closes. `close_requested` can keep
a window open, for example to ask about unsaved changes.

More: [windows](application.md), [saving their position](window-state-and-files.md),
[file dialogs and the clipboard](native-services.md) and
[title bars, cursors and system settings](native-feel.md).

## Async work

A listener must return quickly. `cx.spawn` runs a future on a worker thread and delivers its
result as an update of the state:

```rust
use rxui::{Task, prelude::*};
use std::time::Duration;

struct Report { total: Option<u64>, task: Option<Task> }

impl Report {
    fn load(&mut self, _: &ClickEvent, cx: &mut Context<'_, Self>) {
        self.task = Some(cx.spawn(
            async {
                rxui::sleep(Duration::from_millis(500)).await;
                42
            },
            |this, result, _| this.total = result.ok(),
        ));
    }
}

impl View for Report {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let text = self.total.map_or("No total yet".into(), |total| format!("Total: {total}"));
        column().padding(16.).gap(8.)
            .child(label(text))
            .child(button("Load").on_click(cx.listener(Self::load)))
    }
}
```

Keep the `Task`: dropping it cancels the work. The future cannot borrow the state, so give
it copies of what it needs. Use `cx.spawn_blocking` for file access and long calculations.
A service with its own threads wakes the application through `cx.wake_handle()`.

More: [tasks](async.md).

## Testing

`TestUi` runs a view without a window. Find elements by key, send input and look at the
state:

```rust
use rxui::{FixedMeasure, TestUi, UiError, prelude::*};

struct Counter { value: i32 }

impl View for Counter {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        button(format!("Count: {}", self.value)).key("increase")
            .on_click(cx.listener(|this, _, _| this.value += 1))
    }
}

#[test]
fn a_click_increases_the_value() -> Result<(), UiError> {
    let mut test = TestUi::with_measure([200, 80], Counter { value: 0 }, FixedMeasure)?;
    test.click("increase")?;
    test.settle()?;
    assert_eq!(test.read(|counter| counter.value), 1);
    assert_eq!(test.clipped_controls()?, []);
    Ok(())
}
```

This needs no GPU and no fonts. `TestUi::with_fonts` shapes text with your own fonts, and
`TestUi::render` returns pixels.

To look into a running application, use the [inspector](inspector.md) or the
[`rxui` command](devtools-cli.md). On macOS and Linux, `rxui dev` applies your edits
while the application [runs](hot-reload.md).

More: [headless testing](application.md#headless-testing).

## Where to read on

- The [examples](../crates/rxui/examples) are complete programs in one file each. Start with
  [`counter_window`](../crates/rxui/examples/counter_window.rs) and
  [`gallery`](../crates/rxui/examples/gallery.rs):

  ```sh
  cargo run -p rxui --example gallery --features native
  ```

- [Interaction](interaction.md) has pointer, keyboard, wheel and drag and drop events.
- [Custom elements](custom-elements.md) measure and paint themselves, for charts and editors.
- [Embedding](wgpu-embedding.md) draws RXUI into an application that has its own wgpu device,
  and the [browser host](web.md) draws it into a canvas.
- [Release builds](application.md#release-builds) covers the size of the program.
- [Design](design.md) explains why RXUI works this way.
