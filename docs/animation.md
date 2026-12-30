# Animation

Use a spring for interactive motion or a timing curve for a fixed duration.
`Spring::new(response, damping)` says how long a movement takes about, and how it ends. With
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
                ui.when_some(&self.note, |_, note, ui| {
                    ui.label(note)
                        .transition(Spring::default())
                        .enter_from(Pose::FADED.with_offset([0., 8.]))
                        .exit_to(Pose::FADED);
                });
            });
    }
}
```

| Call | Moves |
| --- | --- |
| `value.animate_to(x, spring)` | A `Value` with a number or an array of numbers, and all that follows it |
| `.transition(spring)` | The colors, the opacity and `translate` of an element, when they change |
| `value.animate_over(x, duration, easing)` | A value over a fixed duration |
| `.transition_over(duration, easing)` | The same properties as `transition` over a fixed duration |
| `.enter_from(pose)`, `.exit_to(pose)` | An element of `ui.when`, `ui.part` or `ui.each` that comes or goes. Uses the chosen transition or the default spring |

The fixed-duration methods and `Easing` are available after 0.3.0-rc.1.
Choose `LINEAR`, `EASE_IN`, `EASE_OUT` or `EASE_IN_OUT`, or supply two control points.
For a timeline, sample the same curve directly.

```rust
use rxui::{Easing, Value};
use std::time::Duration;

let duration = Duration::from_millis(200);
let curve = Easing::cubic_bezier([0.42, 0.], [0.58, 1.]).unwrap();
let opacity = Value::new(0.);
opacity.animate_over(1., duration, curve);
assert_eq!(curve.at(duration / 2, duration), 0.5);
```

- **A new target** starts from the current position. A spring keeps its speed when retargeted.
  A timed movement restarts its curve for the specified duration. A zero duration finishes immediately.
- **`transition` is cheaper.** It only changes the picture. `animate_to` runs the functions that read the value, and a
  size lays out in each frame. To move something, prefer `translate` to `offset`.
- **An element that leaves** gets no clicks any more. Only its picture stays until the end.
- **Less motion.** If the user asked the system for it, RXUI applies animation targets immediately.
  When sampling a curve by hand, the application controls the clock and reduced motion.
- Rows of `ui.list`, popups and dialogs do not enter or leave with a movement.

In a test, `t.advance(time)` moves the clock.
