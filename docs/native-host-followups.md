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

## Remaining production work

Issue #1's native-window checks remain pending. On 2026-10-25, the macOS desktop
reported `CGSSessionScreenIsLocked = true`; the opacity example exposed no window
and screen capture was black. Headless Metal tests do not verify these checks:

- Remove the retained `as_wgpu()` glyph-state workaround temporarily, run
  `opacity_window`, cycle opacity and nesting, and check the caption and warning
  text. Remove the workaround permanently only after that check passes.
- Drive `ViewContext::request_animation_frame` in an actual native window and
  confirm redraws continue until the view stops requesting frames.
- Check `WindowInput::sync_window` cursor changes and IME enablement, candidate
  placement, focus changes and composition reset in an actual native window.

Cursor and mouse-button event translation now has a regression test using
winit's safe `DeviceId::dummy()`. The seven window-input tests pass on headless
Metal, including physical-to-logical scaling, primary/secondary/middle buttons,
activation, focus-loss cancellation and IME event routing.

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

Text outlines, tabular digits and element rotation remain outside this work.
