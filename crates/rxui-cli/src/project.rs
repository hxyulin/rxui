//! Create a standalone application and build a local release with Cargo.
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

type Failure = Box<dyn std::error::Error + Send + Sync>;
pub(crate) const HELP: &str = "rxui new <directory> [--path <rxui crate>]\nrxui bundle";

pub(crate) fn run() -> Option<ExitCode> {
    let mut args = env::args_os().skip(1);
    let command = args.next()?;
    if command != "new" && command != "bundle" {
        return None;
    }
    let args = args.collect::<Vec<_>>();
    let result = match args.as_slice() {
        [help] if help == "--help" || help == "-h" => {
            println!("{HELP}");
            return Some(ExitCode::SUCCESS);
        }
        [dir] if command == "new" => new(dir.as_ref(), None),
        [dir, flag, path] if command == "new" && flag == "--path" => {
            new(dir.as_ref(), Some(path.as_ref()))
        }
        [] if command == "bundle" => bundle(),
        _ => {
            eprintln!("{HELP}");
            return Some(ExitCode::from(2));
        }
    };
    Some(match result {
        Ok(path) => {
            println!("{}", path.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("rxui: {error}");
            ExitCode::FAILURE
        }
    })
}

fn name(path: &Path) -> Result<&str, Failure> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    if !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        || matches!(name, "deps" | "examples" | "build" | "incremental" | "rxui")
    {
        return Err(
            "choose a project name starting with a letter, using ASCII letters, digits, - or _"
                .into(),
        );
    }
    Ok(name)
}

