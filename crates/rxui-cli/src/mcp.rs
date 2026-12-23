//! `rxui mcp`: the commands as tools of a Model Context Protocol server over standard
//! input and output. One JSON-RPC message is one line.
//!
//! It serves two forms of the protocol. In the current one every request names its
//! version. Older clients begin with `initialize`.
mod tools;

use crate::client::Failure;
use serde_json::{Map, Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    process::ExitCode,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};

/// The version whose requests carry their own version and capabilities.
const CURRENT: &str = "2026-07-28";
/// Versions that begin with `initialize`, newest first.
const WITH_HANDSHAKE: [&str; 2] = ["2025-11-25", "2025-06-18"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
/// Far more than the 64 KiB that an application accepts.
const MAX_LINE: usize = 1 << 20;
/// Time for running calls to finish after the client has closed standard input.
const GRACE: Duration = Duration::from_secs(2);

const PARSE: i32 = -32700;
const INVALID_REQUEST: i32 = -32600;
const UNKNOWN_METHOD: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;
const UNSUPPORTED_VERSION: i32 = -32022;

/// Sends one command to an application: its name, arguments and target.
type Send =
    dyn Fn(&tools::Call<'_>) -> Result<(Value, Vec<u8>), Failure> + std::marker::Send + Sync;

pub(crate) fn main() -> ExitCode {
    let served = serve(io::stdin().lock(), io::stdout(), Box::new(tools::send));
    if let Err(error) = served {
        eprintln!("rxui: cannot read standard input: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

struct Job {
    /// Tells calls apart, even if a client uses an id twice.
    number: u64,
    id: Value,
    current: bool,
    tool: String,
    args: Map<String, Value>,
}
/// Calls that have no answer yet, and the way out.
struct State<W> {
    open: Vec<(u64, Value)>,
    running: Option<u64>,
    output: W,
}
struct Server<W> {
    state: Mutex<State<W>>,
    /// One worker takes calls from here, because a click has to follow the typing that
    /// the client sent before it.
    jobs: Mutex<mpsc::Receiver<Job>>,
    send: Box<Send>,
}

fn serve<W: Write + std::marker::Send + 'static>(
    mut input: impl BufRead,
    output: W,
    send: Box<Send>,
) -> io::Result<()> {
    let (queue, jobs) = mpsc::channel();
    let server = Arc::new(Server {
        state: Mutex::new(State {
            open: Vec::new(),
            running: None,
            output,
        }),
        jobs: Mutex::new(jobs),
        send,
    });
    server.start_worker();
    let mut client = Client {
        server: Arc::clone(&server),
        queue,
        calls: 0,
        had_handshake: false,
    };
    let mut line = Vec::new();
    while let Some(fits) = read_line(&mut input, &mut line)? {
        if fits {
            client.message(&line);
        } else {
            let message = format!("a message has at most {MAX_LINE} bytes");
            server.state().error(None, INVALID_REQUEST, &message);
        }
    }
    let closed = Instant::now();
    while !server.state().open.is_empty() && closed.elapsed() < GRACE {
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}
/// None at the end. False if the line was too long; the rest of it is skipped.
fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<Option<bool>> {
    line.clear();
    let limit = MAX_LINE as u64 + 1;
    if input.by_ref().take(limit).read_until(b'\n', line)? == 0 {
        return Ok(None);
    }
    if line.len() <= MAX_LINE || line.ends_with(b"\n") {
        return Ok(Some(true));
    }
    loop {
        let part = input.fill_buf()?;
        let end = part.iter().position(|byte| *byte == b'\n');
        let (length, done) = (part.len(), end.is_some() || part.is_empty());
        input.consume(end.map_or(length, |end| end + 1));
        if done {
            return Ok(Some(false));
        }
    }
}

impl<W: Write> State<W> {
    fn write(&mut self, message: &Value) {
        // A client that no longer reads also closes standard input, which ends the server.
        let _ = writeln!(self.output, "{message}").and_then(|()| self.output.flush());
    }
    fn result(&mut self, id: &Value, current: bool, mut result: Value) {
        if current && let Some(result) = result.as_object_mut() {
            result.insert("resultType".into(), "complete".into());
            let server = json!({ "io.modelcontextprotocol/serverInfo": server_info() });
            result.insert("_meta".into(), server);
        }
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }
    /// Without an id if the message had none that could be read.
    fn error(&mut self, id: Option<&Value>, code: i32, message: &str) {
        self.error_with(id, json!({ "code": code, "message": message }));
    }
    fn error_with(&mut self, id: Option<&Value>, error: Value) {
        let mut message = json!({ "jsonrpc": "2.0" });
        if let Some(id) = id {
            message["id"] = id.clone();
        }
        message["error"] = error;
        self.write(&message);
    }
}
fn server_info() -> Value {
    json!({ "name": "rxui", "version": env!("CARGO_PKG_VERSION") })
}
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<W: Write + std::marker::Send + 'static> Server<W> {
    fn state(&self) -> MutexGuard<'_, State<W>> {
        locked(&self.state)
    }
    fn start_worker(self: &Arc<Self>) {
        let server = Arc::clone(self);
        std::thread::spawn(move || server.work());
    }
    /// Runs calls in order, until the client leaves or cancels the running one.
    fn work(&self) {
        loop {
            let Ok(job) = locked(&self.jobs).recv() else {
                return;
            };
            {
                let mut state = self.state();
                if !state.open.iter().any(|(number, _)| *number == job.number) {
                    continue;
                }
                state.running = Some(job.number);
            }
            let result = tools::call(&*self.send, &job.tool, &job.args);
            let mut state = self.state();
            if state.running != Some(job.number) {
                // Cancelled, and another worker has taken over.
                return;
            }
            state.running = None;
            state.open.retain(|(number, _)| *number != job.number);
            state.result(&job.id, job.current, result);
        }
    }
    /// The application finishes what it is doing, but nobody waits for it any more.
    fn cancel(self: &Arc<Self>, id: &Value) {
        let mut state = self.state();
        let Some(index) = state.open.iter().position(|(_, open)| open == id) else {
            return;
        };
        let (number, _) = state.open.remove(index);
        if state.running == Some(number) {
            state.running = None;
            self.start_worker();
        }
    }
}

struct Client<W> {
    server: Arc<Server<W>>,
    queue: mpsc::Sender<Job>,
    calls: u64,
    had_handshake: bool,
}
impl<W: Write + std::marker::Send + 'static> Client<W> {
    fn message(&mut self, line: &[u8]) {
        if line.trim_ascii().is_empty() {
            return;
        }
        let error = |id: Option<&Value>, code, message: &str| {
            self.server.state().error(id, code, message);
        };
        let message: Value = match serde_json::from_slice(line) {
            Ok(message) => message,
            Err(problem) => return error(None, PARSE, &format!("not valid JSON: {problem}")),
        };
        let Some(message) = message.as_object() else {
            return error(None, INVALID_REQUEST, "a message is one JSON object");
        };
        let id = message.get("id");
        let valid_id = id.filter(|id| id.is_string() || id.is_i64() || id.is_u64());
        let method = message.get("method").and_then(Value::as_str);
        let is_response = message.contains_key("result") || message.contains_key("error");
        if method.is_none() && is_response {
            return;
        }
        let version = message.get("jsonrpc").and_then(Value::as_str);
        let (Some(method), Some("2.0")) = (method, version) else {
            let message = "a message needs `jsonrpc` \"2.0\" and a `method`";
            return error(valid_id, INVALID_REQUEST, message);
        };
        let empty = Map::new();
        let params = match message.get("params") {
            None => Some(&empty),
            Some(params) => params.as_object(),
        };
        match (id, valid_id, params) {
            (None, _, params) => {
                if method == "notifications/cancelled"
                    && let Some(id) = params.and_then(|params| params.get("requestId"))
                {
                    self.server.cancel(id);
                }
            }
            (_, None, _) => error(None, INVALID_REQUEST, "an `id` is a string or an integer"),
            (_, id, None) => error(id, INVALID_PARAMS, "`params` is an object"),
            (_, Some(id), Some(params)) => {
                if let Err(problem) = self.request(id, method, params) {
                    self.server.state().error_with(Some(id), problem);
                }
            }
        }
    }
    fn request(
        &mut self,
        id: &Value,
        method: &str,
        params: &Map<String, Value>,
    ) -> Result<(), Value> {
        let invalid = |message: String| json!({ "code": INVALID_PARAMS, "message": message });
        let instructions = tools::INSTRUCTIONS;
        if method == "initialize" {
            self.had_handshake = true;
            let asked = params.get("protocolVersion").and_then(Value::as_str);
            let known = WITH_HANDSHAKE
                .into_iter()
                .find(|known| Some(*known) == asked);
            let result = json!({
                "protocolVersion": known.unwrap_or(WITH_HANDSHAKE[0]),
                "capabilities": { "tools": {} },
                "serverInfo": server_info(),
                "instructions": instructions,
            });
            self.server.state().result(id, false, result);
            return Ok(());
        }
        let meta = params.get("_meta").unwrap_or(&Value::Null);
        let current = match &meta[VERSION_KEY] {
            Value::Null if self.had_handshake => false,
            Value::Null if method == "ping" => false,
            Value::String(version) if version == CURRENT => {
                if !meta[CAPABILITIES_KEY].is_object() {
                    return Err(invalid(format!("`_meta` needs `{CAPABILITIES_KEY}`")));
                }
                true
            }
            Value::String(version) => {
                return Err(json!({
                    "code": UNSUPPORTED_VERSION,
                    "message": "Unsupported protocol version",
                    "data": { "supported": [CURRENT], "requested": version },
                }));
            }
            _ => {
                return Err(invalid(format!(
                    "`_meta` needs `{VERSION_KEY}` {CURRENT:?}; versions {} begin with \
                     `initialize`",
                    WITH_HANDSHAKE.join(" and ")
                )));
            }
        };
        let result = match method {
            "server/discover" if current => json!({
                "supportedVersions": [CURRENT],
                "capabilities": { "tools": {} },
                "instructions": instructions,
            }),
            "ping" if !current => json!({}),
            "tools/list" => json!({ "tools": tools::list() }),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str);
                let name =
                    name.ok_or_else(|| invalid("a call needs the `name` of a tool".into()))?;
                if !tools::exists(name) {
                    return Err(invalid(format!("Unknown tool: {name}")));
                }
                let args = match params.get("arguments") {
                    None => Map::new(),
                    Some(Value::Object(args)) => args.clone(),
                    Some(_) => return Err(invalid("`arguments` is an object".into())),
                };
                self.calls += 1;
                let number = self.calls;
                self.server.state().open.push((number, id.clone()));
                // The server holds the other end.
                let _ = self.queue.send(Job {
                    number,
                    id: id.clone(),
                    current,
                    tool: name.into(),
                    args,
                });
                return Ok(());
            }
            _ => {
                let message = format!("Method not found: {method}");
                return Err(json!({ "code": UNKNOWN_METHOD, "message": message }));
            }
        };
        let mut result = result;
        if current && let Some(result) = result.as_object_mut() {
            // They change only with the program.
            result.insert("ttlMs".into(), 3_600_000.into());
            result.insert("cacheScope".into(), "public".into());
        }
        self.server.state().result(id, current, result);
        Ok(())
    }
}

#[cfg(test)]
mod tests;
