//! The tools and their results. Descriptions are short, because every session of an
//! agent carries them.
use super::Send;
use crate::{
    client::Failure,
    run::{self, Request},
    text,
};
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// Longest text of a result, about 7000 tokens.
const MAX_TEXT: usize = 20_000;
/// Seconds that an application gets to settle after input.
const SETTLE: f64 = 5.;

pub(super) const INSTRUCTIONS: &str = "Shows and drives running RXUI applications. An \
    application accepts this only if it is built with the `devtools` feature of rxui and \
    started with RXUI_DEVTOOLS=1; start it from a shell, then call `wait`. `app` (name or pid) \
    and `window` (number) choose one of several. Name an element as `button \"Save\"`, `\"Save\"`, \
    `#key` or by its id from `tree`, such as `e12`. Sizes and positions are logical pixels. \
    Input tools return once the application has settled.";

pub(super) type Call<'a> = Request<'a>;

pub(super) fn send(call: &Call<'_>) -> Result<(Value, Vec<u8>), Failure> {
    if call.name == "windows" {
        return run::windows(call.app).map(|reply| (reply, Vec::new()));
    }
    run::request(call)
}

struct Tool {
    name: &'static str,
    description: &'static str,
    properties: Value,
    required: &'static [&'static str],
    /// Only looks at the application.
    reads: bool,
}
static TOOLS: LazyLock<Vec<Tool>> = LazyLock::new(|| {
    let flag = |description: &str| json!({ "type": "boolean", "description": description });
    let string = |description: &str| json!({ "type": "string", "description": description });
    let number = |description: &str| json!({ "type": "number", "description": description });
    let pair = json!({
        "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2,
        "description": "Distance [x, y]; positive is right and down",
    });
    let element = || string("Such as `button \"Save\"`, `#key` or `e12`");
    let place = || string("Element, or position `x,y`");
    let measured = || flag("Report frame times of the motion");
    let values = || flag("Include text input values, never passwords");
    let tool = |name, description, properties, required, reads| Tool {
        name,
        description,
        properties,
        required,
        reads,
    };
    vec![
        tool(
            "windows",
            "List running applications and their windows.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "tree",
            "List elements with id, role, name, key, bounds and state.",
            json!({
                "element": string("List only what is inside it"),
                "all": flag("Include plain containers"),
                "values": values(),
            }),
            &[],
            true,
        ),
        tool(
            "inspect",
            "Show padding, border, margin, parents and problems of an element.",
            json!({ "element": element(), "values": values() }),
            &["element"],
            true,
        ),
        tool(
            "why",
            "Show where an element comes from, what gives its properties their values, why it has its size, and its last changes with causes.",
            json!({ "element": element() }),
            &["element"],
            true,
        ),
        tool(
            "values",
            "List values of the application: place, followers, how often set.",
            json!({ "name": string("Only those with this in their name, type or place") }),
            &[],
            true,
        ),
        tool(
            "updates",
            "Show recent frames with their causes and effects.",
            json!({ "seconds": number("Show the frames of the coming seconds instead") }),
            &[],
            true,
        ),
        tool(
            "problems",
            "List what cannot be reached or seen, and what costs too much.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "screenshot",
            "Draw the window or an element. One image pixel is one logical pixel.",
            json!({
                "element": element(),
                "full": flag("Use all display pixels, for fine detail"),
            }),
            &[],
            true,
        ),
        tool(
            "click",
            "Click an element.",
            json!({
                "element": place(),
                "button": { "enum": ["left", "middle", "right"] },
                "count": { "type": "integer", "minimum": 1, "maximum": 3 },
            }),
            &["element"],
            false,
        ),
        tool(
            "type",
            "Type text into the focused element.",
            json!({
                "text": { "type": "string" },
                "into": string("Click this element first"),
                "clear": flag("Replace the old value"),
            }),
            &["text"],
            false,
        ),
        tool(
            "key",
            "Press keys.",
            json!({ "keys": string("Such as `enter`, `primary+shift+p` or `ctrl+k ctrl+s`") }),
            &["keys"],
            false,
        ),
        tool(
            "scroll",
            "Scroll the area at an element, with either `by` or `to`.",
            json!({
                "element": element(),
                "by": pair,
                "to": {
                    "enum": ["top", "bottom", "left", "right", "element"],
                    "description": "`element`: until the element shows",
                },
                "seconds": number("Spread the motion"),
                "frames": measured(),
            }),
            &[],
            false,
        ),
        tool(
            "drag",
            "Drag with the left button, with either `by` or `to`.",
            json!({
                "element": place(),
                "by": pair,
                "to": place(),
                "seconds": number("Default 0.3"),
                "frames": measured(),
            }),
            &["element"],
            false,
        ),
        tool(
            "resize",
            "Resize the window.",
            json!({ "width": { "type": "number" }, "height": { "type": "number" } }),
            &["width", "height"],
            false,
        ),
        tool(
            "wait",
            "Wait until an application has started and settled.",
            json!({
                "seconds": number("Limit, default 5"),
                "tasks": flag("Wait for background tasks too"),
            }),
            &[],
            true,
        ),
        tool(
            "frames",
            "Show frame times.",
            json!({ "seconds": number("Measure this long instead of reading recent frames") }),
            &[],
            true,
        ),
    ]
});

