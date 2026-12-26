# Comparison with GPUI, Rune, AppKit and SwiftUI

Small programs show the same 1100×520 window at scale 2 with 400 labels, in RXUI, GPUI, Rune, AppKit and
SwiftUI. On macOS, one more only clears its window with Metal, which is the least that a program with its own
renderer can do.

| Mode | What happens |
| --- | --- |
| `idle` | A label and a button, with no input |
| `one` | One of 400 labels changes, 120 times per second |
| `all` | All 400 labels change, 120 times per second |
| `one-resizes`, `all-resize` | The same, with texts that get longer and shorter in labels without a fixed size, so the labels after them move |

In `one` and `all` each label has a fixed size. No label gets a text that another one had shortly before.
On a screen with 60 frames per second, two changes fall into one frame.

Each program updates its labels in the way its framework provides for frequent changes:

| | How a label changes |
| --- | --- |
| RXUI 0.3 | A `Value` per label. A thread sends a message for each change |
| RXUI 0.2.0 | An entity per label |
| GPUI | A cached view per row. A view per label takes more than twice the work if one label changes |
| Rune | A `LiveText` per label |
| AppKit | A text field per label |
| SwiftUI | An observable object per label |

## The CPU and the GPU

RXUI 0.3 is in the tables twice, because an application can choose:

- **RXUI, CPU** is the default, `Rendering::Auto`. The CPU also fills all pixels.
- **RXUI, GPU** is `Rendering::Gpu`: wgpu on Linux and Metal on macOS.

GPUI, Rune and RXUI 0.2.0 let the GPU fill the pixels. **So the instructions of RXUI, CPU contain work that
is missing in the numbers of the others.** Compare RXUI, GPU with them to compare the frameworks. In turn, a
program that draws with the CPU leaves a copy to the compositor, which has a column of its own below.

## What each one is built on

This compares whole frameworks. Their text and layout code differs too:

| | Text | Layout | Drawing |
| --- | --- | --- | --- |
| RXUI 0.3 | a trimmed copy of cosmic-text 0.19 | its own | its own on the CPU, Metal, or wgpu 31 |
| RXUI 0.2.0 | cosmic-text 0.19 | Taffy 0.17 | wgpu 31 |
| GPUI on macOS | Core Text | Taffy 0.16.1 | its own Metal renderer |
| GPUI on Linux | cosmic-text 0.19 | Taffy 0.16.1 | wgpu 31 |
| Rune | its own | its own | its own |
| AppKit, SwiftUI | the system's | the system's | the system's, partly in another process |

Each program uses the default font of its framework.
