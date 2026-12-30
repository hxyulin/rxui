# Guide

This guide starts with a counter and ends with an application that has several windows. It needs Rust
1.98.1 or newer. The desktop examples target macOS and Linux.
[Windows support](design-0.3-windows.md) is experimental. Windows CI tests the libraries and packaging.
Test mouse capture and Direct3D 12 on your target desktop before shipping.

## The first program

The published CLI and library are at 0.3.0-rc.1. For the changes in 0.3.0-rc.2, use the
local checkout instructions below. To try the published version, create an application in a new directory.

```sh
cargo install rxui-cli --version 0.3.0-rc.1 --locked
rxui new counter
cd counter
cargo test
cargo run
```

Click More and Less. Close the window and run the application again to check its saved size.
The test in `src/main.rs` clicks the same buttons without opening a window.
The CLI pins the library to its own release candidate. In an existing application, use
`rxui = "=0.3.0-rc.1"` in `[dependencies]`. The requirement `"0.3"` selects stable releases only.

To work from a local RXUI checkout, run these commands from its root instead.

```sh
cargo install --locked --path crates/rxui-cli
rxui new ../counter --path crates/rxui
cd ../counter
cargo test
cargo run
```

`--path` points to `crates/rxui` inside the checkout and is relative to where you run `rxui new`.
The command creates missing parent directories. Choose a destination that does not exist yet.
The last directory becomes the package and executable name, so names such as `my-counter` work.
The generated `Cargo.toml` records an absolute path to RXUI. On a second machine, point that dependency
at its checkout. For an existing Cargo project, run `cargo add rxui --path /path/to/rxui/crates/rxui`.

Here is the same counter without the saved size and test.

```rust,no_run
use rxui::*;

#[derive(Default)]
struct Counter {
    count: Value<i32>,
}

impl View for Counter {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row()
            .padding(16.)
            .gap(12.)
            .align(Align::Center)
            .show(|ui| {
                ui.button("Less")
                    .on_click(|this, _| this.count.update(|n| *n -= 1));
                ui.text(|this, out| write!(out, "{}", this.count.get()));
                ui.button("More")
                    .on_click(|this, _| this.count.update(|n| *n += 1));
            });
    }
}

fn main() -> Result<(), AppError> {
    let window = WindowOptions::new("Counter").size([240., 80.]);
    App::new("org.example.counter").run_window(window, Counter::default())
}
```

- **The state is a struct.** `Counter` has a number that can change, so the number is in a `Value`.
- **`build` creates the elements. It runs once.** It does not run again when the number changes.
- **`ui.text` follows what its function reads.** When `count` changes, only this function runs again.
- **A listener changes the state.** It gets the struct as `this`.
- **`run_window` puts the struct into an `Entity`.** Use `App::run` when you need to create several windows or share an entity.

There is one mistake that everybody makes once. `ui.label(self.name.get())` reads the value while `build`
runs, so the label never changes. Write `ui.label(&self.name)` and pass the value itself. Debug builds log a
warning when they find such a label.

## Build a local release

Run `rxui bundle` from the application directory or one of its subdirectories. It builds the release
binary with Cargo and prints the path to the result. The binary target must have the package name.
The starter already sets the ID in `Cargo.toml` and passes it to `App::new`. When you choose an ID for your
own application, update both places. Changing the ID also changes where the application looks for saved windows.

```toml
[package.metadata.rxui]
id = "org.example.counter"
```

| Build on | Default output for `counter` |
| --- | --- |
| macOS | `target/release/bundle/counter.app`. Open it with Finder. It has an ad hoc signature for local use |
| Linux | `target/release/bundle/counter/` with `bin/counter` and `share/applications/org.example.counter.desktop`. Install both under the same prefix with its `bin` on the user's PATH |
| Windows | `target/release/counter.exe`. The starter hides the console in release builds |

Use `cargo build --release` if all you need is the binary. Keep `devtools` and `hot-reload` out of release builds.

## Package a desktop app

Commit the application's `Cargo.lock` and run `rxui bundle --archive` on each target system.
The command builds for the Rust host with `--locked`. It refuses builds that enable `devtools` or
`hot-reload` in `rxui-core`. It prints one path, for example
`target/x86_64-pc-windows-msvc/release/bundle/counter-0.1.0-x86_64-pc-windows-msvc.zip`.

| System | Archive | After extraction |
| --- | --- | --- |
| macOS | ZIP made by `ditto` | A locally signed `.app` |
| Windows | ZIP made by Windows `tar.exe` | The release `.exe` |
| Linux | `.tar.gz` made by `tar` | A directory with `bin` and `share/applications` |

To ship an icon and files loaded at runtime, add these optional entries to the existing section
in the application's `Cargo.toml`. Paths are relative to that file.