fn new(dir: &Path, library: Option<&Path>) -> Result<PathBuf, Failure> {
    let name = name(dir)?;
    let id = format!("org.example.{}", name.replace('_', "-"));
    let version = env!("CARGO_PKG_VERSION");
    let rust = env!("CARGO_PKG_RUST_VERSION");
    let dependency = match library {
        Some(path) => {
            let path = path
                .canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            let manifest = path.join("Cargo.toml");
            if !manifest.is_file()
                || !packages(&metadata_in(&path)?).any(|p| {
                    p["name"] == "rxui" && p["version"] == version && is_manifest(p, &manifest)
                })
            {
                return Err(format!(
                    "--path needs the rxui {version} crate directory, usually crates/rxui"
                )
                .into());
            }
            format!(
                "{{ path = {}, version = \"={version}\" }}",
                serde_json::to_string(&path)?
            )
        }
        None if version.contains('-') => {
            return Err(
                "this CLI is a development build. Pass --path /path/to/rxui/crates/rxui".into(),
            );
        }
        None => format!("\"{version}\""),
    };
    let manifest = format!(
        r#"[package]
name = "{name}"
version = "0.1.0"
edition = "2024"
rust-version = "{rust}"

[package.metadata.rxui]
id = "{id}"

[dependencies]
rxui = {dependency}

[profile.release]
strip = "symbols"

[workspace]
"#
    );
    // Never put template files into a directory that already exists.
    fs::create_dir(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    fs::create_dir(dir.join("src"))?;
    fs::write(dir.join("Cargo.toml"), manifest)?;
    fs::write(dir.join(".gitignore"), "/target\n")?;
    let main = include_str!("../templates/main.rs").replace("APP_ID", &id);
    fs::write(dir.join("src/main.rs"), main)?;
    eprintln!(
        "Run cargo test and cargo run in {}. Use rxui bundle for a local release.",
        dir.display()
    );
    Ok(dir.to_owned())
}

pub(crate) fn metadata() -> Result<Value, Failure> {
    metadata_in(&env::current_dir()?)
}

fn metadata_in(dir: &Path) -> Result<Value, Failure> {
    let output = Command::new("cargo")
        .current_dir(dir)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if !output.status.success() {
        return Err("cargo cannot read this workspace".into());
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn packages(data: &Value) -> impl Iterator<Item = &Value> {
    data["packages"].as_array().into_iter().flatten()
}

fn is_manifest(package: &Value, path: &Path) -> bool {
    package["manifest_path"].as_str().is_some_and(|name| {
        let manifest = Path::new(name);
        manifest == path
            || manifest
                .canonicalize()
                .is_ok_and(|p| path.canonicalize().is_ok_and(|q| p == q))
    })
}

fn bundle() -> Result<PathBuf, Failure> {
    let data = metadata()?;
    let manifest = env::current_dir()?.join("Cargo.toml");
    let package = packages(&data)
        .find(|p| is_manifest(p, &manifest))
        .ok_or("run rxui bundle in the application's package directory")?;
    let id = package["metadata"]["rxui"]["id"]
        .as_str()
        .ok_or("set package.metadata.rxui.id in Cargo.toml to the ID passed to App::new")?;
    if !id
        .split('.')
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    {
        return Err("use letters, digits, dashes and dots in package.metadata.rxui.id".into());
    }
    let name = name(Path::new(
        package["name"].as_str().ok_or("missing package name")?,
    ))?;
    let version = package["version"]
        .as_str()
        .ok_or("missing package version")?;
    let output = Command::new("cargo")
        .args([
            "build",
            "--release",
            "--bin",
            name,
            "--message-format=json-render-diagnostics",
        ])
        .stderr(Stdio::inherit())
        .output()?;
    if !output.status.success() {
        return Err("the release build failed".into());
    }
    // Use the artifact path reported by Cargo, including custom target directories.
    let mut binary = None;
    for line in output.stdout.split(|&byte| byte == b'\n') {
        let Ok(message) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        if message["target"]["name"] == "rxui_core"
            && message["features"].as_array().is_some_and(|features| {
                features
                    .iter()
                    .any(|f| f == "devtools" || f == "hot-reload")
            })
        {
            eprintln!(
                "rxui: this release includes development tools. Check your Cargo features before distribution."
            );
        }
        if message["package_id"] == package["id"]
            && message["target"]["name"] == name
            && let Some(path) = message["executable"].as_str()
        {
            binary = Some(PathBuf::from(path));
        }
    }
    let binary = binary.ok_or("cargo did not report a release executable")?;
    package_binary(&binary, name, id, version)
}

fn package_binary(binary: &Path, name: &str, id: &str, version: &str) -> Result<PathBuf, Failure> {
    let out = binary
        .parent()
        .ok_or("missing executable directory")?
        .join("bundle");
    if cfg!(target_os = "macos") {
        let app = out.join(format!("{name}.app"));
        let contents = app.join("Contents");
        let executable = contents.join("MacOS");
        fs::create_dir_all(&executable)?;
        fs::copy(binary, executable.join(name))?;
        let version = version.split(['-', '+']).next().unwrap_or(version);
        fs::write(
            contents.join("Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key><string>{name}</string>
    <key>CFBundleIdentifier</key><string>{id}</string>
    <key>CFBundleName</key><string>{name}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>{version}</string>
    <key>CFBundleVersion</key><string>{version}</string>
    <key>LSMinimumSystemVersion</key><string>14.0</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
            ),
        )?;
        // The linker signs only the executable. Adding Info.plist requires a new, local
        // ad hoc signature over the whole bundle. Never select a distribution identity.
        let signed = Command::new("codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(&app)
            .status()?;
        if !signed.success() {
            return Err("codesign could not sign the local application".into());
        }
        Ok(app)
    } else if cfg!(target_os = "linux") {
        let root = out.join(name);
        let apps = root.join("share/applications");
        fs::create_dir_all(root.join("bin"))?;
        fs::create_dir_all(&apps)?;
        fs::copy(binary, root.join("bin").join(name))?;
        fs::write(
            apps.join(format!("{id}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec={name}\nStartupWMClass={id}\nTerminal=false\n"
            ),
        )?;
        Ok(root)
    } else {
        Ok(binary.to_owned())
    }
}
