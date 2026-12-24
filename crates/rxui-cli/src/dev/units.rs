//! The crates that a developer can edit, and what follows from an edit to a file.
use super::wrapper::Record;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

/// One crate that Cargo compiled from a path. A package can have several.
#[derive(Clone, Debug, Default)]
pub(super) struct Unit {
    pub(super) name: String,
    pub(super) record: Record,
    /// Source files, and others that it includes.
    pub(super) files: Vec<PathBuf>,
    /// Indexes of the crates it uses. They come before it in the list.
    uses: Vec<usize>,
    /// Why an edit needs a new process.
    fixed: Option<&'static str>,
}
impl Unit {
    fn new(record: Record) -> Self {
        let name = record.value("--crate-name").unwrap_or_default().to_owned();
        let mut unit = Self {
            name,
            record,
            ..Self::default()
        };
        unit.read_files();
        unit
    }
    /// The path of the outputs without `lib` and an extension.
    fn output(&self, prefix: &str) -> PathBuf {
        let extra = self.record.codegen("extra-filename").unwrap_or_default();
        let directory = self.record.value("--out-dir").unwrap_or_default();
        Path::new(directory).join(format!("{prefix}{}{extra}", self.name))
    }
    pub(super) fn library(&self) -> PathBuf {
        with_extension(self.output("lib"), "rlib")
    }
    /// Where rustc puts an executable, from which Cargo copies it.
    pub(super) fn executable(&self) -> PathBuf {
        self.output("")
    }
    /// Learns the files from what rustc wrote last.
    pub(super) fn read_files(&mut self) {
        let list = fs::read_to_string(with_extension(self.output(""), "d"));
        if let Ok(list) = list {
            let files = dependencies(&list).into_iter();
            self.files = files.map(|file| self.record.directory.join(file)).collect();
        }
    }
    pub(super) fn is_binary(&self) -> bool {
        self.record.values("--crate-type").any(|kind| kind == "bin")
    }
    fn is_build_script(&self) -> bool {
        self.is_binary() && self.name.starts_with("build_script")
    }
    fn package(&self) -> Option<&Path> {
        self.record
            .variables
            .get("CARGO_MANIFEST_DIR")
            .map(Path::new)
    }
}
/// Unlike [`Path::with_extension`], keeps a part of the name after a dot.
fn with_extension(path: PathBuf, extension: &str) -> PathBuf {
    let mut path = path.into_os_string();
    path.push(".");
    path.push(extension);
    path.into()
}
/// Files in the list that rustc writes for `make`.
fn dependencies(list: &str) -> Vec<String> {
    let rule = list.lines().find_map(|line| line.split_once(": "));
    let mut files = vec![String::new()];
    let mut characters = rule.map_or("", |(_, files)| files).chars();
    while let Some(character) = characters.next() {
        match character {
            ' ' => files.push(String::new()),
            '\\' => files.last_mut().unwrap().extend(characters.next()),
            character => files.last_mut().unwrap().push(character),
        }
    }
    files.retain(|file| !file.is_empty());
    files
}

