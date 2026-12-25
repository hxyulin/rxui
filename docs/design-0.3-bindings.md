# RXUI 0.3 in other languages

Part of the [0.3 design](design-0.3.md). Status: tried on a branch. The packages come after the Rust API works, and
are experimental.

0.3 only has to make C++ and Python possible. The state, layout and drawing always stay on the native side, and a
frame does
not call into Python unless a view or a listener has to run.

- **C++:** a shared library with a C interface, and a header that wraps it in classes. An
  application can change its compiler or C++ library without a new RXUI.
- **Python:** a PyO3 module that uses the Rust crate directly. It releases the interpreter lock once
  per frame, while it waits. Drawing takes about 10 µs, and getting the lock back can take over 5 ms.

Both follow the same model as Rust. In Python:

```python
class Panel(View):
    def __init__(self):
        self.count = Value(0)
        self.voltage = Value(0.0)
        self.filter = Value("")

    def build(self, ui):
        ui.label(self.count.format("Count: {}"))
        ui.label(self.voltage.format("{:.1f} V"))
        ui.button("Increase", on_click=self.increase)
        with ui.row(gap=6):
            ui.text_input(self.filter)
```

`voltage.set(3.2)` updates the label without running Python code for the frame. Formats of
values run natively for this reason.

What this asks of the core:

- A view is a series of calls to functions that are not generic. C and Python call the same
  ones, and no objects for elements have to cross the border.
- Elements and their properties are listed in one table, from which the C functions, the C++
  header and the Python types are generated. The Rust API stays written by hand, and a test
  compares it with the table.
- A panic never crosses the C interface. It becomes an error.

Trials of both bindings, on the branch `slice/bindings`, drew the same screen as Rust with the same
pixels. They work on the core as it is, but each had to build the same layer again. So the real core
needs these things from the start:

- **A layer below `Ui<V>` without generic types.** It adds, opens and closes an element, sets a
  property, listens and fills a part. The Rust API is written on top of it.
- **Listeners without a view.** They get no `&mut V`, and still can ask for `notify()`.
- **A way to give up a run.** After an error in a callback, the old elements stay. This must not
  need a panic, so that it works with `panic = "abort"`.
- **A receiver for errors** that the core only logs today.
- **Places in the source from outside,** so that warnings name the file of the user.
- **Formats read at run time.** Rust needs them for translated texts too.
- **Frames without a window** as a public type, for tests in each language.

| Thousands of instructions | Rust | C++ | Python |
| --- | ---: | ---: | ---: |
| Create the screen with 1,000 rows | 6,275 | 6,764 | 7,922 |
| Change one formatted value | 93 | 93 | 99 |
| Click with a listener | 120 | 123 | 134 |

The C library is 2.1 MB with Metal and 4.6 MB with wgpu, optimized for size and stripped. A Python
thread that is always busy delays a frame by about 8 ms, unless the application lowers
`sys.setswitchinterval`.

Building a description of 400 labels with keys and widths took 27 µs in Rust and 119 µs from
Python 3.15 through PyO3. So building and `part` in Python are fast enough for clicks and
typing, and values cover data that changes in each frame.

## Shared libraries for Rust

Sizes on macOS, all desktop features, measured with 0.2:

| Build | Counter | Gallery | Shared library |
| --- | ---: | ---: | ---: |
| Static, release | 11.3 MB | 12.3 MB | |
| Static, optimized for size | 5.7 MB | 6.2 MB | |
| Rust `dylib`, release | 0.5 MB | 0.9 MB | 24.2 MB and 1.5 MB for `std` |
| C interface with four functions, optimized for size | | | 5.7 MB |

A build after an edit took about 0.87 s static and 0.47 s with the `dylib` for the counter, both
without optimization. Of this, 0.12 to 0.14 s is Cargo when nothing changed.

A Rust `dylib` works only with the exact compiler and features it was built with, and it is
larger because it exports everything. We may offer it as a `dynamic` feature for development, as
Bevy does. Applications ship statically linked.

