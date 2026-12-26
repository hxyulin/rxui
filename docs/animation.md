# Animation

All movement is a spring. `Spring::new(response, damping)` says how long a movement takes about, and how it ends. With
a damping of 1 it does not swing. `Spring::default()` suits most cases.

```rust
use rxui::*;

struct Panel {
    width: Value<f32>,
    note: Value<Option<String>>,
}

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.button("Wide").on_click(|this, _| this.width.animate_to(400., Spring::default()));
        ui.column()
            .width(&self.width)
            .background(theme::SURFACE)
            .hover_background(theme::CONTROL_HOVER)
            .transition(Spring::default())
            .show(|ui| {
                ui.part(|this, ui| {
                    if let Some(note) = this.note.get() {
                        ui.label(note)
                            .transition(Spring::default())
                            .enter_from(Pose::FADED.with_offset([0., 8.]))
                            .exit_to(Pose::FADED);
                    }
                });
            });
    }
}
```

| Call | Moves |
| --- | --- |
| `value.animate_to(x, spring)` | A `Value` with a number or an array of numbers, and all that follows it |
| `.transition(spring)` | The colors, the opacity and `translate` of an element, when they change |
| `.enter_from(pose)`, `.exit_to(pose)` | An element of `ui.when`, `ui.part` or `ui.each` that comes or goes. Needs `transition` |

- **A new target** in the middle of a movement turns it, and keeps its speed.
- **`transition` is cheaper.** It only changes the picture. `animate_to` runs the functions that read the value, and a
  size lays out in each frame. To move something, prefer `translate` to `offset`.
- **An element that leaves** gets no clicks any more. Only its picture stays until the end.
- **Less motion.** If the user asked the system for it, everything is at its target at once. An application does
  nothing for this.
- Rows of `ui.list`, popups and dialogs do not enter or leave with a movement.

In a test, `t.advance(time)` moves the clock.
