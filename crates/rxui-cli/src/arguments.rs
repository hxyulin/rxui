//! The command line, turned into a request.
use serde_json::{Map, Value, json};
use std::path::PathBuf;

pub(crate) const HELP: &str = r#"Creates, builds and inspects RXUI applications.

  rxui new <directory> [--path <rxui crate>]    Create a desktop application
  rxui bundle [--archive]                      Build a local release or a locked distribution archive
  rxui web --flux FILE.rs TYPE CTOR OUT.html   Compile a view to standalone HTML (experimental)

For inspection the application needs the `devtools` feature of rxui, and RXUI_DEVTOOLS=1 when it starts.

Usage: rxui [--json] [--app <name or pid>] [--window <number>] <command>

  windows                      List running applications and their windows
  tree [element]               List the elements of a window
      --all                    Include containers without a role, name or key
      --values                 Include the values of text inputs, never passwords
  inspect <element>            Show everything about one element
      --values                 Include the value of a text input, never a password
  why <element>                Show where an element comes from, what gives its properties
                               their values, why it has its size, and its last changes
  values [name]                List the values of the application, with their followers and
                               how often they were set
  problems                     List what cannot be reached or seen, and what costs too much
  screenshot [element] -o <file.png>
                               Draw the window, or the visible part of an element
  click <element>              Click an element
      --right, --middle        Use another button
      --double                 Click twice
  type <text>                  Type text; `-` reads it from standard input
      --into <element>         Click this element first
      --clear                  Replace the old value
  key <keys>...                Press keys, such as `enter`, `primary+shift+p` or `f2`
  scroll [element]             Scroll an area, or the area around an element
      --by <x,y>               By a distance; positive goes right and down
      --to <top|bottom|left|right>
      --into-view              Until the element shows
      --over <seconds>         Spread the motion over a time
      --frames                 Measure the frames meanwhile
  drag <element>               Drag with the left button
      --by <x,y>               By a distance
      --to <element>           Onto another element
      --over <seconds>         Take this long (0.3)
      --frames                 Measure the frames meanwhile
  resize <width> <height>      Resize the window
  wait                         Wait until the application has settled
      --timeout <seconds>      Give up after this time (5)
      --tasks                  Wait for running background tasks too
  frames                       Show the times of recent frames
      --for <seconds>          Measure the frames of the coming seconds instead
      --all                    List every frame
  updates                      Show recent frames with their causes and effects
      --for <seconds>          Show the frames of the coming seconds instead
  dev [-- <arguments>]         Build and run an application, and apply edits to its code
                               while it runs (macOS on Apple silicon, x86-64 Linux)
      -p, --package <name>     Package to run, if there are several
      --bin <name>, --example <name>
      --features <names>       Turn on features; `--no-default-features` works too
  mcp                          Serve these commands to a coding agent over standard
                               input and output, with the Model Context Protocol

An element is named by its role and accessible name, by its key, or by the id from
`tree`. Quotes that the shell removes are not needed:

  rxui click button "Save"     rxui click '#save'     rxui click e12
  rxui drag splitter --by 80,0     rxui drag '#card' --to 'list "Done"'
  rxui click 120,40            A position in the window

If several elements match, the command fails and lists them. Sizes and positions are
in logical pixels. --json prints JSON. The exit code is 1 if a command fails and 2 for
a wrong command line.
"#;

#[derive(Debug, PartialEq)]
pub(crate) struct Arguments {
    pub(crate) json: bool,
    pub(crate) app: Option<String>,
    pub(crate) window: Option<u64>,
    pub(crate) action: Action,
}
#[derive(Debug, PartialEq)]
pub(crate) enum Action {
    Help,
    Version,
    /// Serves an agent until it closes standard input.
    Mcp,
    Windows,
    /// Runs an application and applies edits.
    Dev(Dev),
    /// One request to one application.
    Send(Command),
}
#[derive(Debug, PartialEq)]
pub(crate) struct Command {
    pub(crate) name: &'static str,
    pub(crate) args: Value,
    /// Seconds that the application may spend on it.
    pub(crate) seconds: f64,
    /// Where a screenshot goes.
    pub(crate) output: Option<PathBuf>,
    /// The text to type comes from standard input.
    pub(crate) reads_text: bool,
}

