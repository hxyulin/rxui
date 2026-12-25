# From RXUI 0.2 to 0.3

Part of the [0.3 design](design-0.3.md). Status: the parts of the core are built, and the way to move
is a proposal. It is based on counts, a program with both versions, and one example that was translated.

This page says what of 0.2 has an answer in 0.3, how an application can move, and what is still needed.
[What is missing](#what-is-missing) and [Ways to migrate](#ways-to-migrate) are enough for a decision. The other
sections are for looking up.

## Summary

- **All parts of the core that the two applications use are built.** The ready-made controls are
  [missing](#what-is-missing).
- **About 12,000 of the 57,600 lines of `rxui` can move almost unchanged.** These files hardly mention
  elements, views or layout. The rest changes with the core.
- **Each application should move all at once, on a branch, in two passes.** The first pass translates
  and keeps plain fields. The second pass turns fields that change often into values.
- **One window at a time works, but helps neither application.** Both have one window.
- **The HUD can start now.** The dashboard needs the controls.
- **One difference is silent.** In 0.2, each listener and each `update` marks its view as changed. In 0.3,
  code that changes a plain field has to call `cx.notify()`. Debug builds warn if the call is missing.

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

"Built" means that `crates/rxui-slice` has it. "Moves" is how much of the 0.2 code can move almost unchanged. Uses
are rounded, first the dashboard and then the HUD.

| Part | Lines | Uses | State | Moves |
| --- | ---: | ---: | --- | --- |
| State and views | 2,160 | 1,150 / 120 | Built | Nothing |
| Elements, layout, style | 9,920 | 7,700 / 490 | Built, without `wrap` and `grid` | Nothing |
| Text and fonts | 1,470 | 850 / 130 | Built | Type definitions |
| Text editing | 1,250 | 380 / 0 | Built, without editors of an application that take an input method | Editing and undo |
| Pointer, keys, focus | 2,220 | 1,550 / 410 | Built, without pinch | Nothing |
| Drag and drop | 630 | 40 / 0 | Built. Files not on Wayland | Nothing |
| Scrolling and lists | 1,770 | 240 / 0 | Built | Table of row heights |
| Tree | 630 | 240 / 0 | `RowSource` built, the control not | Expansion and keys, about half |
| List view | 560 | 10 / 0 | Built as `ui.list` with `.selection(..)` | Nothing |
| Splits and scroll areas | 510 | 80 / 0 | Scroll areas built. The split is an example | Nothing |
| Tabs, table, toolbar | 1,890 | 90 / 0 | Designed | Nothing |
| Select, combobox, slider, checkbox, switch, radio, segmented, number field | 2,820 | 280 / 0 | Designed. Checkbox and select are examples | Matching of search text |
| Small controls, callouts, toasts | 860 | 10 / 0 | Designed | Nothing |
| Tooltip and hover card | 440 | 90 / 0 | Built | Nothing |
| Popups and dialogs | 990 | 250 / 0 | Built. A place at the pointer is missing | Order of dialog buttons |
| Menus | 1,690 | 70 / 0 | Built for the system, designed for windows | Model and native menus |
| Commands and keymaps | 1,170 | 120 / 0 | Commands built. Files with keymaps are left out | Registry and matching of keys |
| Docking | 2,820 | 290 / 0 | Moving a live panel built. The dock above it is an example | Tree, workspace and native drag |
| Theme | 1,720 | 1,540 / 70 | Built | Almost all data and rules |
| Icons | 1,110 | 340 / 0 | Built | Data and SVG paths |
| Images | 290 | 0 / 20 | Video built, images missing | Nothing |
| Animation | 1,160 | 10 / 0 | Built with springs | Springs |
| Custom drawing | 290 and `rxui-draw` | 640 / 180 | Built as `ui.canvas` | Nothing |
| Tasks | 1,080 | 150 / 0 | Built | Almost all |
| Windows and application | 4,680 | 90 / 60 | Built for macOS, Linux and browsers. Windows is missing | Geometry, window buttons, pointer |
| File dialogs, opening files | 740 | 120 / 0 | Dialogs built. Opening and showing files is missing | Almost all |
| Accessibility | 1,530 | 630 / 10 | Built for macOS and Linux, missing in browsers | Mapping of roles, in part |
| Web | 3,540 | not counted | Built, except for accessibility | Text field, roles, services |
| Tests | 250 | 2,660 / 40 | Built | Nothing |
| Inspector and tools | 5,400 | 0 / 0 | Designed in [tools](design-0.3-tools.md) | Protocol, sessions, hot reload |
| Embedding in an own wgpu program | 2,010 | 70 / 10 | Built | Nothing |

`draglet` with 2,400 lines moves unchanged. `rxui-draw` does not move: the scene and the backends of
the slice replace it.

The 962 tests of `rxui` describe the behavior that has to stay. About 790 are in files that build elements
of 0.2. So most of them have to be translated like an application, with the same rules.

## What is missing

| Part | Needed by | State |
| --- | --- | --- |
| The ready-made controls, with splits, tabs, tables and trees | Dashboard, about 650 uses | [Designed](design-0.3-controls.md#the-ready-made-controls) |
| Menus in a window, and a popup at the pointer | Dashboard | [Designed](design-0.3-controls.md#the-ready-made-controls) |
| Opening and showing files with other programs | Dashboard | Move the module |
| `ui.wrap()` and `ui.grid()` | Dashboard, 15 uses | Named |
| Inspector and hot reload | Development | [Designed](design-0.3-tools.md) |
| Images | HUD, 20 uses | Named |

Neither application needs pinch, an own editor that takes an input method, or a host for Windows.

## Ways to migrate

| Way | Works | Cost | For these applications |
| --- | --- | --- | --- |
| **A. All at once, in two passes** | Yes, tried with one example | A branch that lives until the controls exist | Recommended |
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

1. The slice becomes `rxui`. This is a decision of the owner.
2. **The HUD can move.** It uses the canvas, the input of the host, `cx.sender`, video, own fonts and `App`. A text
   above video has `theme::TEXT_SHADOW`, which somebody has to judge with a real video.
3. Checkbox, switch, radio, segmented, slider and select. **The dashboard can start** with its simple pages.
4. Tabs, splits, tables, trees, the combobox, the toolbar and menus. **The dashboard can run fully.**
5. Inspector and `rxui dev`.
6. What neither application uses. It can come after 0.3.0.

## Translation rules

The rules were tried on an early state of 0.3 with `dashboard_window.rs`, an example with a filter, a list, four
charts, a table, a
popup, a split and a slider. The result had the same content and numbers. 321 lines became 454. About 90 of
the new lines are a slider and a split, which 0.3 has to bring.

"Tool" means that a program could do it from the syntax and types alone. A tool is worth writing only for
the dashboard, where the first five rows cover about 4,000 places.

| | 0.2 | 0.3 | Who |
| --- | --- | --- | --- |
| Tree | `.child(x)`, returned elements | Statements in `.show(\|ui\| ...)` | Tool |
| Names | `font_weight(BOLD)`, `row()` | `font_weight(700)`, `ui.row()` | Tool |
| Listeners | `cx.listener(\|this, e, cx\| ...)` | `\|this, cx\| { ...; cx.notify(); }` | Tool |
| Theme | `ThemeColor::Surface` | `theme::SURFACE` | Tool |
| `flex_shrink(0.)`, `min_width(0.)` | Needed | Delete them | Tool |
| `fill_width`, `flex_grow` | 100% of the parent, or a share | See [layout](#layout) | Person |
| Fields that change often | `f32` | `Value<f32>` | Person |
| Inputs with rules | `on_change` stores the text | `on_propose` checks the text and sets the value | Person |
| Popups | A condition in `view` | `ui.popup` or `ui.dialog` with a value | Person |
| Custom elements | `CustomElement::paint` | `ui.canvas` | Person |
| Results of tasks | A completion for each call | The same with `cx.spawn` and `cx.spawn_blocking` | Tool |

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
ui.popup(&self.open, |this, ui| ...);
```

The popup has to follow its anchor directly. `modal` becomes `ui.dialog(&option, ...)`.

### Tasks

```rust,ignore
// 0.2
self.task = Some(cx.spawn_blocking(read_file, |this, result, _| match result {
    Ok(Ok(text)) => this.name = text,
    _ => this.error = Some("failed".into()),
}));

// 0.3
self.task = Some(cx.spawn_blocking(read_file, |this, result, _| match result {
    Ok(Ok(text)) => this.name.set(text),
    _ => this.error.set(Some("failed".into())),
}));
```

A dropped `Task` cancels, as in 0.2.

### Theme

```rust,ignore
row().background(ThemeColor::Surface)        // 0.2
ui.row().background(theme::SURFACE)          // 0.3
```

Buttons, inputs and chosen rows have the height, padding and colors of the theme, as in 0.2.

### Tests

```rust,ignore
// 0.2
assert!(t.click("save")?);
assert!(t.element("status")?.is_some());

// 0.3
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
`TestUi::render`, and in 0.3 from `TestUi::picture`.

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
