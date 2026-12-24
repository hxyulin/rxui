# RXUI guide

This guide tours RXUI feature by feature. RXUI is a declarative desktop UI
framework with an embeddable wgpu renderer, with builder-based composition, persistent typed state,
and context/closure updates. Taffy is the layout engine. The architecture is recorded in
[the design document](design.md).
The [declarative core contract](declarative-core.md) describes the implemented
hosting sequence, identity, resource reuse, input and current limitations.

This workspace implements typed state, declarative element builders, keyed
reconciliation, Taffy flex layout, routed pointer/keyboard input, scrollbars and controlled split panes. The default `layout`
feature works headlessly with host-supplied text measurement. `rendering` adds
`UiPainter` over wgpu. `tasks` adds scoped background futures and blocking
jobs; `native` adds the desktop Application host using rxui-host, including
those features and lazy native AccessKit integration. `accessibility` adds AccessKit
translation independently of the native host. Optional `native-menus` adds Muda-backed
macOS/Windows menu bars, scoped command presentation and vetoable Close/Quit
requests; see [native menus](native-menus.md). `--no-default-features` retains the state-only runtime. Scrolling,
clipping, focus traversal and button activation are implemented. Controlled
single-line and multiline editing, placeholders, password masking, selectable labels,
bounded undo/redo, word/line selection, clipboard and IME are implemented, and
custom elements can act as [text input clients](custom-elements.md#text-input-clients)
that receive typed text and IME composition for application-owned editors.
Optional `native-dialogs` provides parent-bound file/message dialogs;
`desktop-services` adds asynchronous URL/file opening and file-manager reveal.
See [native services](native-services.md) and the standalone
[document example](../crates/rxui/examples/document_window.rs) for Open/Save As and
unsaved Close/Quit workflows. Native clipboard text access requires only `native`.
The native host also exposes persistable normal window geometry, monitor-aware
restoration and native file hover/drop notifications. See
[window state and files](window-state-and-files.md) and the standalone
[window_state example](../crates/rxui/examples/window_state.rs).
Portable semantics, accessible names/roles, focus, activation, controlled values,
selection and scrolling are implemented. Themes, inherited text styling, control
state paints, dark/light/high-contrast presets and a compact density are
implemented. Shared RGBA/GPU images, live framebuffer output, composed buttons and
application graphics hooks are implemented. Optional `image-decoding` adds
PNG/JPEG decoding. Fixed-, explicit variable- and automatically measured-height virtual lists build only nearby rows; see [virtual lists](virtual-lists.md)
and [scaling measurements](performance/virtual-lists.md).

## Declarative views and a window

```rust
use rxui::prelude::*;

struct Counter { value: i32 }

impl View for Counter {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().padding(24.).gap(12.)
            .child(label(format!("Count: {}", self.value)))
            .child(button("Increase").key("increase")
                .on_click(cx.listener(|this, _, _cx| this.value += 1)))
    }
}

fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        let counter = cx.new(|_| Counter { value: 0 });
        cx.open_window(WindowOptions::new().title("Counter"), counter)?;
        Ok(())
    })
}
```

Use `Ui::new(&mut runtime, root)` for one retained placement. Hosts call
`Ui::prepare` with a logical viewport and `TextMeasure`, then inspect the retained
snapshot or prepare/paint it with `UiPainter`. Child `Entity<View>` values can be
passed directly to `.child(...)`; separately placed entities get independent
component mounts. Keyed children preserve compatible node identity across reorder.
Duplicate sibling keys and recursive component placement are diagnosed.

The [single-file window example](../crates/rxui/examples/counter_window.rs) uses
Application for native input, Tab/Shift-Tab focus, Enter/Space activation, scrollable
keyed items, resize, and a cancellable background future. It can open a second
window sharing the same model. Application discovers system fonts once by default;
`.font(...)` selects application-provided fonts, with `.system_fonts(true)` allowing
additional discovery explicitly. See [fonts](fonts.md) for family mapping, runtime
registration and fallback.

```sh
cargo run -p rxui --example counter_window --features native --locked
```

Cloning an entity shares data, including any Task stored in that entity. Each
window creates its own Ui placement and retains independent focus, pointer capture
and scroll offsets. `cx.window()` inside a listener resolves the window where the
event originated, including nested updates. Initialization, ordinary updates and
task completions have no implicit source window.

[The application contract](application.md) documents queued creation, native
handles, close policy and custom hosting. [The task contract](async.md)
documents `cx.spawn`, live-state completions, cancellation, weak owner bindings,
error handling and executor customization. The separate
[custom host example](../crates/rxui/examples/counter_custom_host.rs) implements its own
rxui-host Handler and completion proxy, keeping direct embedding available.
Both examples are standalone files with no test-only mode or support module.

The opt-in `web` feature mounts a view on a WebGPU canvas in the browser; see the
[browser canvas host](web.md) and the
[web_canvas example](../crates/rxui/examples/web_canvas.rs).

## Controlled text input

```rust
text_input(self.name.clone()).key("name").fill_width()
    .accessibility_label("Name")
    .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
        this.name = edit.value.clone();
    }))
```

The application owns the value and can accept, normalize or reject each proposal.
Selection, composition and horizontal scrolling remain local to a placement.
Ordered edits reconcile the application answer without waiting for a frame.
`text_area(value)` edits multiline values with the same contract; `.placeholder`,
`.password(true)` and `label(...).selectable(true)` cover hints, secrets and
copyable static text. The [text-input contract](text-input.md) documents Unicode
geometry, controlled reconciliation, keys, native IME, clipboard and large-document
limits.

The [single-file editing example](../crates/rxui/examples/text_input_window.rs) includes
shared windows, uppercase normalization, digit-only rejection, read-only state,
external replacement, a placeholder and a password field; the
[text area example](../crates/rxui/examples/text_area_window.rs) edits a long
scrolling document and a chat-style composer:

```sh
cargo run -p rxui --example text_input_window --features native --locked
cargo run -p rxui --example text_area_window --features native --locked
```

An application that owns its document, such as a code editor, marks a focusable
custom element with `.text_input_client(true)` and handles `on_text_insert` and
`on_ime` itself; key listeners still run first. See
[text input clients](custom-elements.md#text-input-clients) and the
[client example](../crates/rxui/examples/custom_text_client_window.rs).

`rich_text([span("Build "), span("failed").bold(), ...])` styles spans within one
wrapped paragraph, and `link(text, listener)` makes a span a link: a Tab stop that
a click, Enter or assistive Click activates, with hover feedback and a Link node
for assistive technology. The [rich text contract](rich-text.md) covers spans and
links; the [links example](../crates/rxui/examples/rich_text_links.rs) is shaped
like IDE hover documentation and diagnostics:

```sh
cargo run -p rxui --example rich_text_links --features native --locked
```

## Standard form controls

```rust
checkbox(self.wrap, "Wrap lines")
    .on_change(cx.listener(|this, e: &ToggleEvent, _| this.wrap = e.checked))
```

`checkbox`, `switch`, `toggle_button`, `radio_group`, `segmented`, `slider` and
`select` are controlled like
text inputs: the application owns the value and accepts typed `ToggleEvent`,
`ChoiceEvent` or `SliderEvent` proposals. They are built from buttons and popovers,
so focus, Tab stops, Enter/Space, disabled state and theming behave the same way;
radio groups and segmented controls add arrow-key roving focus, `toolbar` makes
a row of controls one Tab stop with arrow keys between its items, sliders capture drags and take
arrow/Page/Home/End keys, and selects open a list box with keyboard highlight and
type-ahead. `progress_bar` and `spinner` show determinate or indeterminate
progress, animated from the frame clock. `tooltip(cx, target, text)` adds a
delayed hover popover that never takes focus or blocks input, and
`hover_card(cx, target, |card| content)` a popup with any content that the pointer
and Tab can enter. `separator()` draws
a Divider line between groups, `badge` a small toned label, and `kbd` a
shortcut as key caps. Each control
publishes its role, state and assistive actions. The
[controls contract](controls.md) documents keys, semantics, theming and current
limits; the gallery shows them all:

```sh
cargo run -p rxui --example gallery --features native --locked
```

`combobox` filters and ranks items as the user types, for quick open and command
palettes, and `list_view` is a selectable, virtualized list; see
[search and lists](search-and-lists.md). `table` shows rows under a header, with columns
that can be sorted and resized; see [tables](tables.md).

`field` labels a control and shows help or error text, `number_field` edits a
number with a stepper, and `disclosure` reveals a group of settings. `callout`
shows an inline status banner and `toasts` stack notifications in a window
corner; see [forms and feedback](forms-and-feedback.md).

## Icons

```rust
button("Run").leading_icon(Icon::PLAY).variant(ButtonVariant::Primary)
icon_button(Icon::SEARCH).accessibility_label("Search")
```

`icon(Icon::SEARCH)` paints a vector icon in the element's text color, sized by
the theme's `icon_size`. The built-in icons are a Lucide subset;
`Icon::from_svg_path` adds application icons from SVG path data. Icons are hidden
from assistive technology until named, and `icon_button` requires a name. The
[icons contract](icons.md) covers path data, sizing, placement and the icon list.

## Semantics and accessibility

Buttons infer their accessible name from their caption. Name text inputs explicitly
with `.accessibility_label("Name")`; `.accessibility_description(...)` supplies help,
`.accessibility_role(SemanticRole::Form)` describes a container, and
`.accessibility_hidden(true)` excludes decorative subtrees from assistive navigation.
Custom widgets use roles such as CheckBox, Slider, ComboBox, TreeItem and TableCell
with `.accessibility_checked(...)`, `.accessibility_numeric_value(...)`,
`.accessibility_expanded(...)` and `.accessibility_level(...)`, and handle assistive
clicks and value changes with `.on_semantic_action(...)`.
These builders do not change layout or create control behavior.

Application manages one AccessKit adapter per window by default and publishes only
while assistive technology is active. Accessibility actions use the same live
listeners and controlled editing path as pointer/keyboard input. Custom hosts can
read `Ui::semantics()` directly or use `AccessKitTree`. See the
[semantics contract](semantics.md) for actions, identity, hosting and text limits.
The [accessibility performance report](performance/accessibility.md) records
warm-cache costs and the initial-tree boundary.

## Themes and styling

`Application::new().theme(Theme::dark())` chooses the default. `Theme::light()` and
`Theme::high_contrast()` use matching metrics (13-unit text, 28-unit buttons and
inputs, focus rings drawn just outside the box); `.compact()` switches any preset to
the dense metrics, and `Theme::generate(ThemeSeed::new(scheme, accent))` derives a
complete theme from an accent. `.text_role(TextRole::Title)` and the other roles size
text from the theme's type scale, and `.elevation(Elevation::Popover)` adds the
theme's shadow for that level. Elements accept semantic tokens such as `.color(ThemeColor::TextMuted)`
and `.background(ThemeColor::Surface)`, or literal linear RGBA values. `rgb8`/`rgba8`
convert sRGB byte colors for the renderer. Text color, size, family, weight, slope,
line height and alignment inherit across component boundaries (`.font_family(...)`,
`.font_weight(FontWeight::BOLD)`, `.line_height(1.6)`, `.text_align(TextAlign::Center)`);
backgrounds, borders and dimensions stay local.

`Theme::define_color(name, color)` and `define_metric(name, value)` add application
tokens, used as `ThemeColor::Custom(name)` or read with `cx.theme()`.

Native applications follow the system appearance by default: `ThemeMode::System`
switches between light, dark and high-contrast themes and applies the system
accent color as the user changes them. `Application::theme(...)` or `cx.set_theme`
chooses an explicit theme instead, and `cx.set_theme_mode(...)` returns to a mode.

Use `.theme(...)` for a subtree and `WindowOptions::theme(...)` for a window override.
`cx.set_theme`, `cx.set_window_theme` and `cx.use_application_theme` update native
placements live. `Ui::set_theme` supports custom hosts. Explicit element overrides
remain stable, while palette-only switches preserve text measurement/layout caches.
`PaintStyle` supplies local and hover/pressed/disabled patches, with focus painted
independently. Borders can be uniform (`.border(width, color)`) or set per side
(`.border_bottom(1.)` with `.border_color(...)`); `.radius(r)` and
`.corner_radii(tl, tr, br, bl)` round the painted box. `.shadow(BoxShadow::new(...))` adds a
blurred box shadow.

The [styling contract](styling.md) explains inheritance, state precedence,
selection colors, native updates and limitations. Try the standalone gallery:

```sh
cargo run -p rxui --example theme_gallery --features native --locked
```

The [theme measurements](performance/themes.md) record palette/font switch
costs and the retained-cache boundary.

## Animation

Hover, pressed, focus, disabled, explicit paint and theme changes interpolate the
retained paint over `ThemeMetrics::motion` durations instead of snapping, so
buttons, tabs and menus animate without configuration. `.transition(Transition::spring(...))`
or `.transition(Transition::tween(duration, Easing::EaseOut))` configures an element,
and `.no_transition()` opts out. Popovers and modals fade (popovers also slide) in
and out; a closed overlay releases focus, input and semantics at once while only its
visual lingers. Layout never animates implicitly. Animate any value, including
sizes, with `cx.animate(key, target, transition)`:

```rust
let width = cx.animate("width", if self.open { 240. } else { 48. }, Transition::Theme);
column().width(width).fill_height()
```

Motion follows the host's frame time, so it is deterministic in tests, and nothing
requests a frame once it settles. `Runtime::set_reduce_motion(true)` completes all
motion immediately; the native host sets it from the system preference. See
[the animation contract](animation.md) and the standalone example:

```sh
cargo run -p rxui --example animation_window --features native --locked
```

## State and live listeners

```rust
use rxui::Runtime;

let mut runtime = Runtime::new();
let (counter, mount) = runtime.update(|cx| {
    let counter = cx.new(|_| 0_u32);
    let mount = cx.mount(&counter).unwrap();
    (counter, mount)
});

let increment = runtime.evaluate(&mount, |_, cx| {
    cx.listener(|count, _: &(), _cx| *count += 1)
}).unwrap();

runtime.update(|cx| increment.dispatch(&(), cx)).unwrap();
runtime.flush().unwrap();
assert!(runtime.is_dirty(&mount).unwrap());
assert_eq!(runtime.evaluate(&mount, |count, _| *count).unwrap(), 1);
```

An `Entity<T>` owns persistent state; cloning it shares that state. A `Mount<T>`
retains one placement of an entity. Separately mounting the same entity creates
independent mount identities. Listeners bind weakly to their owner and mount,
receive the owner's current `&mut T`, and stop dispatching when that mount is
removed. Ui routes activation through surviving retained button identities;
replacing or removing an element clears its focus/capture. Scroll offsets follow
retained identity; focused buttons are revealed through scroll ancestors.

`cx.use_state(|_| initial)` in a view returns an `Entity<S>` that belongs to the
current placement: it is created on first evaluation, kept across evaluations and
released when the placement is removed. Each call site is one slot;
`cx.use_keyed_state(key, init)` gives one slot per key, for rows built in a loop.
Placements of the same entity in two windows get separate local state. Read it with
`state.read(cx)` and update it from listeners through a cloned handle. `cx.theme()`
returns the placement's theme, including subtree overrides; a view that reads it is
evaluated again when that theme changes. An animating view calls
`cx.request_animation_frame()` and derives its values from `cx.frame_time()`; the
host evaluates it again on the next frame and goes idle once it stops asking.

Updates mutate synchronously and conservatively invalidate dependent mounts. An
update or listener that leaves its state as it was calls `cx.unchanged()` to skip
that invalidation and its observers.
Reads during `Runtime::evaluate` register dependencies; each normally returned
evaluation replaces its previous read set. Reads in ordinary updates do not
subscribe. `ViewContext` offers reads and listener creation, without state
mutation capability.

Deferred work and change observers run only when the host calls `flush()`. This
allows multiple input events to share an evaluation boundary. Observers see final
state after active mutable accesses have ended; pending source notifications
coalesce. Keep a returned `Subscription` alive to keep its observer registered.
Flush has a callback budget to diagnose possible effect cycles, preserving
remaining work for retry or explicit clearing.

`Entity::read` and `Entity::update` diagnose invalid access with a panic;
`try_read` and `try_update` return `AccessError`. Weak updates and listener
dispatch are fallible. Runtime identity and generation checks reject stale or
foreign handles, and reentering the currently updated entity is rejected.
Update scopes restore access and invalidate during unwind, but do not roll back
application mutations. A panic during evaluation retains the previous dependency
set and leaves the mount dirty. A returned application `Result::Err` is ordinary
callback data, rather than a transaction rollback signal.

## Build and try

Rust 1.98.1 or newer is required.

```sh
cargo test --workspace --locked
cargo run -p rxui --example counter_state --locked
cargo check --workspace --all-features --locked
cargo bench -p rxui --bench state --locked
cargo bench -p rxui --bench elements --locked
```

[The standalone console example](../crates/rxui/examples/counter_state.rs) exercises
live listeners, shared-model reads, and dirty evaluation without native/GPU
setup. Use `+`, `-`, `s` to change the step, and `q` to quit. It is a normal
interactive example, with no smoke-test mode or support module.

The state benchmark measures state-runtime operations only. It excludes UI description
construction, Taffy layout, shaping, GPU preparation, and presentation. Its CSV
median/p95 values describe averages across timed batches, not individual-event
latency percentiles.

The [initial baseline report](performance/state-runtime.md) includes three
runs, raw results, reproduction instructions, and the measurement boundaries.
The [elements baseline](performance/elements.md) additionally measures
builder/reconciliation/layout work using deterministic mock text sizing; it does
not measure real shaping or GPU work. The [host and scrolling check](performance/host-scroll.md)
adds retained-scroll geometry costs and compares state dispatch with all features
compiled in.

The GPU cache test is opt-in on a machine with a native adapter:

```sh
cargo test -p rxui --features rendering painting::tests --locked -- --ignored
```

### Release builds of an application

Cargo reads profiles only from the application's own workspace, so RXUI cannot set
them. This profile makes a small native application 31% smaller, 9.0 instead of 13.0 MB
on macOS. A clean build takes 34 instead of 21 seconds, and a rebuild after an edit 10
instead of 0.5:

```toml
[profile.release]
lto = "thin"
codegen-units = 1
strip = true
```

- `strip = true` alone saves 21% and no build time. It removes function names from
  panic backtraces.
- `lto = "fat"` saves another 12%, and a clean build takes 58 seconds.
- `panic = "abort"` saves another 13%, but a panic in a background task then ends the
  application instead of arriving as `TaskError::Panicked`.
- `opt-level = "s"` makes frames 20 to 32% slower on the CPU.
- Leave the `devtools` feature out. It adds 2 MB.

For faster debug builds that still show lines in backtraces, set
`debug = "line-tables-only"` under `[profile.dev]`. A debugger then shows no variables.

See [build time and binary size](performance/build.md) for the measurements, and
[the browser host](web.md#running-the-example) for the browser.

## Inspector

With the `devtools` feature, `Application::inspector()` adds an overlay that shows the
layout, clipping, focus and frame times of a running window. Primary+Shift+I opens it.
See [the inspector](inspector.md). The [`rxui` command](devtools-cli.md) drives and
measures the application from a shell.

## Hot reload

`rxui dev` runs an application and applies your edits to it when you save, and the
application keeps its state. See [hot reload](hot-reload.md) for the edits that restart
it. It works on macOS on Apple silicon.

## Rendering and embedding

RXUI's drawing and host implementations live in this workspace. Enable `rendering`
for an application-owned wgpu device and encoder; enable `native` for the optional
desktop host. See [wgpu embedding](wgpu-embedding.md), including external textures,
custom pipelines and submission-resource lifetimes.

## Images and custom rendering

Keep shared `Image` handles in state, then use
`image(source.clone()).width(240.).height(160.).fit(ImageFit::Cover)`. Sources can
be RGBA pixels, optional decoded PNG/JPEG bytes, textures/views or a live framebuffer
color output. `button(row().child(image(icon)).child(label("Save")))` composes content
with normal control behavior; `.variant(ButtonVariant::Primary)`, Quiet or Danger
selects themed appearances, and `.list_row(selected)` paints a list row.

Implement `CustomElement` and place it with `custom(value)` for leaves that measure,
hit-test and paint themselves with the RXUI drawing context; the
[custom element contract](custom-elements.md) covers measurement, retained state
and painting.

`Application::prepare_graphics` owns allocation, resize and data uploads.
`Application::render_graphics` records application passes before UI painting in the
same frame. The [image contract](images.md) covers layout, alpha, ownership,
clipping, caching and hooks. The [performance report](performance/images.md)
records costs and workload boundaries. Both examples are standalone:

```sh
cargo run -p rxui --example images_window --features native --locked
cargo run -p rxui --example framebuffer_window --features native --locked
```

## Layout and stacked overlays

Rows/columns support flex growth/shrink/basis, min/max constraints, percentage sizes
and axis spacing. `stack()` overlaps children with natural sizing; `.absolute()`
and edge insets anchor overlays. `.z_index(...)` changes sibling paint and pointer
order while Tab/semantics retain description order. `PointerEvents::Block` covers
underlying content; `.inert(true)` disables background interaction/semantics without
removing its layout or painting. See [the layout contract](layout.md).

```sh
cargo run -p rxui --example layout_window --features native --locked
```

## Group opacity

`.opacity(0.5)` fades a complete painted subtree once, preserving overlap between
children. Native windows handle isolated layer passes automatically; custom hosts
use `UiPainter::compose` and retain frame/pass ownership. Opacity changes keep
layout/text measurements; values zero and one need no layer pass. See
[the composition contract](compositing.md) and
[performance measurements](performance/compositing.md).

```sh
cargo run -p rxui --example opacity_window --features native --locked
```

## Scroll areas and resizable panes

`scroll_area(content).handle(handle)` supplies a bounded viewport and visible bars.
`ScrollHandle` resolves commands/metrics in the source UI, and `ScrollPlacement`
provides an explicit weak reference for later app/async work. `split_row` and
`split_column` expose controlled fraction/pixel sizes through `on_resize`. General
pointer/key listeners support propagation, cancellation, focus and explicit capture.
[Typed drag and drop](interaction.md#drag-and-drop-between-elements) carries a value
between elements.
Mouse-wheel steps and programmatic scrolls ease smoothly on macOS and Windows by
default; `.scroll_behavior(ScrollBehavior::Instant)` opts out and trackpads always
scroll directly ([smooth scrolling](animation.md#smooth-scrolling)).
See [the interaction contract](interaction.md) and
[CPU measurements](performance/interaction.md).

```sh
cargo run -p rxui --example workspace_window --features native --locked
```

### Focus groups and tabs

Controlled tabs use stable keys, `cx.listener(...)` selection/close proposals and
retained inactive panels by default. `FocusHandle` restores focus in its source
window; focus scopes can remember targets or cycle keyboard navigation. Selected-only
mounting explicitly releases widget placement state while application entities
retain document data. See [the focus and tabs contract](focus-and-tabs.md).

```sh
cargo run -p rxui --example tabs_window --features native --locked
```

## Controlled docking tree

`DockTree` owns split topology, panel order and selection independently of document
entities. `dock(&tree, resolver)` composes existing tabs and splits, routing controlled
selection, close, resize and drop proposals through `DockEvent`. Checked edits support
reordering, moving, splitting and collapsing empty branches. Drag headers to reorder
or dock into center/edge drop zones with themed previews; completed drops remain
application-controlled. See
[the docking contract](docking.md) for ownership and placement boundaries.

```sh
cargo run -p rxui --example docking_window --features native --locked
```

## Popovers, dialogs and commands

`popover(anchor, content)` and `modal(content)` provide controlled viewport overlays
with placement, dismissal, focus restoration and semantic output. One `Menu`
description drives `menu_button`, `context_menu`, the in-window `menu_bar` and the
native bar, with submenus, checked and radio items and full keyboard access. Typed
`cx.command(value, callback)` actions share captions, availability and callbacks
across buttons, menu items and scoped handlers, with explicit application fallback
registrations. A `Keymap` binds keys and key sequences to them, per key context. See [the overlay and command contract](overlays-and-commands.md).

```sh
cargo run -p rxui --example desktop_window --features native --locked
```

## Native feel

RXUI follows the operating system where users notice it. `SystemPreferences`
reports the light/dark appearance, increased contrast, reduced motion, reduced
transparency and the accent color, refreshed live; animations should honor
`reduce_motion`. Focus rings appear only after keyboard navigation, `Cursor`
covers the standard cursor set including diagonal resizes and `Hidden`, and the
platform interface font replaces the generic sans-serif default.
`WindowOptions::custom_title_bar()` with `.window_drag_region()` builds an
application-drawn title bar; `.transparent`, `.min_size`, `.max_size`,
`.always_on_top`, `.resizable` and `.decorations` cover common window chrome.
`DialogButtonOrder` and `ScrollbarStyle` capture per-platform conventions for
RXUI-drawn dialogs and scroll areas. See [native feel](native-feel.md).

```sh
cargo run -p rxui --example native_feel_window --features native --locked
```
