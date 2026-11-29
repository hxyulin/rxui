# Production native-host follow-ups

RXUI owns its drawing and native lifecycle code in `rxui-draw` and `rxui-host`.

## Implemented contracts

- GPU diagnostics: device-loss and uncaptured-error callbacks feed a bounded
  `GpuEvent` queue, delivered through `Application::error` and the `log` facade.
- Native backend controls: `gles` enables the wgpu GLES backend in the drawing and
  host crates. Runner-created instances carry winit's owned display handle and
  read supported `WGPU_*` settings.
- Surface latency: `WindowOptions::surface(SurfaceSettings)` exposes
  `desired_maximum_frame_latency` alongside present mode, retaining it across
  surface recreation. The default is 2 queued frames.
- Failed-frame policy: recoverable errors use runner retry pacing and capped
  surface-loss backoff; device loss and out-of-memory exit cleanly.
- Leased text atlas pages: partial preparation succeeds, and incomplete retained
  text retries after 100 ms while atlas pressure remains.

See [application hosting](application.md#runtime-errors-and-gpu-diagnostics) for
policy, backend selection, surface latency and custom-host retry contracts.
See [wgpu embedding](wgpu-embedding.md) for application-owned GPU integration.

## Native window verification

Issue #1's Metal glyph check passed on 2026-10-25 on Apple M5 Max, macOS 27.0.1,
at 2× display scale. With the `as_wgpu()` workaround removed, the native
`opacity_window` example kept its caption and warning visible at 0%, 25%, 50%,
75% and 100% opacity, with nesting both enabled and disabled. The workaround
has been removed. [Native capture](images/issue-1-opacity-native.png).

On the same machine, a native probe requested animation frames for one second.
It evaluated 62 times, then its native preparation count stayed unchanged during
a 1.5-second idle interval. Native arrow, crosshair and text cursors were checked
against the system cursor image after pointer movement.

Pinyin - Simplified produced native preedit events and committed `你好`. Its
candidate bar appeared at `(501, 361)`, directly below a field at `(500, 332.2)`
with height 28, in logical screen coordinates. Password and read-only fields
disabled composition. Returning to an editable field re-enabled it. Captures show
the [marked text](images/issue-1-ime-native.png) and the
[native candidate bar](images/issue-1-ime-candidates.png).
Switching between ABC and Pinyin preserved subsequent preedit and committed text.

These checks exposed stale native marked text after focus and caret changes.
Disabling winit's IME state alone did not cancel the input method's composition.
RXUI now also discards that composition through the matching AppKit view's
input context. The macOS regression test covers both password focus and caret
movement. Without cancellation, typing `h` after the interrupted composition
retains its old prefix; with cancellation, it starts fresh.

To run the opt-in native regression, select Pinyin - Simplified before launching
the example. These commands require the macOS command-line tools and permission
to control System Events and generate input. The test clears only the example's
Name and Password fields.

```sh
cargo run -p rxui --example text_input_window --features native
# From another terminal in this checkout:
osascript crates/rxui/tests/native_ime_macos.applescript
```

Cursor and mouse-button event translation now has a regression test using
winit's safe `DeviceId::dummy()`. The seven window-input tests pass on headless
Metal, including physical-to-logical scaling, primary/secondary/middle buttons,
activation, focus-loss cancellation and IME event routing.

## Remaining production work

- Automatic device/resource rebuild after device loss is not provided. The error
  hook receives the fatal diagnostic before clean shutdown. Restart with a fresh
  GraphicsContext and rebuild surfaces, UiPainter/text atlases, prepared text/draw
  geometry and all custom GPU resources. CPU models, layouts and font data can be
  retained. Recreating an event loop in-process depends on the platform.
- Verify GLES at runtime on offline Linux with the target NVIDIA/Intel drivers,
  including EGL display selection and presentation on both X11 and Wayland.
  A macOS build cannot verify those paths. Custom hosts must supply an appropriate
  owned display handle; adopting a caller-created GraphicsContext does not repair
  its instance configuration.
- Exercise real device loss, out-of-memory, repeated surface loss/recreation,
  compositor transitions and atlas lease pressure on the competition hardware.
  Verify fullscreen video/HUD behavior and the application's 75 Hz input service
  during failed frames, minimization, focus changes and recovery. Automated policy
  tests do not establish hardware/driver behavior or match-duration reliability.

On a desktop with a working wgpu adapter, run the native frame and shutdown
regression with `RXUI_TEST_NATIVE_WINDOW=1 cargo test -p rxui --features native
--test native_frame_events`. It skips a frame, retries recording and validation
failures, checks a subsequent submission, and destroys the device to exercise
fatal error delivery and window teardown.

Text outlines, tabular digits and element rotation remain outside this work.
