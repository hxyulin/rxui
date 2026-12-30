# Application

For a single view, `App::new(id).run_window(options, view)` creates the entity and opens the window.
See the [counter](guide.md#the-first-program). Use `run` to set up the application before opening windows.

```rust,no_run
use rxui::*;

struct Editor {
    text: Value<String>,
}

impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_area(&self.text).fill();
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.editor").theme_mode(ThemeMode::System).run(|cx| {
        let editor = Entity::new(Editor { text: Value::default() });
        let options = WindowOptions::new("Editor").size([800., 600.]).min_size([400., 300.]);
        cx.open_window(options.saved_as("main"), &editor);
    })
}
```

`run` returns after the application has quit. On macOS the process can end without this, so do nothing important after
it.

| Method of `App` | Meaning |
| --- | --- |
| `new(id)` | The ID. Linux finds the `.desktop` file by it, and saved places of windows belong to it |
| `font(..)`, `font_family(..)`, `system_fonts(..)` | See [Text](text.md#fonts) |
| `themes(..)`, `theme_mode(..)`, `density(..)` | See [Style](style.md#themes) |
| `state_dir()` | The optional directory for saved state, including window positions |
| `rendering(choice)` | Chooses the renderer for all windows. See below |
| `keep_running(true)` | Goes on without windows. By default, the application quits with its last window |
| `closing_shortcuts(false)` | No keys for closing and quitting |
| `icon(..)` | The icon on X11 and Windows. On macOS it comes from the bundle, and on Wayland from the `.desktop` file |
| `texts(..)` | Other words for "More", "Quit" and the other texts of RXUI, which are English |

Call `app.state_dir()` before `run` to keep preferences beside the saved window positions. It appends
the application ID to the user's Application Support directory on macOS, local application data on Windows,
or `$XDG_STATE_HOME` (usually `~/.local/state`) on Linux. Create the directory before writing to it.
The result is `None` if the path or ID is unavailable.

## The CPU or the GPU

RXUI draws with the CPU by default. This needs less memory, and is cheap if small parts of a window change.
`Rendering::Gpu` is better for a window that changes completely in each frame, such as large charts that scroll.
[The CPU and the GPU](performance/cpu-and-gpu-0.3.md) has measurements.

macOS uses Metal. Linux and Windows need the feature `wgpu`, and draw with Vulkan and Direct3D 12. Without a usable GPU, RXUI draws with the
CPU and logs it.

Use `App::new(id).rendering(Rendering::Adaptive)` to start on the CPU and switch to the GPU for
sustained large redraws. When the windows are quiet the app returns to the CPU.
The [thresholds](performance/cpu-and-gpu-0.3.md#adaptive-rendering) are a starting point.
The default, `Rendering::Auto`, stays on the CPU.

In a listener, call `cx.set_rendering(Rendering::Gpu)` or `cx.set_rendering(Rendering::Cpu)` to
pick a renderer. This ends adaptive switching. Selecting `Adaptive` again starts observing the current renderer.
For live switches a worker prepares the device, command queue and shaders. It also prepares
rounded clipping when the current windows use it. Attaching the new surfaces and drawing the first frame
can still take time. Windows keep their views, focus and input.

- `cx.rendering()` reads the active renderer. A binding can read `Rendering::current()` to follow it.
- `cx.try_set_rendering(choice, |this, result, cx| ...)` delivers the active renderer or a `RenderingError`.
  For `Adaptive` the result reports the renderer when the policy starts. A later request can supersede a pending one.
- An unavailable GPU leaves the current renderer in place. Adaptive mode stops probing after a failed attempt.
  Live video streams hold renderer resources. Drop them before switching or expect `RenderingError::VideoInUse`.
- Live switching requires a desktop host. Embedded views and browsers keep the host's renderer.

A [wgpu viewport](images.md#a-wgpu-viewport-inside-a-desktop-window) can share a device with the host.
Its images survive a live switch. A switch to CPU can cause a readback of the last picture.

Try the selector in `cargo run -p rxui --example dashboard`. On Linux and Windows add `--features wgpu`.

## Windows

`cx.open_window(options, &entity)` works in every listener. It returns a `WindowHandle` with `focus()`, `close()`,
`request_close()`, `is_open()`, `set_fullscreen(..)` and others. `cx.window()` is the window of the current listener.

- The title can be a `&Value`, and the title bar then follows it.
- `saved_as("main")` stores the size and the place when the window closes, and uses them the next time.
- Wayland allows no program to choose the place of a window, to take the focus, or to stay on top.

Two windows can show the same entity. Each has elements of its own, and both follow its values.

### Reporting startup and window errors

On the development branch after 0.3.0-rc.1, `App::try_run` lets startup code use `?`.
Returning an error discards pending window requests and ends the application with
`AppError::Startup`. Its source is the original error.

```rust,no_run
use rxui::*;

struct Notes(String);

impl View for Notes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label(self.0.clone());
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.notes").try_run(|cx| {
        let notes = Entity::new(Notes(std::fs::read_to_string("notes.txt")?));
        cx.try_open_window(WindowOptions::new("Notes"), &notes, |_, result, _| {
            if let Err(error) = result {
                eprintln!("Could not show notes. {error}");
            }
        });
        Ok(())
    })
}
```

`try_open_window` returns a handle immediately. The callback receives the result after the
host tries to create the window. The first desktop window must still open for the app to run.
If a later window fails, its callback can show the problem in an existing window.
Use `TestUi::fail_next_window(error)` to exercise that path. A browser or embedded host
reports `Unsupported`.

## Closing

`on_close_request` runs before a window closes and before the application quits:

```rust
use rxui::*;

struct Document {
    is_modified: Value<bool>,
    question: Value<Option<CloseRequest>>,
}

impl Document {
    fn new(cx: &mut Setup<Self>) -> Self {
        cx.on_close_request(|this, request, cx| {
            if this.is_modified.get() {
                cx.prevent_default();
                this.question.set(Some(request.clone()));
            }
        });
        Self { is_modified: Value::new(false), question: Value::new(None) }
    }
}

impl View for Document {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.dialog(&self.question, |_, request, ui| {
            let request = request.clone();
            ui.column().raised().padding(20.).gap(16.).show(|ui| {
                ui.label("Close without saving?");
                ui.button("Close").danger().on_click(move |this, _| {
                    this.is_modified.set(false);
                    this.question.set(None);
                    request.repeat();
                });
                ui.button("Cancel").on_click(|this, _| this.question.set(None));
            });
        })
        .backdrop(theme::SCRIM);
    }
}

let document = Entity::new_with(Document::new);
```

- `request.repeat()` asks all views again after the decision.
- The button of the title bar, the shortcuts, the menu, the Dock and the end of a session all ask first.
- `window.close()` and `cx.quit()` do not ask.
- If one window refuses, the application does not quit, and no window has closed.

The example [`editor`](../crates/rxui/examples/editor.rs) also saves from this dialog.

## Files, the clipboard and other programs

```rust
use rxui::*;
use std::{fs, path::PathBuf};

struct Page {
    path: Value<Option<PathBuf>>,
    text: Value<String>,
}

impl Page {
    fn open(&mut self, cx: &mut Cx<'_, Self>) {
        let dialog = FileDialog::new().filter("Text", ["txt", "md"]);
        cx.pick_file(dialog, |this, path, cx| {
            let Some(path) = path else { return };
            this.path.set(Some(path.clone()));
            cx.spawn_blocking(
                move || fs::read_to_string(path),
                |this, text, _| {
                    if let Ok(Ok(text)) = text {
                        this.text.set(text);
                    }
                },
            )
            .detach();
        });
    }
    fn copy(&mut self, cx: &mut Cx<'_, Self>) {
        cx.write_clipboard(&self.text.get());
    }
    fn paste(&mut self, cx: &mut Cx<'_, Self>) {
        cx.read_clipboard(|this, text, _| {
            if let Some(text) = text {
                this.text.set(text);
            }
        });
    }
    fn help(&mut self, cx: &mut Cx<'_, Self>) {
        cx.open_url("https://example.org/manual");
    }
}
```

| Call | Meaning |
| --- | --- |
| `pick_file`, `pick_files`, `pick_folder`, `save_file` | The dialogs of the system. They only give paths |
| `read_clipboard`, `write_clipboard` | Text |
| `read_clipboard_image()`, `write_clipboard_image(&image)` | A desktop image. Reading pixels may block |
| `read_clipboard_files()`, `write_clipboard_files(&paths)` | Desktop file references. Supply a nonempty slice of absolute paths |
| `open_url`, `open_file`, `reveal_file` | Another program opens it, or the file manager shows it |

Image and file reads return `None` when unavailable. Writes return `false` on failure.
Wayland needs clipboard data control or an X11 bridge for these formats. Text still uses the window’s seat.
The browser clipboard supports text only. `TestUi` uses a private clipboard for all three formats.

Both `open_file` and `try_open_file` can start a program. Check paths that come from others.

### Handling service errors

On the development branch after 0.3.0-rc.1, the `try_*` methods report the result in a callback.
Keep the returned `Task` while the caller still wants the reply, or call `.detach()`.
Dropping the task cancels the callback. An open dialog or a write that already started can still finish.

```rust
use rxui::*;

struct Importer {
    status: Value<String>,
    pending: Option<Task>,
}

impl Importer {
    fn choose(&mut self, cx: &mut Cx<'_, Self>) {
        self.pending = Some(cx.try_pick_file(FileDialog::new(), |this, result, _| {
            this.pending = None;
            this.status.set(match result {
                Ok(Some(path)) => path.display().to_string(),
                Ok(None) => "No file selected".into(),
                Err(error) => format!("Could not choose a file. {error}"),
            });
        }));
    }
}
```

- `try_pick_file`, `try_pick_folder` and `try_save_file` return `Ok(None)` for no selection.
  `try_pick_files` returns an empty list in that case. Some platform failures also reach RXUI as
  no selection. A host without dialogs reports `Unsupported`. A closed parent window reports
  `Interrupted` if the entity still exists. Test these paths with `TestUi::choose_files` and
  `TestUi::fail_file_dialog`.
- `try_write_clipboard` waits for the browser's write promise. Start the write in a click or key listener.
  Built-in inputs wait for confirmation before deleting a cut selection. In a custom editor,
  delete only on `Ok(())`. Drop the pending task on a new Cut, edit, selection change or focus loss.
- `try_open_url`, `try_open_file` and `try_reveal_file` report whether the host accepted the request.
  The destination application can still fail. A browser can silently block a new tab.
  Finder does not confirm that it selected the file.

Use `App::on_open_files(|paths, cx| { /* open documents */ })` to receive Finder and Dock
requests on macOS. Each request runs on the UI thread after the startup callback, including
documents that launched the app. Register the types your app can view in Cargo.toml before
running `rxui bundle`.

```toml
[package.metadata.rxui]
id = "org.example.notes"
document_types = ["public.plain-text", "net.daringfireball.markdown"]
```

The bundle offers the app as an alternate viewer. Other desktops pass paths as arguments.

## One running instance

Use `App::run_single` in place of `App::run` to forward additional launches to the UI thread.
The first invocation has `launch.first == true`. Each invocation includes the caller's working
directory and arguments after the executable name. Resolve relative paths against that directory.

```rust,ignore
App::new("org.example.notes").run_single(|launch, cx| {
    for name in launch.arguments {
        open_document(launch.directory.join(name), cx);
    }
})?;
```

The primary process holds a lock in its state directory and listens on a local socket.
A secondary process returns when its arguments are queued. On macOS and Linux, if the state
directory path is too long for a socket address, RXUI places the socket in a private
`/tmp/rxui-<user id>` directory. The lock stays in the state directory.

An unavailable state directory or socket, a full queue or a message over 1 MiB can give
`AppError::Instance`. On macOS, also handle Finder documents with `on_open_files`.

## Menus

`cx.set_menus(MenuBar::new().menu(file).menu(Menu::edit()).menu(Menu::window()))` sets the menus of the application.
macOS shows them at the top of the screen. On other systems, put a [`menu_bar()`](controls.md#the-menu-bar) at the top
of each window. The shortcuts of the items work without a bar too.

## Settings of the system

`cx.system()` and `ui.system()` have the values `color_scheme`, `high_contrast`, `reduce_motion`,
`reduce_transparency`, `accent_color` and `text_percent`. The theme and animations follow the first three without any
code. The sizes of the theme follow the last one, which only Windows has.

## Features

| Feature | Meaning |
| --- | --- |
| `native` | `App` and windows. On by default. It includes `accessibility` |
| `wgpu` | The GPU on Linux and Windows, WebGPU, and [embedding](embedding.md) in a wgpu program |
| `image-decoding` | `Image::decode` for PNG and JPEG |
| `web`, `webgl` | A canvas of a page, see [Browsers](web.md) |
| `accessibility` | Screen readers, without `native` |
| `hot-reload` | For [`rxui dev`](hot-reload.md), which turns it on itself |

## Limits

- [Windows support](design-0.3-windows.md) is experimental. Native mouse capture and Direct3D 12 still need desktop testing.
- Windows supports `rxui new` and `rxui bundle`. Hot reload, remote inspection and direct video imports are unavailable.
- System tray icons and notifications are still missing.
- On Linux, dialogs for files need the portal of the desktop or the program `zenity`.
