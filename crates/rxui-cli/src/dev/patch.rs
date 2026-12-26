//! Compiles changed crates and makes a library of them that the application can load.
use super::{
    app::App,
    code::{self, Closures, Code, has_closure_of},
    format,
    layout::Layouts,
    objects::{self, Contents, Failure, Object, Prepared, Running, readable},
    units::{Unit, Units},
    wrapper::{hash, is_rust, link_file},
};
use object::read::archive::ArchiveFile;
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, IsTerminal, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::JoinHandle,
};

pub(super) enum Outcome {
    /// The application uses the new code. These statics did not keep their value.
    Loaded {
        restarted: Vec<String>,
        /// Trait objects from before the edit still call the old code of these.
        old_methods: Vec<String>,
        /// Entities from before the edit keep the old handlers that these gave them.
        old_handlers: Vec<String>,
        /// How many views and parts panicked and stayed as they were.
        panicked: u32,
    },
    /// rustc has reported an error.
    DoesNotCompile,
    Restart(String),
}

/// What the running code consists of.
struct Base {
    running: Running,
    known: Known,
    closures: Closures,
    /// Replaceable functions that keep their first code, because new code cannot use what they
    /// captured, or has another closure with their number.
    stale: HashSet<String>,
}
/// What is known about the object files that run.
#[derive(Default)]
struct Known {
    /// Hashes of the files.
    files: HashSet<u64>,
    layouts: Layouts,
    code: Code,
    /// First values of statics, as in the code that they come from.
    values: HashMap<String, u64>,
}
impl Known {
    fn read(objects: &[Object]) -> Result<Self, Failure> {
        let mut known = Self::default();
        for part in in_parallel(objects, Self::read_one)? {
            known.merge(part);
        }
        Ok(known)
    }
    fn read_one(object: &Object) -> Result<Self, Failure> {
        let contents = Contents::parse(&object.bytes)?;
        let values = contents.initial_values();
        Ok(Self {
            files: HashSet::from([hash(&object.bytes)]),
            layouts: Layouts::read(&contents)?,
            code: Code::read(&contents),
            values: values
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        })
    }
    fn merge(&mut self, mut other: Self) {
        self.layouts.merge(std::mem::take(&mut other.layouts));
        self.merge_rest(other);
    }
    /// Adds what a patch brought.
    fn merge_patch(&mut self, mut other: Self) {
        self.layouts
            .merge_patch(std::mem::take(&mut other.layouts));
        self.merge_rest(other);
    }
    fn merge_rest(&mut self, other: Self) {
        self.files.extend(other.files);
        self.code.merge(other.code);
        self.values.extend(other.values);
    }
}
fn closures(objects: &[Object]) -> Result<Closures, Failure> {
    let read = |object: &Object| Ok(Closures::read(&Contents::parse(&object.bytes)?));
    let mut closures = Closures::default();
    for part in in_parallel(objects, read)? {
        closures.merge(part);
    }
    Ok(closures)
}
/// Runs `work` for each item on several threads.
fn in_parallel<T: Sync, R: Send>(
    items: &[T],
    work: impl Fn(&T) -> Result<R, Failure> + Sync,
) -> Result<Vec<R>, Failure> {
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let run = || {
        let mut results = Vec::new();
        while let Some(item) = items.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            results.push(work(item)?);
        }
        Ok::<_, Failure>(results)
    };
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..threads).map(|_| scope.spawn(run)).collect();
        let mut results = Vec::new();
        for thread in threads {
            results.extend(thread.join().map_err(|_| "cannot read an object file")??);
        }
        Ok(results)
    })
}

