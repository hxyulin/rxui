# Testing

`TestUi` runs a view without a window and without a screen. It finds elements as a user does, by text and role.

```rust
use rxui::{controls::checkbox, *};

struct Form {
    name: Value<String>,
    is_public: Value<bool>,
    sent: Value<Option<String>>,
}

impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(16.).gap(8.).show(|ui| {
            ui.text_input(&self.name).placeholder("Name");
            ui.add(checkbox(&self.is_public, "Public"));
            ui.button("Send").on_click(|this, _| this.sent.set(Some(this.name.get())));
            ui.when_some(&self.sent, |_, name, ui| {
                ui.label(format!("Sent {name}"));
            });
        });
    }
}

let form = Form { name: Value::default(), is_public: Value::new(false), sent: Value::new(None) };
let mut t = TestUi::new(form, [400., 300.]);
t.click((Role::TextInput, "Name"));
t.write("Ada");
t.click("Public");
t.click("Send");
t.find("Sent Ada");
assert_eq!(t.find(Role::CheckBox).checked, Some(Checked::Yes));
assert!(t.read(|form| form.is_public.get()));
assert_eq!(t.unnamed(), []);
assert_eq!(t.warnings(), []);
```

## Finding

| What to look for | Finds |
| --- | --- |
| `"Send"` | This visible text, and only the whole text |
| `Role::Dialog` | An element with this role |
| `(Role::Button, "Send")` | A role with this name. Inputs and icon buttons need it, because their name is no visible text |
| `Find::containing("Sent")` | A part of a text |
| `Find::key("save")`, `&element_ref` | The element with `.key("save")` or `.reference(&element_ref)` |
| `Find::text("Open").inside(Role::Dialog)`, `.nth(2)` | One of several |

`find` and `click` fail if nothing or more than one element fits, and list what is there. `has` returns a `bool`, and
`find_all` a list. An element has `text`, `name`, `role`, `value`, `rect`, `is_disabled` and more.

A click goes to the middle of the element. It fails if something else is above it.

With the `accessibility` feature, `t.semantic_action((Role::Button, "Send"), SemanticAction::Activate)`
uses the same action dispatcher as a screen reader. It returns false for unsupported actions.
Use `SemanticAction::SetValue("Ada".into())` for a text field or `SemanticAction::Increment` for a slider.
The helper refreshes the current window's accessibility tree before each request. Tests that track
their own tree updates should use `Window::accessibility_action` directly.

## What a test can do

| Call | Meaning |
| --- | --- |
| `click`, `double_click`, `hover`, `click_at([x, y])` | The pointer |
| `drag(what, [x, y])`, `drag_onto(what, target)`, `scroll(what, [x, y])` | Moves by a distance, or to another element |
| `pinch(what, PinchPhase::Changed, 0.25)` | Sends a 25% zoom step at the center of the element. Returns whether a listener prevented the default action |
| `write("text")`, `key(Key::Enter)` | Keys, to the element with the focus |
| `compose("ni")`, `commit("你")`, `replace_text(range, "é")` | What an input method does |
| `selected_range()`, `text_in(range)`, `text_rect(range)`, `text_position(at)` | What the system finds in the text with the focus |
| `clipped_controls()` | Clickable or focusable controls with edges that scrolling cannot reveal. Checks rectangular clips on existing elements |
| `advance(time)` | Moves the clock for timers and animations |
| `finish_tasks()` | Waits for tasks on other threads |
| `settle()` | Runs frames until nothing changes, for example after a message from a thread |
| `read(\|view\| ..)`, `update(\|view, cx\| ..)` | The state |
| `windows()`, `switch_to(id)` | Windows that the application opened |
| `request_close()`, `request_quit()` | What the user does with the title bar and the menu |
| `clipboard()`, `file_dialog()`, `choose_files(..)`, `opened()` | What the application asked of the system, and the answers |
| `set_system(state)` | Settings of the system, such as less motion |
| `raw_key(..)`, `raw_motion(..)`, `window_event(..)` | The input of games and remote control |

`warnings()` lists mistakes that debug builds find, such as a forgotten `cx.notify()`. End each test with
`assert_eq!(t.warnings(), [])`.

## The work of a change

`frame()` runs one frame and counts its work. The counts are the same on each computer, so a test can keep a change
cheap:

```rust
use rxui::*;

struct Panel {
    voltage: Value<f32>,
}

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "{:.1} V", this.voltage.get()))
            .width(80.);
    }
}

let mut t = TestUi::new(Panel { voltage: Value::new(3.) }, [200., 100.]);
t.settle();
t.read(|panel| panel.voltage.set(3.2));
let frame = t.frame();
assert_eq!((frame.bindings, frame.laid_out, frame.draws), (1, 0, 1));
```

[`FrameCounts`](https://docs.rs/rxui/0.3.0-rc.2/rxui/embed/struct.FrameCounts.html) lists all counts. The
[inspector](inspector.md) shows them for a running application.

## Pictures

`TestUi::new` uses no fonts. Each letter has the same width, so a test gives the same sizes on each computer, and texts
can wrap at other places than in a window. `t.picture(1.)` returns the pixels of the window, but without letters. For
real text, use `TestUi::with_engine`:

```rust
use rxui::{render::engine::Engine, *};

struct Page;

impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("Hello");
    }
}

let mut engine = Engine::new();
engine.load_system_fonts();
let mut t = TestUi::with_engine(&Entity::new(Page), [200., 100.], engine);
let picture = t.picture(2.);
assert_eq!(picture.size, [400, 200]);
```
