//! Runs one command and prints its result.
use crate::{
    arguments::{self, Action, Arguments, Command},
    client::{self, App, Failure},
    text,
};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufWriter, Read, Write},
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};

/// For a list, which must not hang on one application that does.
const LIST: Duration = Duration::from_secs(2);

pub(crate) fn main() -> ExitCode {
    let arguments = std::env::args_os().skip(1);
    let arguments = arguments.map(|argument| argument.to_string_lossy().into_owned());
    let arguments = match arguments::parse(arguments) {
        Ok(arguments) => arguments,
        Err(message) => {
            eprintln!("rxui: {message}");
            return ExitCode::from(2);
        }
    };
    let result = match &arguments.action {
        Action::Help => return print(arguments::HELP.trim_end()),
        Action::Version => return print(concat!("rxui ", env!("CARGO_PKG_VERSION"))),
        Action::Windows => windows(arguments.app.as_deref()).map(|reply| ("windows", reply)),
        Action::Send(command) => send(&arguments, command).map(|reply| (command.name, reply)),
    };
    match result {
        Ok((_, reply)) if arguments.json => print(&reply.to_string()),
        Ok((name, reply)) => print(text::reply(name, &reply).trim_end()),
        Err(Failure(error)) => {
            if arguments.json {
                let _ = print(&json!({ "error": error }).to_string());
            } else {
                eprintln!("rxui: {}", text::error(&error));
            }
            ExitCode::FAILURE
        }
    }
}
/// A closed pipe, such as `| head`, is not worth a panic.
fn print(text: &str) -> ExitCode {
    match writeln!(io::stdout().lock(), "{text}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// What each running application says about itself.
fn windows(wanted: Option<&str>) -> Result<Value, Failure> {
    let mut list = Vec::new();
    for app in client::apps()? {
        let reply = client::send(&app, None, "windows", &json!({}), LIST);
        match reply {
            Ok(Some((reply, _))) if is_wanted(&app, &reply, wanted) => list.push(reply),
            Ok(_) => {}
            Err(Failure(error)) => list.push(json!({ "pid": app.pid, "error": error })),
        }
    }
    Ok(Value::Array(list))
}
fn is_wanted(app: &App, reply: &Value, wanted: Option<&str>) -> bool {
    wanted.is_none_or(|wanted| app.pid == wanted || reply["app"] == wanted)
}
/// The application with this name or process id, or the only one.
fn find(wanted: Option<&str>) -> Result<App, Failure> {
    let mut found = Vec::new();
    for app in client::apps()? {
        match client::send(&app, None, "windows", &json!({}), LIST) {
            Ok(Some((reply, _))) if is_wanted(&app, &reply, wanted) => {
                let name = reply["app"].as_str().unwrap_or("?");
                found.push((format!("{} ({name})", app.pid), app));
            }
            Ok(_) => {}
            // It may still answer the command itself.
            Err(_) if wanted.is_none_or(|wanted| wanted == app.pid) => {
                found.push((format!("{} (not responding)", app.pid), app));
            }
            Err(_) => {}
        }
    }
    if found.len() > 1 {
        let names: Vec<_> = found.into_iter().map(|(name, _)| name).collect();
        let message = format!(
            "several applications are running, choose one with --app: {}",
            names.join(", ")
        );
        return Err(Failure::new("ambiguous-app", message));
    }
    found.pop().map(|(_, app)| app).ok_or_else(|| {
        let message = match wanted {
            Some(wanted) => format!("no application {wanted:?} accepts commands"),
            None => "no application accepts commands; build one with the `devtools` feature of \
                     rxui and start it with RXUI_DEVTOOLS=1"
                .into(),
        };
        Failure::new("no-app", message)
    })
}

fn send(arguments: &Arguments, command: &Command) -> Result<Value, Failure> {
    let mut args = command.args.clone();
    if command.reads_text {
        let mut text = String::new();
        let read = io::stdin().read_to_string(&mut text);
        read.map_err(|error| Failure::new("io", format!("cannot read the text: {error}")))?;
        // The line end belongs to the shell command, such as `echo`.
        args["text"] = text.strip_suffix('\n').unwrap_or(&text).into();
    }
    let started = Instant::now();
    let limit = Duration::try_from_secs_f64(command.seconds).unwrap_or_default();
    let timeout = limit.saturating_add(Duration::from_secs(20));
    loop {
        let sent = find(arguments.app.as_deref()).and_then(|app| {
            let gone = || Failure::new("no-app", "the application has exited");
            client::send(&app, arguments.window, command.name, &args, timeout)?.ok_or_else(gone)
        });
        match sent {
            // An application that was just started has no window yet.
            Err(failure)
                if command.name == "wait"
                    && matches!(failure.code(), "no-app" | "no-window")
                    && started.elapsed() < limit =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(failure) => return Err(failure),
            Ok((mut reply, pixels)) => {
                if let Some(path) = &command.output {
                    let size = ["width", "height"].map(|side| reply[side].as_u64());
                    save(path, size, &pixels)?;
                    if let Some(reply) = reply.as_object_mut() {
                        reply.shift_remove("bytes");
                        reply.insert("file".into(), path.to_string_lossy().into());
                    }
                }
                return Ok(reply);
            }
        }
    }
}
fn save(path: &Path, size: [Option<u64>; 2], pixels: &[u8]) -> Result<(), Failure> {
    let side = |side: Option<u64>| side.and_then(|side| u32::try_from(side).ok());
    let [Some(width), Some(height)] = size.map(side) else {
        return Err(Failure::new(
            "protocol",
            "the application sent no image size",
        ));
    };
    if u64::from(width) * u64::from(height) * 4 != pixels.len() as u64 {
        return Err(Failure::new(
            "protocol",
            "the application sent an incomplete image",
        ));
    }
    let write = || -> Result<(), png::EncodingError> {
        let mut encoder = png::Encoder::new(BufWriter::new(File::create(path)?), width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(pixels)?;
        writer.finish()
    };
    write().map_err(|error| Failure::new("io", format!("cannot write {}: {error}", path.display())))
}
