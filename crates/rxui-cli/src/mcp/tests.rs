use super::*;
use std::{
    io::{BufReader, PipeReader, PipeWriter},
    thread::JoinHandle,
};

/// A client at one end of the server, with an application that a closure plays.
struct Session {
    input: Option<PipeWriter>,
    output: BufReader<PipeReader>,
    server: Option<JoinHandle<io::Result<()>>>,
}
impl Session {
    fn new(
        app: impl Fn(&tools::Call<'_>) -> Result<Value, Failure> + std::marker::Send + Sync + 'static,
    ) -> Self {
        Self::with_pixels(move |call| app(call).map(|reply| (reply, Vec::new())))
    }
    fn with_pixels(
        app: impl Fn(&tools::Call<'_>) -> Result<(Value, Vec<u8>), Failure>
        + std::marker::Send
        + Sync
        + 'static,
    ) -> Self {
        let (from_client, input) = io::pipe().unwrap();
        let (output, to_client) = io::pipe().unwrap();
        let server = std::thread::spawn(move || {
            serve(BufReader::new(from_client), to_client, Box::new(app))
        });
        Self {
            input: Some(input),
            output: BufReader::new(output),
            server: Some(server),
        }
    }
    fn write(&mut self, line: &str) {
        writeln!(self.input.as_mut().unwrap(), "{line}").unwrap();
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn request(&mut self, id: impl Into<Value>, method: &str, mut params: Value) {
        params["_meta"] = json!({ VERSION_KEY: CURRENT, CAPABILITIES_KEY: {} });
        let id = id.into();
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write(&request.to_string());
    }
    fn call(&mut self, tool: &str, args: Value) -> Value {
        let params = json!({ "name": tool, "arguments": args });
        self.request(tool, "tools/call", params);
        let reply = self.read();
        assert_eq!(reply["id"], tool);
        reply["result"].clone()
    }
    /// Closes standard input and returns what is left of the output.
    fn close(mut self) -> String {
        self.input = None;
        self.server.take().unwrap().join().unwrap().unwrap();
        let mut rest = String::new();
        self.output.read_to_string(&mut rest).unwrap();
        rest
    }
}
fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}
fn silent() -> Session {
    Session::new(|_| Err(Failure::new("no-app", "no application")))
}
fn settled() -> Value {
    json!({ "seconds": 0.1, "running_tasks": 0, "endless_animations": [] })
}

#[test]
fn a_current_client_needs_no_handshake() {
    let mut session = silent();
    session.request(1, "server/discover", json!({}));
    let reply = session.read();
    let result = &reply["result"];
    assert_eq!(reply["id"], 1);
    assert_eq!(result["supportedVersions"], json!([CURRENT]));
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["capabilities"], json!({ "tools": {} }));
    session.request("two", "tools/list", json!({}));
    let reply = session.read();
    assert_eq!(reply["id"], "two");
    assert!(reply["result"]["ttlMs"].is_u64());
    for tool in reply["result"]["tools"].as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
    // The list is in the context of every session.
    assert!(reply["result"]["tools"].to_string().len() < 7000);
    assert_eq!(session.close(), "");
}
#[test]
fn an_older_client_begins_with_a_handshake() {
    let mut session = silent();
    session.write(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    assert_eq!(session.read()["error"]["code"], INVALID_PARAMS);
    for (asked, answered) in [
        ("2025-06-18", "2025-06-18"),
        ("2024-01-01", WITH_HANDSHAKE[0]),
    ] {
        session.write(
            &json!({
                "jsonrpc": "2.0", "id": 2, "method": "initialize",
                "params": { "protocolVersion": asked, "capabilities": {} },
            })
            .to_string(),
        );
        assert_eq!(session.read()["result"]["protocolVersion"], answered);
    }
    session.write(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    session.write(r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#);
    assert_eq!(
        session.read(),
        json!({ "jsonrpc": "2.0", "id": 3, "result": {} })
    );
    session.write(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"tree"}}"#);
    let result = &session.read()["result"];
    assert_eq!(result["isError"], true);
    assert!(result.get("resultType").is_none());
}
#[test]
fn malformed_messages_get_errors_and_do_not_end_the_session() {
    let mut session = silent();
    let long = format!("\"{}\"", "x".repeat(3 * MAX_LINE));
    let deep = "[".repeat(100_000);
    let meta = |version: &str| {
        format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"tools/list","params":{{"_meta":{{"{VERSION_KEY}":{version}}}}}}}"#
        )
    };
    for (line, code, id) in [
        ("{", PARSE, None),
        (&deep, PARSE, None),
        (&long, INVALID_REQUEST, None),
        ("[]", INVALID_REQUEST, None),
        ("{}", INVALID_REQUEST, None),
        (r#"{"id":5,"method":"ping"}"#, INVALID_REQUEST, Some(5)),
        (r#"{"jsonrpc":"2.0","id":5}"#, INVALID_REQUEST, Some(5)),
        (
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            INVALID_REQUEST,
            None,
        ),
        (
            r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#,
            INVALID_REQUEST,
            None,
        ),
        (
            r#"{"jsonrpc":"2.0","id":6,"method":"ping","params":[]}"#,
            INVALID_PARAMS,
            Some(6),
        ),
        (&meta("\"2026-07-28\""), INVALID_PARAMS, Some(7)),
        (&meta("3"), INVALID_PARAMS, Some(7)),
        (&meta("\"1900-01-01\""), UNSUPPORTED_VERSION, Some(7)),
    ] {
        session.write(line);
        let reply = session.read();
        let line = &line[..line.len().min(80)];
        assert_eq!(reply["error"]["code"], code, "{line}");
        assert_eq!(reply.get("id").and_then(Value::as_i64), id, "{line}");
    }
    // Neither of these gets an answer.
    session.write("");
    session.write(r#"{"jsonrpc":"2.0","id":9,"result":{}}"#);
    session.write(r#"{"jsonrpc":"2.0","method":"notifications/unknown"}"#);
    session.write(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":[]}"#);

    session.request(1, "resources/list", json!({}));
    assert_eq!(session.read()["error"]["code"], UNKNOWN_METHOD);
    session.request(2, "tools/call", json!({ "name": "explode" }));
    assert_eq!(session.read()["error"]["code"], INVALID_PARAMS);
    session.request(3, "tools/call", json!({ "name": "tree", "arguments": 4 }));
    assert_eq!(session.read()["error"]["code"], INVALID_PARAMS);
    assert_eq!(session.close(), "");
}
#[test]
fn wrong_arguments_are_explained_to_the_agent() {
    let mut session = silent();
    for (tool, args, words) in [
        ("click", json!({}), "`click` needs `element`"),
        (
            "click",
            json!({ "element": "e1", "x": 1 }),
            "no argument \"x\", only element",
        ),
        ("windows", json!({ "window": 1 }), "no argument \"window\""),
        ("tree", json!({ "window": "main" }), "`window` is a number"),
        ("tree", json!({ "app": [] }), "`app` is a name"),
    ] {
        let result = session.call(tool, args);
        assert_eq!(result["isError"], true);
        assert!(text(&result).contains(words), "{result}");
    }
}
#[test]
fn input_waits_until_the_application_has_settled() {
    let mut session = Session::new(|call| {
        assert_eq!((call.app, call.window), (Some("12"), Some(2)));
        match call.name {
            "key" => {
                assert_eq!(call.args, &json!({ "keys": "enter" }));
                Ok(json!({}))
            }
            "wait" => Ok(settled()),
            name => panic!("{name}"),
        }
    });
    let args = json!({ "keys": "enter", "app": 12, "window": 2, "ignored": null });
    let result = session.call("key", args);
    assert_eq!(text(&result), "pressed\nsettled after 0.1 s");
    assert!(result.get("isError").is_none());
}
#[test]
fn input_that_closes_the_application_has_succeeded() {
    let mut session = Session::new(|call| match call.name {
        "key" => Ok(json!({})),
        _ => Err(Failure::new("no-app", "no application accepts commands")),
    });
    let result = session.call("key", json!({ "keys": "primary+q" }));
    assert!(result.get("isError").is_none());
    assert_eq!(
        text(&result),
        "pressed\nafterwards: no application accepts commands"
    );
}
#[test]
fn an_ambiguous_element_lists_its_matches() {
    let mut session = Session::new(|_| {
        let matches = [("e4", "Save"), ("e9", "Save as")].map(
            |(id, name)| json!({ "id": id, "role": "button", "name": name, "bounds": [1, 2, 3, 4] }),
        );
        Err(Failure(json!({
            "code": "ambiguous", "message": "2 elements match button", "matches": matches,
        })))
    });
    let result = session.call("click", json!({ "element": "button" }));
    assert_eq!(result["isError"], true);
    assert_eq!(
        text(&result),
        "2 elements match button\n  e4 button \"Save\" 3x4 at 1,2\n  e9 button \"Save as\" 3x4 at 1,2"
    );
}
#[test]
fn a_screenshot_has_one_pixel_for_each_logical_pixel() {
    let mut session = Session::with_pixels(|_| {
        let reply = json!({ "width": 4, "height": 2, "scale": 2.0, "bytes": 32 });
        Ok((reply, vec![200; 32]))
    });
    for (full, size) in [(false, [2, 1]), (true, [4, 2])] {
        let result = session.call("screenshot", json!({ "full": full }));
        let about = format!("{} by {} pixels", size[0], size[1]);
        assert!(text(&result).starts_with(&about), "{result}");
        let image = &result["content"][1];
        assert_eq!(
            (&image["type"], &image["mimeType"]),
            (&json!("image"), &json!("image/png"))
        );
        // The first bytes of every PNG file.
        assert!(image["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    }
    let mut session = Session::new(|_| Ok(json!({ "width": 4, "height": 2, "scale": 2.0 })));
    assert_eq!(session.call("screenshot", json!({}))["isError"], true);
}
#[test]
fn calls_run_in_order_and_a_cancelled_one_does_not_hold_the_next() {
    let (release, held) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let (started, starts) = mpsc::channel();
    let mut session = Session::new(move |call| {
        if call.name == "wait" {
            started.send(()).unwrap();
            let _ = locked(&held).recv();
        }
        Ok(json!([]))
    });
    session.request(1, "tools/call", json!({ "name": "wait" }));
    session.request(2, "tools/call", json!({ "name": "problems" }));
    session.request(3, "tools/call", json!({ "name": "windows" }));
    // Other requests do not wait for the call.
    session.request(4, "tools/list", json!({}));
    assert_eq!(session.read()["id"], 4);
    starts.recv().unwrap();
    for id in [2, 1] {
        session.write(
            &json!({
                "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": id },
            })
            .to_string(),
        );
    }
    assert_eq!(session.read()["id"], 3);
    drop(release);
    assert_eq!(session.close(), "");
}
