//! This program in its two other roles. Cargo runs it in place of rustc, and rustc runs it
//! in place of the linker.
//!
//! The idea to record rustc's arguments, and to link an executable that keeps every
//! symbol, comes from the Dioxus CLI (`rustcwrapper.rs` and `build/link.rs`,
//! <https://github.com/DioxusLabs/dioxus>, MIT OR Apache-2.0).
use object::read::archive::ArchiveFile;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

/// The directory for the records, for rustc's role.
const RECORDS: &str = "RXUI_DEV_RECORDS";
/// The wrapper that the developer has configured, which still runs.
const WRAPPER: &str = "RXUI_DEV_WRAPPER";
/// Hashes of the variables that Cargo did not add, so that no value ends up in a file.
const INHERITED: &str = "RXUI_DEV_INHERITED";
/// For the linker's role: [`FAT`], or the file that takes the arguments.
const LINK: &str = "RXUI_DEV_LINK";
const FAT: &str = "fat";
/// The linker that rustc would have run.
const LINKER: &str = "RXUI_DEV_LINKER";

/// Runs one of the two roles if the environment asks for it.
pub(crate) fn run() -> Option<ExitCode> {
    let arguments = env::args_os().skip(1);
    let result = if let Some(link) = env::var_os(LINK) {
        let arguments = arguments.map(|a| a.to_string_lossy().into_owned());
        linker(&link.to_string_lossy(), arguments.collect())
    } else {
        let records = env::var_os(RECORDS)?;
        let arguments = arguments.map(|a| a.to_string_lossy().into_owned());
        rustc(Path::new(&records), arguments.collect())
    };
    Some(result.unwrap_or_else(|error| {
        eprintln!("rxui: {error}");
        ExitCode::FAILURE
    }))
}

/// Makes `cargo` run this program for each crate, and it the wrapper of the developer.
pub(super) fn wrap(cargo: &mut Command, records: &Path, wrapper: Option<&Path>) -> io::Result<()> {
    let inherited = variables().map(|variable| hash(&variable).to_string());
    cargo
        .env("RUSTC_WRAPPER", env::current_exe()?)
        .env(RECORDS, records)
        .env(WRAPPER, wrapper.unwrap_or(Path::new("")))
        .env(INHERITED, inherited.collect::<Vec<_>>().join(" "));
    Ok(())
}
fn variables() -> impl Iterator<Item = (String, String)> {
    let text = |text: std::ffi::OsString| text.to_string_lossy().into_owned();
    env::vars_os().map(move |(name, value)| (text(name), text(value)))
}
pub(super) fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// How Cargo compiled one crate.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Record {
    /// The program and its arguments.
    pub(super) command: Vec<String>,
    pub(super) directory: PathBuf,
    /// Variables from Cargo and build scripts.
    pub(super) variables: HashMap<String, String>,
}
impl Record {
    /// Values of an option in any of rustc's forms, such as `--crate-type`.
    pub(super) fn values(&self, option: &str) -> impl Iterator<Item = &str> {
        values(&self.command, option)
    }
    pub(super) fn value(&self, option: &str) -> Option<&str> {
        self.values(option).last()
    }
    /// The value of `-C <name>=`.
    pub(super) fn codegen(&self, name: &str) -> Option<&str> {
        codegen(&self.command, name)
    }
    pub(super) fn read(path: &Path) -> Option<Self> {
        let json: Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        let text = |value: &Value| value.as_str().map(str::to_owned);
        let variables = json["variables"].as_object()?.iter();
        Some(Self {
            command: json["command"]
                .as_array()?
                .iter()
                .filter_map(text)
                .collect(),
            directory: json["directory"].as_str()?.into(),
            variables: variables
                .filter_map(|(name, value)| Some((name.clone(), text(value)?)))
                .collect(),
        })
    }
    /// The linker that rustc would run for this crate.
    pub(super) fn linker(&self) -> &str {
        self.variables.get(LINKER).map_or("cc", String::as_str)
    }
    fn write(&self, path: &Path) -> io::Result<()> {
        let json = json!({
            "command": self.command,
            "directory": self.directory,
            "variables": self.variables,
        });
        // Another rustc may write at the same time, but never the same record.
        fs::write(path, json.to_string())
    }
    /// The same compilation, which leaves the linker's arguments in `link` and links nothing.
    pub(super) fn replay(&self, link: &Path) -> io::Result<Command> {
        let mut command = Command::new(&self.command[0]);
        command
            .args(&self.command[1..])
            .arg(format!("-Clinker={}", env::current_exe()?.display()))
            .current_dir(&self.directory)
            .envs(&self.variables)
            .env(LINK, link);
        Ok(command)
    }
}
fn values<'a>(arguments: &'a [String], option: &str) -> impl Iterator<Item = &'a str> {
    let next = arguments.iter().skip(1).map(Some).chain([None]);
    arguments.iter().zip(next).filter_map(move |(this, next)| {
        let rest = this.strip_prefix(option)?;
        if rest.is_empty() {
            next.map(String::as_str)
        } else {
            rest.strip_prefix('=')
        }
    })
}
fn codegen<'a>(arguments: &'a [String], name: &str) -> Option<&'a str> {
    let separate = values(arguments, "-C");
    let joined = arguments.iter().filter_map(|a| a.strip_prefix("-C"));
    let options = separate.chain(joined).filter_map(|option| {
        let (key, value) = option.split_once('=')?;
        (key == name).then_some(value)
    });
    // The last one counts.
    options.last()
}

