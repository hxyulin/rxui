# RXUI 0.3 application

Part of the [0.3 design](design-0.3.md). Status: a design. Nothing here is in `crates/rxui-slice`, which has
a `Host` that opens its windows before it runs. Two claims were checked, see
[What was checked](#what-was-checked).

This page covers the type `App`, windows that open and close while it runs, closing and quitting, the
clipboard, shortcuts, the settings of the system, and RXUI inside another wgpu program. It ends with
[the decisions for the owner](#decisions-for-the-owner).

## Summary

- **`App` holds what belongs to the process:** its ID, icon, fonts, themes and the way to draw.
- **All windows open in the same way,** the first one and later ones: `cx.open_window(options, &view)`.
- **A request to close is an event of the window.** The view gets it, and can refuse. `App` has no hook
  for it, so an application needs no view in a shared cell before the view exists.
- **Quitting asks each window in turn.** Applications write one listener for both.
- **Settings of the system are values.** A part or a binding follows them.
- **Embedding stays, but smaller:** RXUI draws into a texture of the program. The promise in the
  description of the crate changes with it.

## A program

```rust,ignore
fn main() -> Result<(), AppError> {
    App::new("org.example.monitor")
        .icon(Image::from_png(include_bytes!("icon.png"))?)
        .font(include_bytes!("Inter.ttf"))
        .themes(my_themes())
        .run(|cx| {
            let monitor = cx.new(Monitor::load);
            cx.open_window(
                WindowOptions::new("Monitor").size([1280., 820.]).min_size([960., 660.]),
                &monitor,
            );
        })
}
```

`run` calls the closure once, on the UI thread, when the system is ready. It returns when the application
quits. It fails if there is no window system, or if the first window cannot open.

### What belongs to `App`

| Method | Meaning |
| --- | --- |
| `new(id)` | The application ID. Wayland uses it to find the `.desktop` file with the icon |
| `icon(image)` | The icon of windows on Windows and X11. macOS takes the one of the bundle, and Wayland the one of the `.desktop` file |
| `font`, `font_family`, `system_fonts` | See [Fonts](design-0.3-style.md#fonts) |
| `themes`, `theme_mode`, `density` | See [Themes](design-0.3-style.md#themes) |
| `rendering(Rendering::Gpu)` | The CPU or the GPU, as [already designed](design-0.3.md#backends). It cannot change while the application runs |
| `shortcuts(false)` | No keys for closing and quitting, see [Shortcuts](#shortcuts) |
| `keep_running(true)` | The application goes on without windows. By default it quits with the last one |

The ID is an argument of `new`, because a missing one is not visible on macOS and gives the wrong icon on
Linux. A wrong font file is an error of `run`, and names the file by its position.

### What belongs to a window

`WindowOptions` has `title`, `size`, `min_size`, `max_size`, `resizable`, `fullscreen` and the ID of
[a saved place](#not-designed-here). A size is in logical pixels and without the title bar. The colors of
the background come from the theme.

The title is a property: `.title(self.file.map(|f| format!("{f} - Monitor")))`. It can be bound like a
text, so a view does not have to keep the window for it.

## Windows

```rust,ignore
let window = cx.open_window(WindowOptions::new("Log"), &log);
window.focus();
window.close();
```

- `cx.open_window` works in each listener, task and observer. It gives the `WindowHandle` that
  `cx.window()` also gives.
- The window appears after the current listener. So the call has no error, and the handle can be kept at
  once. If the system refuses the window, RXUI logs it and the window counts as closed.
- In a panel that [moves between windows](design-0.3-docking.md), `cx.window()` means the window that
  shows the panel at that time. The handle from `cx.open_window` always means that window.
- `window.is_open()` tells whether it is still there. All calls to a closed window do nothing.
- A window keeps its view alive. If nothing else has the entity, it ends with the window.
- One view can be in two windows, as the design already says.

| | The result later, as proposed | `Result` at once, as in 0.2 |
| --- | --- | --- |
| For | The same call works before and in the event loop, and in a browser | The caller sees the error |
| Against | An error is only in the log | Each caller has to handle an error that hardly happens. The host would have to open a window inside of a listener |

**Recommended: the result later.**

## Closing and quitting

```rust,ignore
ui.column()
    .on_window(|this, event, cx| {
        if let WindowEvent::CloseRequest { is_quit } = event && this.is_changed() {
            cx.prevent_default();
            this.ask_to_save.set(Some(*is_quit));
        }
    });

// The button "Discard" in the dialog:
fn discard(&mut self, is_quit: bool, cx: &mut Cx<Self>) {
    self.forget_changes();
    if is_quit { cx.request_quit() } else { cx.window().unwrap().close() }
}
```

`on_window` is the listener that the [page about host input](design-0.3-host-input.md) has for the focus
and the pointer lock. It gets one more event. A refusal is `cx.prevent_default()`, as for a
[dialog](design-0.3-dialogs.md#dialogs). Its type is now `WindowChange`. A request is not a change, so it
should be named `WindowEvent`.

| Call | Asks the views | Use |
| --- | --- | --- |
| `window.request_close()` | Yes | The same as the button in the title bar |
| `window.close()` | No | The decision is made |
| `cx.request_quit()` | Yes, each window | The menu item "Quit", and after a dialog |
| `cx.quit()` | No | The decision is made for all windows |

**The order of quitting.** RXUI asks the windows, first the one with the focus. The first refusal ends
the attempt, and no window has closed. RXUI brings the window that refused to the front. After the user
decided there, `cx.request_quit()` asks all windows again. A view that has nothing left to save agrees.
Only when all agree do all windows close. So the user sees one question at a time, and no window is lost
halfway.

**Every way out goes through this:** the button in the title bar, Cmd+Q, the menu and the Dock, and the
end of the session on macOS. A dialog that is open gets no Escape from it. If the process is killed,
nobody is asked.

**After the decision,** `on_unmount` runs for the elements of each window, and entities end as usual. This
replaces the hook `exiting` of 0.2. An application that has to stop a device or close a link does it there,
or after `run` returns.

| | A. Event of the window | B. `on_close_request` at `App`, as in 0.2 |
| --- | --- | --- |
| Reaches the state | Directly, as `this` | Through a cell that is filled after the view exists. Both applications have such cells |
| Several windows | Each view speaks for itself | One function has to know all windows |
| One listener for closing and quitting | Yes | Two hooks. The dashboard gives the same function to both |
| No view listens | The window closes | The same |

**Recommended: A.**

### The menu of macOS

winit makes a menu by default. Its item "Quit" ends the process through `terminate:`, and winit does not
answer the question that the system asks before. So Cmd+Q would end an application of 0.3 without a
request, and `run` would never return. RXUI therefore must turn that menu off and make its own, with the
same items. Its "Quit" calls `request_quit`.

The Dock and the end of a session also use `terminate:`. They need a method in the delegate of the
application, `applicationShouldTerminate:`, and winit 0.30 has none. Adding one to the class of winit
needs a little unsafe code in the host for macOS. This was not tried.

## Shortcuts

| | macOS | Linux and Windows |
| --- | --- | --- |
| Close the window | Cmd+W | Ctrl+W |
| Quit | Cmd+Q | Ctrl+Q |
| Copy, cut, paste, undo, select all | Cmd | Ctrl |

`App::shortcuts(false)` turns the first two rows off. A program that steers with the keyboard needs this,
because Ctrl and W are often held together. On macOS, its menu then has "Quit" without a key. The keys of
the last row belong to a text field with the focus, and stay.
In 0.2 the switch belongs to a window and turns off all three rows.

A listener can also refuse one key: `cx.prevent_default()` in `on_key` comes before the shortcuts. The
switch only avoids that each such program writes this.

Cmd+H and Cmd+M belong to the menu of macOS and stay.

## Clipboard

```rust,ignore
cx.write_clipboard(&self.command);
cx.read_clipboard(|this, text, cx| this.import(text));
```

- Text fields use the same clipboard. An application needs these calls only for buttons such as "Copy".
- `read_clipboard` gives the text later, or `None`. On Wayland another program writes it, and in a browser
  the user may have to agree. 0.2 has two calls for this, one at once and one later. One is enough.
- In a browser, writing works only inside of a listener for a click or a key.
- `TestUi` has a clipboard of its own.
- Pictures and files are left out. Neither application needs them. The dashboard only writes text.

## Settings of the system

```rust,ignore
ui.when(ui.system().reduce_motion.map(|is_on| !is_on), |this, ui| ...);

if cx.system().color_scheme.get() == ColorScheme::Dark { ... }
```

| Value | Type | RXUI itself uses it for |
| --- | --- | --- |
| `color_scheme` | `Light`, `Dark` | The theme with `ThemeMode::System` |
| `high_contrast` | `bool` | The theme with high contrast |
| `reduce_motion` | `bool` | Animations end at once |
| `reduce_transparency` | `bool` | Nothing |
| `accent_color` | `Option<Paint>` | Themes that want it |

Each one is a `Value` that the host sets, so parts, bindings and `cx.on_change` follow it. Without a
change they cost nothing. `TestUi` can set them. Where a system does not tell a setting, it has the usual
default: light, `false` or `None`.

The code of 0.2 that reads them moves almost unchanged. It listens to the settings portal on Linux, and
to notifications on macOS.

The settings do not belong to a window, although macOS can give one window another color scheme. The
accent color and the font of the system are not followed by default: RXUI has its own look.

## RXUI in another wgpu program

RXUI 0.2 can record its content into a command encoder of the program, between its own passes, also with
several samples per pixel. The description of the crate promises "embeddable wgpu rendering". Neither
application does this. The dashboard uses that code only to draw pictures for its tests. The HUD uses
wgpu for its video, which `ui.video` replaces.

| | A. Texture of the program | B. Recording into an encoder, as in 0.2 | C. No embedding, and a new description |
| --- | --- | --- | --- |
| The program | Gives a texture, then draws it above its scene | Gives an encoder and a target | Opens a window of RXUI |
| Work | A public type around existing code | Another path for uploads and their lifetimes, blending with the target, several samples per pixel | None |
| Extra memory | 4 bytes per pixel, 8 MB at 1080p | None | |
| Unchanged content | The program draws the old texture again. RXUI does nothing | RXUI draws everything in each frame | |
| Version of wgpu | The same major version | The same major version | Not visible |

**Recommended: A.**

```rust,ignore
use rxui::embed::{Embedded, WgpuBackend};

let mut backend = WgpuBackend::new(&device, &queue);
let mut panel = Embedded::new(&view, [400., 300.], scale_factor);

panel.pointer_moved([x, y]);                            // from the events of the program
panel.pointer_pressed(PointerButton::Primary);
if panel.needs_frame() {
    panel.draw(&mut backend, &texture_view)?;           // sends its own commands to the queue
}
```

- `Embedded` is a window without a window system. The same type draws the pictures of `TestUi`, and the
  interfaces for C and Python need it too. So it is not made for embedding alone, and this is the main
  reason for A.
- With the CPU backend it draws into memory, without wgpu.
- The program gives the pointer, keys, text and time. It reads the wanted shape of the cursor.
- **Not included:** input methods, screen readers, the clipboard of the system, popups outside of the
  texture, and menus. The program can set a clipboard.
- The texture has premultiplied alpha and an sRGB format with 8 bits.
- RXUI must not take the callbacks for errors from the device of a program. The backend of the slice does
  this today. For an embedded one, it has to use error scopes, and the program tells it about a lost
  device.
- It is behind the feature `wgpu`. A new major version of wgpu is then a new breaking version of RXUI for
  programs with this feature, as it is today.

The other direction, a texture of the program inside of a window of RXUI, is not part of this. It is for
[a canvas or a video](design-0.3.md#custom-elements). It cannot work in all windows, because RXUI draws
with the CPU or with Metal by default.

**The new promise:** "Declarative user interfaces for desktop applications. Can also draw into a texture of
a wgpu program." If the owner chooses C, the second sentence goes away, and `Embedded` still exists for
tests.

## Cost

Nothing on this page runs in a frame. A setting is a value with an empty list of followers until something
reads it. A request to close looks for listeners in one window, as the other window events do. Own menus on
macOS replace those of winit. No new dependency is needed.

## Not designed here

- Saving the place of a window and opening it there again. The code of 0.2 can move, and `WindowOptions`
  gets an ID for it.
- Menus of the application in the menu bar, file dialogs, the tray, and notifications.
- Windows without a frame, windows that stay above others, and own title bars. 0.2 has them. They can be
  added to `WindowOptions` without a change of this page.
- Only one running process for each application.

## What was checked

| Claim | How |
| --- | --- |
| The default menu of winit 0.30.13 ends the process without a question | Read in its source. Not run, because the screen of the Mac was locked |
| RXUI can draw into a texture of another wgpu program | Tried with Metal below wgpu. A program cleared its picture to blue and drew the texture of RXUI above it. A half transparent panel, a button and a click on it were right in the pixels |

The API itself was not built.

## Decisions for the owner

1. **Closing:** an event of the window (A), or hooks at `App` as in 0.2 (B)?
2. **`WindowChange` becomes `WindowEvent`.** Is the new name fine? The slice has the old one.
3. **The last window:** should the application quit with it on macOS too? The proposal is yes, because it
   is the same everywhere. Many programs on macOS stay open.
4. **Opening a window gives no error,** only a line in the log. Is this enough?
5. **Unsafe code for the Dock and the end of a session** on macOS: a small part of the host now, or later?
   Without it, changes can be lost there.
6. **Embedding:** a texture (A), recording as in 0.2 (B), or a new promise without it (C)?
7. **The application ID is required.** Is this acceptable for small examples too?
