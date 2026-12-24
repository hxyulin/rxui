//! Finds the application in the workspace and builds it with Cargo.
use super::{objects::Failure, relative, units::Units, wrapper};
use crate::arguments::{Dev, Target};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// A profile of its own keeps the developer's build output as it is.
const PROFILE: &str = "rxui-dev";

/// The application to run, and how to build it.
pub(super) struct Project {
    pub(super) name: String,
    pub(super) arguments: Vec<String>,
    root: PathBuf,
    package: Package,
    /// `--bin` or `--example`.
    kind: &'static str,
    features: Vec<String>,
    default_features: bool,
    /// Directories of the packages in the workspace.
    packages: Vec<PathBuf>,
    /// All build output of the workspace.
    output: PathBuf,
}
#[derive(Clone, Debug)]
struct Package {
    name: String,
    directory: PathBuf,
}
/// A successful build.
#[derive(Default)]
pub(super) struct Built {
    pub(super) executable: PathBuf,
    units: Units,
    /// Files that Cargo or a build script reads, but not rustc.
    configuration: Vec<PathBuf>,
    output: PathBuf,
}

fn cargo() -> Command {
    Command::new("cargo")
}
fn metadata() -> Result<Value, Failure> {
    let output = cargo()
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if !output.status.success() {
        return Err("cargo cannot read this workspace".into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}
fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}
fn items<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value[key].as_array().into_iter().flatten()
}
fn directory(package: &Value) -> PathBuf {
    let manifest = Path::new(text(package, "manifest_path"));
    manifest.parent().unwrap_or(manifest).to_owned()
}
fn has_kind(target: &Value, kind: &str) -> bool {
    items(target, "kind").any(|this| this == kind)
}

impl Project {
    pub(super) fn find(options: &Dev) -> Result<Self, Failure> {
        Self::choose(&metadata()?, options, &std::env::current_dir()?).map_err(Into::into)
    }
    /// Like `cargo run`: the package of this directory or the default ones, and the only
    /// executable in them.
    fn choose(metadata: &Value, options: &Dev, here: &Path) -> Result<Self, String> {
        let all = || items(metadata, "packages");
        let around = all().filter(|package| here.starts_with(directory(package)));
        // The root package contains the directories of the others.
        let inner = around.max_by_key(|package| directory(package).as_os_str().len());
        let root = Path::new(text(metadata, "workspace_root"));
        let candidates: Vec<_> = match (&options.package, inner) {
            (Some(name), _) => all()
                .filter(|package| text(package, "name") == name)
                .collect(),
            (None, Some(package)) if here != root => vec![package],
            _ => {
                let default = |package: &&Value| {
                    items(metadata, "workspace_default_members").any(|id| *id == package["id"])
                };
                all().filter(default).collect()
            }
        };
        if let (Some(name), []) = (&options.package, &candidates[..]) {
            return Err(format!("this workspace has no package `{name}`"));
        }
        let (kind, wanted) = match &options.target {
            Some(Target::Example(name)) => ("example", Some(name.as_str())),
            Some(Target::Binary(name)) => ("bin", Some(name.as_str())),
            None => ("bin", None),
        };
        let mut found = Vec::new();
        for package in candidates {
            let default = package["default_run"].as_str();
            for target in items(package, "targets").filter(|target| has_kind(target, kind)) {
                let name = text(target, "name");
                if wanted.or(default).is_none_or(|wanted| wanted == name) {
                    found.push((package, name));
                }
            }
        }
        let (package, name) = match (&found[..], wanted) {
            ([one], _) => *one,
            ([], Some(name)) => return Err(format!("there is no {kind} `{name}`")),
            ([], None) => return Err("there is no application here; choose one with -p".into()),
            (several, _) => {
                let names: Vec<_> = several
                    .iter()
                    .map(|(package, name)| format!("-p {} --{kind} {name}", text(package, "name")))
                    .collect();
                return Err(format!("choose one of these: {}", names.join(", ")));
            }
        };
        let mut features = options.features.clone();
        // An application can also pass on the feature of a crate between it and `rxui`.
        let chosen = |feature: &String| feature.ends_with("hot-reload");
        match hot_reload(package) {
            Some(feature) => features.push(feature),
            None if features.iter().any(chosen) => {}
            None => {
                return Err(format!(
                    "`{}` does not depend on rxui itself; add it, or turn on its hot-reload \
                     feature through another crate with --features",
                    text(package, "name")
                ));
            }
        }
        Ok(Self {
            name: name.to_owned(),
            arguments: options.arguments.clone(),
            root: root.to_owned(),
            package: Package {
                name: text(package, "name").to_owned(),
                directory: directory(package),
            },
            kind: if kind == "bin" { "--bin" } else { "--example" },
            features,
            default_features: options.default_features,
            packages: all().map(directory).collect(),
            output: text(metadata, "target_directory").into(),
        })
    }
    pub(super) fn packages(&self) -> impl Iterator<Item = &Path> {
        self.packages.iter().map(PathBuf::as_path)
    }
    /// Files that decide how Cargo builds the workspace.
    pub(super) fn files(&self) -> Vec<PathBuf> {
        let root = [
            "Cargo.toml",
            "Cargo.lock",
            ".cargo/config.toml",
            "rust-toolchain.toml",
            "rust-toolchain",
        ];
        let packages = self.packages().map(|package| package.join("Cargo.toml"));
        packages
            .chain(root.map(|name| self.root.join(name)))
            .collect()
    }
    /// A path as the developer would write it.
    pub(super) fn short(&self, file: &Path) -> String {
        relative(file, &self.root)
    }

