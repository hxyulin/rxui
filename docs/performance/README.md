# Performance

RXUI keeps the elements, layout and prepared text of the last frame. A window without changes
does nothing, and a frame redoes only what changed before it paints the window.

Unless a report says otherwise, numbers come from macOS on Apple silicon. Windows is not
measured.

| Question | Answer | Report |
| --- | --- | --- |
| How long does a busy dashboard take per frame? | 1 ms of CPU time with live charts, tables and logs when frames run back to back, and 3 to 5 ms at 120 frames per second, where a frame has 8.33 ms | [Dashboard](dashboard.md) |
| How soon does a window appear? | The first frame is submitted 98 ms after the start of `main`, most of it in AppKit | [Startup](startup.md) |
| Does the length of a list matter? | Scrolling costs the same with 100 and 100,000 rows | [Virtual lists](virtual-lists.md) |
| How much memory does it use? | 49 MB idle and 165 MB while animating on an M3 Pro; a program that only clears its window with Metal uses 32 and 149 MB | [Comparison](native-comparison.md#memory) |
| How large is a program? | 9.0 MB for a minimal one, with thin LTO and stripped | [Build](build.md) |
| How long does a build take after an edit? | About 0.5 s in debug | [Build](build.md) |

## Compared with other frameworks

Millions of CPU instructions per frame for a window with 400 labels, 120 updates per second,
on an M3 Pro:

| | RXUI | GPUI | Rune | AppKit | SwiftUI |
| --- | ---: | ---: | ---: | ---: | ---: |
| One label changes | 2.7 | 2.8 | 4.2 | 3.9 | 7.9 |
| All labels change | 11.3 | 40.7 | 22.7 | 269 | 302 |
| One label changes and resizes | 3.0 | 3.0 | 4.7 | 7.7 | 8.8 |
| All labels change and resize | 18.4 | 46.2 | 48.4 | 350 | 277 |

RXUI and GPUI do the least work when one label changes, and RXUI does the least when all labels
change. The three frameworks that draw themselves use about the same memory, most of it in the
Metal driver. AppKit and SwiftUI need less memory, because the system draws part of their windows in another process, but they skip
frames when all labels change. The [comparison](native-comparison.md) has the details, the
programs, what each framework is built on, and numbers from Linux.

## Reports

Each report names its machine, revision and commands.

| Report | Measures |
| --- | --- |
| [Dashboard](dashboard.md) | Whole frames of a debugging tool with live data |
| [Comparison](native-comparison.md) | The same window in RXUI, GPUI, Rune, AppKit and SwiftUI |
| [Startup](startup.md) | From `main` to the first frame, and shutdown |
| [Build](build.md) | Build times and the size of a program |
| [Virtual lists](virtual-lists.md) | Scrolling and changes by number of rows |
| [Containers](containers.md) | Content that depends on the size of its container |
| [Inspector](inspector.md) | A frame with the inspector absent, closed and open |
| [Frames](frames.md) | Preparation, painting and accessibility per frame |
| [Animation](animation.md) | Transitions and animated values |
| [Frames in 0.3](frames-0.3.md) | Whole frames, memory and the first frame in the trial of 0.3 |
| [CPU or GPU](cpu-and-gpu-0.3.md) | Large, busy windows in the trial of 0.3, drawn by the CPU and by the GPU |

These older reports explain single changes. Their numbers no longer describe RXUI:
[state runtime](state-runtime.md), [elements](elements.md), [host and scrolling](host-scroll.md),
[themes](themes.md), [accessibility](accessibility.md), [interaction](interaction.md),
[layout](layout.md), [images](images.md), [compositing](compositing.md),
[scrolling](scrolling.md), [text areas](text.md), [measurement and
deadlines](performance-apis.md) and [issue 1](issue-1.md).