pub(super) struct Patcher {
    /// Read while the application starts.
    reading: Option<JoinHandle<Result<Base, Failure>>>,
    base: Option<Base>,
    /// Crates with new code since the start, by index.
    replaced: BTreeSet<usize>,
    /// For the files of the patches.
    directory: PathBuf,
    count: u32,
}
impl Patcher {
    pub(super) fn new(executable: &Path, units: &Units) -> Self {
        let directory = executable.with_extension("patches");
        // From an earlier run.
        let _ = fs::remove_dir_all(&directory);
        let path = executable.to_owned();
        let libraries: Vec<_> = units
            .replaceable()
            .filter(|unit| !unit.is_binary())
            .collect();
        let libraries: Vec<_> = libraries.into_iter().map(Unit::library).collect();
        let main = units.replaceable().find(|unit| unit.is_binary());
        let link = main.map(|unit| link_file(&unit.executable()));
        let read = move || {
            let mut objects = Vec::new();
            for library in &libraries {
                objects.extend(library_objects(library)?);
            }
            if let Some(link) = link {
                objects.extend(linked_objects(&fs::read_to_string(link)?)?);
            }
            Ok(Base {
                running: Running::read(&read(&path)?)?,
                known: Known::read(&objects)?,
                closures: closures(&objects)?,
                stale: HashSet::new(),
            })
        };
        Self {
            reading: Some(std::thread::spawn(read)),
            base: None,
            replaced: BTreeSet::new(),
            directory,
            count: 0,
        }
    }
    /// Compiles these crates and loads them into the application.
    pub(super) fn patch(&mut self, units: &mut Units, changed: &[usize], app: &mut App) -> Outcome {
        match self.try_patch(units, changed, app) {
            Ok(outcome) => outcome,
            Err(error) => Outcome::Restart(error.to_string()),
        }
    }
    fn try_patch(
        &mut self,
        units: &mut Units,
        changed: &[usize],
        app: &mut App,
    ) -> Result<Outcome, Failure> {
        // Compiling replaces the files that this reads.
        if let Some(reading) = self.reading.take() {
            let base = reading.join().map_err(|_| "cannot read the executable")?;
            self.base = Some(base?);
        }
        let base = self.base.as_mut().ok_or("cannot read the executable")?;
        fs::create_dir_all(&self.directory)?;
        let link = self.directory.join("link");
        for at in changed {
            if !compile(&units.list[*at], &link)? {
                return Ok(Outcome::DoesNotCompile);
            }
            units.list[*at].read_files();
        }
        self.replaced.extend(changed);

        // The crate with `main` uses the others, so it is always new, and the last one.
        let main = &units.list[*self.replaced.last().ok_or("nothing changed")?];
        let link = fs::read_to_string(&link)?;
        let mut objects = linked_objects(&link)?;
        for at in &self.replaced {
            if !units.list[*at].is_binary() {
                objects.extend(library_objects(&units.list[*at].library())?);
            }
        }
        let is_new = |object: &&Object| !base.known.files.contains(&hash(&object.bytes));
        let new: Vec<_> = objects.iter().filter(is_new).cloned().collect();
        let mut new = Known::read(&new)?;
        if let Some(reason) = base.known.layouts.conflict(&new.layouts) {
            return Ok(Outcome::Restart(reason));
        }
        let changed = base.known.code.changed(&new.code);
        let closures = closures(&objects)?;
        let mut old_handlers = BTreeSet::new();
        let renumbered = base.closures.changed(&closures);
        for entry in base.running.entries() {
            let name = readable(entry);
            if base.known.layouts.same_captures(&new.layouts, entry)
                && !renumbered
                    .iter()
                    .any(|function| has_closure_of(&name, function))
            {
                continue;
            }
            if base.stale.insert(entry.to_owned()) {
                old_handlers.extend(base.closures.around(&name).map(str::to_owned));
            }
        }
        let once = code::only_at_start(&objects, &base.running, &base.stale, &changed)?;
        if let Some(function) = once.first() {
            return Ok(Outcome::Restart(
                if base.known.layouts.is_called(function) {
                    format!("trait objects from the start keep the old `{function}`")
                } else {
                    format!("`{function}` only runs at the start")
                },
            ));
        }
        let mut old_methods: Vec<_> = changed
            .into_iter()
            .filter(|function| base.known.layouts.is_called(function))
            .map(str::to_owned)
            .collect();
        old_methods.sort_unstable();
        let slide = app.main()?.wrapping_sub(base.running.main());
        let keep = |symbol: &str| {
            // Unchanged object files do not count as new.
            let value = new.values.get(symbol);
            let same = value.is_none_or(|value| base.known.values.get(symbol) == Some(value));
            same && (value.is_none() || base.known.layouts.same_static(&new.layouts, symbol))
        };
        let prepared = objects::prepare(&objects, &base.running, slide, keep)?;
        self.count += 1;
        let library = self
            .directory
            .join(format!("patch-{}.{}", self.count, format::EXTENSION));
        link_library(main.record.linker(), &link, &prepared, &library)?;
        let path = library.to_string_lossy();
        let bytes = read(&library)?;
        let table = base.running.jump_table(&path, &bytes, &base.stale)?;
        let (first, panicked) = app.load(&table)?;
        let restarted = &prepared.restarted;
        if let Some(start) = table.first() {
            let distance = first.wrapping_sub(slide).wrapping_sub(start);
            base.running.add_patch(&bytes, restarted, distance)?;
        }
        // It stays loaded without its file.
        let _ = fs::remove_file(&library);
        if !restarted.is_empty() {
            // Another edit can bring back object files with their old first values.
            base.known.files.clear();
            base.known.layouts.forget_statics(restarted);
        }
        // The others were made with the first value that is known.
        let values = &base.known.values;
        new.values
            .retain(|name, _| restarted.contains(name) || !values.contains_key(name));
        base.known.merge_patch(new);
        base.closures.merge_patch(closures);
        Ok(Outcome::Loaded {
            restarted: restarted.iter().map(|symbol| readable(symbol)).collect(),
            old_methods,
            old_handlers: old_handlers.into_iter().collect(),
            panicked,
        })
    }
}
impl Drop for Patcher {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}
/// Compiles one crate again and prints what rustc says. Returns whether it worked.
fn compile(unit: &Unit, link: &Path) -> Result<bool, Failure> {
    let mut command = unit.record.replay(link)?;
    let mut child = command
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let color = std::io::stderr().is_terminal();
    for line in BufReader::new(child.stderr.take().unwrap()).lines() {
        let line = line?;
        if let Some(text) = diagnostic(&line, color) {
            let _ = write!(std::io::stderr().lock(), "{text}");
        }
    }
    Ok(child.wait()?.success())
}
/// What Cargo would print for a line of rustc.
fn diagnostic(line: &str, color: bool) -> Option<String> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(format!("{line}\n"));
    };
    let rendered = message["rendered"].as_str()?;
    // Cargo asks for this one and checks it itself.
    let own = message["code"]["code"] == "unused_crate_dependencies";
    let summary = message["spans"].as_array().is_some_and(Vec::is_empty)
        && message["code"].is_null()
        && [
            "aborting due to",
            "warning emitted",
            "warnings emitted",
            "For more information",
        ]
        .iter()
        .any(|part| {
            message["message"]
                .as_str()
                .unwrap_or_default()
                .contains(part)
        });
    if own || summary {
        return None;
    }
    let mut text = rendered.to_owned();
    if !color {
        text = without_color(&text);
    }
    if !text.ends_with("\n\n") {
        text.push('\n');
    }
    Some(text)
}
fn without_color(text: &str) -> String {
    let mut parts = text.split('\x1b');
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |plain, part| {
        plain + part.split_once('m').map_or(part, |(_, rest)| rest)
    })
}