impl Tool {
    fn schema(&self) -> Value {
        let mut properties = self.properties.clone();
        properties["app"] = json!({ "type": "string" });
        if self.name != "windows" {
            properties["window"] = json!({ "type": "integer" });
        }
        let mut schema = json!({
            "type": "object",
            "properties": properties,
            "additionalProperties": false,
        });
        if !self.required.is_empty() {
            schema["required"] = json!(self.required);
        }
        schema
    }
    /// The target and the arguments for the application, which checks their values.
    fn arguments(&self, args: &Map<String, Value>) -> Result<Arguments, String> {
        let mut args = args.clone();
        // Some clients write null for an argument they leave out.
        args.retain(|_, value| !value.is_null());
        if let Some(missing) = self.required.iter().find(|name| !args.contains_key(**name)) {
            return Err(format!("`{}` needs `{missing}`", self.name));
        }
        let schema = self.schema();
        let known = &schema["properties"];
        if let Some(unknown) = args.keys().find(|name| known.get(name).is_none()) {
            let known: Vec<_> = known.as_object().into_iter().flat_map(Map::keys).collect();
            let known: Vec<_> = known.iter().map(|name| name.as_str()).collect();
            return Err(format!(
                "`{}` has no argument {unknown:?}, only {}",
                self.name,
                known.join(", ")
            ));
        }
        let app = match args.shift_remove("app") {
            None => None,
            Some(Value::String(app)) => Some(app),
            // A pid.
            Some(Value::Number(app)) => Some(app.to_string()),
            Some(_) => return Err("`app` is a name or a pid".into()),
        };
        let window = match args.shift_remove("window") {
            None => None,
            Some(window) => Some(
                window
                    .as_u64()
                    .ok_or("`window` is a number from `windows`")?,
            ),
        };
        let full = match args.shift_remove("full") {
            None => false,
            Some(full) => full.as_bool().ok_or("`full` is true or false")?,
        };
        Ok(Arguments {
            app,
            window,
            full,
            rest: Value::Object(args),
        })
    }
}
struct Arguments {
    app: Option<String>,
    window: Option<u64>,
    full: bool,
    rest: Value,
}

pub(super) fn exists(name: &str) -> bool {
    TOOLS.iter().any(|tool| tool.name == name)
}
pub(super) fn list() -> Value {
    let tools = TOOLS.iter().map(|tool| {
        json!({
            "name": tool.name,
            "description": tool.description,
            "inputSchema": tool.schema(),
            "annotations": { "readOnlyHint": tool.reads },
        })
    });
    tools.collect()
}

