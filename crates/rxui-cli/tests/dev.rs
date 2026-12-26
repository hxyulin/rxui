//! Runs `rxui dev` on a small workspace, edits it, and reads what the views print.
#![cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
))]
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
use rxui::{App, AppError, WindowOptions};
fn main() -> Result<(), AppError> {
    App::new("rxui.dev.test").run(|cx| {
        // Nobody sees the window.
        let options = WindowOptions::new("rxui dev test").size([300., 200.]).frame(false);
        cx.open_window(options.position([-20000., -20000.]), &Root::new(State::new()));
    })
}
"#;
const LIBRARY: &str = r#"
use rxui::{Entity, Sender, Ui, Value, View};
use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicU32, Ordering},
};
static VIEWS: AtomicU32 = AtomicU32::new(0);
static STARTS: AtomicU32 = AtomicU32::new(0);
// Runs when the program is loaded, and must not run again with a patch.
#[used]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_os = "macos"), unsafe(link_section = ".init_array"))]
static START: extern "C" fn() = start;
extern "C" fn start() {
    STARTS.fetch_add(1, Ordering::Relaxed);
}
thread_local! {
    static LOCAL: Cell<u32> = const { Cell::new(0) };
    static LAZY: RefCell<Vec<String>> = RefCell::new(Vec::new());
}
/// One more with each call.
fn next(cell: &Cell<u32>) -> u32 {
    cell.set(cell.get() + 1);
    cell.get()
}
fn lazy() -> usize {
    LAZY.with_borrow_mut(|list| {
        list.push("more".into());
        list.len()
    })
}
fn fail(text: &str) {
    panic!("caught {text}");
}
fn caught() -> String {
    let result = std::panic::catch_unwind(|| fail("one"));
    *result.unwrap_err().downcast::<String>().unwrap()
}
// new thread-local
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
    times: Value<u32>,
    more: Entity<More>,
}
impl Root {
    pub fn new(state: State) -> Entity<Self> {
        Entity::new_with(|setup| {
            let times = Value::new(0);
            setup.on_change(&times, |_, times, _| eprintln!("HANDLER one {times}"));
            tick(setup.sender(|this: &mut Self, (), _| this.times.update(|times| *times += 1)));
            Self { state, times, more: Entity::new(More) }
        })
    }
}
/// Sends a message ten times in a second.
fn tick(sender: Sender<()>) {
    std::thread::spawn(move || {
        while sender.send(()).is_ok() {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
}
pub struct More;
impl View for More {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.label("more");
        // new handler
        ui.keep("other", || {
            Entity::new_with(|setup| {
                tick(setup.sender(|_, (), _| eprintln!("INNER one")));
                Other
            })
        });
    }
}
struct Other;
// new view
impl View for Root {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let views = VIEWS.fetch_add(1, Ordering::Relaxed);
        let size = self.state.items[0].size;
        let new = 0; // new value
        let used = shapes::USED.fetch_add(1, Ordering::Relaxed) + 1;
        let starts = STARTS.load(Ordering::Relaxed);
        eprintln!("CODE {}, {}, {starts} starts", shapes::twice(4), caught());
        eprintln!("VALUES {}, {}, {used}, {new}", LOCAL.with(next), lazy());
        eprintln!("VIEW library one, {}, {views}, {size}", shapes::name());
        ui.label("text");
        ui.view(&self.more);
        // more elements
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
pub static USED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn twice<T: Copy + std::ops::Add<Output = T>>(value: T) -> T {
    value + value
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
        let dependencies =
            format!("shapes = {{ path = \"../shapes\" }}\nrxui = {{ path = {rxui:?} }}\n");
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
            assert!(!line.contains("rxui: the application ended"), "{line}");
        }
    }
    /// A thread-local, one with a destructor, a static of another crate, and what the test
    /// adds. All of them count the views.
    fn values(&self) -> [u32; 4] {
        let line = self.line("VALUES ");
        let numbers = line.trim_start_matches("VALUES ").split(", ");
        let numbers: Vec<_> = numbers.map(|number| number.parse().unwrap()).collect();
        numbers.try_into().unwrap()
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
#[ignore = "needs a window system, and builds rxui for some minutes the first time"]
fn edits_apply_to_the_running_application() {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("rxui-dev");
    let dev = Dev::start(directory);
    dev.line("rxui: running");
    dev.line("CODE 8, caught one, 1 starts");
    let before = dev.values();
    let (_, state) = dev.view("VIEW library one, shapes one");

    let (library, shapes) = ("app/src/lib.rs", "shapes/src/lib.rs");
    dev.edit(library, "library one", "library two");
    let after = dev.values();
    let more = before.iter().zip(&after).take(3);
    assert!(
        more.clone().all(|(before, after)| before < after),
        "{after:?}"
    );
    let (first, now) = dev.view("VIEW library two, shapes one");
    assert_eq!(now, state);
    dev.edit(shapes, "shapes one", "shapes two");
    let (second, now) = dev.view("VIEW library two, shapes two");
    assert_eq!(now, state);
    assert!(second > first, "the static starts again");

    // Generic code, and a panic in new code that new code catches.
    dev.edit(library, "fail(\"one\")", "fail(\"two\")");
    dev.line("CODE 8, caught two, 1 starts");
    dev.edit(shapes, "value + value", "value + value + value");
    dev.line("CODE 12, caught two, 1 starts");
    dev.values();

    // A thread-local that comes with a patch, and that the next ones use.
    dev.edit(
        library,
        "// new thread-local",
        "thread_local! {
            static OTHER: Cell<u64> = const { Cell::new(7) };
            static NEW: Cell<u32> = const { Cell::new(100) };
        }",
    );
    dev.edit(
        library,
        "let new = 0;",
        "OTHER.set(1); let new = NEW.with(next);",
    );
    let mut last = dev.values();
    while last[3] == 0 {
        // The view did not have the second edit yet.
        last = dev.values();
    }
    assert_eq!(last[3], 101);
    for name in ["three", "four", "five"] {
        dev.edit(library, "fail(\"", &format!("fail(\"{name} "));
        dev.line(&format!("CODE 12, caught {name} "));
        let now = dev.values();
        assert!(
            last.iter().zip(&now).all(|(last, now)| last < now),
            "{last:?} {now:?}"
        );
        last = now;
    }

    // Handlers that `main` made, and those that a view keeps.
    dev.edit(library, "HANDLER one", "HANDLER two");
    dev.line("HANDLER two");
    dev.edit(library, "INNER one", "INNER two");
    dev.line("INNER two");
    // A closure before it takes its number, so the entity keeps the old one.
    dev.edit(library, "// new handler", "let _ = [1].map(|one| one + 1);");
    dev.line("entities from before this edit keep the old handlers of");
    dev.line("INNER two");
    // An entity that new code makes has the new handler, also after the next edit.
    dev.edit(library, "ui.keep(\"other\"", "ui.keep(\"another\"");
    dev.line("rxui: reloaded");
    dev.edit(library, "INNER two", "INNER three");
    dev.line("INNER three");

    // A view that comes with a patch, and an edit of it.
    dev.edit(
        library,
        "// new view",
        "struct New(u64);
        impl View for New {
            fn build(&self, ui: &mut Ui<'_, Self>) {
                eprintln!(\"NEW one {}\", self.0);
                ui.label(\"new\");
            }
        }",
    );
    dev.edit(
        library,
        "// more elements",
        "let new = ui.keep(\"new\", || Entity::new(New(7)));
        ui.view(&new);",
    );
    dev.line("NEW one 7");
    dev.edit(library, "NEW one", "NEW two");
    dev.line("NEW two 7");
    dev.edit(library, "ui.label(\"new\")", "panic!(\"on purpose\")");
    dev.line("1 of the views and parts panicked");
    dev.edit(library, "panic!(\"on purpose\")", "ui.label(\"new\")");
    dev.line("NEW two 7");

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
    // The old application goes on until the new one is built.
    dev.line("rxui: running");
    assert_ne!(dev.view("VIEW library three, shapes two").1, state);

    dev.edit("app/src/main.rs", "rxui dev test", "rxui dev");
    dev.line("rxui: restarting: `app::main::{closure#0}` only runs at the start");
}