/// Runs rustc for one crate, and records how if its source can be edited.
fn rustc(records: &Path, mut command: Vec<String>) -> io::Result<ExitCode> {
    let mut linker = None;
    // Cargo compiles incrementally what has a path, and nothing from a registry.
    if codegen(&command, "incremental").is_some()
        && let Some(name) = values(&command, "--crate-name").last()
    {
        let path = records.join(record_name(name, codegen(&command, "metadata")));
        let is = |kind| values(&command, "--crate-type").any(|this| this == kind);
        if is("bin") && !name.starts_with("build_script") {
            linker = Some(codegen(&command, "linker").unwrap_or("cc").to_owned());
        }
        // Types are compared by their debug information, which must be in the objects.
        command.extend(["-Cdebuginfo=2", "-Csplit-debuginfo=unpacked"].map(String::from));
        if linker.is_some() {
            let this = env::current_exe()?;
            command.push("-Cstrip=none".into());
            command.push(format!("-Clinker={}", this.display()));
        }
        let wrapper = env::var(WRAPPER).ok().filter(|wrapper| !wrapper.is_empty());
        command.splice(0..0, wrapper);
        let inherited = env::var(INHERITED).unwrap_or_default();
        let inherited: Vec<_> = inherited.split(' ').collect();
        let own = |variable: &(String, String)| {
            let known = hash(variable).to_string();
            let name = &variable.0;
            !inherited.contains(&known.as_str())
                && !name.starts_with("RXUI_DEV_")
                && !matches!(&**name, "RUSTC_WRAPPER" | "CARGO_MAKEFLAGS" | "MAKEFLAGS")
        };
        let mut record = Record {
            command: command.clone(),
            directory: env::current_dir()?,
            variables: variables().filter(own).collect(),
        };
        let real = linker
            .iter()
            .map(|linker| (LINKER.to_owned(), linker.clone()));
        record.variables.extend(real);
        record.write(&path)?;
    } else if let Some(wrapper) = env::var(WRAPPER).ok().filter(|wrapper| !wrapper.is_empty()) {
        command.insert(0, wrapper);
    }
    let Some((program, arguments)) = command.split_first() else {
        return Err(io::Error::other("this is a wrapper for rustc"));
    };
    let mut rustc = Command::new(program);
    rustc.args(arguments).env_remove("RUSTC_WRAPPER");
    if let Some(linker) = linker {
        rustc.env(LINK, FAT).env(LINKER, linker);
    }
    // Returns only if it fails.
    Err(rustc.exec())
}
fn record_name(name: &str, metadata: Option<&str>) -> String {
    format!("{name}-{}.json", metadata.unwrap_or_default())
}