    /// Builds the application. Returns nothing if Cargo has reported an error.
    pub(super) fn build(&self) -> Result<Option<Built>, Failure> {
        let records = self
            .output
            .join(PROFILE)
            .join(concat!("records-", env!("CARGO_PKG_VERSION")));
        // Without records, Cargo has to compile everything again to make them.
        if !records.exists() && self.output.join(PROFILE).exists() {
            self.clean()?;
        }
        let Some(built) = self.build_with(&records)? else {
            return Ok(None);
        };
        if !built.units.list.is_empty() {
            return Ok(Some(built));
        }
        // A copy of the workspace that shares the target directory has replaced them.
        self.clean()?;
        match self.build_with(&records)? {
            Some(built) if built.units.list.is_empty() => {
                Err("cannot find out how cargo compiled the application".into())
            }
            built => Ok(built),
        }
    }
    fn clean(&self) -> Result<(), Failure> {
        let mut command = cargo();
        command.args(["clean", "--quiet"]).args(profile());
        if !command.status()?.success() {
            return Err("cargo cannot remove old build output".into());
        }
        Ok(())
    }
    fn build_with(&self, records: &Path) -> Result<Option<Built>, Failure> {
        fs::create_dir_all(records)?;
        let mut command = cargo();
        command
            .args(["build", "--message-format=json-render-diagnostics"])
            .args(["-p", &self.package.name, self.kind, &self.name])
            .args(profile())
            // Only incremental compilation is fast enough, and it tells which crates have
            // a path.
            .env("CARGO_INCREMENTAL", "1")
            .stdout(Stdio::piped());
        if !self.features.is_empty() {
            command.args(["--features", &self.features.join(",")]);
        }
        if !self.default_features {
            command.arg("--no-default-features");
        }
        wrapper::wrap(&mut command, records, configured_wrapper().as_deref())?;
        let mut child = command.spawn()?;
        let mut executable = None;
        let mut configuration = self.files();
        for line in BufReader::new(child.stdout.take().unwrap()).lines() {
            // A build script can print other lines.
            let Ok(message) = serde_json::from_str::<Value>(&line?) else {
                continue;
            };
            match text(&message, "reason") {
                "compiler-artifact" => {
                    let target = &message["target"];
                    if text(target, "name") == self.name
                        && has_kind(target, self.kind.trim_start_matches('-'))
                        && let Some(path) = message["executable"].as_str()
                    {
                        executable = Some(PathBuf::from(path));
                    }
                }
                "build-script-executed" => {
                    if let Some(package) = local_package(text(&message, "package_id")) {
                        configuration.push(package.join("Cargo.toml"));
                        let output = Path::new(text(&message, "out_dir"));
                        configuration.extend(script_files(output, package));
                    }
                }
                _ => {}
            }
        }
        if !child.wait()?.success() {
            return Ok(None);
        }
        let executable = executable.ok_or("cargo built no executable")?;
        let name = self.name.replace('-', "_");
        let units = Units::read(records, &name, &self.package.directory).unwrap_or_default();
        let manifests = units
            .packages()
            .into_iter()
            // There may be no build script yet.
            .flat_map(|package| ["Cargo.toml", "build.rs"].map(|file| package.join(file)));
        configuration.extend(manifests);
        Ok(Some(Built {
            executable,
            units,
            configuration,
            output: self.output.clone(),
        }))
    }
}
fn profile() -> [String; 6] {
    [
        "--profile".into(),
        PROFILE.into(),
        "--config".into(),
        format!("profile.{PROFILE}.inherits=\"dev\""),
        "--config".into(),
        // `subsecond` does nothing without them.
        format!("profile.{PROFILE}.debug-assertions=true"),
    ]
}
/// The feature that lets the application load changed code.
fn hot_reload(package: &Value) -> Option<String> {
    if text(package, "name") == "rxui" {
        return Some("hot-reload".into());
    }
    let mut dependencies = items(package, "dependencies");
    let rxui = dependencies.find(|dependency| text(dependency, "name") == "rxui")?;
    let name = rxui["rename"].as_str().unwrap_or("rxui");
    Some(format!("{name}/hot-reload"))
}
/// The directory of a package that has a path.
fn local_package(id: &str) -> Option<&Path> {
    let path = id.strip_prefix("path+file://")?;
    Some(Path::new(
        path.split_once('#').map_or(path, |(path, _)| path),
    ))
}
/// Files that a build script has asked Cargo to watch.
fn script_files(output: &Path, package: &Path) -> Vec<PathBuf> {
    // Cargo 1.100 moved the output of the script.
    let printed = ["../run/stdout", "../output"];
    let printed = printed
        .iter()
        .find_map(|name| fs::read_to_string(output.join(name)).ok());
    let mut files = Vec::new();
    for line in printed.unwrap_or_default().lines() {
        let line = line.strip_prefix("cargo::").or(line.strip_prefix("cargo:"));
        if let Some(path) = line.and_then(|line| line.strip_prefix("rerun-if-changed=")) {
            add_files(&package.join(path), &mut files);
        }
    }
    files
}
fn add_files(path: &Path, files: &mut Vec<PathBuf>) {
    match fs::read_dir(path) {
        Ok(entries) => {
            for entry in entries.flatten() {
                add_files(&entry.path(), files);
            }
        }
        Err(_) => files.push(path.to_owned()),
    }
}
/// The rustc wrapper from the developer's environment or Cargo configuration.
fn configured_wrapper() -> Option<PathBuf> {
    if let Some(wrapper) = std::env::var_os("RUSTC_WRAPPER") {
        // An empty one turns off the one in the configuration.
        return Some(PathBuf::from(wrapper)).filter(|path| !path.as_os_str().is_empty());
    }
    // Cargo has no stable way to ask for its configuration. Without an answer, the build
    // works, but does not use the wrapper.
    let output = cargo()
        .args(["-Zunstable-options", "config", "get", "--show-origin"])
        .arg("build.rustc-wrapper")
        .env("RUSTC_BOOTSTRAP", "1")
        .output()
        .ok()?;
    parse_wrapper(&String::from_utf8_lossy(&output.stdout))
}
/// Reads `build.rustc-wrapper = "sccache" # /home/me/.cargo/config.toml`.
fn parse_wrapper(answer: &str) -> Option<PathBuf> {
    let line = answer
        .lines()
        .find_map(|line| line.strip_prefix("build.rustc-wrapper = "))?;
    let (value, origin) = line.rsplit_once(" # ")?;
    let wrapper = PathBuf::from(serde_json::from_str::<String>(value).ok()?);
    if wrapper.as_os_str().is_empty() {
        return None;
    }
    // A name comes from PATH. A path starts at the directory with `.cargo`.
    let base = Path::new(origin).parent().and_then(Path::parent);
    Some(match base {
        Some(base) if wrapper.components().count() > 1 => base.join(wrapper),
        _ => wrapper,
    })
}

