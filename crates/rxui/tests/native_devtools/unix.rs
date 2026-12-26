//! Another process drives a window through the connection of the feature `devtools`.
//!
//! It opens windows for a few seconds, so it runs only with `RXUI_TEST_NATIVE_WINDOW=1`.
use rxui::*;
use serde_json::{Value as Json, json};
use std::{
    error::Error,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};

pub type Outcome<T> = Result<T, Box<dyn Error>>;

struct Form {
    name: Value<String>,
    saved: Value<u32>,
    rows: ListValue<u32>,
}
impl View for Form {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let column = ui.column().fill();
        column.background(theme::BACKGROUND).show(|ui| {
            ui.text_input(&self.name).accessibility_label("Name");
            ui.button("Save")
                .key("save")
                .on_click(|this, _| this.saved.update(|saved| *saved += 1));
            ui.text(|this, out| write!(out, "Saved {}: {}", this.saved.get(), this.name.get()))
                .key("result");
            ui.list(&self.rows, 20., |ui| {
                ui.text(|_, row, out| write!(out, "Line {}", **row));
            })
            .key("list")
            .fill_width()
            .height(80.);
        });
    }
}
fn application() -> Result<(), AppError> {
    // Nobody is left to stop a run that hangs.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(40));
        std::process::exit(1);
    });
    inspector::install();
    App::new("org.example.devtools-test").run(|cx| {
        let form = Form {
            name: Value::new(String::new()),
            saved: Value::new(0),
            rows: (0..50).collect(),
        };
        // Behind another window it would leave out the frames of the motion.
        let options = WindowOptions::new("Devtools test").size([420., 320.]);
        let options = options.position([40., 560.]).always_on_top(true);
        cx.open_window(options, &Entity::new(form));
    })
}

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn start(setting: &str) -> Outcome<(Running, PathBuf)> {
    let child = Command::new(std::env::current_exe()?)
        .env("RXUI_DEVTOOLS", setting)
        .spawn()?;
    let user = String::from_utf8(Command::new("id").arg("-u").output()?.stdout)?;
    let path = PathBuf::from(format!("/tmp/rxui-{}/{}.sock", user.trim(), child.id()));
    Ok((Running(child), path))
}
fn ask(socket: &Path, command: &str, args: Json) -> Outcome<(Json, Vec<u8>)> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    let request = json!({ "protocol": 2, "command": command, "args": args });
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    let reply: Json = serde_json::from_str(&line)?;
    let reply = reply.get("ok").cloned();
    let reply = reply.ok_or_else(|| format!("{command} failed: {line}"))?;
    let bytes = match command {
        "screenshot" => reply["bytes"].as_u64().unwrap_or(0),
        _ => 0,
    };
    let mut pixels = Vec::new();
    reader.take(bytes).read_to_end(&mut pixels)?;
    Ok((reply, pixels))
}
fn client() -> Outcome<()> {
    let (_app, socket) = start("1")?;
    let (_off, closed) = start("0")?;
    let until = Instant::now() + Duration::from_secs(20);
    while ask(&socket, "tree", json!({})).is_err() {
        assert!(Instant::now() < until, "the window never opened");
        std::thread::sleep(Duration::from_millis(50));
    }
    let run = |command: &str, args: Json| ask(&socket, command, args).map(|(ok, _)| ok);

    run(
        "type",
        json!({ "text": "Ada, née B", "into": "text-input Name" }),
    )?;
    run("click", json!({ "element": "button \"Save\"" }))?;
    // Clicks the button with the focus.
    run("key", json!({ "keys": "space" }))?;
    run("wait", json!({}))?;
    let result = run("inspect", json!({ "element": "#result" }))?;
    assert_eq!(result["name"], "Saved 2: Ada, née B");
    let input = run("inspect", json!({ "element": "text-input Name" }))?;
    assert!(input.get("value").is_none(), "{input}");
    let why = run("why", json!({ "element": "#result" }))?.to_string();
    assert!(
        why.contains("saved.set at") && why.contains("native_devtools/unix.rs"),
        "{why}"
    );

    let scrolled = run(
        "scroll",
        json!({ "element": "#list", "to": "bottom", "seconds": 0.3, "frames": true }),
    )?;
    let scroll = &scrolled["area"]["scroll"];
    assert_eq!(scroll["offset"], scroll["range"]);
    let frames = scrolled["frames"]["count"].as_u64();
    assert!(frames > Some(3), "{scrolled}");

    let picture = || -> Outcome<Vec<u8>> {
        let (shot, pixels) = ask(&socket, "screenshot", json!({}))?;
        let side = |name: &str| shot[name].as_u64().unwrap_or(0) as usize;
        assert_eq!(pixels.len(), side("width") * side("height") * 4);
        Ok(pixels)
    };
    let pixels = picture()?;
    assert!(pixels.chunks(4).any(|pixel| *pixel != pixels[..4]));

    // The inspector has a window of its own, which no command sees.
    let values = run("values", json!({}))?;
    run("key", json!({ "keys": "primary+shift+i" }))?;
    std::thread::sleep(Duration::from_millis(500));
    let windows = run("windows", json!({}))?;
    assert_eq!(windows["windows"].as_array().map(Vec::len), Some(1));
    assert_eq!(run("values", json!({}))?, values);
    let click = run("click", json!({ "element": "button \"Save\"" }));
    assert!(click.is_ok(), "{click:?}");
    run("key", json!({ "keys": "primary+shift+i" }))?;

    run("resize", json!({ "width": 500, "height": 360 }))?;
    let windows = run("windows", json!({}))?;
    assert_eq!(windows["windows"][0]["size"], json!([500., 360.]));

    // Built with the feature, but not asked to listen.
    assert!(!closed.exists());
    Ok(())
}

pub fn main() -> Outcome<()> {
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    // The application starts with the setting, as it would from a shell.
    match std::env::var_os("RXUI_DEVTOOLS") {
        Some(_) => Ok(application()?),
        None => client(),
    }
}