/// Links an executable with every symbol, or only notes the arguments of a replay.
fn linker(link: &str, arguments: Vec<String>) -> io::Result<ExitCode> {
    let mut all = Vec::new();
    for argument in arguments {
        // rustc writes them to a file if there are too many.
        match argument.strip_prefix('@') {
            Some(file) => all.extend(fs::read_to_string(file)?.lines().map(unescape)),
            None => all.push(argument),
        }
    }
    if link != FAT {
        keep(&all, Path::new(link))?;
        return Ok(ExitCode::SUCCESS);
    }
    let output = all
        .iter()
        .position(|a| a == "-o")
        .and_then(|at| all.get(at + 1));
    let output = output.ok_or_else(|| io::Error::other("the linker has no output"))?;
    let extracted = PathBuf::from(format!("{output}.objects"));
    keep(&all, &link_file(Path::new(output)))?;
    let mut whole = Vec::new();
    for argument in all {
        if argument == "-Wl,-dead_strip" {
            continue;
        }
        if argument.ends_with(".rlib") {
            whole.extend(whole_library(&argument, &extracted)?);
        }
        whole.push(argument);
    }
    // `subsecond` finds out where the executable is by this symbol.
    whole.push("-Wl,-exported_symbol,_main".into());
    let linker = env::var_os(LINKER).unwrap_or_else(|| "cc".into());
    Err(Command::new(linker).args(whole).env_remove(LINK).exec())
}
/// Writes the arguments to a file, with copies of the object files. rustc deletes some of
/// them, and overwrites the others next time.
fn keep(arguments: &[String], file: &Path) -> io::Result<()> {
    let directory = file.with_extension("kept");
    if directory.exists() {
        fs::remove_dir_all(&directory)?;
    }
    fs::create_dir_all(&directory)?;
    let mut lines = Vec::new();
    for argument in arguments {
        let path = Path::new(argument);
        match path.file_name().filter(|_| is_rust(argument)) {
            Some(name) => {
                let copy = directory.join(name);
                fs::copy(path, &copy)?;
                lines.push(copy.to_string_lossy().into_owned());
            }
            None => lines.push(argument.clone()),
        }
    }
    fs::write(file, lines.join("\n"))
}
/// Where the arguments for an executable are.
pub(super) fn link_file(executable: &Path) -> PathBuf {
    let mut path = executable.as_os_str().to_owned();
    path.push(".link");
    path.into()
}
fn unescape(line: &str) -> String {
    let mut text = String::new();
    let mut characters = line.trim_matches('"').chars();
    while let Some(character) = characters.next() {
        text.extend(match character {
            '\\' => characters.next(),
            character => Some(character),
        });
    }
    text
}
/// Arguments that link all Rust code of a library. Changed code may call what nothing
/// calls yet. Objects from other languages are left to the linker, because some of them
/// define a symbol twice or need a library that is not there.
fn whole_library(library: &str, extracted: &Path) -> io::Result<Vec<String>> {
    let file = object::read::ReadCache::new(fs::File::open(library)?);
    let archive = ArchiveFile::parse(&file).map_err(io::Error::other)?;
    let mut rust = Vec::new();
    let mut foreign = false;
    for member in archive.members() {
        let member = member.map_err(io::Error::other)?;
        let name = String::from_utf8_lossy(member.name()).into_owned();
        if is_rust(&name) {
            rust.push((name, member));
        } else {
            foreign |= !name.ends_with(".rmeta");
        }
    }
    if !foreign {
        let force = ["-Xlinker", "-force_load", "-Xlinker", library];
        return Ok(force.map(String::from).to_vec());
    }
    let mut objects = Vec::new();
    let stem = Path::new(library).file_stem().unwrap_or_default();
    let directory = extracted.join(stem);
    fs::create_dir_all(&directory)?;
    for (name, member) in rust {
        let path = directory.join(name);
        fs::write(&path, member.data(&file).map_err(io::Error::other)?)?;
        objects.push(path.to_string_lossy().into_owned());
    }
    Ok(objects)
}
/// Whether an archive member has code from rustc.
pub(super) fn is_rust(member: &str) -> bool {
    member.ends_with(".rcgu.o")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }
    #[test]
    fn options_are_found_in_every_form() {
        let command = arguments(
            "rustc --crate-name app --crate-type=lib --crate-type rlib -C metadata=1 \
             -Cmetadata=2 --extern a=/a.rmeta --extern noprelude:b=/b.rmeta -C",
        );
        let found = |option| values(&command, option).collect::<Vec<_>>();
        assert_eq!(found("--crate-name"), ["app"]);
        assert_eq!(found("--crate-type"), ["lib", "rlib"]);
        assert_eq!(found("--extern"), ["a=/a.rmeta", "noprelude:b=/b.rmeta"]);
        assert!(found("--crate").is_empty());
        assert_eq!(codegen(&command, "metadata"), Some("2"));
        assert_eq!(codegen(&command, "meta"), None);
    }
    #[test]
    fn a_record_survives_its_file() {
        let record = Record {
            command: arguments("rustc --crate-name app"),
            directory: "/work".into(),
            variables: HashMap::from([("CARGO_PKG_NAME".into(), "a \"b\"\n".into())]),
        };
        let path = env::temp_dir().join(format!("rxui-record-{}.json", std::process::id()));
        record.write(&path).unwrap();
        let read = Record::read(&path);
        fs::remove_file(&path).unwrap();
        assert_eq!(read, Some(record));
        assert_eq!(Record::read(&path), None);
    }
    #[test]
    fn a_replay_adds_the_variables_and_does_not_link() {
        let record = Record {
            command: arguments("sccache rustc --crate-name app"),
            directory: "/work".into(),
            variables: HashMap::from([("OUT_DIR".into(), "/out".into())]),
        };
        let command = record.replay(Path::new("/link")).unwrap();
        assert_eq!(command.get_program(), "sccache");
        let last = command.get_args().last().unwrap().to_string_lossy();
        assert!(last.starts_with("-Clinker="));
        let variables: HashMap<_, _> = command.get_envs().collect();
        assert_eq!(
            variables[std::ffi::OsStr::new(LINK)],
            Some("/link".as_ref())
        );
        assert_eq!(
            variables[std::ffi::OsStr::new("OUT_DIR")],
            Some("/out".as_ref())
        );
    }
    #[test]
    fn arguments_in_a_file_are_read_back() {
        assert_eq!(unescape(r#""/a\ b/c\\d""#), r"/a b/c\d");
        assert_eq!(unescape("-lSystem"), "-lSystem");
    }
}
