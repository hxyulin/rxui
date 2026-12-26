# RXUI 0.3 host input

Status: built in the slice for macOS and Linux. Tested on Linux with real windows and injected input.
On macOS, only the parts without a window are tested. See [What was tested](#what-was-tested).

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

It first gives the pointer back to the system, because no listener can stop that. Then it sends the
release of each held key and button, and then the events for the lock and the focus.

A panic goes on after that, and ends the host as before. If a release makes a listener panic too, the
other keys still get theirs. With `panic = "abort"`, the process ends at once, and the system frees the
pointer.

## API

```rust,ignore
ui.column()
    .on_raw_key(|this, e, cx| {
        if e.code == KeyCode::Escape {
            unlock_pointer();
            cx.prevent_default();
        }
        this.keys.set(e.code, e.is_pressed);
    })
    .on_raw_motion(|this, e, _| this.aim(e.delta, e.time))
    .on_window(|this, change, _| match change {
        WindowEvent::Focus(has_focus) => this.has_focus.set(*has_focus),
        WindowEvent::Lock(lock) => this.lock.set(*lock),
        WindowEvent::LockRefused => this.note("no pointer lock here"),
        WindowEvent::Fullscreen(is_on) => this.is_fullscreen.set(*is_on),
        _ => {}
    })
    .on_click(|_, cx| cx.window().unwrap().lock_pointer());
```

- **`cx.window()`** gives a `WindowHandle` for the window of the listener. It can be kept. It has
  `lock_pointer`, `unlock_pointer`, `set_fullscreen`, `set_cursor_hidden`, and reads the state. In a
  panel that [moves between windows](design-0.3-docking.md), it means the window that shows the panel.
- **`unlock_pointer()`** is also a free function. It works from any place on the UI thread, without a
  handle, because only one window can have the pointer. So a message about a lost link cannot miss.
- Calls are wishes. The host fulfills them after the current event, and before it sleeps.
- **`cx.window()` is `None`** if no window caused the call, for example for a message from another
  thread. A view keeps the handle from `on_mount` for that.
- **`on_window`** reaches all elements that listen, wherever the focus is. **`on_raw_motion`** goes the way
  of raw keys: from the element with the focus outwards, or to the outermost element.
- Neither makes an element stop the pointer, so a layer above others can listen.

## Raw keys

- A key counts from its press in this window. Presses that the system makes up when a window gets the
  focus do not count, and neither do releases of keys that were not pressed here.
- All events of a held key go to the elements that got its press, also if the focus moved or an
  element became disabled since then. Otherwise an element could keep a key forever.
- After the host let go of a key, its repeats and its real release are ignored until the next press.
- Held buttons are released too. The elements that got the press get `on_pointer_up`, but no click.
  In normal use, `on_pointer_up` goes to what is below the pointer. A view that must not miss it calls
  `cx.capture_pointer()`.
- Keys that `KeyCode` has no name for are all `KeyCode::Other`. An application cannot tell them apart.
- Keys that an input method uses do not arrive.

## Pointer lock

| State | Meaning |
| --- | --- |
| `Off` | The pointer moves freely |
| `Locked` | The pointer stays in its place |
| `Confined` | The pointer stays in the window. Relative motion goes on at the edges |

**Each request gets one answer:** `Lock(Locked)`, `Lock(Confined)` or `LockRefused`. `LockRefused` also
comes if something took the request back. No event says that the host waits, because an application that
calls `unlock_pointer()` at each other change would end its own request with it. A view that wants to
show the wait reads `is_waiting_for_lock()`.

Motion comes only in the last two states, and `on_pointer_move` pauses there. The pointer is hidden.
A window without the focus gets no lock. A lock ends if the panel that asked for it leaves the window.
A lost lock does not come back by itself. The host does not reserve a key for the way out, so the
application has to offer one, usually Escape.

| System | How | Time of the motion |
| --- | --- | --- |
| Wayland | Our own objects for `pointer-constraints` and `relative-pointer`, for the first seat | From the compositor, in microseconds |
| X11 | winit confines the pointer, because it has no lock there. The host reads the motion on a connection of its own | From the server, in milliseconds |
| macOS | winit separates the mouse from the pointer | From the event |

- **Wayland.** winit does not wake the UI thread if only the answer to a lock arrives. So the host looks
  again after 5 ms while it waits, and four times per second while the pointer is locked. This costs
  about 0.3 ms of CPU time per second. A window without a lock does not wake.
- **X11.** The server sends each motion twice to the program that confines the pointer. Another
  connection gets it once.
- **macOS.** If the pointer is outside of the window, the host first moves it to the middle. Otherwise
  it would stay visible there, and clicks would go to another window.
- **Units.** Linux gives steps without acceleration. macOS gives points with acceleration.

## Fullscreen

- `set_fullscreen(true)` covers the screen without a border. There is no mode that changes the
  resolution.
- The event comes when the change is done, whoever asked for it.
- macOS animates the change. A wish during the animation waits for its end, and only the last one
  counts. The host listens to the notifications of the window. If the end does not come within three
  seconds, it looks at the window and goes on.
- winit does not know what an X11 window manager changed, and then ignores the way back. So the host
  reads and sets the state of the window itself there.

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

## Tests of an application

`TestUi` has no system, so a test plays its part. `requested()` shows what the application asked for, and
`window_event` answers:

```rust,ignore
t.click("Steer");
assert!(t.requested().wants_pointer_lock);
t.window_event(WindowEvent::Lock(PointerLock::Locked));
```

`Requested` has `wants_pointer_lock`, `wants_focus`, `is_fullscreen`, `is_cursor_hidden`, the title, the shape of
the pointer, and `color_scheme`, which is the look of the title bar.

## What was tested

The rules have tests without a window, with a stand-in for the system. Real windows ran under headless
compositors with injected input. Each of the 22 checks passed on each of the three:

| | GNOME 46, Wayland | KWin 6.8, Wayland | KWin 6.8, X11 through Xwayland |
| --- | --- | --- | --- |
| Raw keys, repeats and releases | Yes | Yes | Yes |
| Pointer | Locked | Locked | Confined |
| Motion goes on beyond the size of the window | Yes | Yes | Yes |
| Loss of the focus, panic, lost link, end of the host | All let go | All let go | All let go |
| Fullscreen from code and from the window manager | Yes | Yes | Yes |
| Input method | Yes, with a test engine for IBus | Not tested | Not tested |

GNOME ran with wgpu and with the CPU, KWin with the CPU.

**Input method.** The compositor got the caret area after each change, and the engine got it in places of
the screen. The unfinished text appeared in the input, and the final one replaced it. The loss of the
focus removed the unfinished text.

**Delay.** This is the time from the mouse to the listener, for about 800 motions per second and 9
seconds. The load changes 1,200 labels with each frame, drawn by the CPU:

| µs | Median | 99% | Longest |
| --- | ---: | ---: | ---: |
| GNOME, no load | 41 | 139 | 20,919 |
| GNOME, load | 78 | 532 | 959 |
| KWin, no load | 9 | 29 | 150 |
| KWin, load | 9 | 431 | 954 |

A frame of this load took 444 and 532 µs in the median. So a motion waits at most for the frame that is
being drawn, and never for the screen. The one long time on GNOME came without a load, and its cause is
unknown. X11 gives whole milliseconds, which is too coarse for this table.

**macOS.** The notifications for fullscreen, and copy and paste through a real pasteboard, have tests
without a window. The lock, the focus and the animation need a person. The tool `capture_window`
shows all of it.

Not tested: Xorg without Wayland, other compositors, a real mouse, several seats, and several screens.