/// What `dev` runs.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Dev {
    pub(crate) package: Option<String>,
    pub(crate) target: Option<Target>,
    pub(crate) features: Vec<String>,
    pub(crate) default_features: bool,
    /// For the application.
    pub(crate) arguments: Vec<String>,
}
#[derive(Debug, PartialEq)]
pub(crate) enum Target {
    Binary(String),
    Example(String),
}

/// Options that take a value. The others are flags.
const VALUED: [&str; 16] = [
    "--package",
    "-p",
    "--bin",
    "--example",
    "--features",
    "--app",
    "--window",
    "--output",
    "--into",
    "--by",
    "--to",
    "--over",
    "--timeout",
    "--for",
    "-o",
    "-w",
];

struct Parsed {
    words: Vec<String>,
    /// How many of the words came after `--`.
    literal: usize,
    options: Vec<(String, Option<String>)>,
}
impl Parsed {
    fn new(arguments: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut words = Vec::new();
        let mut options = Vec::new();
        let mut arguments = arguments.into_iter();
        let mut only_words = false;
        let mut literal = 0;
        while let Some(argument) = arguments.next() {
            literal += usize::from(only_words);
            if only_words || argument == "-" || !argument.starts_with('-') {
                words.push(argument);
            } else if argument == "--" {
                only_words = true;
            } else {
                let (name, value) = match argument.split_once('=') {
                    Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
                    None => (argument, None),
                };
                let value = match value {
                    None if VALUED.contains(&name.as_str()) => {
                        let next = arguments.next();
                        Some(next.ok_or_else(|| format!("{name} needs a value"))?)
                    }
                    value => value,
                };
                options.push((name, value));
            }
        }
        Ok(Self {
            words,
            literal,
            options,
        })
    }
    fn value(&mut self, name: &str) -> Result<Option<String>, String> {
        let Some(index) = self.options.iter().position(|(option, _)| option == name) else {
            return Ok(None);
        };
        let value = self.options.remove(index).1;
        value
            .map(Some)
            .ok_or_else(|| format!("{name} needs a value"))
    }
    fn flag(&mut self, name: &str) -> bool {
        let index = self
            .options
            .iter()
            .position(|(option, value)| option == name && value.is_none());
        index.map(|index| self.options.remove(index)).is_some()
    }
    fn number(&mut self, name: &str) -> Result<Option<f64>, String> {
        self.value(name)?.map(|text| number(&text)).transpose()
    }
    fn pair(&mut self, name: &str) -> Result<Option<[f64; 2]>, String> {
        let Some(text) = self.value(name)? else {
            return Ok(None);
        };
        let pair = text.split_once(',');
        let (x, y) = pair.ok_or_else(|| format!("{name} needs two numbers, such as 0,200"))?;
        Ok(Some([number(x)?, number(y)?]))
    }
}
fn number(text: &str) -> Result<f64, String> {
    let number = text.trim().parse::<f64>().ok();
    number
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("{text:?} is not a number"))
}
/// One word names an element as the application reads it. Two are a role and a name,
/// because the shell removes the quotes from `button "Save"`.
fn element(words: Vec<String>) -> Result<Option<String>, String> {
    match &words[..] {
        [] => Ok(None),
        [element] => Ok(Some(element.clone())),
        [role, key] if key.starts_with('#') => Ok(Some(format!("{role} {key}"))),
        [role, name] => {
            let name = name.replace('\\', r"\\").replace('"', "\\\"");
            Ok(Some(format!("{role} \"{name}\"")))
        }
        _ => Err("an element is one word, or a role and a name".into()),
    }
}

