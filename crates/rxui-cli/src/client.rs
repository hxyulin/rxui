//! Finds applications and talks to them. docs/devtools-cli.md describes the protocol.
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::{fs::MetadataExt, net::UnixStream},
    path::{Path, PathBuf},
    time::Duration,
};

/// Applications with RXUI 0.2 speak 1.
const PROTOCOL: u32 = 2;
/// More than any window has, so that a wrong size cannot use up the memory.
const MAX_BYTES: u64 = 1 << 30;

/// Why a command failed, in the form of the application's own errors.
#[derive(Debug)]
pub(crate) struct Failure(pub(crate) Value);
impl Failure {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self(json!({ "code": code, "message": message.into() }))
    }
    pub(crate) fn code(&self) -> &str {
        self.0["code"].as_str().unwrap_or_default()
    }
}
/// The socket of one application.
#[derive(Clone, Debug)]
pub(crate) struct App {
    pub(crate) pid: String,
    path: PathBuf,
}

/// Sockets in the directory of this user, by process id. They may be dead.
pub(crate) fn apps() -> Result<Vec<App>, Failure> {
    let user = rustix::process::geteuid().as_raw();
    apps_in(Path::new(&format!("/tmp/rxui-{user}")), user)
}
fn apps_in(directory: &Path, user: u32) -> Result<Vec<App>, Failure> {
    let failure = |error: io::Error| {
        Failure::new(
            "io",
            format!("cannot read {}: {error}", directory.display()),
        )
    };
    let data = match fs::symlink_metadata(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        data => data.map_err(failure)?,
    };
    // Another user could answer from a directory of their own.
    if !data.is_dir() || data.uid() != user || data.mode() & 0o077 != 0 {
        let message = format!(
            "{} is not a private directory of yours",
            directory.display()
        );
        return Err(Failure::new("not-private", message));
    }
    let mut apps = Vec::new();
    for entry in fs::read_dir(directory).map_err(failure)?.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "sock")
            && let Some(pid) = path.file_stem()
        {
            let pid = pid.to_string_lossy().into_owned();
            apps.push(App { pid, path });
        }
    }
    apps.sort_by_key(|app| app.pid.parse::<u64>().unwrap_or(u64::MAX));
    Ok(apps)
}
/// Sends one command and returns its reply with the bytes after it. None if nothing
/// listens at the socket any more.
pub(crate) fn send(
    app: &App,
    window: Option<u64>,
    command: &str,
    args: &Value,
    timeout: Duration,
) -> Result<Option<(Value, Vec<u8>)>, Failure> {
    let stream = match UnixStream::connect(&app.path) {
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
            ) =>
        {
            return Ok(None);
        }
        stream => stream.map_err(|error| lost(&error))?,
    };
    exchange(stream, window, command, args, timeout).map(Some)
}
fn lost(error: &io::Error) -> Failure {
    let message = match error.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
            return Failure::new("not-responding", "the application does not respond");
        }
        _ => format!("lost the connection: {error}"),
    };
    Failure::new("io", message)
}
fn exchange(
    mut stream: UnixStream,
    window: Option<u64>,
    command: &str,
    args: &Value,
    timeout: Duration,
) -> Result<(Value, Vec<u8>), Failure> {
    let request = json!({
        "protocol": PROTOCOL,
        "window": window,
        "command": command,
        "args": args,
    });
    let work = || -> io::Result<(String, BufReader<UnixStream>)> {
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        stream.write_all(format!("{request}\n").as_bytes())?;
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        Ok((line, reader))
    };
    let (line, reader) = { work }().map_err(|error| lost(&error))?;
    if line.is_empty() {
        return Err(Failure::new(
            "closed",
            "the application closed the connection",
        ));
    }
    let malformed = || Failure::new("protocol", "the application sent a malformed reply");
    let mut reply: Value = serde_json::from_str(&line).map_err(|_| malformed())?;
    if let Some(error) = reply.get_mut("error") {
        return Err(Failure(error.take()));
    }
    let reply = reply.get_mut("ok").ok_or_else(malformed)?.take();
    let mut bytes = Vec::new();
    if let Some(count) = reply.get("bytes").and_then(Value::as_u64) {
        if count > MAX_BYTES {
            return Err(malformed());
        }
        let read = reader.take(count).read_to_end(&mut bytes);
        read.map_err(|error| lost(&error))?;
        if bytes.len() as u64 != count {
            return Err(malformed());
        }
    }
    Ok((reply, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

    fn answered(reply: &[u8]) -> Result<(Value, Vec<u8>), Failure> {
        let (client, mut server) = UnixStream::pair().unwrap();
        server.write_all(reply).unwrap();
        server.shutdown(std::net::Shutdown::Write).unwrap();
        exchange(client, None, "tree", &json!({}), Duration::from_secs(5))
    }
    #[test]
    fn replies_carry_bytes_and_malformed_ones_are_errors() {
        let (reply, bytes) = answered(b"{\"ok\":{\"bytes\":3}}\nabc").unwrap();
        assert_eq!(
            (reply["bytes"].as_u64(), &bytes[..]),
            (Some(3), &b"abc"[..])
        );
        for (reply, code) in [
            (&b"{\"error\":{\"code\":\"covered\"}}\n"[..], "covered"),
            (b"{\"ok\":{\"bytes\":4}}\nabc", "protocol"),
            (b"{\"ok\":{\"bytes\":99999999999}}\n", "protocol"),
            (b"hello\n", "protocol"),
            (b"[]\n", "protocol"),
            (b"", "closed"),
        ] {
            assert_eq!(answered(reply).unwrap_err().code(), code);
        }
    }
    #[test]
    fn a_directory_that_others_can_enter_is_refused() {
        let directory = std::env::temp_dir().join(format!("rxui-cli-{}", std::process::id()));
        let user = rustix::process::geteuid().as_raw();
        assert!(apps_in(&directory, user).unwrap().is_empty());
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&directory)
            .unwrap();
        fs::write(directory.join("12.sock"), "").unwrap();
        fs::write(directory.join("notes"), "").unwrap();
        let found = apps_in(&directory, user).unwrap();
        assert_eq!(found.iter().map(|app| &app.pid).collect::<Vec<_>>(), ["12"]);
        assert_eq!(
            apps_in(&directory, user + 1).unwrap_err().code(),
            "not-private"
        );
        fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(apps_in(&directory, user).unwrap_err().code(), "not-private");
        fs::remove_dir_all(&directory).unwrap();
    }
}
