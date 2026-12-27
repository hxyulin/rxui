# Inspector

The inspector is a window beside your application. It shows why an element has its size, its
text and its colors, what changed it last, and which value caused a frame. It needs the feature
`devtools`, which is off by default. Use it only for development.

## Opening it

Give your application a feature that turns on `rxui/devtools`:

```toml
[features]
devtools = ["rxui/devtools"]
```

Then install the inspector at the start of `main`:

```rust,ignore
fn main() -> Result<(), AppError> {
    #[cfg(feature = "devtools")]
    rxui::inspector::install_on_demand();
    App::new("org.example.app").run(|cx| {
        // ...
    })
}
```

Call it before the first value and window exist, because it knows only what was made later.

`install_on_demand()` keeps names, keys and source locations while the window is closed.
Open the inspector before reproducing a change to see what caused it. Closing it stops
recording. To investigate startup or a change that happened before opening the window,
use `rxui::inspector::install()` instead. Starting with `RXUI_DEVTOOLS=1` always records.

Command+Shift+I on macOS and Ctrl+Shift+I on Linux open it for the window with the keyboard, and
close it. The application does not get these keys. Try it in the gallery:

```sh
cargo run -p rxui --example gallery --features devtools
```

The [`rxui` command](devtools-cli.md) reads the same data from a shell.

With the inspector open, F6 moves focus between the inspector and the selected window.
Escape returns from the inspector to that window. Controls, menus and dock navigation have first use of the keys.

## Elements

The tree has every element of the window. A name behind a row, such as `Gallery`, is the view that starts
there. An element is called by its role and its key, such as `button #save`. Without a key, its
name follows. A sign marks a row with a problem.

**Pick element** chooses the next element that you click in the application. The application does
not get this click, and Escape cancels. The other way round, the application marks the element of the
row below the pointer, or else the chosen one. The mark is blue, with the padding in green and the
margin in orange.

The right side answers these questions about the chosen element:

| Part | Answer |
| --- | --- |
| Below the name | The line that made it. For a ready-made control, it is the line that adds the control |
| Size | Its width and height with the reason, such as `212: fills its share of 212`. Also how much of it is visible |
| Properties | Those that differ from the usual ones. If one can change, its source follows: the value, or the place of the function |
| Last changes | Who set a value, and what followed, such as `voltage.set at src/link.rs:88 -> text -> painted` |
| Cost | Elements inside of it, instances in the scene, and how often its functions ran. "Without a difference" counts runs that changed nothing |

The names of values come from your source files. If the program does not find them, it shows only the
place.

## Problems

| Problem | Meaning |
| --- | --- |
| cannot scroll | A scroll area has nothing to scroll, and reaches past what is around it |
| no width or no height | The content of `ui.sized` has no room, so nobody sees it |
| cut off | A part of a control is out of view, and no scrolling can show it |
| many rows | `ui.each` made 100 or more rows, and most of them are out of view. `ui.list` makes only those that show |
| set too often | A value was set 10 times or more for each frame that shows it. A [`Writer`](tasks.md) sets it once |
| a warning | What a debug build reports, such as a field that `build` reads and that changed without `cx.notify()` |

A click on a problem shows its element.

## Values

The table has each value of the application, with the place that made it. Values from the same place share a row, and
**Count** says how many there are. **Followers** counts what runs when the value changes. **Set** and
**In frames** show how often it was set, and how many frames it changed.

The inspector does not show what is in a value.

## Updates

This page lists the last 240 frames with their causes. The chosen frame shows its times, its work and
the elements that it changed. Choosing a frame stops the list, and so does the button beside the graph.

The graph has one bar for each frame, with the newest at the right. A line marks the time between two
frames of the display, if the longest frame reaches it. The phases are these:

- **Evaluation**: functions of the views, such as `build`, parts and the functions of properties.
- **Layout**: sizes and places of elements, with measuring text.
- **Preparation**: writing the scene, with shaping text.
- **Painting**: drawing with the CPU, or giving the work to the GPU. The time on the GPU is not in it.

A debug build is several times slower than a release build. Measure times with a release build.

## Effect on the application

Without the feature, nothing of the inspector is in the program. The numbers below are instructions in the core, for 400 texts that
follow a value each. They were counted with `core_cost` on an Apple M5 Max.

| | One value changes | All 400 change |
| --- | ---: | ---: |
| Without the feature | 10,000 | 675,600 |
| Feature enabled, inspector absent | 10,200 | 700,900 |
| `install_on_demand()`, closed | 10,100 | 700,900 |
| `install()`, closed | 14,700 | 1,339,900 |

Including CPU drawing and presentation to an offscreen buffer, the closed on-demand
inspector added 0.95% to the frame with 400 changes. See the
[measurement and commands](performance/frames-0.3.md#closed-inspector-on-axiom).

An open inspector looks at the application after its frames, at most 10 times in a second. A look visits every
element. It took 0.6 ms with 1,000 elements and 14 ms with 25,000, on the same computer.

- Its window, its values and its frames are not in its own lists and numbers. The mark is not in the counts of a frame.
- It does not keep the application running. If the last window of the application closes, the inspector closes too.
- The commands of the application stay enabled while you use the inspector.
- The focus of the keyboard moves to its window, as with any other window.

## Limits

- It does not work in browsers.
- It cannot open your editor, and it cannot change a value.
- There are no pages for the scene and for memory yet.
- A view in an application with its own event loop, as in [embedding](embedding.md), has no inspector.
