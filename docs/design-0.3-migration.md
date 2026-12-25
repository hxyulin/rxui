# From RXUI 0.2 to 0.3

Part of the [0.3 design](design-0.3.md). Status: proposal. It is based on counts, a program with both
versions, and one example that was translated.

This page says what of 0.2 has an answer in 0.3, how an application can move, and in which order the
parts are needed. [Without an answer](#without-an-answer), [Ways to migrate](#ways-to-migrate) and
[Order](#order) are enough for a decision. The other sections are for looking up.

## Summary

- **The core and most uses have an answer.** About 1,500 of the 20,000 places where a dashboard uses
  RXUI need a part that no page of the design describes. Another 1,500 need only names for the colors of the
  theme. These parts are [listed below](#without-an-answer).
- **About 12,000 of the 57,600 lines of `rxui` can move almost unchanged.** These files hardly mention
  elements, views or layout. The rest changes with the core.
- **Each application should move all at once, on a branch, in two passes.** The first pass translates
  and keeps plain fields. The second pass turns fields that change often into values.
- **One window at a time works, but helps neither application.** Both have one window.
- **The HUD can start first.** It needs seven parts, and four of them are being built now. The dashboard
  needs almost everything.
- **One difference is silent.** In 0.2, each listener and each `update` marks its view as changed. In 0.3,
  code that changes a plain field has to call `cx.notify()`. Debug builds must warn about this before the
  dashboard starts.

## How it was counted

Public items and methods come from the JSON output of rustdoc for macOS. Lines are without tests,
comments and empty lines. Uses are exact references from an index of rust-analyzer, not a text search.

| | Public items | Public methods | Lines | Lines of tests |
| --- | ---: | ---: | ---: | ---: |
| `rxui` | 403 | 1,594 | 57,600 | 37,900 |
| `rxui-draw` | 169 | 718 | 18,100 | 15,400 |
| `rxui-host` | 31 | 109 | 2,900 | |
| `rxui-slice` | 107 | 279 | 17,900 | 5,500 |

Two applications were counted:

| | A dashboard | A HUD over live video |
| --- | ---: | ---: |
| Uses of RXUI | 20,000 | 1,600 |
| Files with uses | 110 | 11 |
| Lines with uses, without tests | 9,400 | 1,000 with tests |
| Lines with uses, in tests | 3,100 | |
| Views | 8, one of them very large | 6 |
| Custom elements | 8 | 1 |
| Windows | 1 | 1 |
| Version of RXUI | 0.2 | before 0.2, with wgpu 30 |

The code for browsers is missing in the first table and in the counts of uses, because the index was made
on macOS. The dashboard also runs in a browser.

## Inventory

The state of a part is one of these:

- **Built:** `rxui-slice` has it on `develop`.
- **Designed:** a page describes its API. Several of these are being built on other branches.
- **Named:** the design says in a sentence that it stays or how it works. Nobody has designed the API.
- **Open:** no page has an answer.

"Moves" is how much of the 0.2 code can move almost unchanged. Uses are rounded, first the dashboard and
then the HUD.

| Part | Lines | Uses | State | Moves |
| --- | ---: | ---: | --- | --- |
| State and views | 2,160 | 1,150 / 120 | Built; reactions designed | Nothing |
| Elements, layout, style | 9,920 | 7,700 / 490 | Built. `wrap` and `grid` named. Borders of one side, several radii and gradients open | Nothing |
| Text and fonts | 1,470 | 850 / 130 | Built for one style. Families, italics, spans, links, selection and shadows open | Type definitions |
| Text editing | 1,250 | 380 / 0 | Built for one line. Undo named. Several lines, passwords and custom text clients open | Editing and undo |
| Pointer, keys, focus | 2,220 | 1,550 / 410 | Built; raw keys and pointer lock designed; focus scopes named. Cursor shape, pinch and elements that let the pointer through open | Nothing |
| Drag and drop | 630 | 40 / 0 | Open, also for files | Nothing |
| Scrolling and lists | 1,770 | 240 / 0 | Built for rows of one height. Measured rows named. Scroll bars, horizontal scrolling and access to the offset open | Table of row heights |
| Tree | 630 | 240 / 0 | Named, as a `RowSource` | Expansion and keys, about half |
| List view | 560 | 10 / 0 | Built as `ui.list` with `Selection` | Nothing |
| Splits and scroll areas | 510 | 80 / 0 | Open | Nothing |
| Tabs, table, toolbar | 1,890 | 90 / 0 | Open. Only the overflow of a toolbar is named | Nothing |
| Select, combobox, slider, checkbox, switch, radio, segmented, number field | 2,820 | 280 / 0 | No page. The slice has the pieces, and its examples build some | Matching of search text |
| Small controls, callouts, toasts | 860 | 10 / 0 | No page | Nothing |
| Tooltip and hover card | 440 | 90 / 0 | Open | Nothing |
| Popups and dialogs | 990 | 250 / 0 | Popups built, dialogs designed. Place at the pointer named | Order of dialog buttons |
| Menus | 1,690 | 70 / 0 | Named | Model and native menus |
| Commands and keymaps | 1,170 | 120 / 0 | Named | Registry and matching of keys |
| Docking | 2,820 | 290 / 0 | Moving a live panel designed. The control above it is named | Tree, workspace and native drag |
| Theme | 1,720 | 1,540 / 70 | Colors built as numbers in a table. Names, sizes, text roles, contrast and following the system open | Almost all data and rules |
| Icons | 1,110 | 340 / 0 | Open. The scene can hold them | Data and SVG paths |
| Images | 290 | 0 / 20 | Named; video built | Nothing |
| Animation | 1,160 | 10 / 0 | Named | Springs and curves |
| Custom drawing | 290 and `rxui-draw` | 640 / 180 | Canvas designed | Nothing |
| Tasks | 1,080 | 150 / 0 | Messages from threads designed. `spawn` named | Almost all |
| Windows and application | 4,680 | 90 / 60 | Windows built, input of the host designed. See the list below for what is open | Geometry, window buttons, pointer |
| File dialogs, opening files | 740 | 120 / 0 | Open, but independent of the core | Almost all |
| Accessibility | 1,530 | 630 / 10 | Designed | Mapping of roles, in part |
| Web | 3,540 | not counted | Designed | Text field, roles, services |
| Tests | 250 | 2,660 / 40 | Designed | Nothing |
| Inspector and tools | 5,400 | 0 / 0 | Designed in [tools](design-0.3-tools.md) | Protocol, sessions, hot reload |
| Embedding in an own wgpu program | 2,010 | 70 / 10 | Open | Nothing |

`draglet` with 2,400 lines moves unchanged. `rxui-draw` does not move: the scene and the backends of
the slice replace it.

The 962 tests of `rxui` describe the behavior that has to stay. About 790 are in files that build elements
of 0.2. So most of them have to be translated like an application, with the same rules.

## Without an answer

Someone has to decide each of these. The first group stops one of the two applications.

| Part | Needed by | Proposal |
| --- | --- | --- |
| Names for the 37 colors of the theme, its sizes, text roles, light and dark | Dashboard, 1,500 uses | Constants such as `theme::SURFACE`, and the theme of 0.2 as the data behind them |
| Icons | Dashboard, 340 uses | `ui.icon(Icon::X)`. The glyph texture holds them. `ui.button` gets a leading icon |
| Tooltip | Dashboard, 85 uses | `.tooltip("text")` on each element. The core needs a timer for it |
| Text that the user can select | Dashboard, 75 uses | `.selectable()` on labels, with the editor of inputs in read-only mode |
| File dialogs, opening and showing files | Dashboard, 120 uses | Move the modules. Results come through a sender |
| The ready-made controls | Dashboard, 320 uses | Move them one by one in the [order](#order) below |
| Splits | Dashboard, 75 uses | A control on two panes and a value |
| Table | Dashboard, 50 uses | `ui.list` with shared column widths |
| Scroll offset, scroll bars, horizontal scrolling | Dashboard, 160 uses | A `Value` for the offset, and an axis for `ui.scroll` |
| Drag with data, and files dropped on a window | Dashboard, 60 uses | Keep the behavior of 0.2. Docking needs the same pointer path |
| Borders of one side | Dashboard, 35 uses | `border_sides`, or a line as an element |
| Elements that let the pointer through | Dashboard, 40 uses | `.pointer_events(false)` |
| Shape of the cursor | Dashboard, 15 uses | `.cursor(Cursor::X)`. Inputs and splits set it themselves |
| Fonts of the application, families, monospace, italics | Both, 30 uses | A list of font files in `App`, and `.font(...)` on text |
| Shadow of a text, box shadow with an offset, gradients | HUD, 15 uses | Try a dark box behind the text first. If this is not enough, a glyph with a blur |
| `App`: icon, minimum size, application ID, the request to close or quit, opening windows while it runs | Both, 100 uses | A page of its own. The slice opens windows only before `run` |
| Clipboard for code of the application | Dashboard, 5 uses | `cx.write_clipboard(text)` |
| Text with several styles, and links in it | Dashboard, 10 uses | Spans in `ui.text` |
| Reduced motion, contrast and color scheme of the system | Dashboard, 15 uses | Values that the host sets |

Neither application needs these. They can wait, but the owner should know that they would be missing:
several lines of text input, password fields, number fields, toasts and callouts, hover cards, pinch,
custom text clients with an input method, several radii on one box, and embedding RXUI in another wgpu
program. The last one is a promise in the description of the crate. So 0.3 needs an answer or a new
description.

## Ways to migrate

| Way | Works | Cost | For these applications |
| --- | --- | --- | --- |
| **A. All at once, in two passes** | Yes, tried with one example | A branch that lives until all needed parts exist | Recommended |
| B. One window at a time, both versions in one process | Yes, tried on macOS | 0.4 to 0.9 MB, 14 MB of memory, and a new hook in 0.2 | No use, because both have one window |
| C. One panel at a time, as a picture in a window of 0.2 | Estimated only | 500 to 800 lines of a bridge that is thrown away | Rejected |
| D. The builders of 0.2 as a layer above the core of 0.3 | Not tried | 186 methods of `Element`, and the layout rules of CSS | Rejected |

### A. All at once, in two passes

**Before 0.3 is ready,** the application prepares itself in 0.2: it splits large views into one per page,
and moves data out of the views. These steps are useful without 0.3, and nothing has to wait.

**Pass one translates.** The old body of `view` goes into one `ui.part`, and fields stay plain. This runs
again as a whole, as in 0.2.

**Pass two makes the hot parts fast.** Fields that change often become `Value` or `ListValue`. This can
happen page by page, after the application runs.

The table shows a page with 400 rows of two labels and a button. One number changes. The counts contain
state, layout and scene, with a real font and without a GPU.

| | Instructions |
| --- | ---: |
| 0.2 | 7,140,000 |
| Pass one: plain fields in one `ui.part` | 2,890,000 |
| Pass two: values | 5,600 |

So pass one is already about 2.5 times cheaper than 0.2, and no pass makes an application slower on this
page. Its first label is a constant in the last row of the table, which makes this row a little too good.

The risk is a long branch. Fixes for the application have to go to both sides until it moves.

### B. One window at a time

A small program contains `rxui` 0.2.0 from crates.io and the slice. Cargo permits this, because the names
differ. With two versions of one name, one of them gets another name in `Cargo.toml`.

| | 0.2 only | 0.3 only | Both |
| --- | ---: | ---: | ---: |
| Size, release | 9.6 MB | 3.5 MB | 10.5 MB |
| Size, optimized for size | 4.9 MB | 2.0 MB | 5.3 MB |
| Memory with Metal, without a visible window | 371 MB | 223 MB | 385 MB |
| Crates | 148 | 81 | 151 |

- **Event loop:** winit permits one per process. A second host fails with "EventLoop can't be recreated".
- With one shared loop, a hidden window of 0.2 and one of 0.3 both get events. A click in the old view
  changed a value of the new one, and the loop woke up for it.
- **wgpu:** both use 31, so it is there once. A HUD on wgpu 30 would have it twice on Linux, unless it
  moves to 0.2 first.
- **Missing:** the shared loop needed the low-level `Runner` of 0.2. The usual `Application` drops events
  of windows that it does not know, and gives no access to the loop. The host of the slice owns its loop
  too. So this way needs a release 0.2.x with a hook, and a host of 0.3 that can join a loop.
- **Global state:** the function that wakes the loop is one per process in the slice.

This way is right for an application with many windows. The hook is small, so it can wait until somebody
has such an application. Linux, Windows and visible windows were not tried.

### C. One panel at a time

A view of 0.3 could draw into an image that a custom element of 0.2 shows. The window code of the slice for
input is about 400 lines, and a bridge needs about the same plus the image. These things stay broken:

- popups and dialogs are cut at the edge of the panel;
- Tab and the focus stop at the edge, and an input method and the clipboard need code of their own;
- assistive technology does not see the panel, because 0.2 cannot contain a foreign tree;
- nothing can be dragged across the edge;
- two themes and two font engines have to agree.

The state would also exist twice, as plain fields and as values. Each panel then moves twice: into the
picture and out of it.

### D. A layer with the old API

A crate could offer the builders of 0.2 and record elements of 0.3. An application would compile almost
unchanged. But `fill_width` and shrinking mean something else in 0.3, so pages would look wrong without a
compiler error. Taffy would have to stay for this. All controls would exist twice. Pass one of way A gives
the same speed, and its result does not have to be thrown away.

## Order

A step needs the steps in the second column. "Lines" are those of 0.2 and only show the size.

| | Part | Needs | Lines | State |
| ---: | --- | --- | ---: | --- |
| 1 | Core, text and backends of the slice become `rxui` | | | Decision of the owner |
| 2 | Messages and reactions, `TestUi`, dialogs, input of the host, canvas | 1 | | Branches of this round |
| 3 | `App`: fonts, close request, icon, windows while it runs | 1 | 4,700 | Open |
| 4 | Font families, monospace, italics | 1 | | Open |
| 5 | Theme names and sizes, warning for a missing `cx.notify()` | 1 | 1,700 | Open |
| | **The HUD can run fully** after 1 to 4, with video | | | |
| 6 | Icons, cursor, tooltip, borders of one side | 5 | 1,600 | Open |
| 7 | Button, checkbox, switch, radio, segmented, slider, select | 5, 6 | 1,600 | Open |
| 8 | Tasks, file dialogs, clipboard | 2, 3 | 1,800 | Move |
| | **The dashboard can start** with its simple pages | | | |
| 9 | Scroll offset, scroll bars, horizontal scrolling, measured rows | 1 | 1,800 | Partly open |
| 10 | Tree, table, splits, tabs, combobox | 7, 9 | 3,400 | Open |
| 11 | Selectable text, undo | 1 | 1,200 | Open |
| 12 | Commands, keymaps, menus, native menus, toolbar | 2, 7 | 3,300 | Move, in part |
| 13 | Drag with data, dropped files, docking | 2, 10 | 3,500 | Partly designed |
| 14 | Accessibility | 7 | 1,500 | Branch of this round |
| 15 | Browser host | 2 | 3,500 | Branch of this round |
| | **The dashboard can run fully** | | | |
| 16 | Inspector, `rxui dev` | 1 | 5,400 | Designed |
| 17 | What neither application uses | | | Can come after 0.3.0 |

Steps 3 to 8 do not depend on the results of the open branches, except where the table says so. The core can
get pages for them now. Accessibility should be tested with the first controls, although only step 14
finishes it.

The HUD needs exactly this:

1. Canvas, for arcs, ticks and its vector shapes.
2. Raw keys, relative motion, pointer lock, focus and fullscreen of the host.
3. `cx.sender`, for messages of the connection.
4. Video from the decoder. It replaces the application's own wgpu pipeline.
5. Its own fonts, and a monospace family.
6. `App` with a close request, an application ID and a switch for the built-in shortcuts.
7. A readable text above video: a shadow, or something in its place.

Its tests also draw pictures without a window. The renderer of the slice can do this with the CPU, and
`TestUi` should offer it in one call.

## Translation rules

The rules were tried with `dashboard_window.rs`, an example with a filter, a list, four charts, a table, a
popup, a split and a slider. The result had the same content and numbers. 321 lines became 454. About 90 of
the new lines are a slider and a split, which 0.3 has to bring.

"Tool" means that a program could do it from the syntax and types alone. A tool is worth writing only for
the dashboard, where the first five rows cover about 4,000 places.

| | 0.2 | 0.3 | Who |
| --- | --- | --- | --- |
| Tree | `.child(x)`, returned elements | Statements in `.show(\|ui\| ...)` | Tool |
| Names | `font_weight(BOLD)`, `padding_x` | `weight(700)`, `paddings([..])` | Tool |
| Listeners | `cx.listener(\|this, e, cx\| ...)` | `\|this, cx\| { ...; cx.notify(); }` | Tool |
| Theme | `ThemeColor::Surface` | A constant | Tool |
| `flex_shrink(0.)`, `min_width(0.)` | Needed | Delete them | Tool |
| `fill_width`, `flex_grow` | 100% of the parent, or a share | See [layout](#layout) | Person |
| Fields that change often | `f32` | `Value<f32>` | Person |
| Inputs with rules | `on_change` stores the text | The value stores it; `on_change` only checks | Person |
| Popups | A condition in `view` | `ui.popup` or `ui.dialog` with a value | Person |
| Custom elements | `CustomElement::paint` | `ui.canvas` | Person |
| Results of tasks | A completion for each call | A sender | Person |

The samples were compiled, those of 0.3 with the branch for reactions. Exceptions are the samples for
tests, the proposed names of the theme, and lines with `...`.

### State and views

```rust,ignore
// 0.2
fn receive(&mut self, volts: f32) {
    self.volts = volts;
}
fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    label(format!("{:.1} V", self.volts))
}

// 0.3, pass one. `volts` stays an f32.
fn receive(&mut self, volts: f32, cx: &mut Cx<'_, Self>) {
    self.volts = volts;
    cx.notify();
}
fn build(&self, ui: &mut Ui<'_, Self>) {
    ui.part(|this, ui| {
        ui.label(format!("{:.1} V", this.volts));
    });
}

// 0.3, pass two. `volts` is a Value<f32>.
fn receive(&mut self, volts: f32) {
    self.volts.set(volts);
}
fn build(&self, ui: &mut Ui<'_, Self>) {
    ui.text(|this, out| write!(out, "{:.1} V", this.volts.get()));
}
```

- **Add `cx.notify()` to everything that changes a plain field.** A test showed that the screen stays old
  without it. An extra call only runs the part once more, so a tool can add it to every listener.
- 0.2 has `cx.unchanged()` for the opposite. Delete it.
- A closure for `show`, `part` or `each` returns nothing. End the last element with `;`.
- `use_state` becomes `ui.keep`, and an entity as a child becomes `ui.view(&entity)`.
- If other parts use the selected row too, keep its key in a `Value`. Use `Selection` if only the list needs
  it.

### Lists

```rust,ignore
// 0.2
virtual_list(self.items.len(), 28., &self.scroll, cx, |i| {
    label(self.items[i].name.clone()).key(self.items[i].id)
})

// 0.3, `items` is a ListValue<Item>.
ui.list(&self.items, 28., |ui| {
    ui.text(|_, item, out| out.push(&item.name));
});
```

The closure describes one row, not row `i`. So it cannot contain `if item.is_group`. Use `ui.variant` or
`ui.when` for this. Filtering moves into `derive_list`. A row has an ID of its own, so its key is not needed.

### Inputs

```rust,ignore
// 0.2
text_input(self.name.clone())
    .key("name")
    .on_change(cx.listener(|this, e: &TextChangeEvent, _| this.name = e.value.clone()))

// 0.3, `name` is a Value<String>.
ui.text_input(&self.name);
```

An input needs a `Value<String>` already in pass one.

### Popups

```rust,ignore
// 0.2
button("Menu").anchor_handle(self.menu.clone())
    .on_click(cx.listener(|this, _, _| this.open = true));
if self.open {
    root = root.child(popover(self.menu.clone(), content)
        .on_dismiss(cx.listener(|this, _, _| this.open = false)));
}

// 0.3, `open` is a Value<bool>.
ui.button("Menu").on_click(|this, _| this.open.set(true));
ui.popup(&self.open, Place::default(), |this, ui| ...);
```

The popup has to follow its anchor directly. `modal` becomes `ui.dialog(&option, ...)`.

### Tasks

```rust,ignore
// 0.2
self.task = Some(cx.spawn_blocking(read_file, |this, result, _| match result {
    Ok(Ok(text)) => this.name = text,
    _ => this.error = Some("failed".into()),
}));

// 0.3 without the module for tasks
let sender = cx.sender(|this: &mut Self, result, _| match result {
    Ok(text) => this.name.set(text),
    Err(error) => this.error.set(Some(error)),
});
std::thread::spawn(move || sender.send(read_file()));
```

A dropped `Task` cancels in 0.2, and a dropped sender does not stop a thread. The dashboard has about 150 uses
of tasks, so `spawn` and `spawn_blocking` should move with their behavior. Then this rule is not needed.

### Theme

```rust,ignore
row().background(ThemeColor::Surface)        // 0.2
ui.row().background(theme::SURFACE)          // 0.3, proposed
const SURFACE: Paint = Paint::theme(1);      // 0.3, today
```

0.2 gives buttons, inputs and rows their height, padding and colors from the theme. The slice does not. Until
this exists, each control needs three to five more calls.

### Tests

```rust,ignore
// 0.2
assert!(t.click("save")?);
assert!(t.element("status")?.is_some());

// 0.3, designed
t.click(Find::key("save"));
t.find(Find::key("status"));
```

The dashboard has about 570 tests, and most find elements by key. So keys have to stay in 0.3. With them, a
tool can translate most lines. Tests of exact places have to be read by a person, because the layout differs.

### Layout

| In 0.2 | In 0.3 |
| --- | --- |
| `fill_width` on a container in a column | Delete it. Containers stretch |
| `fill_height` on a container in a row | Delete it |
| `fill_width` in a row, `fill_height` in a column | **Keep it.** It takes the free space |
| `flex_grow(1.)`, with or without `flex_basis(0.)` | `fill_width()` in a row, `fill_height()` in a column |
| `align_self` on a child that has to fill | Add `fill_width()`, because alignment ends the stretching |
| `justify_content(SPACE_BETWEEN)` | `ui.spacer()` between the children |
| `absolute().left(x).top(y)` | A child of `ui.stack()` with `offset` |

The first draft of these rules deleted every `fill_height`. The charts then had no height. It also made
`ui.sized` run again and again in the first frame: 26 parts and 3,700 bindings in place of 12 and 930.

The layout of a page needs a look at a picture of both versions. In 0.2 such a picture comes from
`TestUi::render`. 0.3 needs the same function for this.

## Names, features and the Rust version

**`rxui` keeps its name.** The version already says that the API differs, and Cargo can use both.

**`rxui-draw` keeps its name but is no longer a library for applications.** Its 0.2 is a painter for wgpu, and
0.3 is a scene with backends. `rxui::drawing` goes away, and canvas types are in `rxui`. A program that wants
the painter stays on `rxui-draw` 0.2. The README has to say this.

**winit and Taffy are no longer visible.** `rxui::host`, `rxui::taffy` and `device_event` show their types
today. The HUD needs them only for raw keys and motion, which get types of their own. `rxui::wgpu` exists only
with the feature `wgpu`. `rxui::accesskit` can go when `Role` is a type of RXUI.

**Features:**

| 0.2 | 0.3 | Why |
| --- | --- | --- |
| Default is `layout` | Default is `native` | Almost every application needs a window. Libraries and browsers turn it off |
| `layout`, `rendering` | Go away | The core always has layout, and drawing with the CPU needs no GPU crate |
| `gles` | Goes away | The CPU backend is the answer for a weak GPU |
| | `wgpu` | The GPU on Linux and Windows, WebGPU and own pipelines |
| `web`, `webgl` | Stay; `webgl` includes `wgpu` | |
| `tasks`, `accessibility` | Stay; `native` and `web` include them | |
| `native-dialogs`, `desktop-services`, `native-menus`, `native-docking`, `image-decoding`, `devtools`, `hot-reload` | Stay | Each brings dependencies of its own |

**The Rust version stays 1.98.1.** The slice also compiles with 1.97.1, but not with 1.89, because it uses three
newer functions of the standard library. The highest version that a dependency needs is 1.92. So a lower
version is possible, but nobody asked for it. A higher one brings nothing today.

## What is not known

- The dashboard itself was not translated. The largest step tried is one example.
- Layout differences in a large application are the largest unknown. A page with many nested splits should
  be translated early.
- The speed of pass one was measured for one page. A view with everything in one part can behave
  differently.
- The counts say how often a part is used, not how hard it is to replace.
