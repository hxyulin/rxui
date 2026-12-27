# RXUI 0.3 tools

Part of the [0.3 design](design-0.3.md). Status: agreed. The counts of a frame are in the core.
[Hot reload](hot-reload.md) is built, except for what `ui!` and theme files need. The [inspector](inspector.md) and
the [command](devtools-cli.md) are built, except for what [is open](design-0.3-open.md#tools).

0.2 has hot reload (`rxui dev`), an inspector in the window, and a command and MCP server for
scripts and agents. They stay. Building views once changes what they have to show: a screen that
is wrong or slow now has a value, a binding or a layout limit as its cause. The core therefore
records causes from the start, instead of tools finding them later.

## Hot reload

| Edit | What happens | Restart |
| --- | --- | --- |
| Text, sizes, colors, order or new fixed elements in `ui!` | Waits for the macro. `rxui dev` reads it itself and sends a new template. No compiler runs | No |
| An expression or listener in `ui!`, or code of `build` | Compiled, loaded, and the view is built again | No |
| Theme and design values in a theme file | Waits for such files. Sent as data | No |
| Fields of a view or of a type in it | As in 0.2 | Yes |

- **Building again** finds each element at its place, by kind and key, as `part` does. So focus,
  scroll offsets, text selection and `ui.keep` stay. Values are in the entity and stay too.
- It is a transaction. New followers, listeners and templates are collected first, then replace
  the old ones together. If `build` panics, the old set stays.
- Listeners and computed properties come from the new code, because the view was built again. Handlers of
  an entity, such as those of `cx.on_change`, are led to the new code. In 0.2, some kept the old code.
- A template edit is checked first. If it uses a binding that the program does not have, the
  compiler runs. Elements and bindings are matched by their IDs, not by their order.
- Code written with functions instead of `ui!` always takes the second row of the table.
- A swapped template was tested with a stand-in: the rows kept their values, and the new size,
  text and order showed. The goal is less than 100 ms from saving to the screen. With the
  compiler, an edit takes 0.2 to 0.9 s.

## Inspector

The inspector is a window of its own, so it does not cover the application and can use the ready-made controls. **Pick
element** stays. Selecting an element shows these things:

| Question | Answer |
| --- | --- |
| Where is it from? | File and line of the call or of the macro, and a button that opens the editor |
| Why does it show this? | Each property with its source: fixed, theme, state such as hover, or the value it follows |
| Why did it change? | The last changes with their causes: `voltage.set at link.rs:88 -> text -> painted` |
| Why does it have this size? | The limit from its parent, the size it chose, the reason (fixed, fit, fill, shrink), and who used the rest |
| Why can I not see or click it? | The clip, opacity, order or element above it |
| What does it cost? | Bytes of its elements, and instances in the scene |

Other pages:

- **Values:** each value with its place in the code, its followers, and how often it was set. A
  value can be changed there to try a state.
- **Updates:** a list of frames. Each has its causes and the work that followed. Changed elements
  can flash in the window.
- **Problems:** those of 0.2, and new ones:
  - a plain field or a value was read in `build` and has changed since;
  - a `part` ran often without a difference;
  - a value is set much more often than frames are drawn;
  - rows are removed and created again because their keys change;
  - a list has many rows out of view and is not virtual.
- **Scene:** draws, the reason for each new draw, overdraw, and bytes sent to the GPU.
- **Memory:** bytes by view and template, glyph textures and buffers.

## Profiler

It works on three levels:

1. **Counts.** Each frame counts values set, bindings run, elements laid out, texts shaped,
   instances written, bytes uploaded and draws. Counts are the same on each computer, so a test
   can check them:

   ```rust,ignore
   t.read(|panel| panel.voltage.set(3.2));
   let frame = t.frame();
   assert_eq!((frame.bindings, frame.laid_out, frame.draws), (1, 0, 1));
   ```

2. **Times.** Phases of the CPU, time on the GPU where the backend has timestamps, and the time
   from input to submission. The inspector shows them as in 0.2, and marks which value or view
   took the time.
3. **Traces.** `rxui profile` writes a file for Perfetto with phases, causes, input and frames of
   all threads. On macOS the phases also appear in Instruments. The `profiling` crate still
   connects other tools, such as Tracy.

## Command line and agents

All of this is available without the panel, as text or JSON, and as MCP tools:

| Command | Result |
| --- | --- |
| `rxui why <element>` | Source, properties with their sources, and the reason for its size |
| `rxui values [name]` | Values, followers and how often they were set |
| `rxui set <value> <new>` | Changes a value, if its type can be read from text |
| `rxui updates --for 5` | Frames with their causes and counts |
| `rxui profile --for 5 -o trace.json` | A trace |
| `rxui memory` | Bytes by view and template |

The commands of 0.2, such as `tree`, `click`, `screenshot` and `problems`, stay. So do its rules
on who can connect. Values follow the rule for inputs: contents are left out unless asked for,
and passwords are never shown.

## Cost

- Without the `devtools` feature, no cause, name or place in the code is stored. Counts stay,
  because they are a few additions per frame.
- With the feature but nothing connected, the goal is at most 1% more instructions per frame.
  The [400-label CPU frame](performance/frames-0.3.md#closed-inspector-on-axiom) meets it with
  the feature alone and with `install_on_demand()` while closed. `install()` collects history continuously.
- The tools show the application without their own work.