fn read(path: &Path) -> Result<Vec<u8>, Failure> {
    fs::read(path).map_err(|error| format!("cannot read {}: {error}", path.display()).into())
}
fn library_objects(library: &Path) -> Result<Vec<Object>, Failure> {
    let bytes = read(library)?;
    let archive = ArchiveFile::parse(&*bytes)?;
    let mut objects = Vec::new();
    for member in archive.members() {
        let member = member?;
        let name = String::from_utf8_lossy(member.name()).into_owned();
        if is_rust(&name) {
            let bytes = member.data(&*bytes)?.to_vec();
            objects.push(Object { name, bytes });
        }
    }
    Ok(objects)
}
/// The object files among the arguments of a linker.
fn linked_objects(arguments: &str) -> Result<Vec<Object>, Failure> {
    let mut objects = Vec::new();
    for path in arguments.lines().map(Path::new) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if is_rust(&name) {
            objects.push(Object {
                name: name.into_owned(),
                bytes: read(path)?,
            });
        }
    }
    Ok(objects)
}
fn link_library(
    linker: &str,
    arguments: &str,
    prepared: &Prepared,
    library: &Path,
) -> Result<(), Failure> {
    let directory = library.with_extension("objects");
    fs::create_dir_all(&directory)?;
    let files: Vec<_> = prepared.objects.iter().enumerate().collect();
    let paths = in_parallel(&files, |(at, object)| {
        let path = directory.join(format!("{at}.o"));
        fs::write(&path, &object.bytes)?;
        Ok(path.to_string_lossy().into_owned())
    })?;
    let mut command = Command::new(linker);
    command
        .args(format::library(arguments, paths, &directory)?)
        .arg("-o")
        .arg(library);
    let output = command.output()?;
    let _ = fs::remove_dir_all(&directory);
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(format!("the changed code does not link:\n{}", text.trim()).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_look_as_in_cargo() {
        let error = r#"{"message":"mismatched types","code":{"code":"E0308"},"spans":[],
            "rendered":"\u001b[1merror\u001b[0m: mismatched types\n\n"}"#;
        let expected = "error: mismatched types\n\n";
        assert_eq!(diagnostic(error, false).unwrap(), expected);
        assert!(diagnostic(error, true).unwrap().contains('\x1b'));
        let own = r#"{"message":"x","code":{"code":"unused_crate_dependencies"},"rendered":"x"}"#;
        let artifact = r#"{"artifact":"/libapp.rmeta","emit":"metadata"}"#;
        let summary = r#"{"message":"aborting due to 1 previous error","code":null,"spans":[],
            "rendered":"error: aborting due to 1 previous error\n\n"}"#;
        for line in [own, artifact, summary] {
            assert_eq!(diagnostic(line, false), None);
        }
        assert_eq!(
            diagnostic("thread panicked", false).unwrap(),
            "thread panicked\n"
        );
    }
}