pub(crate) fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Arguments, String> {
    let mut parsed = Parsed::new(arguments)?;
    let json = parsed.flag("--json");
    let app = parsed.value("--app")?;
    let window = match parsed.value("--window")?.or(parsed.value("-w")?) {
        Some(text) => Some(
            text.parse()
                .map_err(|_| format!("{text:?} is not a window number"))?,
        ),
        None => None,
    };
    let help = parsed.flag("--help") || parsed.flag("-h");
    let version = parsed.flag("--version") || parsed.flag("-V");
    let mut words = std::mem::take(&mut parsed.words);
    let action = if help || words.first().is_none_or(|word| word == "help") && !version {
        parsed.options.clear();
        Action::Help
    } else if version {
        Action::Version
    } else {
        let name = words.remove(0);
        action(&name, words, &mut parsed)?
    };
    if let Some((option, _)) = parsed.options.first() {
        return Err(format!("{option} does not belong to this command"));
    }
    Ok(Arguments {
        json,
        app,
        window,
        action,
    })
}
fn action(name: &str, words: Vec<String>, options: &mut Parsed) -> Result<Action, String> {
    let mut args = Map::new();
    let mut seconds = 0.;
    let mut output = None;
    let mut reads_text = false;
    let mut set = |name: &str, value: Value| {
        // The application has the defaults.
        if !value.is_null() && value != Value::Bool(false) {
            args.insert(name.into(), value);
        }
    };
    let none = |words: &[String]| match words.first() {
        Some(word) => Err(format!("unexpected {word:?}")),
        None => Ok(()),
    };
    let required = |words| {
        let missing = || format!("{name} needs an element, such as button \"Save\"");
        element(words)?.ok_or_else(missing)
    };
    let name = match name {
        "mcp" => {
            none(&words)?;
            return Ok(Action::Mcp);
        }
        "windows" => {
            none(&words)?;
            return Ok(Action::Windows);
        }
        "dev" => {
            if options.literal < words.len() {
                return Err(format!("unexpected {:?}; put -- before it", words[0]));
            }
            let (binary, example) = (options.value("--bin")?, options.value("--example")?);
            let mut features = Vec::new();
            while let Some(names) = options.value("--features")? {
                features.extend(names.split([',', ' ']).map(str::to_owned));
            }
            features.retain(|name| !name.is_empty());
            return Ok(Action::Dev(Dev {
                package: options.value("--package")?.or(options.value("-p")?),
                target: match (binary, example) {
                    (Some(_), Some(_)) => return Err("choose --bin or --example".into()),
                    (Some(name), None) => Some(Target::Binary(name)),
                    (None, name) => name.map(Target::Example),
                },
                features,
                default_features: !options.flag("--no-default-features"),
                arguments: words,
            }));
        }
        "tree" => {
            set("element", json!(element(words)?));
            set("all", options.flag("--all").into());
            set("values", options.flag("--values").into());
            "tree"
        }
        "inspect" => {
            set("element", required(words)?.into());
            set("values", options.flag("--values").into());
            "inspect"
        }
        "why" => {
            set("element", required(words)?.into());
            "why"
        }
        "values" => {
            let ([] | [_]) = &words[..] else {
                return Err("values takes one name, or a part of one".into());
            };
            set("name", json!(words.first()));
            "values"
        }
        "updates" => {
            none(&words)?;
            if let Some(time) = options.number("--for")? {
                seconds = time;
                set("seconds", seconds.into());
            }
            "updates"
        }
        "problems" => {
            none(&words)?;
            "problems"
        }
        "screenshot" => {
            set("element", json!(element(words)?));
            let file = options.value("-o")?.or(options.value("--output")?);
            output = Some(PathBuf::from(file.ok_or("screenshot needs -o <file.png>")?));
            "screenshot"
        }
        "click" => {
            set("element", required(words)?.into());
            if options.flag("--right") {
                set("button", "right".into());
            } else if options.flag("--middle") {
                set("button", "middle".into());
            }
            if options.flag("--double") {
                set("count", 2.into());
            }
            "click"
        }
        "type" => {
            let [text] = &words[..] else {
                return Err("type needs one text; quote it if it has spaces".into());
            };
            reads_text = text == "-";
            set("text", text.as_str().into());
            set("into", json!(options.value("--into")?));
            set("clear", options.flag("--clear").into());
            "type"
        }
        "key" => {
            if words.is_empty() {
                return Err("key needs a key, such as enter or primary+s".into());
            }
            set("keys", words.join(" ").into());
            "key"
        }
        "scroll" => {
            set("element", json!(element(words)?));
            set("by", json!(options.pair("--by")?));
            set("to", json!(options.value("--to")?));
            if options.flag("--into-view") {
                set("to", "element".into());
            }
            seconds = options.number("--over")?.unwrap_or(0.);
            set("seconds", seconds.into());
            set("frames", options.flag("--frames").into());
            "scroll"
        }
        "drag" => {
            set("element", required(words)?.into());
            set("by", json!(options.pair("--by")?));
            set("to", json!(options.value("--to")?));
            seconds = options.number("--over")?.unwrap_or(0.3);
            set("seconds", seconds.into());
            set("frames", options.flag("--frames").into());
            "drag"
        }
        "resize" => {
            let [width, height] = &words[..] else {
                return Err("resize needs a width and a height".into());
            };
            set("width", number(width)?.into());
            set("height", number(height)?.into());
            "resize"
        }
        "wait" => {
            none(&words)?;
            seconds = options.number("--timeout")?.unwrap_or(5.);
            set("seconds", seconds.into());
            set("tasks", options.flag("--tasks").into());
            "wait"
        }
        "frames" => {
            none(&words)?;
            if let Some(time) = options.number("--for")? {
                seconds = time;
                set("seconds", seconds.into());
            }
            set("all", options.flag("--all").into());
            "frames"
        }
        other => return Err(format!("{other:?} is not a command; see rxui --help")),
    };
    Ok(Action::Send(Command {
        name,
        args: Value::Object(args),
        seconds,
        output,
        reads_text,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &[&str]) -> Result<Arguments, String> {
        parse(line.iter().map(|word| (*word).to_owned()))
    }
    fn args(line: &[&str]) -> Value {
        match parsed(line).unwrap().action {
            Action::Send(command) => command.args,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn elements_keep_their_meaning_without_the_quotes_of_the_shell() {
        let element = |line: &[&str]| args(line)["element"].clone();
        assert_eq!(element(&["click", "button \"Save\""]), "button \"Save\"");
        assert_eq!(element(&["click", "button", "Save"]), "button \"Save\"");
        assert_eq!(
            element(&["click", "button", r#"Say "hi" \"#]),
            r#"button "Say \"hi\" \\""#
        );
        assert_eq!(element(&["click", "button", "#save"]), "button #save");
        assert_eq!(element(&["click", "e12"]), "e12");
        assert!(parsed(&["click", "button", "Save", "as"]).is_err());
        assert!(parsed(&["click"]).is_err());
    }
    #[test]
    fn options_can_stand_anywhere_and_unknown_ones_fail() {
        let arguments = parsed(&["scroll", "--by", "0,-40", "list", "--json", "--window=2"]);
        let arguments = arguments.unwrap();
        assert!(arguments.json);
        assert_eq!(arguments.window, Some(2));
        let Action::Send(command) = arguments.action else {
            panic!()
        };
        assert_eq!(
            command.args,
            json!({"element": "list", "by": [0., -40.], "seconds": 0.})
        );
        assert!(parsed(&["tree", "--double"]).is_err());
        assert!(parsed(&["scroll", "--by", "40"]).is_err());
        assert!(parsed(&["scroll", "--over", "inf"]).is_err());
        assert!(parsed(&["screenshot"]).is_err());
        assert!(parsed(&["explode"]).is_err());
        assert_eq!(args(&["values", "volt"]), json!({"name": "volt"}));
        assert_eq!(args(&["updates", "--for", "2"]), json!({"seconds": 2.}));
        assert!(parsed(&["why"]).is_err());
        assert!(parsed(&["tree", "--app"]).is_err());
    }
    #[test]
    fn text_that_looks_like_an_option_can_be_typed() {
        assert_eq!(args(&["type", "--", "--all"])["text"], "--all");
        let Action::Send(command) = parsed(&["type", "-"]).unwrap().action else {
            panic!()
        };
        assert!(command.reads_text);
    }
    #[test]
    fn help_is_the_default() {
        assert_eq!(parsed(&[]).unwrap().action, Action::Help);
        assert_eq!(parsed(&["tree", "--help"]).unwrap().action, Action::Help);
        assert_eq!(parsed(&["--version"]).unwrap().action, Action::Version);
    }
    #[test]
    fn dev_passes_on_only_what_follows_the_dashes() {
        let line = "dev -p app --features a,b --features=c --example small -- --app x -v";
        let Action::Dev(dev) = parsed(&line.split(' ').collect::<Vec<_>>()).unwrap().action else {
            panic!()
        };
        assert_eq!(dev.package.as_deref(), Some("app"));
        assert_eq!(dev.target, Some(Target::Example("small".into())));
        assert_eq!(dev.features, ["a", "b", "c"]);
        assert!(dev.default_features);
        assert_eq!(dev.arguments, ["--app", "x", "-v"]);
        assert!(parsed(&["dev", "app"]).is_err());
        assert!(parsed(&["dev", "--bin", "a", "--example", "b"]).is_err());
        assert!(parsed(&["dev", "--release"]).is_err());
    }
    #[test]
    fn mcp_has_no_options_of_its_own() {
        assert_eq!(parsed(&["mcp"]).unwrap().action, Action::Mcp);
        assert!(parsed(&["mcp", "tree"]).is_err());
        assert!(parsed(&["mcp", "--values"]).is_err());
    }
}