```toml
[package.metadata.rxui]
id = "org.example.counter"
icon = "art/app.png"
assets = "data"
```

Use a square PNG, ideally 1024 × 1024. macOS uses `iconutil` to make a bundle icon. Linux installs
a 256 px icon under `share/icons/hicolor` and names it in the desktop entry. On Windows, build with
MSVC and the Windows SDK. The resource compiler embeds the icon as resource 1.

`rxui bundle` copies the contents of `data` recursively. Choose a dedicated directory without symlinks
or private files. In a packaged app, `rxui::App::assets_dir()` locates these files relative to the
executable. For example, to read `data/help/start.txt` both during development and after installation:

```rust,no_run
let assets = rxui::App::assets_dir()
    .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data"));
let text = std::fs::read_to_string(assets.join("help/start.txt"))?;
# Ok::<(), std::io::Error>(())
```

Each build starts with a clean bundle. Rebuilding replaces the local application directory,
so keep source files and user data outside it. Move an older, unmarked bundle aside once
before rebuilding. Keep the executable and its assets together. Windows archives
with assets have a top-level application directory. Test the result on a clean machine.
On Linux, build on the oldest distribution you intend to support and check the runtime dependencies.
### Create an installer

Run `rxui bundle --installer` on the destination OS. The command uses the same locked release
and clean staging directory as `--archive`. It prints the resulting file path.

- On macOS, `hdiutil` creates a compressed DMG containing the app and a link to Applications.
  The signature is ad hoc. Sign and notarize separately for public distribution.
- On x86-64 and ARM64 Linux, `dpkg-deb` packages the files under `/usr`. Set the first
  `package.authors` entry to the maintainer's name and email. Set `package.metadata.rxui.deb_depends`
  to the Debian dependency string for your target distribution. The CLI does not infer dependencies.
- On x64 and ARM64 Windows, add WiX 5 to PATH. The MSI installs into Program Files for the machine.
  Set `package.metadata.rxui.msi_upgrade_code` to a GUID generated once for your app with
  `[guid]::NewGuid()` in PowerShell. Keep it stable between versions. Use a numeric package
  version such as `1.2.3`. The installer is unsigned.

The desktop workflow builds archives by default. To also produce installers, configure the metadata above
and check **Also build DMG, DEB and MSI packages** when starting the workflow manually.

### Build on GitHub Actions

Copy [the desktop workflow](../crates/rxui-cli/templates/desktop.yml) to
`.github/workflows/desktop.yml` in the application's repository. It expects the application package at
the repository root. Make sure every runner can fetch its dependencies. For an app created with
`rxui new --path`, replace the local dependency with a Git revision or published version and regenerate
`Cargo.lock` before committing it.

Run **Package desktop app** in Actions or push a `v*` tag. Each runner tests the application, installs a
pinned RXUI CLI, and uploads its native archive with a SHA-256 checksum. The filename uses the package
version from `Cargo.toml`. Download the artifacts from the workflow run. Publishing a release, signing
with a distribution identity and notarization remain separate steps.

## A list and an input

The next program keeps notes. A note has a title and a text:

```rust
use rxui::*;

struct Note {
    title: Value<String>,
    text: Value<String>,
}

struct Notes {
    notes: ListValue<Entity<Note>>,
    title: Value<String>, // of the next note
}

impl Notes {
    fn add(&mut self) {
        let title = self.title.take();
        if !title.is_empty() {
            self.notes.push(Entity::new(Note {
                title: Value::new(title),
                text: Value::default(),
            }));
        }
    }
}

impl View for Notes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(16.).gap(8.).show(|ui| {
            ui.row().gap(8.).show(|ui| {
                ui.text_input(&self.title)
                    .placeholder("New note")
                    .on_submit(|this, _| this.add())
                    .fill_width();
                ui.button("Add")
                    .bind_disabled(|this| this.title.with(String::is_empty))
                    .on_click(|this, _| this.add());
            });
            ui.list(&self.notes, 36., |ui| {
                ui.text(|_, note, out| note.read(|note| out.push(&note.title.get())));
            })
            .fill_height();
        });
    }
}
```

- **`ui.row()` and `ui.column()` place their children.** `fill_width()` takes the space that is left.
- **`ui.text_input` writes into its value.** No listener is necessary.
- **Most properties can follow a value.** `disabled(..)` takes a value, and `bind_disabled(..)` takes a function.
- **`ListValue` is a list that rows can follow.** The function of `ui.list` describes one row, and runs once
  for all rows. What belongs to a row comes as the argument `note`.
- **`ui.list` scrolls,** and only the visible rows have elements. So it can have a million rows.

## A window for each note

A note is an `Entity` with a state of its own. It becomes something that a window can show when it implements
`View`. This is the whole program:

