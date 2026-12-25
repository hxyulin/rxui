# RXUI 0.3 host input

Status: designed, not built yet.

A full-screen client with a HUD over live video steers something with the mouse and the keyboard. It
needs raw keys, a locked pointer, the focus of the window and fullscreen. This page says how the
window host gives them to an application.

## The safety rule

**No key stays held and the pointer does not stay locked, whatever happens.** One function lets go of
everything. It runs when

- the window loses the focus,
- the window closes, or the host stops,
- the lock ends, for any reason,
- a listener panics.

It first gives the pointer back to the system, which cannot fail in application code. Then it sends the
release of each held key and button, and then the events for the lock and the focus.

## API

```rust,ignore
ui.column()
    .on_raw_key(|this, e, cx| {
        if e.code == KeyCode::Escape {
            rxui::unlock_pointer();
            cx.prevent_default();
        }
        this.keys.set(e.code, e.pressed);
    })
    .on_motion(|this, e, _| this.aim(e.delta, e.time))
    .on_window(|this, change, _| match change {
        WindowChange::Focus(has_focus) => this.has_focus.set(*has_focus),
        WindowChange::Lock(lock) => this.lock.set(*lock),
        WindowChange::LockRefused => this.note("no pointer lock here"),
        WindowChange::Fullscreen(is_on) => this.is_fullscreen.set(*is_on),
        _ => {}
    })
    .on_click(|_, cx| cx.window().unwrap().lock_pointer());
```

- **`cx.window()`** gives a `WindowHandle` for the window of the listener. It can be kept. It has
  `lock_pointer`, `unlock_pointer`, `set_fullscreen`, `set_cursor_hidden`, and reads the state.
- **`unlock_pointer()`** is also a free function. It works from any place on the UI thread, without a
  handle, because only one window can have the pointer. So a message about a lost link cannot miss.
- Calls are wishes. The host fulfills them after the current listener, and before it sleeps.

## Raw keys

- A key counts from its press in this window. Presses that the system makes up when a window gets the
  focus do not count, and neither do releases of keys that were not pressed here.
- All events of a held key go to the elements that got its press, also if the focus moved or an
  element became disabled since then. Otherwise an element could keep a key forever.
- After the host let go of a key, its repeats and its real release are ignored until the next press.
- Held buttons follow the same rule. An element gets `on_pointer_up`, but no click.

## Pointer lock

| State | Meaning |
| --- | --- |
| `Off` | The pointer moves freely |
| `Waiting` | The system has the request, but has not locked yet |
| `Locked` | The pointer stays in its place |
| `Confined` | The pointer stays in the window. Relative motion goes on at the edges |

Motion comes only in the last two states, and `on_pointer_move` pauses there. The pointer is hidden.
A window without the focus gets no lock. A lost lock does not come back by itself.

| System | How | Time of the motion |
| --- | --- | --- |
| Wayland | Our own objects for `pointer-constraints` and `relative-pointer` | From the compositor |
| X11 | winit confines the pointer, because it has no lock there | When the UI thread gets it |
| macOS | winit separates the mouse from the pointer | From the event |

## Fullscreen

- `set_fullscreen(true)` covers the screen without a border. There is no mode that changes the
  resolution.
- The event comes when the change is done, whoever asked for it.
- macOS animates the change. A wish during the animation waits for its end, and only the last one
  counts. The host listens to the notifications of the window. If the end does not come within three
  seconds, it looks at the window and goes on.

## Alternatives

| Alternative | Why not |
| --- | --- |
| winit locks the pointer on Wayland | It drops the time of the motion, and the events that say whether the compositor locked or ended it |
| `Application::device_event`, as in 0.2 | It has the types of winit, no window and no time. Each application would write the safety rule itself |
| A thread of its own for motion | The listener runs on the UI thread anyway. It only helps if a frame takes long |
| Joining the motion of one wake-up | The time of each event is lost, which steering needs |
| Values for focus, lock and fullscreen | Values cannot run code, and the safety rule needs an order. A listener can set a value |
| Release events go to the element with the focus, as in browsers | An element that lost the focus would keep the key |
| Lock again when the focus comes back | The user cannot reach other windows, and the application does not expect it |
| Confine on Wayland if a lock fails | Both are in the same protocol. If it is missing, neither works |
