//! Runs `rxui dev` on a small workspace, edits it, and reads what the views print.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]
#![allow(unused_crate_dependencies)]
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

const MAIN: &str = r#"
use app::{Root, State};
use rxui::prelude::*;
fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        let root = cx.new(|_| Root { state: State::new() });
        cx.open_window(WindowOptions::new().title("rxui dev test").size(300., 200.), root)?;
        Ok(())
    })
}
"#;
const LIBRARY: &str = r#"
use rxui::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};
static VIEWS: AtomicU32 = AtomicU32::new(0);
pub struct State {
    pub items: Vec<shapes::Item>,
}
impl State {
    pub fn new() -> Self {
        Self { items: vec![shapes::Item { size: std::process::id() }] }
    }
}
pub struct Root {
    pub state: State,
}
impl View for Root {
    fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let views = VIEWS.fetch_add(1, Ordering::Relaxed);
        let size = self.state.items[0].size;
        eprintln!("VIEW library one, {}, {views}, {size}", shapes::name());
        label("text")
    }
}
"#;
const SHAPES: &str = r#"
pub struct Item {
    pub size: u32,
}
pub fn name() -> &'static str {
    "shapes one"
}
"#;

struct Dev {
    child: Child,
    lines: Receiver<String>,
    directory: PathBuf,
}
impl Dev {
    fn start(directory: PathBuf) -> Self {
        let rxui = Path::new(env!("CARGO_MANIFEST_DIR")).with_file_name("rxui");
        let package = |name: &str, dependencies: &str| {
            format!(
                "[package]\nname = \"{name}\"\nedition = \"2024\"\n[dependencies]\n{dependencies}"
            )
        };
        let dependencies = format!(
            "shapes = {{ path = \"../shapes\" }}\nrxui = {{ path = {rxui:?}, features = [\"native\"] }}\n"
        );
        for (path, text) in [
            (
                "Cargo.toml",
                "[workspace]\nresolver = \"3\"\nmembers = [\"app\", \"shapes\"]\n".into(),
            ),
            ("app/Cargo.toml", package("app", &dependencies)),
            ("app/src/main.rs", MAIN.into()),
            ("app/src/lib.rs", LIBRARY.into()),
            ("shapes/Cargo.toml", package("shapes", "")),
            ("shapes/src/lib.rs", SHAPES.into()),
        ] {
            let path = directory.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_rxui"))
            .args(["dev", "-p", "app"])
            .current_dir(&directory)
            .env("CARGO_TARGET_DIR", directory.join("target"))
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, lines) = channel();
        let errors = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(errors).lines().map_while(Result::ok) {
                eprintln!("{line}");
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            lines,
            directory,
        }
    }
    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.directory.join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file} has no {from}");
        fs::write(path, text.replacen(from, to, 1)).unwrap();
    }
    /// The next line with this text.
    fn line(&self, text: &str) -> String {
        let end = Instant::now() + Duration::from_secs(600);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left);
            let line = line.unwrap_or_else(|_| panic!("`{text}` did not appear"));
            if line.contains(text) {
                return line;
            }
        }
    }
    /// How many views there were before this one, and the state, which starts as the
    /// number of the process.
    fn view(&self, text: &str) -> (u32, u32) {
        let line = self.line(text);
        let mut numbers = line.rsplit(", ").map(|number| number.parse().unwrap());
        let state = numbers.next().unwrap();
        (numbers.next().unwrap(), state)
    }
}
impl Drop for Dev {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "opens a window, and builds rxui for some minutes the first time"]
fn edits_apply_to_the_running_application() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rxui-dev");
    let dev = Dev::start(directory);
    dev.line("rxui: running");
    let (_, state) = dev.view("VIEW library one, shapes one");

    let (library, shapes) = ("app/src/lib.rs", "shapes/src/lib.rs");
    dev.edit(library, "library one", "library two");
    let (first, now) = dev.view("VIEW library two, shapes one");
    assert_eq!(now, state);
    dev.edit(shapes, "shapes one", "shapes two");
    let (second, now) = dev.view("VIEW library two, shapes two");
    assert_eq!(now, state);
    assert!(second > first, "the static starts again");

    dev.edit(library, "let views =", "let views = nonsense +");
    dev.line("cannot find value `nonsense`");
    dev.edit(library, "nonsense + ", "");
    dev.edit(library, "library two", "library three");
    assert_eq!(dev.view("VIEW library three").1, state);

    // Items from before the edit are smaller than the new code expects.
    dev.edit(
        shapes,
        "pub size: u32,",
        "pub size: u32,\n    pub more: u64,",
    );
    dev.edit(
        library,
        "std::process::id() }",
        "std::process::id(), more: 1 }",
    );
    dev.line("rxui: restarting: the fields of `shapes::Item` changed");
    assert_ne!(dev.view("VIEW library three, shapes two").1, state);

    dev.edit("app/src/main.rs", "rxui dev test", "rxui dev");
    dev.line("rxui: restarting: `app::main::{closure#0}` only runs at the start");
}
