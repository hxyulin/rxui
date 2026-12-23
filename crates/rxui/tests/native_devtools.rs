//! Desktop integration test: another process drives a window through the devtools socket.
//! Opens a window for a few seconds; run with `RXUI_TEST_NATIVE_WINDOW=1`.
#[cfg(not(unix))]
fn main() {}

#[cfg(unix)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os("RXUI_TEST_NATIVE_WINDOW").is_none() {
        return Ok(());
    }
    // The application starts with the setting, as it would from a shell.
    match std::env::var_os("RXUI_DEVTOOLS") {
        Some(_) => Ok(unix::application()?),
        None => unix::client(),
    }
}

#[cfg(unix)]
mod unix {
    use rxui::prelude::*;
    use serde_json::{Value, json};
    use std::{
        error::Error,
        io::{BufRead, BufReader, Read, Write},
        os::unix::net::UnixStream,
        path::{Path, PathBuf},
        process::{Child, Command},
        time::{Duration, Instant},
    };

    struct Form {
        name: String,
        saved: u32,
    }
    impl View for Form {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .fill_width()
                .fill_height()
                .background(ThemeColor::Background)
                .child(
                    text_input(self.name.clone())
                        .accessibility_label("Name")
                        .on_change(
                            cx.listener(|s, e: &TextChangeEvent, _| s.name.clone_from(&e.value)),
                        ),
                )
                .child(
                    button("Save")
                        .key("save")
                        .on_click(cx.listener(|s, _, _| s.saved += 1)),
                )
                .child(label(format!("Saved {}: {}", self.saved, self.name)).key("result"))
                .child(
                    column()
                        .key("list")
                        .height(80.)
                        .scroll_y()
                        .children((0..50).map(|i| label(format!("Line {i}")).key(i))),
                )
        }
    }
    pub fn application() -> Result<(), ApplicationError> {
        // Nobody is left to stop a run that hangs.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(40));
            std::process::exit(1);
        });
        Application::new().inspector().run(|cx| {
            let root = cx.new(|_| Form {
                name: String::new(),
                saved: 0,
            });
            cx.open_window(
                WindowOptions::new()
                    .title("RXUI — devtools test")
                    .size(420., 320.),
                root,
            )?;
            Ok(())
        })
    }

    struct Running(Child);
    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    fn start(setting: &str) -> Result<(Running, PathBuf), Box<dyn Error>> {
        let child = Command::new(std::env::current_exe()?)
            .env("RXUI_DEVTOOLS", setting)
            .spawn()?;
        let user = rustix::process::geteuid().as_raw();
        let path = PathBuf::from(format!("/tmp/rxui-{user}/{}.sock", child.id()));
        Ok((Running(child), path))
    }
    fn ask(socket: &Path, command: &str, args: Value) -> Result<(Value, Vec<u8>), Box<dyn Error>> {
        let mut stream = UnixStream::connect(socket)?;
        stream.set_read_timeout(Some(Duration::from_secs(20)))?;
        let request = json!({ "protocol": 1, "command": command, "args": args });
        stream.write_all(format!("{request}\n").as_bytes())?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let reply: Value = serde_json::from_str(&line)?;
        let reply = reply
            .get("ok")
            .cloned()
            .ok_or_else(|| format!("{command} failed: {line}"))?;
        let bytes = match command {
            "screenshot" => reply["bytes"].as_u64().unwrap_or(0),
            _ => 0,
        };
        let mut pixels = Vec::new();
        reader.take(bytes).read_to_end(&mut pixels)?;
        Ok((reply, pixels))
    }

    pub fn client() -> Result<(), Box<dyn Error>> {
        let (_app, socket) = start("1")?;
        let (_off, closed) = start("0")?;
        let until = Instant::now() + Duration::from_secs(20);
        while ask(&socket, "tree", json!({})).is_err() {
            assert!(Instant::now() < until, "the window never opened");
            std::thread::sleep(Duration::from_millis(50));
        }
        let run = |command: &str, args: Value| ask(&socket, command, args).map(|(ok, _)| ok);

        run(
            "type",
            json!({ "text": "Ada, née B", "into": "text-input Name" }),
        )?;
        run("click", json!({ "element": "button \"Save\"" }))?;
        // Activates the focused button.
        run("key", json!({ "keys": "space" }))?;
        run("wait", json!({}))?;
        let result = run("inspect", json!({ "element": "#result" }))?;
        assert_eq!(result["name"], "Saved 2: Ada, née B");
        let input = run("inspect", json!({ "element": "text-input Name" }))?;
        assert!(input.get("value").is_none(), "{input}");

        let scrolled = run(
            "scroll",
            json!({ "element": "#list", "to": "bottom", "seconds": 0.3, "frames": true }),
        )?;
        let scroll = &scrolled["area"]["scroll"];
        assert_eq!(scroll["offset"], scroll["range"]);
        let frames = scrolled["frames"]["count"].as_u64();
        assert!(frames > Some(3), "{scrolled}");

        let (shot, pixels) = ask(&socket, "screenshot", json!({}))?;
        let side = |name: &str| shot[name].as_u64().unwrap_or(0) as usize;
        assert_eq!(pixels.len(), side("width") * side("height") * 4);
        let (pixels, _) = pixels.as_chunks::<4>();
        assert!(pixels.iter().any(|pixel| *pixel != pixels[0]));

        // The panel gets keys only while it has the keyboard, and never typed text.
        run("key", json!({ "keys": "primary+shift+i" }))?;
        let key = run("key", json!({ "keys": "f6" }))?;
        assert_eq!(key["inspector"], false);
        let key = run("key", json!({ "keys": "down" }))?;
        assert_eq!(key["inspector"], true);
        let typed = run("type", json!({ "text": "lost" })).unwrap_err();
        assert!(typed.to_string().contains("inspector-focus"), "{typed}");
        run("type", json!({ "text": "!", "into": "text-input Name" }))?;
        let click = run("click", json!({ "element": "400,200" }))?;
        assert_eq!(click["inspector"], true);
        run("key", json!({ "keys": "primary+shift+i" }))?;
        let click = run("click", json!({ "element": "400,200" }))?;
        assert_eq!(click["inspector"], false);

        run("resize", json!({ "width": 500, "height": 360 }))?;
        let windows = run("windows", json!({}))?;
        assert_eq!(windows["windows"][0]["size"], json!([500., 360.]));

        // Built with the feature, but not asked to listen.
        assert!(!closed.exists());
        Ok(())
    }
}
