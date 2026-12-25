# RXUI 0.3 templates and the `ui!` macro

Part of the [0.3 design](design-0.3.md). Status: draft for review.

A template is the part of an interface that is the same each time: kinds, parents, styles, fixed
text and listeners. A block holds what differs for one instance. The functions of `Ui` record
templates while the program runs. The macro writes them while it compiles. Both give the same
data to the core.

## Source

```rust,ignore
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui! { ui, self =>
            column padding=20 gap=10 {
                row {
                    label "Signals" role=Heading
                    spacer
                    label "{self.active} active" color=TextMuted
                }
                text_input {self.filter} placeholder="Filter"
                for signal in self.signals key=signal.id {
                    row gap=8 height=24
                        background={if self.selected == signal.id { Accent } else { Clear }}
                    {
                        label {signal.name} width=120
                        label "{signal.voltage:.1} V" width=80 color=TextMuted
                        button "Select" on_click=|this, _| this.selected.set(signal.id)
                    }
                }
                if self.alarm { label "Voltage too high" color=Danger }
            }
        }
    }
}
```

### Rules

- An element is a name, an optional main argument, properties as `name=value`, and children in
  braces. A name that is not a built-in element calls a function that takes `ui`.
- A value is a literal, a name from the enum of that property, or a Rust expression in braces.
- Text in quotes formats like `format!`. Numbers use the fast formatter.
- `for` becomes `each`, and `if` and `match` become `when`.
- Each expression becomes a binding for every `Value` that it reads through a field, such as
  `self.selected` or `signal.voltage`.
- A plain field of the view is a compiler error outside of `part { ... }`, because the screen
  would not follow it. The message names the field and both ways to fix it.
- Plain fields of a row, such as `signal.name`, are fine. If `ListValue` reports a changed row,
  all bindings of that row run.
- Reads that hide in a function, such as `{self.title()}`, are not visible. The macro permits
  calls only on what a field holds, and a function of the view only inside `part`.
- A listener may use `this`, the event, and fields of the row that are `Copy`. The block stores
  these fields.
- Rust code can stand between elements only inside `part`.

## What the macro writes

This is the row of the list. It was written by hand and runs against a small stand-in for the
core. The names of the core are not final.

```rust,ignore
static SIGNAL_ROW: Template = Template {
    source: "panel.rs:12",
    nodes: &[
        Node { kind: Kind::Row,    parent: 0, style: Style { gap: 8., height: 24., ..STYLE }, text: Text::None },
        Node { kind: Kind::Label,  parent: 0, style: Style { width: 120., ..STYLE },          text: Text::Slot(0) },
        Node { kind: Kind::Label,  parent: 0, style: Style { width: 80., color: Color::TextMuted, ..STYLE }, text: Text::Slot(1) },
        Node { kind: Kind::Button, parent: 0, style: STYLE,                                   text: Text::Fixed("Select") },
    ],
    bindings: &["selected -> background", "signal.voltage -> text"],
};

/// What differs between two rows. The rows of a list are one array of these.
struct SignalRow { id: u32, background: Color, selected: Value<u32>, voltage: Value<f64>, name: Short, voltage_text: Short }

impl Block for SignalRow {
    type Item<'a> = (&'a Panel, &'a Signal);
    type View = Panel;
    const TEMPLATE: &'static Template = &SIGNAL_ROW;

    fn create((this, signal): Self::Item<'_>, at: Place) -> Self {
        this.selected.follow(at, 0);
        signal.voltage.follow(at, 1);
        let mut row = Self {
            id: signal.id, background: Color::Clear, name: Short::new(&signal.name), voltage_text: Short::EMPTY,
            selected: this.selected.clone(), voltage: signal.voltage.clone(),
        };
        row.update(0);
        row.update(1);
        row
    }
    fn update(&mut self, binding: u16) -> Change {
        match binding {
            0 => self.background.write(if self.selected.get() == self.id { Color::Accent } else { Color::Clear }),
            1 => self.voltage_text.number(self.voltage.get(), 1, " V"),
            _ => unreachable!(),
        }
    }
    fn click(&self, node: u16, this: &mut Panel) {
        if node == 3 { this.selected.set(self.id) }
    }
    fn text(&self, slot: u16) -> &str { if slot == 0 { self.name.get() } else { self.voltage_text.get() } }
    fn background(&self) -> Color { self.background }
}
```

- A row has 72 bytes. The rows of a list are one array.
- `voltage.set(23.7)` runs `update(1)` of one row. `selected.set(3)` runs `update(0)` of all rows
  that follow it, and only the two that look different are painted.
- Setting 23.71 after 23.7 changes no text, so nothing is painted.
- Nothing in the block is generic, and there is no closure or allocation for each row, except
  for names longer than 23 bytes.

A selection that all rows follow costs work for each row. `ListValue` therefore has a selection
of its own, which updates only the old and the new row.

## Limits

- Compiler errors point into the macro, but completion in editors is weaker than for functions.
- A clean build also has to compile the macro crate.
- The functions stay complete. Nothing works only in the macro.
