# Performance

RXUI keeps the elements, layout and prepared text of the last frame. A window without changes
does nothing, and a frame redoes only what changed before it paints the window.

All numbers come from macOS on Apple silicon. Windows and Linux are not measured.

| Question | Answer | Report |
| --- | --- | --- |
| How long does a busy dashboard take per frame? | 1 ms of CPU time with live charts, tables and logs when frames run back to back, and 3 to 5 ms at 120 frames per second, where a frame has 8.33 ms | [Dashboard](dashboard.md) |
| How soon does a window appear? | The first frame is submitted 98 ms after the start of `main`, most of it in AppKit | [Startup](startup.md) |
| Does the length of a list matter? | Scrolling costs the same with 100 and 100,000 rows | [Virtual lists](virtual-lists.md) |
| How much memory does it use? | 49 MB idle and 167 MB while animating on an M3 Pro; a program that only clears its window with Metal uses 32 and 149 MB | [Comparison](native-comparison.md#memory) |
| How large is a program? | 9.0 MB for a minimal one, with thin LTO and stripped | [Build](build.md) |
| How long does a build take after an edit? | About 0.5 s in debug | [Build](build.md) |

## Compared with AppKit and SwiftUI

Millions of CPU instructions per second for a window with 400 labels, 120 updates per second:

| | AppKit | SwiftUI | RXUI |
| --- | ---: | ---: | ---: |
| Idle | 0.3 | 0.3 | 0.3 |
| One label changes | 464 | 875 | 628 |
| All labels change | 13,389 | 14,811 | 5,794 |

RXUI does less work when much of a window changes, and AppKit when little does. Both native
toolkits need less memory. The [comparison](native-comparison.md) has the details and the
programs.

## Reports

Each report names its machine, revision and commands.

| Report | Measures |
| --- | --- |
| [Dashboard](dashboard.md) | Whole frames of a debugging tool with live data |
| [Comparison](native-comparison.md) | The same window in AppKit, SwiftUI, RXUI and Metal |
| [Startup](startup.md) | From `main` to the first frame, and shutdown |
| [Build](build.md) | Build times and the size of a program |
| [Virtual lists](virtual-lists.md) | Scrolling and changes by number of rows |
| [Containers](containers.md) | Content that depends on the size of its container |
| [Inspector](inspector.md) | A frame with the inspector absent, closed and open |
| [Frames](frames.md) | Preparation, painting and accessibility per frame |
| [Animation](animation.md) | Transitions and animated values |

These older reports explain single changes. Their numbers no longer describe RXUI:
[state runtime](state-runtime.md), [elements](elements.md), [host and scrolling](host-scroll.md),
[themes](themes.md), [accessibility](accessibility.md), [interaction](interaction.md),
[layout](layout.md), [images](images.md), [compositing](compositing.md),
[scrolling](scrolling.md), [text areas](text.md), [measurement and
deadlines](performance-apis.md) and [issue 1](issue-1.md).