/// The editable crates of one application, each after the crates that it uses.
#[derive(Clone, Debug, Default)]
pub(super) struct Units {
    pub(super) list: Vec<Unit>,
}
/// What an edit to a file means.
#[derive(Debug, PartialEq)]
pub(super) enum Effect {
    /// These crates changed, by index.
    Reload(Vec<usize>),
    Restart(String),
    /// Nothing that runs has this file.
    Unused,
}
impl Units {
    /// The crates behind the executable `name` of a package.
    pub(super) fn read(records: &Path, name: &str, package: &Path) -> Option<Self> {
        let mut all = Vec::new();
        for entry in fs::read_dir(records).ok()?.flatten() {
            let changed = entry.metadata().and_then(|data| data.modified()).ok()?;
            all.push((changed, Record::read(&entry.path())?));
        }
        // Another set of features has another record. The newest one ran last.
        all.sort_by_key(|(changed, _)| std::cmp::Reverse(*changed));
        Self::new(all.into_iter().map(|(_, record)| record), name, package)
    }
    fn new(records: impl Iterator<Item = Record>, name: &str, package: &Path) -> Option<Self> {
        let mut units: Vec<_> = records.map(Unit::new).collect();
        let main = units.iter().position(|unit| {
            unit.is_binary() && unit.name == name && unit.package() == Some(package)
        })?;
        let outputs = units.iter().enumerate();
        let outputs: HashMap<_, _> = outputs.map(|(at, unit)| (unit.output("lib"), at)).collect();
        let uses = |unit: &Unit| -> Vec<usize> {
            let paths = unit.record.values("--extern");
            let paths = paths.filter_map(|value| Some(Path::new(value.split_once('=')?.1)));
            paths
                .filter_map(|path| outputs.get(&path.with_extension("")).copied())
                .collect()
        };
        // Depth first, so that each crate comes after those that it uses.
        let mut order: Vec<usize> = Vec::new();
        let mut seen = HashSet::new();
        let mut open = vec![(main, false)];
        loop {
            while let Some((at, done)) = open.pop() {
                if done {
                    order.push(at);
                } else if seen.insert(at) {
                    open.push((at, true));
                    open.extend(uses(&units[at]).into_iter().map(|used| (used, false)));
                }
            }
            // Cargo runs the build scripts of these packages, which can use more crates.
            let packages: HashSet<_> = order.iter().filter_map(|at| units[*at].package()).collect();
            let scripts = (0..units.len()).filter(|at| {
                units[*at].is_build_script()
                    && units[*at]
                        .package()
                        .is_some_and(|package| packages.contains(package))
            });
            open.extend(
                scripts
                    .filter(|at| !seen.contains(at))
                    .map(|at| (at, false)),
            );
            if open.is_empty() {
                break;
            }
        }
        let places: HashMap<_, _> = order
            .iter()
            .enumerate()
            .map(|(to, from)| (*from, to))
            .collect();
        let mut list = Vec::new();
        for at in order {
            let used: BTreeSet<_> = uses(&units[at]).iter().map(|used| places[used]).collect();
            let mut unit = std::mem::take(&mut units[at]);
            unit.uses = used.into_iter().collect();
            if unit.is_build_script() {
                unit.fixed = Some("is a build script");
            } else if unit
                .record
                .values("--crate-type")
                .any(|kind| kind == "proc-macro")
            {
                unit.fixed = Some("runs in the compiler");
            }
            list.push(unit);
        }
        // Views run inside of RXUI, whose own code does not change while it runs.
        let mut frames: Vec<_> = (0..list.len())
            .filter(|at| list[*at].name == "rxui")
            .collect();
        while let Some(at) = frames.pop() {
            list[at].fixed.get_or_insert("runs the views");
            frames.extend(&list[at].uses);
        }
        Some(Self { list })
    }
    /// What the changed crates and those that use them need.
    pub(super) fn effect(&self, file: &Path) -> Effect {
        let has = |unit: &Unit| unit.files.iter().any(|known| known == file);
        let mut changed: Vec<_> = (0..self.list.len())
            .filter(|at| has(&self.list[*at]))
            .collect();
        if changed.is_empty() {
            return Effect::Unused;
        }
        self.add_users(&mut changed);
        for at in &changed {
            let unit = &self.list[*at];
            if let Some(why) = unit.fixed {
                return Effect::Restart(format!("`{}` {why}", unit.name));
            }
        }
        Effect::Reload(changed)
    }
    /// Adds the crates that use one of these. They have copies of its generic code.
    fn add_users(&self, changed: &mut Vec<usize>) {
        for (at, unit) in self.list.iter().enumerate() {
            if !changed.contains(&at) && unit.uses.iter().any(|used| changed.contains(used)) {
                changed.push(at);
            }
        }
        changed.sort_unstable();
    }
    /// Crates that a patch can replace.
    pub(super) fn replaceable(&self) -> impl Iterator<Item = &Unit> {
        self.list.iter().filter(|unit| unit.fixed.is_none())
    }
    /// Directories of the packages.
    pub(super) fn packages(&self) -> BTreeSet<&Path> {
        self.list.iter().filter_map(Unit::package).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, kind: &str, package: &str, uses: &[&str]) -> Record {
        let mut command = vec!["rustc".to_owned(), "--crate-name".into(), name.into()];
        command.extend([
            "--crate-type".into(),
            kind.into(),
            "--out-dir".into(),
            "/out".into(),
        ]);
        command.push(format!("-Cextra-filename=-{kind}.1"));
        for used in uses {
            let file = match *used {
                "macros" => "macros-proc-macro.1.dylib".to_owned(),
                used => format!("{used}-lib.1.rmeta"),
            };
            command.extend(["--extern".into(), format!("{used}=/out/lib{file}")]);
        }
        let variables = [("CARGO_MANIFEST_DIR".to_owned(), package.to_owned())];
        Record {
            command,
            directory: "/work".into(),
            variables: variables.into(),
        }
    }
    fn units() -> Units {
        let records = [
            record("app", "bin", "/app", &["app", "macros"]),
            record("other", "bin", "/app", &["app"]),
            record("app", "lib", "/app", &["core", "rxui"]),
            record("build_script_build", "bin", "/core", &["generator"]),
            record("generator", "lib", "/generator", &[]),
            record("build_script_build", "bin", "/unrelated", &[]),
            record("core", "lib", "/core", &[]),
            record("rxui", "lib", "/rxui", &["rxui_draw"]),
            record("rxui_draw", "lib", "/draw", &[]),
            record("macros", "proc-macro", "/macros", &[]),
        ];
        let mut units = Units::new(records.into_iter(), "app", Path::new("/app")).unwrap();
        for unit in &mut units.list {
            let kind = unit.record.value("--crate-type").unwrap();
            unit.files = vec![format!("/{}-{kind}.rs", unit.name).into()];
        }
        units
    }
    fn reloads(units: &Units, file: &str) -> Vec<String> {
        match units.effect(Path::new(file)) {
            Effect::Reload(changed) => {
                let list = changed.iter().map(|at| &units.list[*at]);
                list.map(|unit| {
                    format!(
                        "{} {}",
                        unit.name,
                        unit.record.value("--crate-type").unwrap()
                    )
                })
                .collect()
            }
            effect => panic!("{file}: {effect:?}"),
        }
    }
    #[test]
    fn an_edit_reaches_every_crate_that_uses_the_file() {
        let units = units();
        assert_eq!(reloads(&units, "/app-bin.rs"), ["app bin"]);
        assert_eq!(reloads(&units, "/app-lib.rs"), ["app lib", "app bin"]);
        assert_eq!(
            reloads(&units, "/core-lib.rs"),
            ["core lib", "app lib", "app bin"]
        );
    }
    #[test]
    fn code_that_cannot_be_replaced_restarts() {
        let units = units();
        for (file, reason) in [
            ("/rxui_draw-lib.rs", "`rxui_draw` runs the views"),
            (
                "/build_script_build-bin.rs",
                "`build_script_build` is a build script",
            ),
            (
                "/generator-lib.rs",
                "`build_script_build` is a build script",
            ),
            ("/macros-proc-macro.rs", "`macros` runs in the compiler"),
        ] {
            assert_eq!(
                units.effect(Path::new(file)),
                Effect::Restart(reason.into())
            );
        }
        assert_eq!(units.effect(Path::new("/notes.rs")), Effect::Unused);
        assert_eq!(units.effect(Path::new("/other-bin.rs")), Effect::Unused);
        assert!(!units.packages().contains(Path::new("/unrelated")));
    }
    #[test]
    fn a_missing_executable_is_noticed() {
        let records = [record("app", "lib", "/app", &[])];
        assert!(Units::new(records.into_iter(), "app", Path::new("/app")).is_none());
    }
    #[test]
    fn names_with_spaces_and_later_rules_are_read() {
        let list = "/out/app.d: src/main.rs src/my\\ file.rs /abs/x.txt\n\nsrc/main.rs:\n";
        assert_eq!(
            dependencies(list),
            ["src/main.rs", "src/my file.rs", "/abs/x.txt"]
        );
        assert!(dependencies("").is_empty());
    }
}
