# Video editors, robotics displays and CAD

These are design notes for evaluating RXUI 0.3. The proposed tests below are future work.
Start with a desktop application that owns the windows and [docks](docking.md).
Keep media, sensor data and precise geometry in the application's model.

## Choose who owns the frame

| Work | Use in 0.3 | Cost or limit |
| --- | --- | --- |
| Waveforms, maps, sketch geometry and handles | [Canvas layers](drawing.md) with a separate moving overlay | Coordinates are local `f32` values. Mesh interpolation is affine. |
| A camera or a decoded preview | [Video stream](images.md#video) | The most recent submission replaces any pending picture. |
| A 3D scene inside an RXUI window | A [wgpu snapshot](images.md#a-wgpu-viewport-inside-a-desktop-window) from a worker | Each snapshot copies the resolved color texture and waits. |
| A renderer that owns the window | [Embed RXUI](embedding.md) into a texture | The application takes responsibility for native integration, including input methods and accessibility. |

A wgpu viewport does **not** change the window renderer. A matching GPU can sample the copy directly.
CPU drawing and incompatible devices can require a readback. A 3840 × 2160 RGBA8 image is about 32 MiB.
Copying one such image 60 times per second moves about 1.85 GiB/s before any extra readback or upload.
These figures describe the raw pixel volume. Actual transfer time depends on the device.

### Keep work bounded

1. Keep one render in flight and at most one newer request. Replace obsolete requests before spending GPU time.
   Pause production when `DockState::is_visible` becomes false. Hidden tabs keep their contents by default.
2. Send one value with the image, frame ID, camera transform, physical size, scale and matching overlays.
   [A writer](tasks.md) coalesces results for the UI. It cannot cancel work already running.
3. Keep the pick data for the frame used by the view. Convert `PointerEvent::local` through the image's
   actual destination rectangle, including letterboxing. Send the frame ID with the pick request.
   Reject stale results after a model replacement. Keep ordered commands separate from replaceable images.
4. Measure input to visible response, source age, pending work and GPU copy time separately.
   `Report::Frame` measures submission. `Report::Presented` is unavailable on X11, Windows and macOS CPU.
   Label submission times explicitly where actual presentation is unknown.

## Video editor

For a timeline, keep time in integer ticks with an explicit time base. Subtract the visible origin before
converting to canvas coordinates. Draw only visible clips, use peak envelopes for waveforms, and update
the playhead independently. Group a trim gesture into one undo operation.

For a preview, keep the decoder, audio clock, effects, caches and export in the application.
The [video writer](../crates/rxui-core/src/host/video.rs) accepts packed 8-bit NV12 or a supported
hardware buffer. The portable path expects even dimensions and limited-range BT.709. Native import
depends on the device and format. Windows requires a copy. CPU layers on macOS and Wayland can show
one stream per window. Choose GPU rendering before opening two monitors or composite them in the app.
A live native video stream blocks a renderer change, even while paused.

**First test.** Scrub backwards in a source monitor while a program monitor plays. Complete old seeks
out of order and verify that the old picture never replaces the requested one. Close the project while a
decode is in flight. Gate submissions by seek generation in the application today. A generation check
and the submission must be serialized with seeking.

**Framework gaps.** Prioritize explicit clear, frame identity and per-stream feedback. The host currently
reports at most one picture arrival per UI frame. Then evaluate stride, color and bit-depth negotiation,
multiple CPU previews, and a way to reconnect streams after device loss or renderer changes.

## Robotics visualization

Use a simulated robot before connecting live sensors. Keep time synchronization, coordinate transforms,
middleware and the point cloud renderer in the application. Use a canvas for the 2D map and a tree for
topics. `Series` expects uniformly spaced samples. Preserve timestamps for irregular telemetry and
project them into a visible time range before plotting.

**First test.** Feed scans faster than the viewport can draw. Pick the front of two overlapping objects
while the camera moves. Check that the map and inspector select the same object. Hide the 3D tab,
reopen it at a different scale and verify that rendering stopped while hidden and resumes with fresh data.

**Framework gaps.** Measure whether the snapshot wait or readback dominates. A useful next API would
return a completion signal for a submitted texture and tell the producer when it may reuse that storage.
Expose frame age and skipped updates. Keep the scene's depth buffer and ID lookup with the renderer.

## CAD

Use retained paths for drawings, measurements and hover feedback. Keep model coordinates in double
precision and transform them near the viewport origin. Use `Stroke::preserve_points()` where contour
reduction would affect a handle. Snap against the model. Canvas targets work for a small set of handles.
The [hit test](../crates/rxui-core/src/canvas.rs) visits shapes in reverse order, so use a spatial
index or an engine pick buffer for dense geometry. The application owns topology, constraints and history.

**First test.** Orbit a large assembly while resizing a docked viewport. Select a face in the viewport,
locate it in a virtualized tree, edit a property and undo it. Move the pane between displays and check
that dimensions stay aligned. Include UI composition and presentation in the measurements.
[Outline construction](design-0.3-canvas.md#cad-outlines) and an engine-only orbit benchmark cover
different parts of this operation.

Keep stable model IDs separate from tree selection. Collapsing a parent can move tree selection to
that parent. When a drag ends, use [`is_cancelled`](interaction.md) to distinguish focus loss from
a commit. Embedded hosts must forward a lost press with `pointer_cancelled`.

**Framework gaps.** A shared local-to-image transform for `Contain` and `Cover` would avoid duplicating
crop and pixel snapping rules in every picker. Evaluate pen pressure, tilt and device identity for sketching.
Try a property editor with units, expressions, mixed selection and invalid drafts before extending the numeric field.
Do this before building specialized property grids or a general gizmo API.

## Order of work

Start with the moving 3D viewport. It tests texture lifetime, stale picks and backpressure for both
robotics and CAD. Follow it with the two-monitor seek test. It exercises media timing that a 3D
benchmark cannot cover. Keep [the desktop viewport regression checks](migrating-to-0.3.md#check-a-live-viewport)
as the minimum for any change to texture exchange.
