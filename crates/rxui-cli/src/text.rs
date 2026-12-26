//! Replies as short text. Everything that an application chose, such as a name, is
//! quoted, so it cannot send control characters to the terminal.
use serde_json::Value;
use std::fmt::Write;

/// Longest name or value in a line.
const SHORT: usize = 80;

pub(crate) fn reply(command: &str, reply: &Value) -> String {
    let mut out = String::new();
    // Writing to a string does not fail.
    let _ = match command {
        "windows" => windows(&mut out, reply),
        "tree" => tree(&mut out, reply),
        "inspect" => inspect(&mut out, reply),
        "why" => why(&mut out, reply),
        "values" => values(&mut out, reply),
        "updates" => updates(&mut out, reply),
        "problems" => problems(&mut out, reply),
        "screenshot" => writeln!(
            out,
            "{}: {} by {} pixels, scale {}",
            text(reply, "file"),
            reply["width"],
            reply["height"],
            reply["scale"]
        ),
        "click" => pointer(&mut out, "clicked", reply),
        "type" => writeln!(out, "typed {} characters", reply["characters"]),
        "key" => writeln!(out, "pressed"),
        "scroll" => scroll(&mut out, reply),
        "drag" => pointer(&mut out, "dragged", reply),
        "resize" => writeln!(out, "the window is {}", size(&reply["size"])),
        "wait" => wait(&mut out, reply),
        "frames" => frames(&mut out, reply),
        _ => writeln!(out, "{reply}"),
    };
    if command != "frames" && !reply["frames"].is_null() {
        let _ = frames(&mut out, &reply["frames"]);
    }
    out
}
pub(crate) fn error(error: &Value) -> String {
    let mut out = text(error, "message").to_owned();
    for element in items(&error["matches"]) {
        let _ = write!(out, "\n  {}", line(element));
    }
    out
}

