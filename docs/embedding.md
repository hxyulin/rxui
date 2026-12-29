# Embedding

A program with windows of its own can show a view of RXUI. The view draws into a texture of wgpu, or into memory. The
program passes on the input and the time, and puts the picture into its own.

If RXUI owns the window, [show a wgpu viewport as an image](images.md#a-wgpu-viewport-inside-a-desktop-window).
That path lets the rest of the window use Metal or the CPU.

```rust
use rxui::{
    embed::{Embedded, Painter},
    render::{engine::Engine, webgpu::WebGpu},
    *,
};
use std::time::Duration;

struct Panel {
    is_on: Value<bool>,
}

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(controls::switch(&self.is_on, "Wireframe"));
    }
}

struct Overlay {
    painter: Painter<WebGpu>,
    panel: Embedded<WebGpu>,
}

impl Overlay {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, scale: f32) -> Self {
        let mut engine = Engine::new();
        engine.load_system_fonts();
        let view = Entity::new(Panel { is_on: Value::new(false) });
        Self {
            painter: Painter::wgpu(engine, device, queue), // one for all views of a thread
            panel: Embedded::new(&view, [260., 150.], scale),
        }
    }
    /// From the events of the program, in logical pixels from the corner of the panel.
    fn press(&mut self, at: [f32; 2]) {
        self.panel.pointer_moved(at);
        self.panel.pointer_pressed(PointerButton::Primary);
    }
    fn draw(&mut self, now: Duration, texture: &wgpu::TextureView) {
        self.panel.set_time(now);
        if self.panel.needs_frame()
            && let Err(error) = self.panel.draw(&mut self.painter, texture)
        {
            eprintln!("the panel cannot draw: {error}");
        }
    }
}
```

The example [`embed`](../crates/rxui/examples/embed.rs) is a whole program:

```sh
cargo run -p rxui --features wgpu --example embed
```

- **The texture** has the format `Rgba8UnormSrgb` or `Bgra8UnormSrgb`, and the size of `panel.physical_size()`. Its colors
  are multiplied with alpha. An unchanged panel needs no new picture.
- **`wakes_at()`** gives the next deadline for timers, caret blinking, animations and hiding overlay scrollbars.
  At that time, call `set_time` with the current time, check `needs_frame()` and draw if needed.
  Read the next deadline after drawing. Use `embed::set_waker` for updates from worker threads.
- **`cursor()`** is the wanted shape of the pointer.
- **`resize(size, scale)`** follows the window, and the program then makes a new texture.
- **`Painter::cpu(engine)`** draws into memory, and needs no feature.
- `embed::set_clipboard`, `embed::set_waker` and `embed::set_system` connect the clipboard, the event loop and the
  settings of the system.
- After a lost device, `painter.set_device(..)` goes on with a new one.

**Not included:** input methods, screen readers, menus of the system, other windows, and popups outside of the
texture.

The program needs the same major version of wgpu as RXUI.
