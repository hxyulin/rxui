# RXUI 0.3 application

Part of the [0.3 design](design-0.3.md). Status: built in `crates/rxui-slice` for macOS, Linux and, where
it applies, browsers. `themes`, `theme_mode` and `density` at `App` belong to the [page about style](design-0.3-style.md).
[What was checked](#what-was-checked) lists the proof, and what nobody has tried.

This page covers the type `App`, windows that open and close while it runs, closing and quitting, menus,
the clipboard, dialogs for files, the settings of the system, and RXUI inside of another program.

## Summary

- **`App` holds what belongs to the process:** its ID, icon, fonts and the way to draw.
- **All windows open in the same way,** the first one and later ones: `cx.open_window(options, &view)`.
- **Entities are asked before a window closes,** not elements. So the view of a hidden tab is asked too.
- **Quitting asks each view in turn,** and closes all windows or none. Applications write one function for
  closing and quitting.
- **Menus of macOS** belong to RXUI, so "Quit", the Dock and the end of a session ask first.
- **Settings of the system are values.** A part or a binding follows them.
- **`Embedded` draws a view into a texture of a wgpu program or into memory.** `TestUi` uses the same code
  for pictures.

## A program

```rust,ignore
fn main() -> Result<(), AppError> {
    App::new("org.example.monitor")
        .font(include_bytes!("Inter.ttf"))
        .run(|cx| {
            let monitor = Entity::new(Monitor::load());
            let options = WindowOptions::new("Monitor").size([1280., 820.]).min_size([960., 660.]);
            cx.open_window(options.saved_as("main"), &monitor);
        })
}
```

`run` calls the closure once, on the UI thread, when the system is ready. It returns when the application
has quit. It fails without a window system, with a font that cannot be used, and if the first window cannot
open. An application that opens no window waits for one.

### What belongs to `App`

| Method | Meaning |
| --- | --- |
| `new(id)` | The ID of the application. Linux finds the `.desktop` file by it, and saved places of windows belong to it |
| `icon(AppIcon)` | The icon of windows on X11. macOS takes the one of the bundle, and Wayland the one of the `.desktop` file |
| `font`, `font_file`, `font_family`, `system_fonts` | Installed fonts are read only when a text needs them. The first own font turns them off on purpose, see [Fonts](design-0.3-style.md#fonts). `font_file` maps a file instead of copying it |
| `rendering(Rendering)` | `Auto`, `Cpu` or `Gpu`. `Auto` is the CPU. `Gpu` without a usable GPU falls back to the CPU and logs it. `cx.rendering()` tells which one the application really uses |
| `shortcuts(false)` | No keys for closing and quitting, see [Shortcuts](#shortcuts) |
| `keep_running(true)` | The application goes on without windows. By default it quits with the last one, also on macOS |
| `host()` | For measurements and tests with real windows. An application does not need it |

### What belongs to a window

| Method of `WindowOptions` | Meaning |
| --- | --- |
| `new(title)` | A text, a `Value` or a `Derived`. The title bar follows it |
| `size`, `min_size`, `max_size`, `resizable` | In logical pixels, without the title bar |
| `fullscreen` | At the start. `WindowHandle::set_fullscreen` changes it later |
| `frame(false)` | No title bar and border. `WindowHandle::drag` moves such a window |
| `always_on_top(true)` | Above other windows. Wayland does not allow it |
| `position([x, y])` | The place at the start, in logical pixels from the top left corner of the main screen. A place outside of all screens moves into the closest one. Wayland does not allow it |
| `saved_as(name)` | Opens the window where the last one with this name closed. A saved place counts more than `position` |
| `commands_from(&element)` | A [command](design-0.3-interaction.md) that nothing in this window handles goes to this element of another window, and to those around it. A dialog there covers it |
| `theme` | A window with colors of its own |
| `background` | Replaces the background of the theme |

**Without a position,** macOS puts a new window a little below and beside the last one, so it does not cover
it exactly. On X11 the window manager chooses the place, and on Wayland the desktop.

**Saved places.** A small text file has a line for each window. It is in `Application Support` on macOS and
in `$XDG_STATE_HOME` on Linux. RXUI writes it when a window closes, so a crash saves nothing. A window comes
back into a screen that exists. A window that was maximized opens maximized, and keeps its usual size for
later. Wayland tells no positions, so only the size comes back there.

## Windows

```rust,ignore
let window = cx.open_window(WindowOptions::new("Log"), &log);
window.focus();
window.close();
```

- `cx.open_window` works in each listener and task, and in `run`. It gives the kind of handle that
  `cx.window()` gives.
- The window appears after the current listener. So the call has no error, and the handle can be kept at
  once. If the system refuses the window, RXUI logs it and the window counts as closed. Only an error of the
  first window ends `run`.
- In a [movable](design-0.3-docking.md), `cx.window()` means the window that shows the panel at that time.
  The handle from `cx.open_window` always means that window.
- `window.position()` tells where the window is, as `WindowOptions::position` takes it. Wayland does not tell.
- `window.is_open()` tells whether it is still there. Calls to a closed window do nothing.
- A window keeps its view alive. If nothing else has the entity, it ends with the window.
- All windows share their elements. So a panel can move to a window that opened a moment ago, and keeps the
  focus, the text and the state of its elements. A dock tears off a panel that way.
- Videos can start at any time too.
- Wayland lets no program take the focus. There, `focus` asks the desktop to show that the window wants
  attention.

## Closing and quitting

```rust,ignore
let document = Entity::new_with(|cx| {
    cx.on_close_request(|this: &mut Document, request, cx| {
        if this.is_changed() && !this.is_given_up.get() {
            cx.prevent_default();
            this.question.set(Some(request.clone()));
        }
    });
    Document::new()
});

// In `build`. A `CloseRequest` can be the value of a dialog.
ui.dialog(&self.question, |_, _, ui| {
    ui.button("Discard").on_click(|this, _| {
        this.is_given_up.set(true);
        if let Some(request) = this.question.get() {
            this.question.set(None);
            request.repeat();
        }
    });
});
```

`request.is_quit()` and `request.window()` tell what should close. `request.repeat()` asks all again after
the decision. A request does not tell whether the menu, the Dock, a key or the end of the session caused it.
The question to the user is the same for all of them.

| Call | Asks the views | Use |
| --- | --- | --- |
| `window.request_close()` | Yes | The same as the button in the title bar |
| `window.close()` | No | The decision is made |
| `cx.request_quit()` | Yes, all of them | The menu item "Quit" |
| `cx.quit()` | No | The decision is made for all windows |

**Who is asked.** For a window, RXUI asks each view that is in this window and in no other. A view that no
window shows, such as that of a hidden tab, is asked for each window and for quitting. For quitting, RXUI
asks each view once: first those in the window with the focus, then those in the other windows, then those
that no window shows.

**The first refusal ends the attempt.** No window has closed, and the window that refused comes to the
front. So the user sees one question at a time. After the answer, `repeat()` asks all again, and a view that
has nothing left to ask agrees.

**Nothing is discarded before all agreed.** "Discard" only means that a view agrees from now on. Another
window can still refuse. Then the changes must be there, and the next edit takes the decision back.

**Every way out goes through this:** the button in the title bar, the shortcuts, the menu, the Dock and the
end of a session on macOS, and `beforeunload` in a browser. A browser shows its own question and lets the
page go without waiting. If the process is killed, nobody is asked.

**Tasks do not hold it up.** Quitting waits for no task. A task that ends after the application opens no
window, and its result is dropped.

**After the decision,** all windows close, `on_unmount` runs for their elements, and entities end. An
application stops a device in the `Drop` of the entity that has it. `on_unmount` is the wrong place,
because it also runs when a panel is hidden or a tab changes. On macOS, the process can end without a return
from `run`, so nothing important should come after it.

The design had an event of an element for this. It is gone, because a hidden tab has no elements, and one
way is better than two.

### Menus

```rust,ignore
let save = Command::new("Save").with_shortcut(Key::Char('s').with_command());
let file = Menu::new("File")
    .item(MenuItem::command(&save))
    .item(MenuItem::new("Import…").on_click(cx.listener(|this, (), cx| this.import(cx))));
cx.set_menus(MenuBar::standard().menu(file));
```

- RXUI turns the menu of winit off, whose "Quit" ends the process without a question. Its own has the usual
  items of the application, "Edit" and "Window".
- An item of a [command](design-0.3-interaction.md) has its name and its key. The element around the focus
  that handles the command runs it, as with the key. So the item is disabled while none can.
- With `on_click`, such an item also works without an element. The function runs if no element handles the
  command.
- "Copy" and "Select All" belong to the text field with the focus, or else to the selected text of labels.
  "Cut", "Paste", "Undo" and "Redo" belong to the text field.
- `Cx::set_menus` replaces the menus. The menu with the name of the application stays, and
  `MenuBar::app_item` adds to it.
- Only macOS shows this menu bar. A `Menu` can also be [in the window](design-0.3-controls.md#menus-and-toolbars).
  Shortcuts work on all systems, after the listeners of elements.
- `TestUi::choose_menu` chooses an item by its title.
- An item that is disabled does not take its key from the elements.

### Texts of RXUI

RXUI has 22 texts of its own, such as "More", "Dismiss", "No results", "Quit {name}" and "Undo". They are English. An
application gives others once:

```rust,ignore
App::new("org.example.editor").texts(|text| match text {
    StandardText::More => "Mehr",
    StandardText::Quit => "{name} beenden",
    text => text.english(),
});
```

- `cx.set_texts(..)` does the same later, for example after a change of the language. Controls on the screen and the
  menu bar follow.
- `{name}` stands for the name of the application.
- `StandardText::ALL` has all of them, for a test that none was forgotten.
- An own control can show one: `ui.label(StandardText::More)`.

The names of keys in shortcuts, such as "Ctrl", stay English.

The Dock and the end of a session call `applicationShouldTerminate:`. winit 0.30 has no such method, so the
host adds it to the class of its delegate.

## Files that the system opens

RXUI does not support this on macOS yet. The Finder does not pass a file as an argument of the program. It sends
an event, for "Open with", a double click on a document and a file that is dropped on the Dock icon. winit 0.30
has no method for this event, and RXUI adds none. So:

- If the application does not run, macOS starts it, and the application does not hear about the file.
- If it runs, macOS brings it to the front and starts no second instance. The application does not hear about
  the file here either.
- macOS may tell the user that the application cannot open the file.

An application should not declare document types in its bundle before RXUI supports them. The class of the
delegate could get `application:openURLs:` as it got `applicationShouldTerminate:`. The files should then come
to a function at `App`, also those from before the first window.

On Linux, the desktop starts the program again with the path as an argument. This is a new process. RXUI does
not connect it with the one that runs.

This section comes from the source of winit and RXUI. Nobody tried it with a bundle.

## Shortcuts

| | macOS | Linux |
| --- | --- | --- |
| Close the window | Cmd+W | Ctrl+W |
| Quit | Cmd+Q | Ctrl+Q |
| Copy, cut, paste, undo, redo, select all | Cmd | Ctrl |

`App::shortcuts(false)` turns the first two rows off. A program that steers with the keyboard needs this,
because Ctrl and W are often held together. The menu of macOS then has "Quit" without a key. The keys of the
last row belong to text, and stay.

The keys for closing and quitting are no commands. An element that handles a command with the same key comes
first, and so it takes the key away from the window.

A listener can also refuse one key: `cx.prevent_default()` in `on_key` comes before the shortcuts.

## Clipboard

```rust,ignore
let is_accepted = cx.write_clipboard(&self.command);
cx.read_clipboard(|this, text, cx| this.import(text));
```

- `write_clipboard` returns `false` if the system refused the text at once. On Wayland it is always `true`,
  because the desktop does not answer.
- `read_clipboard` gives the text later, or `None`. On Wayland another program writes it, and in a browser
  the user may have to agree.
- In a browser, writing works only inside of a listener for a click or a key.
- `TestUi` has a clipboard of its own.
- Pictures and files are left out.

## Dialogs for files

```rust,ignore
let dialog = FileDialog::new().filter("Text", ["txt", "md"]);
cx.pick_file(dialog, |this, path, cx| { /* Option<PathBuf> */ });
```

- `pick_file`, `pick_files`, `pick_folder` and `save_file` show the dialog of the system. RXUI reads and
  writes no file.
- There is always one answer, as long as the entity lives. It is `None` or an empty list if the user chose
  nothing, and if the system has no such dialog.
- `TestUi::file_dialog` shows what the application asked for, and `TestUi::choose_files` answers.
- `rfd` shows the dialogs. On Linux it uses the portal of the desktop, or the program `zenity` without one.
- A browser has no such dialogs in RXUI. The answer there is `None`.

## Addresses and files in other programs

```rust,ignore
cx.open_url("https://example.org/manual");
cx.open_file(&self.report);
cx.reveal_file(&self.report);
```

- `open_url` opens an address with the browser, or with the program for its scheme. `open_file` opens a file
  or a folder with the program for its kind. `reveal_file` shows it in the file manager.
- RXUI checks only that an address has a scheme and no control characters. Each scheme works, and `open_file`
  can start a program. So an application checks what comes from others.
- No answer comes back, because the systems tell only that they took the request. RXUI logs what it knows of an
  error.
- macOS does it with `NSWorkspace`. Linux uses the portal of the desktop, and `xdg-open` and the file manager
  without one. Neither goes through a shell.
- On Wayland, the other program does not always come to the front, because RXUI gives it no activation token.
- In a browser, only `open_url` works, in a listener for a click or a key. An embedded view opens nothing.
- `TestUi::opened` has what the application opened. A test opens nothing.

## Settings of the system

```rust,ignore
ui.when(|this| !this.system.reduce_motion.get(), |this, ui| ...);

if cx.system().color_scheme.get() == Some(ColorScheme::Dark) { ... }
```

| Value of `SystemSettings` | Type |
| --- | --- |
| `color_scheme` | `Option<ColorScheme>`. `None` if the system has no wish or does not tell it |
| `high_contrast`, `reduce_motion`, `reduce_transparency` | `bool` |
| `accent_color` | An `Option` with a color |

Each one is a `Derived`, so parts, bindings and `cx.on_change` follow it. RXUI reads the settings at the
first use. The theme is such a use, unless the application chooses one with `App::theme_mode`. `TestUi::set_system` sets them.

macOS tells changes by notifications. Linux tells them through the settings portal, and the first use waits
for it for 100 ms at most. Animations need the wish for less motion too, but they do not wait. So the first
one can still move. A browser tells them by media queries, but not transparency everywhere, and never
the accent color.

With `reduce_motion`, animations of RXUI end at once, and a running one jumps to its end. An application
does nothing for it. The theme follows light, dark and high contrast.

## RXUI in another program

```rust,ignore
use rxui::embed::{Embedded, Painter};

let mut painter = Painter::wgpu(engine, &device, &queue);   // one for all views of a thread
let mut panel = Embedded::new(&view, [400., 300.], scale_factor);

panel.set_time(time);
panel.pointer_moved([x, y]);                                // from the events of the program
panel.pointer_pressed(PointerButton::Primary);
if panel.needs_frame() {
    panel.draw(&mut painter, &texture_view)?;               // sends its own commands to the queue
}
```

- `Embedded` is a window without a window system. `Painter::cpu` draws into memory, without wgpu.
- The program gives the pointer, keys, text and time. `cursor()` tells the wanted shape of the pointer, and
  `wakes_at()` when the view needs the time again.
- The texture has premultiplied alpha and the format `Rgba8UnormSrgb` or `Bgra8UnormSrgb`. Nothing is behind
  the elements unless `set_background` sets a color.
- Unchanged content costs nothing: the program draws the old texture again. The texture needs 4 bytes per
  pixel, 8 MB at 1080p.
- RXUI collects the errors of its own calls with error scopes, and `draw` returns them. The callbacks of the
  device stay those of the program. In a browser, an error comes with a later `draw`.
- Only the program hears that a device is lost. `Painter::set_device` goes on with another one.
- `embed::set_clipboard` and `embed::set_waker` connect the clipboard and the event loop of the program.
  `embed::set_system` gives the settings of the system.
- **Not included:** input methods, screen readers, popups outside of the texture, menus, and other windows.
  Requests for those go to the log.
- A new major version of wgpu is a new breaking version of RXUI for programs with the feature `wgpu`.

`TestUi::picture` draws with the same code and the CPU backend. So a test sees what a program gets.

The other direction, a texture of a program inside of a window of RXUI, is not part of this. It is for
[a canvas or a video](design-0.3.md#custom-elements).

**The promise of the crate:** "Declarative user interfaces for desktop applications. Can also draw into a
texture of a wgpu program."

## Browsers

A page has one window. So `cx.open_window`, `close` and `quit` only write to the log there. The clipboard,
the settings and the question before leaving work. `App` is for desktop systems, and a page starts with its
own type. Both take the same `Rendering`.

## Cost

Nothing on this page runs in a frame. Views that appear cost nothing more until an application calls
`on_close_request` for the first time. On Linux with the CPU, two windows have their first frame after the
same time as before this work: 35 ms with an integrated GPU and 9 ms on a fast desktop.

## What was checked

| What | How |
| --- | --- |
| Opening from a listener, refusing, quitting with several windows, hidden tabs, menus, the clipboard, settings, dialogs for files, addresses and files for other programs | Tests with `TestUi` |
| A second window that opens later, a panel that moves into it, the button of the title bar, refusing, quitting while a task runs, saved places | `examples/app_window.rs` in GNOME on Wayland and in KWin on Wayland and X11, without a screen, with the CPU and the GPU. A script used the close request of the desktop |
| A drag from one window to another that opened later, in both directions | A virtual pointer in GNOME on Wayland |
| "Quit" in the Dock and the end of a session on macOS | A program without a visible window sends itself the events of the system. `tests/macos_quit.rs` |
| Above another wgpu program | `tests/embed.rs` compares pixels, clicks on a button, and checks who gets which error |
| Clipboard, settings and leaving a page | Headless Chromium, with the CPU, WebGL2 and WebGPU |

**Not tried:** visible windows on macOS, so the look of the menus, the Dock itself, the dialogs for files and
saved places there. A script for a person exists. The portal for files was not there in the desktops without
a screen, so only its missing was tried. No address or file was opened on a desktop yet. Other browsers than Chromium were not tried.

## Not part of this

- The tray, notifications, and own title bars with the look of the system.
- Only one running process for each application.
- Windows. The code has no host for it yet.
