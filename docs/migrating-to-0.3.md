# From 0.2 to 0.3

Version 0.3 has another way to describe a view. In 0.2, `view` ran again after each change. In 0.3, `build` runs once,
and what changes is in values. So an application has to change its views. Its data, its threads and most of its logic
stay.

Follow the [installation instructions](guide.md#the-first-program) for the checkout or the published
release candidate. Keep the CLI and library on the same version.
The [0.2 branch](https://github.com/hxyulin/rxui/tree/release/0.2) keeps the previous guide and examples.

**Windows support is experimental.** [Windows CI](design-0.3-windows.md#what-was-tried) covers the workspace tests and packaging.
The interactive window tests have run under Wine.
If your application depends on Windows, test it on a native desktop before migrating.

## What else to check first

| | 0.2 | 0.3 |
| --- | --- | --- |
| Microsoft Windows | Yes | Experimental. Check mouse capture and Direct3D 12 on your hardware |
| Drawing | GPU | CPU by default. `App::rendering(Rendering::Gpu)` asks for the GPU |
| `grid()` | Yes | [`ui.grid(columns)`](layout.md) uses equal columns |
| A theme for a part of a window | Yes | Only for a whole window |
| Pinch gestures | Yes | [`on_pinch`](interaction.md#pinch-to-zoom) on macOS and WebCanvas. Embedded hosts can forward gestures |
| Files with keymaps | Yes | Read the file yourself, and call `Command::set_shortcut` |
| An editor of the application with an input method | Yes | Yes, with `on_text` on a [canvas](editors.md) |
| Rust | 1.98.1 | 1.98.1 |

## Updating an early 0.3 port

On the development branch after 0.3.0-rc.1, use [the service callbacks](application.md#handling-service-errors)
when migrating a `DialogTask` or reporting a copy or launch error. Keep the returned `Task` to cancel
a stale reply. [Dock sizing](docking.md#settings-of-the-dock) can now match an existing workspace
without changing the whole theme. A theme change from JavaScript wakes an idle WebCanvas automatically.

| Migrating a 0.2 feature | On the development branch after 0.3.0-rc.1 |
| --- | --- |
| Fallible startup and new windows | Use [`App::try_run` and `cx.try_open_window`](application.md#reporting-startup-and-window-errors). A window request can fail after startup returns. |
| A button containing a row, or a `kbd` caption | Give [`ui.row_button`](controls.md#buttons-with-custom-content) an accessible name. Show `command.hint()` for a shortcut. Use `roving_focus()` on a toolbar for one Tab stop. |
| A panel that reads its parent's state | Keep [the dock and its registrations](docking.md#inline-panels) outside the page switch. Use `Entity::new(ui.content(...))` for the panel view. |
| Editing across page switches | Keep the editor in a `Movable` to retain selection and undo. Reusing a key after unmount creates a fresh input. If you use `on_propose`, write accepted text into the bound value. |
| A child subscription | `cx.observe(&child, ...)` coalesces the child's explicit `cx.notify()` calls. Use `cx.on_change` for an individual value. |
| `LocalTask` and worker delays | Keep the `Task` from `cx.spawn_local` and use [`rxui::sleep`](tasks.md#waiting-inside-a-future) inside a future. Use `cx.after` with the test clock. |
| A browser that requires WebGPU | Enable `web` and `wgpu`, then call [`require_backend(WebBackend::WebGpu)`](web.md#canvas). A GPU preference permits fallback. |
| Six-coefficient projection | Use `Affine::apply` on points or `CanvasPath::transformed` on paths. Stroke widths stay in drawing coordinates. |

For [tests](testing.md), use `Key` for keyboard input and `TestUi::write`, `compose` and `commit` for
text and input methods. Find controls by `Role` and name. Use `TestElement::rect` for geometry and
`TestUi::semantic_action` for accessibility actions with the `accessibility` feature.
`TestUi::picture(scale)` renders a CPU image. Check GPU presentation separately on the target device.

- A floating-point `number_field` keeps fractions by default. Use `.decimals(0)` for whole numbers.
- Interrupted slider, split and column drags restore the starting value and skip `on_commit`.
  Check `PointerEvent::is_cancelled` in custom controls before committing a drag.
- `select` takes `Into<Text>` for labels, including `option` and `options`. Keep passing strings directly.
  For a custom type with only `Into<String>`, convert it to a `String` first.
  Use `&Value<String>` when the label can change.
- `WheelPhase`, `WindowEvent`, `TextEvent` and `Opened` support exhaustive matches.
  Remove unreachable fallback arms. Keep a fallback for open theme tokens such as `TextRole`.
- For a [custom view](drawing.md), keep image handles and paths in the view and reuse them across frames.
  If a panel already draws with wgpu, [render it offscreen](images.md#a-wgpu-viewport-inside-a-desktop-window).
  The rest of the window keeps its selected renderer.

## Two passes

Move an application on a branch, and move all of it. Cargo can link both versions into one program, but winit permits
only one event loop in a process.

**The first pass translates.** Put the body of `view` into one `ui.part`, and keep the fields as they are:

```rust
use rxui::*;

struct Meter {
    volts: f32,
}

impl Meter {
    fn receive(&mut self, volts: f32, cx: &mut Cx<'_, Self>) {
        self.volts = volts;
        cx.notify(); // new in 0.3
    }
}

impl View for Meter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            ui.label(format!("{:.1} V", this.volts));
        });
    }
}
```

The part runs again as a whole, as `view` did. Elements that stay the same keep their focus, their scroll offset and a
drag that is going on.

**One difference makes no error.** In 0.2, each listener and each `update` marked its view as changed. In 0.3, code that
changes a plain field has to call `cx.notify()`, or the screen shows the old state. Debug builds log a warning if the
call is missing. An extra call does no harm.

**The second pass makes the hot parts cheap.** Turn fields that change often into values, one page after another:

```rust
use rxui::*;

struct Meter {
    volts: Value<f32>,
}

impl Meter {
    fn receive(&mut self, volts: f32) {
        self.volts.set(volts);
    }
}

impl View for Meter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text(|this, out| write!(out, "{:.1} V", this.volts.get()));
    }
}
```

Now a change runs one function and creates no element. Lists become a `ListValue`, and inputs need a `Value<String>`
already in the first pass.

**Helper functions** get `ui` in place of `cx`, and return nothing:

```rust
use rxui::*;

fn heading<V: 'static>(ui: &mut Ui<'_, V>, text: &str) {
    ui.label(text).text_role(TextRole::Heading);
}
```

A struct that made elements for several views, with a function to reach it, becomes a view of its own in an `Entity`.
Each of them shows it with `ui.view(&entity)`.

## Names

| 0.2 | 0.3 |
| --- | --- |
| `Application::new().run(..)` | `App::new("org.example.app").run(..)` |
| `fn view(&self, cx) -> impl IntoElement` | `fn build(&self, ui: &mut Ui<'_, Self>)` |
| `cx.new(\|_\| state)` | `Entity::new(state)` |
| `cx.open_window(options, view)?` | `cx.open_window(options, &view)`. The system can refuse later, which goes to the log |
| `row().child(a).child(b)` | `ui.row().show(\|ui\| { .. })` |
| `label(format!(..))` | `ui.text(\|this, out\| write!(out, ..))` |
| `cx.listener(\|this, event, cx\| ..)` at an element | `\|this, cx\| ..`, or `\|this, event, cx\| ..` |
| `use_state` | `ui.keep(key, \|\| ..)` |
| An entity as a child | `ui.view(&entity)` |
| `cx.unchanged()` | Delete it |
| `ThemeColor::Surface` | `theme::SURFACE` |
| `virtual_list(count, height, &scroll, cx, \|i\| ..)` | `ui.list(&rows, height, \|ui\| ..)` |
| `text_input(text).on_change(..)` | `ui.text_input(&value)` |
| `on_change` that checks the text | `on_propose` |
| `cx.listener(\|this, event, cx\| ..)` for a control | `ui, \|this, event, cx\| ..`, such as `.on_commit(ui, \|this, size, cx\| ..)` |
| `popover(anchor, content)` in an `if` | `ui.popup(&is_open, \|this, ui\| ..)`, right after its anchor |
| `modal(..)` | `ui.dialog(&item, \|this, item, ui\| ..)` |
| `text_input_client(true)`, `on_ime` | `on_text`, `text_context`. See [an editor of your own](editors.md) |
| `accessibility_text(..)` | `accessibility_document` for the full text, `Canvas::document_line` and `Canvas::offscreen_line` for bounds |
| `CustomElement::paint` | `ui.canvas(\|this, c\| ..)`, see [below](#drawing-of-your-own) |
| Order of table columns | [`column_order` and `on_reorder`](lists.md#tables) |
| Vertical toolbar | `toolbar(…).vertical()` |
| `image(source)`, `ImageFit::Stretch` | `ui.image(&image)`, `ImageFit::Fill` |
| `font_weight(BOLD)` | `font_weight(700)` |
| `rich_text([span(..), ..])` | `ui.text(\|this, out\| ..)` with `out.bold()` and others, see [Text](text.md) |
| `variable_list` | `ui.list` with `RowHeight::measured(40.)` |
| `input.local_position`, `input.bounds` | `e.local`, `cx.element_rect()` |
| `on_pointer_cancel` | `on_pointer_up`. It runs after a cancelled press too |
| `raw_keyboard(true)`, `PhysicalKey::KeyW` | `on_raw_key`, `KeyCode::Char('W')`. Call `cx.prevent_default()` while handling the key |
| `set_pointer_lock(true)` | `window.lock_pointer()` requests a lock. Wait for `WindowEvent::Lock(lock)` with `lock.is_active()` before accepting input |
| `DeviceEvent::MouseMotion` | Ask for `window.lock_pointer()` in a click handler and read `event.delta` in `on_raw_motion` |
| `WheelInput` | `on_wheel` receives a `WheelEvent`. Handle magnification separately with `on_pinch` |
| `WindowOptions::icon` | `App::icon(image)`, with an `Image` |
| `Image::from_rgba8(width, height, pixels)` | `Image::from_rgba([width, height], pixels)` |
| `KeyboardKey::ArrowLeft`, `KeyCode::F2` | `Key::Left`, `KeyCode::F(2)` |
| `cx.set_keymap`, `Keymap` | `Command::new(..).with_shortcut(..)` |
| `cx.request_animation_frame()` | An [animation](animation.md), or `cx.after` for a part that counts time |
| `cx.request_wakeup_at(..)` | `cx.after(time, \|this, cx\| ..)`. Keep its `Task`, because dropping it cancels it |
| `ApplicationWakeHandle::wake` | Create `value.writer()` on the UI thread and call `writer.set(next)` on the worker. For ordered messages use [`cx.sender`](tasks.md) and handle a full queue |
| `FileDropEvent` | `on_drop` and `on_drag_over` with `DragEvent<Files>` |
| `t.click("save")?`, with a key | `t.click(Find::key("save"))` |
| `TestUi::render` | `TestUi::picture` |
| Tests that construct a `Runtime`, a `Ui` and a `TextMeasure` | [`TestUi::new(view, size)`](testing.md) uses fixed character widths. Use `TestUi::with_engine` for real font measurements |

`cx.spawn` and `cx.spawn_blocking` work as before, and dropping a `Task` still cancels it.

## Lists

The function of a list describes one row, and not the row with the number `i`:

```rust
use rxui::*;

struct Item {
    name: String,
    is_group: bool,
}

struct Items {
    items: ListValue<Item>,
}

impl View for Items {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.list(&self.items, 28., |ui| {
            ui.variant(|item| item.is_group, |ui| {
                ui.text(|_, item, out| out.bold().push(&item.name));
            });
            ui.text(|_, item, out| out.push(&item.name));
        })
        .fill_height();
    }
}
```

- An `if` about the row becomes `ui.variant` or `ui.when`.
- Filtering and sorting move into [`derive_list`](lists.md#searching-and-sorting).
- A row has an ID of its own, so it needs no key.

## Drawing of your own

| What the application draws | Where to put it |
| --- | --- |
| Plots, markers and a playhead | [Canvas](drawing.md) shapes, `Series` and a separate overlay for the playhead |
| A text editor or a grid of glyphs | [Canvas text](editors.md), `on_text` and `text_context`. Supply document byte offsets for selection |
| A software raster or a decoded RGBA frame | Create `let writer = photo.writer()` on the UI thread. On the worker call `Image::from_rgba` and `writer.set(image)` |
| A 3D scene with its own depth buffer and shader | Resolve the color target and [show a wgpu snapshot](images.md#a-wgpu-viewport-inside-a-desktop-window) |
| An engine that already presents the window | [`embed::Painter::wgpu`](embedding.md) on the engine device |

If you used `prepare_graphics` and `render_graphics` to draw a viewport, keep the pipeline and render
target in your renderer. Submit the commands on its queue. Publish each changed frame with
`Image::from_wgpu` and `writer.set(Some(image))`. This waits for a GPU copy, so do it on a worker for
live scenes. For an engine on a different major version of wgpu, send packed RGBA pixels instead.

The `wgpu` feature enables the texture API. Loading a texture keeps the window renderer unchanged.
For a decoder that supplies NV12, see the [video path](images.md#video) before converting each frame to RGBA.

- **`prepare` and its cache go away.** The function of a canvas runs only if something that it read changes.
- **Separate moving overlays from static drawings.** With `ui.canvas_layers().layer(grid).layer(cursor)`,
  a pointer move updates the cursor while the grid keeps its geometry. The layers share pointer listeners.
- **Pass the whole line to `polyline`.** RXUI reduces dense round strokes within 0.15 display pixels.
  Call `stroke.preserve_points()` to retain every input vertex. Longer contours use triangles.
  Use `Series` for live data sampled at equal intervals.
- **The CPU draws now.** A chart that changes in each frame costs more time of the CPU than before, and one that stands
  still costs nothing. Measure large ones with both kinds of `Rendering`.

Custom scene backends need to handle `render::scene::Kind::Triangle` for meshes
and tessellated paths. Read `instance.triangle_positions()` and
`instance.triangle_colors()` in the same order. Use the top-left fill rule
and interpolate premultiplied colors in linear light.

When matching `Draw::Image`, replace the `at` field with the nonempty `instances` range.
Draw the entire range with one binding. For `Kind::TexturedTriangle`, use the image bound by `Draw::Image` and the
normalized coordinates in `instance.triangle_uvs()`. A clip with
`clip.is_path()` uses `rounds.coverage(clip, x, y)` for physical pixel coverage.
[The drawing guide](drawing.md#clipped-images) shows both features together.

A `Kind::Gradient` with `shape[1] == -1.` draws a single color interval.
Use `shape[0]` for all four corner radii and `shape[2..4]` for the normalized
start and end. Include only the final interval’s right endpoint. The spatial
index after a `Kind::Path` is optional for backend authors. The original
coordinates still precede it.

### Check a live viewport

A small pilot can use the existing simulation, decoder or renderer with a new window.
Keep the two applications in separate binaries. Exercise one interaction all the way
from input to pixels with [`TestUi`](testing.md).

| What to try | What to check |
| --- | --- |
| Step, play, pause, then `t.advance(duration)` | The simulation stops at the expected tick. Dropping the timer on pause cancels its next callback. |
| Pick a surface after resizing | With `ImageFit::Contain`, subtract the centered margins from `e.local` before dividing by the image scale. Ignore clicks in the margins. |
| Change the camera twice while a worker renders | Keep one job in flight and remember the newest request. Publish each image and its projected labels together. After `t.finish_tasks()`, compare the viewport pixels alone so a changed caption cannot make the test pass. |
| Decode a burst before the UI runs | Keep only the newest frame. If a mailbox uses a pending flag, clear it before taking the frame so a concurrent arrival can wake the UI again. |
| Lose focus while holding a key | Send `t.window_event(WindowEvent::Focus(false))`. Check that the application's held keys, buttons and accumulated motion are clear. Also test `WindowEvent::LockRefused`. |

`TestUi` draws on the CPU. A test that creates a wgpu texture still needs a GPU adapter.
Check native input capture and presentation separately on the target desktop.

## Layout

0.2 followed the rules of CSS. 0.3 has [rules of its own](layout.md). These differences matter most:

| 0.2 | 0.3 |
| --- | --- |
| `flex_shrink(0.)`, `min_width(0.)` | Delete them |
| `width(300.).flex_shrink(1.)` | `fill_width().max_width(300.)` |
| `flex_grow(1.)` inside of a scroll area | There is no space to share. Put `ui.sized` around the area, and set heights |
| `text_align` on a text in a column | `align_self(Align::End, Align::Start)`, or a width for the text |
| `fill_width` on a container in a column | Delete it. The container takes the whole width |
| `fill_width` in a row, `fill_height` in a column | Keep it. It takes the space that is left |
| `flex_grow(1.)` | `fill_width()` in a row, `fill_height()` in a column |
| `fill_width().fill_height()` | `fill()` |
| `align_self` on a child that fills | Add `fill_width()` |
| `justify_content(SPACE_BETWEEN)` | `justify(Justify::SpaceBetween)`, or `ui.spacer()` between the children |
| `absolute().left(x).top(y)` | A child of `ui.stack()` with `offset([x, y])` |
| A border takes space | It takes none. Add padding |

The compiler does not find these. Compare pictures of both versions, from `TestUi::render` and `TestUi::picture`.

Popups and dialogs have no background any more. Call `raised()` on their outermost element, and
`backdrop(theme::SCRIM)` on a dialog. `controls::dialog_buttons(ui)` puts its buttons in the order of the system.

The theme of one window, `WindowOptions::theme(..)`, changes only its colors. `cx.set_themes(..)` changes the sizes
too, for all windows.

## Features

| 0.2 | 0.3 |
| --- | --- |
| `layout`, `rendering`, `tasks` | Delete them. They are always there |
| The default is `layout` | The default is `native`. A library and a page turn it off |
| `native-dialogs`, `desktop-services`, `native-menus`, `native-docking` | `native` |
| `gles` | Delete it. The CPU draws without a GPU |
| `accessibility`, `image-decoding` | The same. `native` includes `accessibility` |
| `hot-reload` | The same. [`rxui dev`](hot-reload.md) turns it on |
| `devtools` | The same. `Application::inspector()` is `rxui::inspector::install()`, see the [inspector](inspector.md) |
| `web` | The same, with `default-features = false`. `webgl` adds WebGL2 |
| | `wgpu`: the GPU on Linux and Windows, WebGPU, [viewports](images.md#a-wgpu-viewport-inside-a-desktop-window) and [embedding](embedding.md) |

## What is gone

- **`rxui::drawing` and `rxui-draw`.** A program that uses the painter alone stays on `rxui-draw` 0.2. The types for a
  canvas are in `rxui`.
- **The types of winit and Taffy.** RXUI has [events of its own](interaction.md#games-and-remote-control) for raw keys
  and motion.
- **`DockTree` and the parts around it.** A [dock](docking.md) now has a `DockState`, which stores its layout as a line of
  text.