/// Runs a tool. Its failures are results too, so that the agent sees them.
pub(super) fn call(send: &Send, name: &str, args: &Map<String, Value>) -> Value {
    match content(send, name, args) {
        Ok(content) => json!({ "content": content }),
        Err(message) => json!({ "content": [plain(&message)], "isError": true }),
    }
}
fn plain(text: &str) -> Value {
    json!({ "type": "text", "text": cut(text.trim_end()) })
}
fn content(send: &Send, name: &str, args: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let tool = TOOLS.iter().find(|tool| tool.name == name);
    let tool = tool.ok_or_else(|| format!("no tool {name:?}"))?;
    let Arguments {
        app,
        window,
        full,
        rest,
    } = tool.arguments(args)?;
    let request = |name, args, seconds| {
        send(&Request {
            app: app.as_deref(),
            window,
            name,
            args,
            seconds,
        })
    };
    let default = if name == "wait" { SETTLE } else { 0.3 };
    let seconds = rest["seconds"].as_f64().unwrap_or(default);
    let (reply, pixels) = request(name, &rest, seconds).map_err(|failure| explained(&failure))?;
    if name == "screenshot" {
        return image(&reply, &pixels, full).map_err(|failure| explained(&failure));
    }
    let mut out = match name {
        "tree" => tree(&reply),
        _ => reworded(&text::reply(name, &reply)),
    };
    if !tool.reads {
        // Otherwise nearly every call would need a second one.
        let wait = json!({ "seconds": SETTLE });
        out += &match request("wait", &wait, SETTLE) {
            Ok((reply, _)) => reworded(&text::reply("wait", &reply)),
            // The input itself has succeeded.
            Err(failure) => format!("afterwards: {}", explained(&failure)),
        };
    }
    Ok(vec![plain(&out)])
}
fn explained(failure: &Failure) -> String {
    reworded(&text::error(&failure.0))
}
/// Options of the command, as arguments of the tools.
fn reworded(text: &str) -> String {
    text.replace("choose one with --app:", "choose one with `app`:")
        .replace("--into-view`", "to: \"element\"`")
        .replace(
            "(--tasks waits for them)",
            "(`tasks` of `wait` waits for them)",
        )
}

/// The elements down to the level that fits, so that the agent sees where to look closer.
fn tree(elements: &Value) -> String {
    let full = text::reply("tree", elements);
    if full.len() <= MAX_TEXT {
        return if full.is_empty() {
            "no elements".into()
        } else {
            full
        };
    }
    let levels = elements.as_array().into_iter().flatten();
    let levels = levels.map(|element| element["depth"].as_u64().unwrap_or(0));
    let lines: Vec<_> = levels.zip(full.lines()).collect();
    let up_to = |level: u64| lines.iter().filter(move |(depth, _)| *depth <= level);
    let size = |level| up_to(level).map(|(_, line)| line.len() + 1).sum::<usize>();
    let deepest = lines.iter().map(|(depth, _)| *depth).max().unwrap_or(0);
    // Leaves room for the first line.
    let fits = |level: &u64| size(*level) <= MAX_TEXT - 200;
    let level = (0..=deepest).take_while(fits).last().unwrap_or(0);
    let mut out = format!(
        "cut: {} of {} elements, down to level {} of {}; `element` lists what is inside one\n",
        up_to(level).count(),
        lines.len(),
        level + 1,
        deepest + 1,
    );
    for (_, line) in up_to(level) {
        out += line;
        out.push('\n');
    }
    out
}
/// At most `MAX_TEXT` bytes of whole lines, and a note about the rest.
fn cut(text: &str) -> String {
    if text.len() <= MAX_TEXT {
        return text.into();
    }
    let start = &text[..text.floor_char_boundary(MAX_TEXT)];
    let start = start.rfind('\n').map_or(start, |end| &start[..end]);
    let rest = text[start.len()..].trim_start().lines().count();
    format!("{start}\ncut: {rest} more lines")
}