```rust,no_run
use rxui::*;

struct Note {
    title: Value<String>,
    text: Value<String>,
    window: Option<WindowHandle>,
}

impl Note {
    fn new(title: &str) -> Entity<Self> {
        Entity::new(Self {
            title: Value::new(title.into()),
            text: Value::default(),
            window: None,
        })
    }
}

impl View for Note {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(16.).gap(8.).show(|ui| {
            ui.text_input(&self.title).placeholder("Title");
            ui.text_area(&self.text).placeholder("Text").fill_height();
        });
    }
}

struct Notes {
    notes: ListValue<Entity<Note>>,
    title: Value<String>,
}

impl Notes {
    fn new() -> Self {
        Self {
            notes: ListValue::from(vec![Note::new("Shopping"), Note::new("Ideas")]),
            title: Value::default(),
        }
    }
    fn add(&mut self) {
        let title = self.title.take();
        if !title.is_empty() {
            self.notes.push(Note::new(&title));
        }
    }
    fn open(note: &Entity<Note>, cx: &mut Cx<'_, Self>) {
        let (title, window) = note.read(|note| (note.title.clone(), note.window.clone()));
        match window {
            Some(window) if window.is_open() => window.focus(),
            _ => {
                let options = WindowOptions::new(&title).size([360., 280.]);
                let window = cx.open_window(options, note);
                note.update(|note, _| note.window = Some(window));
            }
        }
    }
}

impl View for Notes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_height().padding(16.).gap(8.).show(|ui| {
            ui.row().gap(8.).show(|ui| {
                ui.text_input(&self.title)
                    .placeholder("New note")
                    .on_submit(|this, _| this.add())
                    .fill_width();
                ui.button("Add")
                    .bind_disabled(|this| this.title.with(String::is_empty))
                    .on_click(|this, _| this.add());
            });
            ui.list(&self.notes, 36., |ui| {
                ui.row().fill_height().align(Align::Center).show(|ui| {
                    ui.text(|_, note, out| note.read(|note| out.push(&note.title.get())))
                        .fill_width();
                    ui.button("Open")
                        .on_click(|_, note, cx| Self::open(note, cx));
                });
            })
            .fill_height();
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.notes").run(|cx| {
        let notes = Entity::new(Notes::new());
        cx.open_window(WindowOptions::new("Notes").size([360., 480.]), &notes);
    })
}
```

- **`cx.open_window` works in every listener.** It returns a `WindowHandle`, which the note keeps. So a second click
  brings the open window to the front.
- **The title of the window is a value too.** The title bar, the input and the row in the list show the same
  `Value`. When the user types a new title, all three change.
- **A window keeps its view alive.** The application quits when its last window is closed.

This program is the example [`notes`](../crates/rxui/examples/notes.rs).

## A test

`TestUi` runs a view without a window, so a test needs no screen:

```rust,ignore
#[test]
fn a_note_can_be_added() {
    let mut t = TestUi::new(Notes::new(), [360., 480.]);
    t.click((Role::TextInput, "New note"));
    t.write("Plan");
    t.key(Key::Enter);
    t.find("Plan");
}
```

`find` fails if there is not exactly one such text, and lists the texts that are there.

## Where to go on

| Topic | Page |
| --- | --- |
| Values, computed values, and content that comes and goes | [State](state.md) |
| Files, long computations and messages from threads | [Tasks and threads](tasks.md) |
| Rows, columns, sizes and scrolling | [Layout](layout.md) |
| Selection, trees, tables and long lists | [Lists](lists.md) |
| Checkboxes, sliders, tabs, menus, and controls of your own | [Controls](controls.md) |
| Inputs, wrapping, several styles, fonts | [Text](text.md) |
| The pointer, keys, commands, popups, dialogs and dragging | [Interaction](interaction.md) |
| Themes, colors, icons and density | [Style](style.md) |
| Movement | [Animation](animation.md) |
| Charts and other drawings | [Drawing](drawing.md) |
| An editor for code, or a terminal | [An editor of your own](editors.md) |
| Rendering choices, pointer coordinates and background updates | [Custom content](custom-content.md) |
| Pictures, video and custom wgpu content | [Images and video](images.md), [viewport example](../crates/rxui/examples/viewport.rs) |
| Panels that the user can arrange | [Docking](docking.md) |
| Windows, closing, menus, files and the clipboard | [Application](application.md) |
| Screen readers | [Accessibility](accessibility.md) |
| Tests | [Testing](testing.md) |
| Edits in a running application | [Hot reload](hot-reload.md) |
| Why something looks as it does, or is slow | [Inspector](inspector.md) |
| Driving an application from a shell or an agent | [The `rxui` command](devtools-cli.md) |
| Browser canvas and experimental HTML controls | [Browsers](web.md) |
| A view inside of another program | [Embedding](embedding.md) |

The [examples](../crates/rxui/examples) are complete programs, and each has a test.
