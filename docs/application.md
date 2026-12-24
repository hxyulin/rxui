# Native applications

`Application` opens windows and runs the event loop on macOS, Windows and Linux. It needs the
`native` feature. It combines `Runtime`, `Ui`, `UiPainter` and rxui-host, which you can also
use [without it](declarative-core.md#hosting-a-view-yourself). An application has one graphics
device and one `UiPainter` for all of its windows.

## Creation and ownership

`Application::new().run(initialize)` invokes its initializer once on the first
native resume. `cx.open_window(WindowOptions, Entity<View>)` validates options and
runtime identity immediately, then queues native creation outside the entity update
scope. Its returned WindowHandle has a stable RXUI WindowId before the winit
window exists. Platform/device creation failures propagate from Application::run.

WindowOptions configures title, icon, logical size, initial state, clear color and
SurfaceSettings.
`native_attributes(...)` exposes winit configuration, while `.graphics(...)` and
`.runner_options(...)` customize the device and lifecycle policy. `.font(...)`
selects application fonts instead of default system discovery; `.system_fonts(true)`
explicitly enables discovery alongside those fonts.

`WindowOptions::geometry` restores application-persisted normal size/position and
maximized state against current monitor bounds. `WindowHandle::geometry` exposes
the latest snapshot; `Application::window_geometry_changed` reports changes without
polling or disk I/O. `Application::file_drop` receives window-level native path
notifications. See [window state and files](window-state-and-files.md) for units,
storage ownership, teardown behavior and platform limits.

Dropping a WindowHandle does not close its window. `cx.close_window(&handle)`
queues an explicit close and marks the handle closing immediately; repeated close
requests while closing are idempotent. A queued close before creation cancels the
creation. `is_closed()` reports closing/removed state; `native_window()` returns
an Arc only after creation and before closing. RXUI clears its native Arc on removal.
An explicitly cloned native Arc follows winit ownership rules.

### Changing an open window

`WindowHandle` changes a window without winit types, for example from a listener:

```rust
if let Some(window) = cx.window() {
    window.set_title(format!("{name} - Editor"));
    window.set_fullscreen(!window.is_fullscreen());
}
```

| Method | Effect |
| --- | --- |
| `set_title`, `title` | Changes and reads the title. |
| `set_size(width, height)` | Sets the logical content size. An invalid size or a closed window is an error. |
| `set_minimized(bool)` | Minimizes or restores. |
| `set_maximized(bool)`, `is_maximized` | Maximizes (macOS zoom) or returns to the normal size. |
| `set_fullscreen(bool)`, `is_fullscreen` | Borderless fullscreen on the window's monitor. |
| `set_visible(bool)` | Shows or hides. |
| `focus` | Restores a minimized window, brings it to the front and focuses it. |
| `request_attention(Option<Attention>)` | Asks for the user while the window is in the background. |

The changes apply in order when the current update or hook ends. Changes made between
`open_window` and native creation apply as the window opens. A closed window ignores
them. `title` returns the new title at once. `is_maximized` and `is_fullscreen` ask the
platform, so they still report the old state in the update that requests a change:

- macOS animates into and out of fullscreen. `is_fullscreen` is true for the whole time,
  and false again if the system refuses, as it does on a locked screen. A window opened
  with `fullscreen(true)` keeps trying and reports true meanwhile.
- Windows applies changes at once.
- X11 and Wayland report `is_maximized` once the window manager confirms it. On X11,
  `is_fullscreen` is the last request. It misses fullscreen that the window manager
  started itself.

A fullscreen window ignores `set_size` and `set_maximized`. On macOS that includes the
animation out of fullscreen.

`WindowOptions::maximized`, `fullscreen` and `visible` set the state a window opens in.
A window opened with `visible(false)` runs without a surface on screen until
`set_visible(true)`. It counts as open, so it keeps the application running.

Wayland leaves some of this to the compositor: a window cannot restore itself from
minimized, take focus, or hide after it has appeared. Those requests do nothing.

### Icon and application identifier

`WindowOptions::icon` takes an `Image` with pixels in memory. Windows shows it in the
title bar and taskbar, and X11 desktops where they show window icons. macOS uses the
icon of the application bundle. Wayland uses the `.desktop` file whose name matches the
application identifier:

```rust
Application::new().app_id("com.example.Editor") // com.example.Editor.desktop
```

`Application::app_id` sets the Wayland `app_id` and the X11 `WM_CLASS` of every window.
Other platforms ignore it.

With `native-dialogs`, an open native dialog delays physical parent destruction
after a decided close, and delays decided app exit until the dialog responds.
Delivery is suppressed for a closing parent. See [native services](native-services.md)
for cancellation, parent ownership, clipboard and desktop launch contracts.

Each managed window owns a distinct Ui placement. Sharing an Entity<View> shares
its fields and any Task stored there, while focus, capture, hover and scroll belong
to the individual placement. Removing one window releases that placement and its
resources; shared models/jobs remain alive while another strong owner exists.
When application view state also needs to differ per window, create a separate
view entity for each window and give both a cloned handle to one domain model.

## Theme selection

By default the application theme follows the system: `ThemeMode::System` picks the
light, dark or high-contrast theme of a `ThemeSet` and applies the system accent.
Application::theme selects an explicit default instead, and Application::theme_mode
and Application::themes configure the mode. Windows inherit the application theme
unless WindowOptions::theme supplies an explicit override. AppContext::set_theme updates inheriting windows,
set_window_theme chooses an explicit window value, and use_application_theme resumes
inheritance. WindowHandle::theme reports the latest selection, including pending
creation. Updates are queued outside active entity borrows. The default clear color
follows the effective palette; an explicit WindowOptions::background stays fixed.
See [the styling contract](styling.md) for subtree scopes, overrides and cache behavior,
and [native feel](native-feel.md) for system preferences, title-bar appearance,
cursors and window chrome options such as custom title bars and transparency.

## Event source and lifecycle hooks

`cx.window()` resolves the window whose mounted listener received the event.
Nested updates inherit that source. Shared entity identity never chooses a window.
Initialization, direct runtime updates and task completions have no implicit source.
Capture an explicit WindowHandle for background window operations and account for
its possible closure.

`.window_created(...)` runs after native creation and before showing the window;
its handle has native_window available for platform adapter setup. The built-in
AccessKit adapter is already installed at that point. Use `.accessibility(false)`
when a custom hook will own accessibility integration.

On macOS and Windows the first frame is prepared, drawn and submitted while the
window is still hidden, so the window appears with its content. `prepare_graphics`,
`render_graphics` and `frame_submitted` can therefore run before it is visible. See
[startup and shutdown](performance/startup.md) for what runs in parallel at launch.

`.close_requested(...)` can return CloseResponse::KeepOpen for an OS close request,
for example while asynchronous saving completes. Once saving succeeds, use an
explicit `cx.close_window(...)`, which bypasses that veto hook. This separates an
OS request from the application's decided close operation.

`.exiting(...)` provides final synchronous cleanup with a valid AppContext. Finish
required async shutdown work before accepting close or calling `cx.exit()`; the
host does not block indefinitely on pending jobs. Exit stops accepting window
operations, and runtime disposal cancels outstanding task delivery. A custom
RunnerOptions policy can select whether closing the last window exits.

### Several hooks and plugins

Each hook builder adds a hook. The hooks of one kind run in the order they were added, in
one application update, so a plugin's hook does not replace the application's. A plugin is
a function that takes an `Application` and returns it:

```rust,ignore
pub fn install(app: Application) -> Application {
    app.window_created(|window, _| log::info!("opened {:?}", window.id()))
        .woken(|cx| drain_messages(cx))
}

install(Application::new()).window_created(|window, cx| { /* the application's own */ })
```

| Hooks | With several |
| --- | --- |
| `close_requested`, `quit_requested` | All run. One `KeepOpen` keeps the window or application open. |
| `error` | All run. One `Exit` exits. Any hook replaces the default policy, so leave this one to the application. |
| `prepare_graphics`, `render_graphics` | They run in order. An error skips the later ones and the frame. All `render_graphics` hooks record into the same frame, before the UI pass clears the window. |
| Others | All run. |

Settings such as `theme`, `executor` and `menu_bar` keep the last value.

## Runtime errors and GPU diagnostics

The host continues after recoverable prepare/render/submitted callback failures,
surface acquisition/recreation failures, submission errors, and validation/internal
GPU diagnostics when `RunError::can_continue()` allows it. Failed frame work is
skipped and retried with RXUI drawing's `RunnerOptions::retry_delay` (16 ms by default).
Surface loss uses capped exponential backoff. Initialization, lifecycle and input
callback errors exit by default. Continuing skips the failed callback; it does not
replay input or roll back model changes or already submitted GPU work.

`Application::error` receives `rxui::host::RunError` and returns
`rxui::host::ErrorAction`. It can count/log failures and override the
default policy. The original callback error is retained in `RunError::Handler`,
including errors returned by `prepare_graphics`, custom element preparation and
RXUI's own UI preparation. Panics are not caught. The hook runs in a fresh
application update without an implicit source window. `RunError` carries a native
winit window ID where available; it is distinct from RXUI's `WindowId`.

```rust,no_run
use rxui::{Application, host::ErrorAction};

let app = Application::new().error(|error, _cx| {
    eprintln!("native failure: {error}");
    if error.can_continue() {
        ErrorAction::Continue
    } else {
        ErrorAction::Exit
    }
});
```

This example also opts into continuing lifecycle/input failures. Return
`ErrorAction::Exit` for any failure your application cannot handle. RXUI drawing logs
runner failures and uncaptured GPU diagnostics through the `log` facade; RXUI
installs no logging backend. Applications choose one to retain those messages.
The runner polls and drains `GraphicsContext::take_gpu_events()` before rendering
and sleeping. While submitted GPU work is in flight it polls every 100 ms; after
that an idle application sleeps until its next event or deadline. Code that submits
GPU work or can fail on another thread wakes the application to have its callbacks
and diagnostics delivered.
RXUI forwards the resulting `RunError::Graphics` through the same error hook and
does not drain the shared queue a second time. Shared-device diagnostics affect
all resources on that device, even though delivery names one window.

With the default device-loss callback, reported device loss and GPU out-of-memory
force shutdown after notifying the error hook, even if it returns `Continue`. The host
closes window handles before calling `Application::exiting`. `Application::run`
then returns `ApplicationError::Native` containing the original
`RunError::Graphics`. Propagate that error from `main` so a process supervisor can
detect the failure. A fresh process rebuilds the GraphicsContext, surfaces,
UiPainter, and application GPU resources. CPU models, layouts and font data may
be retained for reconstruction. `GraphicsContext::set_device_lost_callback`
replaces default loss delivery and is intended for custom hosts that handle
replacement themselves. RXUI does not rebuild the device and its resources in a running
process. Wgpu can panic when polling the device returns a backend error, before RXUI
receives a diagnostic.

Atlas pressure is separate from a failed frame. RXUI drawing prepares the glyphs that
fit and omits new glyphs while pages are leased. RXUI keeps that partial text
drawable and prepares incomplete normal text, placeholders and long-text chunks
again, even when layout is unchanged. The native host requests another redraw
100 ms later while pressure remains; it does not spin an on-demand window.
Custom hosts can inspect `UiPainter::text_atlas_full(&ui)` after preparation and
schedule their own paced retry while releasing obsolete text and driving GPU
progress. Permanently retained resources may keep the atlas full indefinitely;
retrying does not expand its page budget or change layout/hit testing.

## Native backends and surface latency

RXUI's `gles` feature forwards to `rxui-draw/gles` and, when `native` is enabled,
`rxui-host/gles`. It enables rendering without enabling the native host on its own. The native
runner passes winit's owned display handle into instance creation, including the EGL display
connection required for GLES presentation. RXUI drawing reads instance environment settings
such as `WGPU_BACKEND`, plus `WGPU_POWER_PREF` and `WGPU_ADAPTER_NAME` for adapter selection.
An unmatched adapter name returns `Error::RequestedAdapterNotFound`. For example, build with
`native,gles` and set `WGPU_BACKEND=gl` to request GL. GLES presentation on Linux, on X11 and
Wayland, has not been tested.

`WindowOptions::surface` accepts RXUI drawing's `SurfaceSettings`, including present
mode and desired maximum queued frames:

```rust
use rxui::{WindowOptions, drawing::wgpu, host::SurfaceSettings};

let options = WindowOptions::new().surface(
    SurfaceSettings::new()
        .present_mode(wgpu::PresentMode::AutoVsync)
        .desired_maximum_frame_latency(1),
);
```

The latency default is 2; zero becomes 1, and wgpu clamps to supported values.
One queued frame may lower latency while serializing CPU/GPU work.

A change after a pause is drawn at once. With vsync, frames that follow each other,
such as an animation or live data, each wait for the next refresh of the display. The
queue then stays short, and each frame shows the newest state. This needs macOS 14 or
Wayland. Elsewhere frames start as soon as the queue has room. Other present modes do
not wait.

Settings
survive resize, surface replacement and suspension. A caller-supplied device via
`Application::graphics` keeps its instance configuration. Custom GLES hosts should
use `WindowContext::with_display` or `GraphicsContext::with_surface_instance` with
a display-configured instance; the older constructors without a display handle
do not establish the native EGL display contract.

## Scheduling and embedding

The default is on-demand rendering. Input/task updates invalidate dependent
placements and request redraw through rxui-host. Completion uses event-loop
proxy wakeups rather than periodic polling. The host drains task results and
flushes deferred effects after update scopes end, then processes window commands.
Dirty UI preparation happens before surface acquisition.

Animations are frame-driven rather than timer-driven. A view that is animating
calls `cx.request_animation_frame()` on each evaluation and computes its values from
`cx.frame_time()`. Before preparing a window, the host calls `Runtime::begin_frame`
with the time since the application started, which makes requesting views dirty.
After preparation it requests one more redraw for every window showing a view that
asked again. Redraws follow the surface's presentation pacing, and a window with no
requesting views returns to on-demand rendering with no polling. Custom hosts do
the same: call `runtime.begin_frame(elapsed)` before `Ui::prepare`, and request a
redraw when `runtime.animation_frame_requested()` is true afterwards. They also combine
`Runtime::next_wakeup()` (or `Ui::next_wakeup` per window) with the caret and other
platform timers, and replace the combined timer after each preparation. See
[deadline wakeups](animation.md#deadline-wakeups).

Pointer input, wheel scrolling, Tab/Shift-Tab focus, button activation and controlled
text editing are routed in logical coordinates. The host wires native keyboard text,
clipboard, IME enable/reset/candidate geometry and on-demand caret blink deadlines.
Resize/DPI changes invalidate geometry and select
the appropriate text raster density. Model/task progression continues while
presentation is suspended; queued new windows wait for resume. Surface recovery,
retry pacing and presentation remain RXUI drawing responsibilities.

The host opens its own clear-color UI pass. Applications requiring custom 2D/3D
passes or complete input/platform control can use the explicit
[custom host example](../crates/rxui/examples/counter_custom_host.rs): route events,
call Ui::prepare, prepare UiPainter resources, then use UiPainter::compose to
record any opacity layers and paint into a caller-owned pass.

`WindowInput` is the event translation the native host uses, public for custom
hosts. Keep one per window and pass each winit `WindowEvent` to
`input.handle(&mut runtime, &mut ui, &mut painter, metrics, &event)`. It prepares
stale geometry, converts physical cursor positions to logical ones, assigns click
counts, tracks modifiers, sends keys to listeners, then standard shortcuts to
command handlers, then Tab traversal, Enter/Space activation and text editing, and
translates wheel, focus and IME events. `WindowInputResult::changed` asks for a
redraw; `WindowInputResult::command` names a standard shortcut (copy, paste, undo,
close, quit, ...) that no handler took, so the host can apply its platform default,
such as reading the clipboard into `TextInputEvent::Paste`. After input and after
each preparation, `input.sync_window(&mut ui, &mut painter, window)` applies the
cursor icon and IME enablement and area. Clipboard, caret blink deadlines,
accessibility and file drops stay with the host. Native hosting does
this automatically after application graphics hooks. See [group opacity](compositing.md).
UiPainter preserves the caller's scissor and supports multiple placements; call
`forget(&ui)` when removing a placement from a shared painter.

The native host installs one AccessKit adapter per window before showing it, forwards native
window events to that adapter, and handles its asynchronous activation/action events through
the same event-loop proxy used for tasks. While active, CPU layout and semantic publication
progress independently of surface acquisition. Focus, button activation, text
values/selections and scrolling route through the existing retained controls and source-window
listeners. Closing a window drops its adapter before releasing the native window. Publication
caches are per placement and released on deactivation. See [semantics](semantics.md) for
custom integration and the limits of text geometry.

The native host also applies queued `FocusHandle`/`FocusPlacement` commands during
preparation and honors tab-group keyboard defaults before ordinary Tab or button
activation. [Focus groups and controlled tabs](focus-and-tabs.md) describe source
window resolution, mounting policy and the equivalent custom-host responsibilities.

## Application-owned GPU work

`.prepare_graphics(...)` creates/resizes/uploads application resources before
acquisition and UI GPU preparation. It receives compatible graphics, window
metrics/format, an explicit WindowHandle and mutable AppContext. Updates are flushed
before preparing the UI; it may run on acquisition retries without a presentation.
`.render_graphics(...)` records before UI painting into the host's Frame, so offscreen
output and its image placement can share one submission. The recording hook receives
no mutable model context and leaves finish/presentation to the host.
`.frame_submitted(|window, submission, cx| ...)` observes the managed frame after
queue submission and handoff to wgpu's present API. The `WindowHandle` identifies
the window and the `wgpu::SubmissionIndex` identifies the queue submission on its
device. Skips and failures observed during frame processing suppress the callback,
and an update that changes nothing visible draws no frame.
The runner checks submission validity without waiting for GPU completion.
The callback runs on the event-loop thread with a fresh AppContext. GPU completion
and compositor display happen separately, and wgpu does not expose compositor
presentation status through this API. Custom hosts can use
`rxui::host::Handler::submitted` at the same boundary. See
[images and graphics output](images.md) and the standalone
[framebuffer chart](../crates/rxui/examples/framebuffer_window.rs).

## Headless testing

`TestUi` mounts one root view without a window, for tests and tools. It owns a
`Runtime`, the `Ui` and the text measurement, and lays out at a fixed logical size.
Interaction, layout, focus and accessibility tests need no GPU and no installed
fonts:

```rust
const FONT: &[u8] = include_bytes!("../assets/Inter-Regular.ttf");

let mut test = TestUi::with_fonts([200, 80], Counter(0), &[FONT])?;
test.click("increment")?;                     // Center of the element keyed "increment".
test.settle()?;                               // Run effects and layout until both are done.
assert_eq!(test.read(|c| c.0), 1);
let bounds = test.element("increment")?.unwrap().bounds;
let role = test.semantics("increment")?.unwrap().role;
assert!(test.is_visible("increment")?);
assert_eq!(test.focused_key()?, Some(&"increment".into()));
assert_eq!(test.clipped_controls()?, []);     // No control is out of reach.
```

| Constructor | Feature | GPU | Text |
| --- | --- | --- | --- |
| `TestUi::with_fonts(size, root, fonts)` | `rendering` | no | Shaped on the CPU |
| `TestUi::with_measure(size, root, FixedMeasure)` | `layout` | no | 8 by 20 units per character |
| `TestUi::new(&graphics, size, root)` | `rendering` | yes | Shaped on the CPU, drawn by `render` |

Prefer `with_fonts`. It uses the same shaping as a window, so widths, wrapping, hit
testing and carets are real. It uses only the fonts the test supplies, so results do
not depend on the machine. `painter_mut()` can load more fonts or map families.
`with_fonts` is not available on `wasm32`.

`FixedMeasure` is for crates that do not enable `rendering`. It does not wrap text
and has no caret or hit-test geometry. Any other `TextMeasure` works too. These tests
have the type `TestUi<T, FixedMeasure>`; the other two constructors return
`TestUi<T>`, so a helper function can serve both.

Rendering needs a GPU:

```rust
let graphics = pollster::block_on(GraphicsContext::headless())?;
let mut test = TestUi::new(&graphics, [200, 80], Counter(0))?;
test.painter_mut().register_font(FONT)?;
let pixels = test.render()?;                  // 200 x 80 RGBA8 over transparent black.
```

`render` uses a raster scale of one and reads back through `Framebuffer::read_rgba8`.
Without a device it fails with `UiError::NoGraphicsDevice`. A zero size fails with
`UiError::InvalidGeometry`.

Input methods (`click`, `pointer`, `wheel`, `key`, `text_input`,
`semantic_action`) prepare stale geometry first and route through the same `Ui`
entry points as the native host. Lookups by key return the first displayed match in
paint order; keys are unique among siblings only. `parts()` lends the runtime,
placement and text measurement together for anything else, such as `Ui::focus_next`.

- `settle` prepares and flushes effects until neither leaves work for the other. It
  fails with `UiError::Unsettled` after 32 rounds or on an effect cycle. It does not
  advance time or wait for background tasks.
- `is_visible` is false for an element that its ancestors or the viewport clip away.
  `ElementInfo::visible_bounds` returns the part that is left.
- `focused_key` returns the key of the focused element.
- `clipped_controls` lists interactive elements that are partly or fully cut off
  where no scrolling can reveal them, with the hidden width and height. It is also
  available as `Ui::clipped_controls`. The [inspector](inspector.md) marks them in a
  running window.

Custom elements are measured, laid out, hit tested and described as in a window.
Their `prepare` and `paint` run only in `render`. See
[custom elements](custom-elements.md#testing).

## Input policy and native event observers

`WindowOptions::standard_shortcuts(false)` disables the built-in primary+W/Q/Z/Y/C/X/V/A table
for one window, including close and quit. Registered application shortcuts and explicit
commands/menu actions still work. Custom hosts use
`WindowInput::set_standard_shortcuts(false)`. For a control view that must also suppress
registered shortcuts, Tab, activation and text input, use `Element::raw_keyboard(true)`; see
[interaction](interaction.md#raw-keyboard-input-and-deactivation). These policies do not veto
OS close requests. `close_requested` and `quit_requested` remain the lifecycle veto hooks.

`Application::device_event` receives winit `DeviceId` and a borrowed `DeviceEvent`,
including `MouseMotion { delta }` for relative mouse input. Device events have no
implicit source window and follow winit's default focused-window delivery policy.
Filter by your application's active window and control mode. `window_event`
receives an explicit `WindowHandle` and a borrowed raw `WindowEvent` before RXUI
routes it. These observers run in fresh application updates with no implicit
`cx.window()` and cannot consume or replace RXUI handling. They may update models
or queue the usual application operations. `window_active_changed` runs after the
window's held inputs are released and its pointer is unlocked, so views can clear
control state without losing release notifications. The hooks do not establish
a fixed-rate input publisher; schedule that work in the application's service
runtime and transfer owned snapshots across the thread boundary.

`cx.wake_handle()` returns an `ApplicationWakeHandle`, which is cloneable,
`Send + Sync` and holds no entities or windows. External services send owned data
through a channel and call `wake()`. `Application::woken` then drains the channel
and updates entities on the UI thread, followed by normal effects, window commands
and redraw scheduling. Calls after event-loop shutdown return
`ApplicationError::Exited`. Wakes sent before the callback starts share it, so the
callback must drain the whole channel. After 4 ms of application messages the host
draws pending frames before it handles more.
See [streaming updates](async.md#streaming-updates-from-external-runtimes) for a
50 Hz example using an application-owned Tokio runtime.

## Pointer locking and visibility

`WindowHandle::set_pointer_lock(true)` requests `CursorGrabMode::Locked`, falls
back to `Confined` when locking fails, and hides the cursor once a request is
accepted. The native window must exist and have focus. The result and
`pointer_lock()` report the selected request mode. `pointer_lock_state()` reports
`Confirmed(mode)` for synchronous native success, `Unobservable(mode)` when the
backend accepts a request without observation of activation, or `Released` when
RXUI has no outstanding grab request. If both modes fail, the original logical
state is preserved. An unsupported grab is reported as winit's
`ExternalError::NotSupported` inside `ApplicationError::Native`.
`set_pointer_lock(false)` requests release. `set_cursor_hidden(bool)` controls
visibility independently, including before native creation.

Focus loss automatically requests release. Focus gain never requests a new grab.
The cursor becomes visible again unless explicitly hidden or over a hidden-cursor
element. An automatic release failure is available through
`take_pointer_lock_error()`; it does not become a fatal runner error. Custom hosts
have equivalent `WindowInput::set_pointer_lock`, `pointer_lock_state`,
`set_cursor_hidden`, and `take_pointer_lock_error` operations. Call `sync_window`
after focus events to apply the release. Custom hosts receive winit's
`ExternalError` directly for explicit requests.

X11 does not implement Locked, so RXUI selects Confined. Confinement is bounded by
the window and does not promise unbounded relative movement; use the device-event
observer and account for the returned mode. On Wayland, winit 0.30.13 can defer
a request until pointer entry and discards the compositor's lock, unlock,
confine, and unconfine events. RXUI reports every accepted Wayland grab request
as `Unobservable`, including after pointer entry and relative motion. Relative
motion can also arrive without a grab. macOS supports `Locked` and returns
unsupported for `Confined`. Runtime grab behavior depends on the target desktop.

## Release builds

Cargo reads profiles only from the application's own workspace, so RXUI cannot set them. This
profile makes a small native application 31% smaller, 9.0 instead of 13.0 MB on macOS. A clean
build takes 34 instead of 21 seconds, and a rebuild after an edit 10 instead of 0.5:

```toml
[profile.release]
lto = "thin"
codegen-units = 1
strip = true
```

- `strip = true` alone saves 21% and no build time. It removes function names from panic
  backtraces.
- `lto = "fat"` saves another 12%, and a clean build takes 58 seconds.
- `panic = "abort"` saves another 13%, but a panic in a background task then ends the
  application instead of arriving as `TaskError::Panicked`.
- `opt-level = "s"` makes frames 20 to 32% slower on the CPU.
- Leave the `devtools` feature out. It adds 2 MB.

For faster debug builds that still show lines in backtraces, set `debug = "line-tables-only"`
under `[profile.dev]`. A debugger then shows no variables.

See [build time and binary size](performance/build.md) for the measurements, and
[the browser host](web.md#running-the-example) for the browser.