impl Built {
    pub(super) fn units(&self) -> &Units {
        &self.units
    }
    /// Everything that an edit can change. Build scripts write into the output.
    pub(super) fn files(&self) -> Vec<PathBuf> {
        let units = self.units.list.iter().flat_map(|unit| &unit.files);
        let files = units.chain(&self.configuration);
        files
            .filter(|file| !file.starts_with(&self.output))
            .cloned()
            .collect()
    }
    pub(super) fn is_configuration(&self, file: &Path) -> bool {
        self.configuration.iter().any(|known| known == file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn package(name: &str, targets: &[(&str, &str)]) -> Value {
        let targets = targets
            .iter()
            .map(|(kind, name)| json!({ "kind": [kind], "name": name }));
        json!({
            "id": name,
            "name": name,
            "manifest_path": format!("/work/{name}/Cargo.toml"),
            "targets": targets.collect::<Vec<_>>(),
            "dependencies": [{ "name": "rxui", "rename": null }],
        })
    }
    fn workspace() -> Value {
        let mut tools = package("tools", &[("bin", "one"), ("bin", "two")]);
        tools["dependencies"] = json!([{ "name": "rxui", "rename": "ui" }]);
        json!({
            "packages": [
                package("app", &[("lib", "app"), ("bin", "app"), ("example", "small")]),
                tools,
                package("core", &[("lib", "core")]),
            ],
            "workspace_root": "/work",
            "workspace_default_members": ["app", "tools", "core"],
            "target_directory": "/work/target",
        })
    }
    fn choose(
        package: Option<&str>,
        target: Option<Target>,
        here: &str,
    ) -> Result<Project, String> {
        let options = Dev {
            package: package.map(str::to_owned),
            target,
            ..Dev::default()
        };
        Project::choose(&workspace(), &options, Path::new(here))
    }
    #[test]
    fn the_application_is_the_one_that_cargo_would_run() {
        let app = choose(None, None, "/work/app/src").unwrap();
        assert_eq!((&*app.name, app.kind), ("app", "--bin"));
        assert_eq!(app.features, ["rxui/hot-reload"]);
        let one = choose(Some("tools"), Some(Target::Binary("one".into())), "/work").unwrap();
        assert_eq!((&*one.name, &*one.features[0]), ("one", "ui/hot-reload"));
        let small = Target::Example("small".into());
        assert_eq!(
            choose(None, Some(small), "/work").unwrap().kind,
            "--example"
        );
    }
    #[test]
    fn an_unclear_choice_names_the_options() {
        let error = |package, target, here| choose(package, target, here).err().unwrap();
        assert_eq!(
            error(Some("tools"), None, "/work"),
            "choose one of these: -p tools --bin one, -p tools --bin two"
        );
        assert!(error(None, None, "/work").contains("-p app --bin app"));
        assert!(error(Some("core"), None, "/work").contains("no application"));
        assert!(error(Some("none"), None, "/work").contains("`none`"));
        let none = Some(Target::Binary("none".into()));
        assert_eq!(error(None, none, "/work/app"), "there is no bin `none`");
    }
    #[test]
    fn an_application_without_rxui_needs_the_feature_of_another_crate() {
        let mut workspace = workspace();
        workspace["packages"][0]["dependencies"] = json!([{ "name": "ui-kit", "rename": null }]);
        let find = |features: &[&str]| {
            let options = Dev {
                package: Some("app".into()),
                features: features.iter().map(|&feature| feature.to_owned()).collect(),
                default_features: true,
                ..Dev::default()
            };
            Project::choose(&workspace, &options, Path::new("/work"))
        };
        let error = find(&["ui-kit/extra"]).err().unwrap();
        assert!(error.contains("`app` does not depend on rxui itself"));
        let found = find(&["ui-kit/hot-reload"]).unwrap();
        assert_eq!(found.features, ["ui-kit/hot-reload"]);
    }
    #[test]
    fn the_wrapper_of_the_configuration_is_understood() {
        let parse = |answer: &str| parse_wrapper(answer);
        let line = "build.rustc-wrapper = \"sccache\" # /home/me/.cargo/config.toml\n";
        assert_eq!(parse(line), Some("sccache".into()));
        let line = "build.rustc-wrapper = \"tools/wrap\" # /work/.cargo/config.toml";
        assert_eq!(parse(line), Some("/work/tools/wrap".into()));
        let line = "build.rustc-wrapper = \"/a/wrap\" # environment variable `X`";
        assert_eq!(parse(line), Some("/a/wrap".into()));
        let line = "build.rustc-wrapper = \"\" # /work/.cargo/config.toml";
        assert_eq!(parse(line), None);
        assert_eq!(parse(""), None);
    }
    #[test]
    fn packages_with_a_path_are_recognized() {
        let id = "path+file:///work/app#demo@0.1.0";
        assert_eq!(local_package(id), Some(Path::new("/work/app")));
        assert_eq!(local_package("registry+https://github.com/x#libc@1"), None);
    }
}
