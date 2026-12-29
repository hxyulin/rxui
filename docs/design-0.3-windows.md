# Windows of Microsoft Windows in RXUI 0.3

Part of the [0.3 design](design-0.3.md). The code is in `crates/rxui-core/src/host/windows/`.

**Windows support is experimental.** [Windows CI](#what-was-tried) tests the libraries and packaging.
The interactive window checks have run under Wine 11. Mouse capture and Direct3D 12 still need
[testing on a Windows desktop](#run-the-native-windows-checks).

It is for Windows 10 22H2 and Windows 11, on x86-64 and ARM.

## How pictures of the CPU reach the window

The CPU draws into a bitmap that GDI knows (`CreateDIBSection`). `BitBlt` copies the changed rectangles into the window.
The window manager keeps the picture of the window, so the rest of it stays.

| Way | Copies for a small change | Memory of a driver | Why not |
| --- | --- | --- | --- |
| **`BitBlt` with rectangles** | The rectangles, once | No device of the GPU in the process | Chosen |
| DXGI with flips, `Present1` with rectangles | The rectangles twice, because two pictures take turns, and an upload | A Direct3D device. This is what the CPU backend avoids on macOS and Linux too | A device can get lost. Remote sessions need a second way |
| `UpdateLayeredWindow` | Rectangles too, with `UpdateLayeredWindowIndirect` | None | It is for windows with transparent parts. The system then draws no title bar and no border |
| DirectComposition | As with DXGI, or whole surfaces | A Direct3D device | The same reasons as for DXGI |

What follows from this choice:

- **Tearing.** The window manager puts all windows together and shows them with the refresh. It can take a window
  between two rectangles of one frame. A frame with many rectangles therefore copies the area around all of them.
- **The GPU can sleep** between changes, as far as this process decides it. The window manager itself uses the GPU.
- **Remote sessions** work without a special case, and send the changed rectangles.
- **No time of presentation.** GDI does not tell when a picture was visible, so `Report::Presented` never comes.
- A window that other windows cover completely still draws, because Windows does not tell. A minimized window, and one
  on another virtual desktop, does not draw.

`Rendering::Gpu` uses wgpu with Direct3D 12. `Rendering::Auto` is the CPU, as on the other systems.

## Timing

A thread waits in `DwmFlush` for the next picture of the window manager, and then wakes the application. It only waits
while a window has something to draw. If `DwmFlush` returns too early, as it can in a remote session, the thread sleeps
for the rest of the interval.

- With several screens, `DwmFlush` follows the window manager and not the screen of the window. So a window on a faster
  screen can get fewer frames than that screen shows.
- `DCompositionWaitForCompositorClock` could replace it, but Windows 10 does not have it. Both have to be measured on Windows first.
- A new size draws at once and does not wait for the clock.

## Loops of the system

While the user moves or resizes a window, or its menu is open, Windows runs a loop of its own. winit then sends events
of windows, but no longer says when it waits. A subclass of the window (`hook.rs`) does the rest of the work after each
message, and a timer keeps tasks and animations going.

The adapter for screen readers puts a procedure of its own around that of the window. The hook has to be there first
and go last. In the other order, the program ended with an error when a window closed.

A new size arrives inside of this loop. RXUI lays out and draws before it returns, so the new border and the new
picture come together. The background brush of the window is empty, so Windows paints nothing in between.

## Input

- A key has the meaning of the keyboard layout. AltGr writes characters and starts no shortcut.
- A letter with Alt writes nothing. It belongs to the [menu bar](controls.md#the-menu-bar).
- Alt+Space opens the menu of the window, as in other programs.
- One notch of the wheel moves as many lines as the settings say, with 20 logical pixels for each. A precise touchpad
  comes as small parts of a notch. Windows tells no phase, so a gesture does not stay in its area.
- The pointer cannot be locked in a remote session, because Windows sends no relative motion there.

## Menus

[`menu_bar()`](controls.md#the-menu-bar) draws the menus of `cx.set_menus` with elements. A menu of Win32 was the other
choice. Reasons for the own bar:

- It works on Linux too, where no system has a bar for all desktops.
- It has the theme, the scale and the text size of the window. A Win32 menu stays light in a dark window.
- An open Win32 menu runs a loop of the system.
- The items are the elements of `menu()`, with the same keys, commands and roles for screen readers.

A bar needs three things of the core: `Element::on_menu_key`, `Cx::borrow_focus` with `Cx::return_focus`, and
`MenuBar::in_window`. An application can write another bar with them.

On desktop, `Menu::window()` offers Minimize and Zoom for the window that owns the bar.
Zoom toggles maximization. Fullscreen and fixed-size windows ignore it.
A custom title bar can call `WindowHandle::minimize()`, `toggle_maximized()` and `focus()`.
The last asks the system to restore a minimized window and bring it to the front.

## Settings

The registry and `SystemParametersInfo` tell light or dark, the accent color, contrast, transparency, animations and
the text size. RXUI reads them again after `WM_SETTINGCHANGE`.

- `text_percent` is a new setting. Only Windows has it apart from the scale of the screen. The sizes of the theme follow.
- With a contrast theme, RXUI shows its own theme with high contrast. It does not take the colors that the user chose.

## Text

The family for all text is "Segoe UI Variable" on Windows 11 and "Segoe UI" on Windows 10. "Consolas" is the one with
equal widths. Other characters come from the installed fonts. Pictures of colored emoji need a check: "Segoe UI Emoji"
has a format on Windows 11 that not every library draws.

## Hot reload and the inspector

`rxui dev`, and the connection of the `rxui` command to a program, need Unix sockets. Neither works on Windows, but the
window of the inspector does.

What it takes:

1. **A socket.** Windows has `AF_UNIX` since version 1803. The standard library has the types only in nightly Rust, so
   this needs calls of Winsock or a named pipe with rights for the user only. A named pipe has no
   path that a crash leaves behind.
2. **The command.** `rxui new` and `rxui bundle` are available on Windows. The inspector client is Unix-only.
   It finds programs by their socket files and ends them with signals.
3. **Hot reload.** `subsecond` supports Windows, but the thin link of `rxui dev` is written for `ld64` and `lld` with
   ELF. It needs a way for `link.exe`, which lists symbols in another form.

The first two are about one file each. The third is the large one, so none of them is in this step.

## Dependencies

`windows-sys` 0.61 for the calls, `arboard` for the clipboard, and `draglet` with its feature `win32`. All of them
were in the lock file before. `rfd`, `accesskit_winit` and `winit` are the same as on the other systems.

## What was tried

| | |
| --- | --- |
| Compiles and has no warnings of clippy | `x86_64-pc-windows-gnu`, with all features, all tests and examples |
| Tests that run on every system | Meaning of messages, choice of rectangles, wheel, settings, names of fonts, the menu bar and its keys |
| Under Wine 11, the tests of `rxui-core`, `rxui` and `draglet` | All pass |
| Under Wine 11, with the CPU and without a screen | A program that sends messages and mouse input to a window and reads its pixels: first picture, small changes, lost pictures, sizes, keys, fullscreen, minimizing, another scale, the clipboard, 20 windows that open and close, the end of a session |
| Under Wine, in the loops of the system | While the edge was dragged, the right edge had its color in 99.9% of all looks. While the title bar was held, an animation had 120 frames in 2 s |
| Under Wine 11.23 and Xvfb, CPU | 30 and 29 wakes in two separate two-second idle samples. 44 frames during 40 label changes. Both windows kept drawing on the CPU when the requested GPU was unavailable |
| Under Wine, not possible | Direct3D 12. RXUI logged it and drew with the CPU |
| Windows x64 on GitHub Actions | All-feature workspace tests, starter application, extracted ZIP with assets, and byte checks of the MSI payload |
| Windows ARM64 | Cross-compiled checks of `rxui` and `rxui-core` |

### Repeat the Wine checks

Build with a Windows GNU toolchain. Pass the two executable paths Cargo prints to the script on a
Linux machine with Wine, Xvfb, `xvfb-run` and `timeout`, in the order shown.

```sh
cargo test --locked -p rxui --target x86_64-pc-windows-gnu --features wgpu --test wakes --test switching --no-run
crates/rxui/tests/in_wine.sh path/to/wakes-HASH.exe path/to/switching-HASH.exe
```

The script creates a disposable Wine prefix and installs the repository's copy of Noto Sans there.
Without a font the label can change without drawing any glyphs. The test counts wakes, frames and
process CPU time. Each two-second idle sample allows up to 60 wakes and 100 ms of CPU time.
Wine can leave an old paint notification in the queue after an empty poll. RXUI waits for fresh
input in that case so the old notification cannot keep the loop busy.

The switching check requests an unavailable adapter to exercise CPU fallback. This setup has no
window manager and cannot validate Direct3D 12, tearing or visible resize behavior.

### Run the native Windows checks

On an unlocked Windows desktop with Rust and the MSVC build tools, run this from the checkout
in PowerShell. Leave the desktop idle. The tests open topmost windows and briefly take mouse capture.

```powershell
.\crates\rxui\tests\on_windows.ps1
```

The [runner](../crates/rxui/tests/on_windows.ps1) builds the test programs and finds their paths in Cargo's
JSON output. It unpacks and runs a sample Windows ZIP, tests Win32 capture loss and release, measures
idle wakes and CPU time, and forces an unavailable GPU. It then switches two windows between the CPU
and Direct3D 12 twice and checks that adaptive rendering returns to the CPU after inactivity.
Each test program has a 60-second timeout. The first build can take much longer.

Use `-SkipGpu` only to omit the Direct3D 12 round trips on a machine without a usable GPU.
The missing-adapter test still runs. A passing CPU-only run leaves hardware validation open.
The tests do not modify the clipboard or require input from the operator.

### Deferred to a Windows machine

Not certain, and to look at first:

- resizing without black or stretched edges, and at the left and upper edge above all,
- `DwmFlush` with screens of different rates,
- the place of the window after a change of the scale,
- characters that are typed with Alt and the number block,
- the end of a session with a question about changes,
- screen readers.