fn image(reply: &Value, pixels: &[u8], full: bool) -> Result<Vec<Value>, Failure> {
    let size = run::image_size(reply, pixels)?;
    let scale = reply["scale"].as_f64().unwrap_or(1.);
    let shrunk = (!full && (2. ..=8.).contains(&scale) && scale.fract() == 0.)
        .then(|| shrink(size, pixels, scale as usize));
    let (size, pixels) = match &shrunk {
        Some((size, pixels)) => (*size, pixels.as_slice()),
        None => (size, pixels),
    };
    let mut png = Vec::new();
    run::write_png(&mut png, size, pixels)
        .map_err(|error| Failure::new("io", format!("cannot encode the image: {error}")))?;
    let mut about = format!("{} by {} pixels", size[0], size[1]);
    if shrunk.is_none() && scale != 1. {
        about += &format!(", {scale} for each logical pixel");
    }
    Ok(vec![
        plain(&about),
        json!({ "type": "image", "data": base64(&png), "mimeType": "image/png" }),
    ])
}
/// Averages squares of pixels. An edge that does not fill a square averages what it has.
fn shrink([width, height]: [u32; 2], pixels: &[u8], by: usize) -> ([u32; 2], Vec<u8>) {
    let row = width as usize * 4;
    let columns = (width as usize).div_ceil(by);
    let mut out = Vec::with_capacity(pixels.len() / (by * by));
    for rows in pixels.chunks(row.max(1) * by) {
        let mut sums = vec![[0_u32; 5]; columns];
        for line in rows.chunks(row.max(1)) {
            for (sum, square) in sums.iter_mut().zip(line.chunks(4 * by)) {
                for pixel in square.as_chunks::<4>().0 {
                    for (total, part) in sum.iter_mut().zip(pixel) {
                        *total += u32::from(*part);
                    }
                    sum[4] += 1;
                }
            }
        }
        for [r, g, b, a, count] in sums {
            // An average of bytes is a byte.
            out.extend([r, g, b, a].map(|total| (total / count.max(1)) as u8));
        }
    }
    let by = by as u32;
    ([width.div_ceil(by), height.div_ceil(by)], out)
}
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let byte = |index: usize| u32::from(part.get(index).copied().unwrap_or(0));
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for index in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * index) & 63) as usize];
            out.push(if index <= part.len() {
                char::from(letter)
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_pads_the_last_bytes() {
        for (bytes, text) in [
            ("", ""),
            ("f", "Zg=="),
            ("do", "ZG8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(bytes.as_bytes()), text);
        }
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
    }
    #[test]
    fn a_smaller_image_averages_its_pixels() {
        let gray = |values: &[u8]| -> Vec<u8> {
            let pixels = values.iter().flat_map(|v| [*v, *v, *v, 255]);
            pixels.collect()
        };
        let (size, pixels) = shrink([3, 3], &gray(&[0, 10, 50, 20, 30, 70, 8, 10, 9]), 2);
        assert_eq!((size, pixels), ([2, 2], gray(&[15, 60, 9, 9])));
    }
    #[test]
    fn a_large_tree_is_cut_by_level_and_says_so() {
        let element = |depth: u64, id: usize| json!({ "id": format!("e{id}"), "role": "row", "depth": depth, "bounds": [0, 0, 9, 9] });
        let mut elements = vec![element(0, 0)];
        for table in 0..20 {
            elements.push(element(1, 1000 * (table + 1)));
            elements.extend((1..100).map(|row| element(2, 1000 * (table + 1) + row)));
        }
        let text = tree(&Value::Array(elements));
        assert!(
            text.starts_with("cut: 21 of 2001 elements, down to level 2 of 3;"),
            "{text}"
        );
        assert!(text.contains("e20000 ") && !text.contains("e20001 "));

        // One level that is too long on its own keeps its first lines.
        let flat: Value = (0..2000).map(|id| element(0, id)).collect();
        let text = cut(&tree(&flat));
        assert!(text.len() < MAX_TEXT + 100);
        assert!(text.ends_with(" more lines"), "{text}");
    }
    #[test]
    fn a_cut_keeps_whole_characters() {
        let text = cut(&"é".repeat(MAX_TEXT));
        assert!(text.contains("cut: "));
    }
}