type Written = std::fmt::Result;

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or("?")
}
fn items(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn number(value: &Value) -> String {
    let number = value.as_f64().unwrap_or(0.);
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}
fn position(value: &Value) -> String {
    format!("{},{}", number(&value[0]), number(&value[1]))
}
fn size(value: &Value) -> String {
    format!("{}x{}", number(&value[0]), number(&value[1]))
}
fn quoted(value: &str) -> String {
    if value.chars().count() > SHORT {
        let short: String = value.chars().take(SHORT).collect();
        format!("{short:?}...")
    } else {
        format!("{value:?}")
    }
}
/// `e12 button "Save" #save 80x28 at 12,40, focused`
fn line(element: &Value) -> String {
    let mut out = format!("{} {}", text(element, "id"), text(element, "role"));
    let mut add = |part: String| {
        let _ = write!(out, "{part}");
    };
    if let Some(name) = element["name"].as_str() {
        add(format!(" {}", quoted(name)));
    }
    if let Some(key) = element["key"].as_str() {
        let plain = !key.is_empty() && !key.contains(|c: char| c.is_whitespace() || c.is_control());
        add(if plain {
            format!(" #{key}")
        } else {
            format!(" #{key:?}")
        });
    }
    if let Some(view) = element["view"].as_str() {
        add(format!(" {view}"));
    }
    let bounds = &element["bounds"];
    let area = Value::from(vec![bounds[2].clone(), bounds[3].clone()]);
    add(format!(" {} at {}", size(&area), position(bounds)));
    for (name, shown) in [
        ("focused", "focused"),
        ("disabled", "disabled"),
        ("selected", "selected"),
        ("out_of_view", "out of view"),
    ] {
        if element[name] == true {
            add(format!(", {shown}"));
        }
    }
    match element["checked"].as_str() {
        Some("true") => add(", checked".into()),
        Some("mixed") => add(", partly checked".into()),
        Some(_) => add(", not checked".into()),
        None => {}
    }
    match element["expanded"].as_bool() {
        Some(true) => add(", expanded".into()),
        Some(false) => add(", collapsed".into()),
        None => {}
    }
    if let Some(value) = element["value"].as_str() {
        add(format!(", value {}", quoted(value)));
    }
    let scroll = &element["scroll"];
    if !scroll.is_null() {
        let (offset, range) = (position(&scroll["offset"]), position(&scroll["range"]));
        add(format!(", scrolled {offset} of {range}"));
    }
    out
}

fn windows(out: &mut String, apps: &Value) -> Written {
    if items(apps).is_empty() {
        return writeln!(
            out,
            "no application accepts commands; build one with the `devtools` feature of rxui \
             and start it with RXUI_DEVTOOLS=1"
        );
    }
    for app in items(apps) {
        let pid = app["pid"].as_u64().map(|pid| pid.to_string());
        let pid = pid.unwrap_or_else(|| text(app, "pid").to_owned());
        if !app["error"].is_null() {
            writeln!(out, "pid {pid}: {}", error(&app["error"]))?;
            continue;
        }
        writeln!(out, "{} pid {pid}", quoted(text(app, "app")))?;
        for window in items(&app["windows"]) {
            let (id, title) = (&window["id"], quoted(text(window, "title")));
            let (size, scale) = (size(&window["size"]), number(&window["scale"]));
            write!(out, "  window {id} {title} {size} scale {scale}")?;
            for state in ["active", "hidden"] {
                if window[state] == true {
                    write!(out, ", {state}")?;
                }
            }
            writeln!(out)?;
        }
    }
    Ok(())
}
fn tree(out: &mut String, elements: &Value) -> Written {
    for element in items(elements) {
        let depth = element["depth"].as_u64().unwrap_or(0).min(100) as usize;
        writeln!(out, "{:width$}{}", "", line(element), width = depth * 2)?;
    }
    Ok(())
}
fn inspect(out: &mut String, element: &Value) -> Written {
    writeln!(out, "{}", line(element))?;
    writeln!(out, "kind      {}", text(element, "kind"))?;
    if let Some(place) = element["place"].as_str() {
        writeln!(out, "from      {}", plain(place))?;
    }
    if let Some(value) = element["description"].as_str() {
        writeln!(out, "about     {}", quoted(value))?;
    }
    let visible = &element["visible_bounds"];
    if !visible.is_null() && *visible != element["bounds"] {
        let area = Value::from(vec![visible[2].clone(), visible[3].clone()]);
        writeln!(out, "visible   {} at {}", size(&area), position(visible))?;
    }
    for edge in ["padding", "border", "margin"] {
        let lengths: Vec<_> = items(&element[edge]).iter().map(number).collect();
        if lengths.iter().any(|length| length != "0") {
            writeln!(
                out,
                "{edge:<9} {} (left top right bottom)",
                lengths.join(" ")
            )?;
        }
    }
    ran(out, element)?;
    for problem in items(&element["problems"]) {
        writeln!(out, "problem   {}", problem.as_str().unwrap_or("?"))?;
    }
    for parent in items(&element["parents"]) {
        writeln!(out, "in        {}", line(parent))?;
    }
    Ok(())
}
fn problems(out: &mut String, problems: &Value) -> Written {
    if items(problems).is_empty() {
        return writeln!(out, "no problems");
    }
    for problem in items(problems) {
        let (what, message) = (text(problem, "problem"), plain(text(problem, "message")));
        let place = problem["place"].as_str().map(plain);
        match (&problem["element"], &place) {
            (Value::Null, Some(place)) => writeln!(out, "{what}: {place}\n  {message}")?,
            (Value::Null, None) => writeln!(out, "{what}: {message}")?,
            (element, place) => {
                writeln!(out, "{what}: {}\n  {message}", line(element))?;
                if let Some(place) = place {
                    writeln!(out, "  {place}")?;
                }
            }
        }
    }
    Ok(())
}
/// How often something in an element ran again.
fn ran(out: &mut String, element: &Value) -> Written {
    let count = |name: &str| element[name].as_u64().unwrap_or(0);
    match (count("runs"), count("idle_runs")) {
        (0, _) => Ok(()),
        (runs, 0) => writeln!(out, "ran       {runs} times"),
        (runs, idle) => writeln!(out, "ran       {runs} times, {idle} without a difference"),
    }
}
fn why(out: &mut String, reply: &Value) -> Written {
    writeln!(out, "{}", line(&reply["element"]))?;
    if let Some(place) = reply["place"].as_str() {
        writeln!(out, "from      {}", plain(place))?;
    }
    for side in ["width", "height"] {
        writeln!(out, "{side:<9} {}", plain(text(reply, side)))?;
    }
    for property in items(&reply["properties"]) {
        let (name, value) = (text(property, "name"), plain(text(property, "value")));
        match property["source"].as_str() {
            Some(source) => writeln!(out, "{name:<13} {value}, from {}", plain(source))?,
            None => writeln!(out, "{name:<13} {value}")?,
        }
    }
    for change in items(&reply["changes"]) {
        let ago = number(&change["seconds_ago"]);
        writeln!(out, "{ago} s ago: {}", plain(text(change, "change")))?;
    }
    ran(out, reply)?;
    let (elements, instances) = (&reply["elements"], &reply["instances"]);
    writeln!(
        out,
        "costs     {elements} elements, {instances} instances in the scene"
    )
}
fn values(out: &mut String, reply: &Value) -> Written {
    if items(reply).is_empty() {
        return writeln!(out, "no such value");
    }
    for value in items(reply) {
        let name = value["name"].as_str().unwrap_or("?");
        write!(out, "{}: {}", plain(name), plain(text(value, "type")))?;
        if value["count"].as_u64() > Some(1) {
            write!(out, ", {} of them", value["count"])?;
        }
        write!(out, ", set {} times", value["sets"])?;
        write!(out, " in {} frames", value["frames"])?;
        writeln!(out, ", {} followers", value["followers"])?;
        writeln!(out, "  made at {}", plain(text(value, "place")))?;
        if let Some(place) = value["set_at"].as_str() {
            writeln!(out, "  last set at {}", plain(place))?;
        }
    }
    Ok(())
}
fn updates(out: &mut String, reply: &Value) -> Written {
    if items(reply).is_empty() {
        return writeln!(out, "no frames; nothing changed");
    }
    for frame in items(reply) {
        let count = |name: &str| frame[name].as_u64().unwrap_or(0);
        writeln!(
            out,
            "frame {}: {} ms, {} values, {} bindings, {} laid out, {} texts, {} instances",
            frame["number"],
            number(&frame["total"]),
            count("values"),
            count("bindings"),
            count("laid_out"),
            count("texts"),
            count("instances"),
        )?;
        for name in ["reasons", "causes"] {
            for cause in items(&frame[name]) {
                writeln!(out, "  because of {}", plain(cause.as_str().unwrap_or("?")))?;
            }
        }
        for effect in items(&frame["effects"]) {
            let (element, change) = (text(effect, "element"), text(effect, "change"));
            writeln!(out, "  {element}: {}", plain(change))?;
        }
        if let Some(more) = frame["more_effects"].as_u64() {
            writeln!(out, "  and {more} more")?;
        }
    }
    Ok(())
}
/// Text of the application without control characters.
fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c.is_control() {
            true => out.extend(c.escape_default()),
            false => out.push(c),
        }
    }
    out
}
fn pointer(out: &mut String, done: &str, reply: &Value) -> Written {
    let at = position(&reply["at"]);
    match &reply["element"] {
        Value::Null => write!(out, "{done} {at}")?,
        element => write!(out, "{done} {} at {at}", short(element))?,
    }
    if !reply["to"].is_null() {
        write!(out, " to {}", position(&reply["to"]))?;
    }
    match &reply["receives"] {
        Value::Null => writeln!(out, "; nothing there takes the pointer"),
        receiver if receiver["id"] == reply["element"]["id"] => writeln!(out),
        receiver => writeln!(out, "; {} receives it", short(receiver)),
    }
}
/// `button "Save" (e12)`
fn short(element: &Value) -> String {
    let name = element["name"].as_str();
    let name = name.map_or_else(String::new, |name| format!(" {}", quoted(name)));
    format!("{}{name} ({})", text(element, "role"), text(element, "id"))
}
fn scroll(out: &mut String, reply: &Value) -> Written {
    let area = &reply["area"];
    let (from, to) = (&reply["from"], &area["scroll"]["offset"]);
    let (from, to) = (position(from), position(to));
    let range = position(&area["scroll"]["range"]);
    let area = short(area);
    if from == to {
        writeln!(out, "{area} stays at {to} of {range}")
    } else {
        writeln!(out, "{area} scrolled from {from} to {to} of {range}")
    }
}
fn wait(out: &mut String, reply: &Value) -> Written {
    writeln!(out, "settled after {} s", reply["seconds"])?;
    match reply["running_tasks"].as_u64() {
        Some(0) | None => {}
        Some(count) => writeln!(
            out,
            "background tasks still running: {count} (--tasks waits for them)"
        )?,
    }
    for window in items(&reply["endless_animations"]) {
        writeln!(out, "animates without an end: window {window}")?;
    }
    Ok(())
}
fn frames(out: &mut String, reply: &Value) -> Written {
    let count = reply["count"].as_u64().unwrap_or(0);
    let seconds = reply["seconds"].as_f64();
    let interval = number(&reply["display_interval"]);
    match seconds {
        Some(seconds) if count > 0 => {
            let rate = count as f64 / seconds;
            write!(
                out,
                "{count} frames in {seconds:.2} s ({rate:.0} per second)"
            )?;
        }
        Some(seconds) => return writeln!(out, "no frames in {seconds:.2} s; nothing changed"),
        None if count == 0 => return writeln!(out, "no frames yet"),
        None => write!(out, "last {count} frames")?,
    }
    writeln!(
        out,
        ", {} dropped, display interval {interval} ms",
        reply["dropped"]
    )?;
    let phases = [
        "total",
        "evaluation",
        "layout",
        "preparation",
        "painting",
        "bindings",
        "laid_out",
    ];
    writeln!(
        out,
        "ms        {:>8}{:>12}{:>8}{:>13}{:>10}{:>10}{:>10}",
        phases[0], phases[1], phases[2], phases[3], phases[4], phases[5], "laid out"
    )?;
    let mut row = |name: &str, frame: &Value| {
        let [
            total,
            evaluation,
            layout,
            preparation,
            painting,
            bindings,
            laid_out,
        ] = phases.map(|phase| number(&frame[phase]));
        writeln!(
            out,
            "{name:<10}{total:>8}{evaluation:>12}{layout:>8}{preparation:>13}{painting:>10}{bindings:>10}{laid_out:>10}"
        )
    };
    row("mean", &reply["mean"])?;
    row("slowest", &reply["slowest"])?;
    for (index, frame) in items(&reply["frames"]).iter().enumerate() {
        row(&format!("{}", index + 1), frame)?;
    }
    writeln!(
        out,
        "95% of frames took at most {} ms",
        number(&reply["p95_total"])
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn elements_fit_one_line_and_escape_control_characters() {
        let element = json!({
            "id": "e4", "role": "button", "name": "Save\u{1b}[31m", "key": "save as",
            "bounds": [12., 40.5, 80., 28.], "disabled": true, "checked": "mixed",
            "scroll": { "offset": [0., 10.], "range": [0., 500.25] },
        });
        assert_eq!(
            line(&element),
            r#"e4 button "Save\u{1b}[31m" #"save as" 80x28 at 12,40.5, disabled, partly checked, scrolled 0,10 of 0,500.25"#
        );
    }
    #[test]
    fn replies_of_another_shape_do_not_panic() {
        for command in [
            "windows",
            "tree",
            "inspect",
            "problems",
            "screenshot",
            "click",
            "type",
            "key",
            "scroll",
            "drag",
            "resize",
            "wait",
            "frames",
            "why",
            "values",
            "updates",
        ] {
            for value in [
                json!(null),
                json!([null, 1]),
                json!({ "frames": [1] }),
                json!([{ "effects": [1], "causes": [2] }]),
                json!("x"),
            ] {
                reply(command, &value);
            }
        }
    }
}
