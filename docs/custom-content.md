# Custom content and live updates

## Choose a rendering path

| What the application supplies | RXUI API | Constraint |
| --- | --- | --- |
| Paths, images, text and interactive overlays | [Canvas layers](drawing.md) | Local coordinates use `f32`. Mesh interpolation is affine. |
| An occasional GPU image | [A wgpu snapshot](images.md#a-wgpu-viewport-inside-a-desktop-window) | Each snapshot copies a resolved texture and waits for completion. |
| A sequence of decoded pictures | [Video stream](images.md#video) | A new submission replaces the pending picture. The application controls timing. |
| A window and a renderer of its own | [Embedded view](embedding.md) | The host supplies input and native integration. |

A wgpu snapshot can appear in a CPU or Metal window. It does not change the window renderer.
Keep the copy off the UI thread. CPU drawing, downsampling or another device may require readback.
The [viewport example](../crates/rxui/examples/viewport.rs) shows the snapshot path for a static image.

## Keep input and drawing consistent

- Store high-precision values in the model. Subtract the visible origin before converting to canvas coordinates.
  Draw the visible region and put independently changing overlays in separate layers.
- Publish the image, source revision, physical size, transform and matching overlays together.
  Map `PointerEvent::local` through the destination rectangle, accounting for cropping, margins and scale.
  Use the transform of the displayed image when handling a click.
- Use canvas targets for a small set of hit regions. For dense content, query an application index.
  Keep selection by stable model ID, independently of which rows a view currently shows.
- Capture the pointer for a drag. On [interruption](interaction.md), check `is_cancelled` before committing.
  An embedded host forwards lost presses with `pointer_cancelled`. Offer keyboard actions and accessible
  names for interactive regions.

## Keep work bounded

Limit expensive producers to one job in flight and one replaceable request. A [writer](tasks.md)
coalesces completed values at delivery. It cannot cancel work already running. Serialize publication
with invalidation so a late completion cannot overwrite a newer revision. Use a separate ordered
channel for commands that must all run.

[Docked panels](docking.md) keep their contents while hidden by default. Observe
`DockState::is_visible` and suspend expensive work. Resume using the current size, scale and device.
A live native video stream prevents [renderer switching](application.md#the-cpu-or-the-gpu),
even when paused.

## Verification priorities

These are checks to run when changing the framework. The [viewport regression cases](migrating-to-0.3.md#check-a-live-viewport)
describe how to set up the first tests.

| Priority | Mechanism | Pass condition |
| --- | --- | --- |
| Before release | Input and coordinates | At 1× and 2×, a click selects the drawn target. Losing focus during capture sends one cancelled release and no click. |
| Before release | Update ordering and lifetime | Deliver a burst, close the view and finish an old job. The latest valid update wins, no pending wake is lost and closed views release their resources. |
| Before release | Renderer recovery | Resize and switch with an image visible. A failed switch keeps the old view usable. An unsupported operation reports its limit. |
| Next | Texture transfer | Measure copy, wait and readback separately under continuous updates. Bound live textures and verify when the producer can reuse storage. |
| Next | Frame identity and feedback | Correlate each source revision with its submission and, where available, presentation. Distinguish replaced, rejected and displayed updates. |
| Next | Format and device capabilities | Exercise padded rows, incompatible formats and device replacement. Check for a documented conversion, fallback or explicit rejection. |

Measure frame age, input latency, queue depth and retained memory separately. `Report::Frame`
records submission. `Report::Presented` is unavailable on X11, Windows and macOS CPU.
Label submission measurements accordingly.

Use the results to decide whether to expose shared coordinate conversion, asynchronous texture
handoff or per-source feedback. Keep content interpretation, domain commands and scheduling policy
in the application.
