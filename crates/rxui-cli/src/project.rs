//! Create a standalone application and build a local release with Cargo.
mod assets;
mod installer;
use assets::Assets;
use serde_json::Value;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

type Failure = Box<dyn std::error::Error + Send + Sync>;
#[cfg(not(unix))]
pub(crate) const HELP: &str = "rxui new <directory> [--path <rxui crate>]\nrxui bundle [--archive | --installer]\nrxui web --flux FILE.rs TYPE CTOR OUT.html";
const WEB_HELP: &str = "Usage: rxui web --flux FILE.rs TYPE CONSTRUCTOR OUTPUT.html [--host MODULE.mjs [--wasm ENGINE.wasm]]\n\
    Build a standalone HTML page from an RXUI view and a zero-argument constructor.\n\
    This experimental target needs a local RXUI checkout with the Flux build tools.\n\
    Set RXUI_SOURCE to the checkout root when using an installed CLI.";
const NEW_HELP: &str = "Usage: rxui new <directory> [--path <rxui crate>]\n\
    Create a desktop application in a new directory. For a development checkout,\n\
    pass --path with the path to its crates/rxui directory.";
const BUNDLE_HELP: &str = "Usage: rxui bundle [--archive | --installer]\n\
    Build a local release from the application's Cargo package directory or a subdirectory.\n\
    Set package.metadata.rxui.id in Cargo.toml to the ID passed to App::new.\n\
    The binary target must have the package name.\n\
    --archive requires Cargo.lock and builds a native .zip or .tar.gz for distribution.\n\
    --installer requires Cargo.lock and builds a DMG, DEB or MSI with system tools.";

pub(crate) fn run() -> Option<ExitCode> {
    let mut args = env::args_os().skip(1);
    let command = args.next()?;
    let help = if command == "new" {
        NEW_HELP
    } else if command == "bundle" {
        BUNDLE_HELP
    } else if command == "web" {
        WEB_HELP
    } else {
        return None;
    };
    let args = args.collect::<Vec<_>>();
    let result = match args.as_slice() {
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{help}");
            return Some(ExitCode::SUCCESS);
        }
        [flag] | [_, flag] if command == "new" && flag == "--path" => {
            eprintln!("rxui: --path needs a directory\n{help}");
            return Some(ExitCode::from(2));
        }
        [dir] if command == "new" => new(dir.as_ref(), None),
        [dir, flag, path] if command == "new" && flag == "--path" => {
            new(dir.as_ref(), Some(path.as_ref()))
        }
        [] if command == "bundle" => bundle(Bundle::Local),
        [flag] if command == "bundle" && flag == "--archive" => bundle(Bundle::Archive),
        [flag] if command == "bundle" && flag == "--installer" => bundle(Bundle::Installer),
        [flag, source, view, constructor, output, extra @ ..]
            if command == "web" && flag == "--flux" =>
        {
            match extra {
                [] => {}
                [host, _] if host == "--host" => {}
                [host, _, wasm, _] if host == "--host" && wasm == "--wasm" => {}
                _ => {
                    eprintln!("{help}");
                    return Some(ExitCode::from(2));
                }
            }
            flux(source.as_ref(), view, constructor, output.as_ref(), extra)
        }
        _ => {
            eprintln!("{help}");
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

fn flux(
    source: &Path,
    view: &std::ffi::OsStr,
    constructor: &std::ffi::OsStr,
    output: &Path,
    extra: &[std::ffi::OsString],
) -> Result<PathBuf, Failure> {
    if !source.is_file() {
        return Err(format!("cannot find view source `{}`", source.display()).into());
    }
    let root = env::var_os("RXUI_SOURCE")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let script = root.join("experiments/flux-js/build-app.mjs");
    if !script.is_file() {
        return Err(
            "set RXUI_SOURCE to an RXUI checkout containing experiments/flux-js/build-app.mjs"
                .into(),
        );
    }
    let result = Command::new("node")
        .arg(script)
        .arg(source)
        .arg(view)
        .arg(constructor)
        .arg(output)
        .args(extra)
        .status()
        .map_err(|e| format!("cannot run the Flux builder with Node.js: {e}"))?;
    if !result.success() {
        return Err("Flux build failed".into());
    }
    Ok(output.to_owned())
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
    {
        return Err(format!(
            "invalid project name in `{}`; use ASCII letters, digits, - or _, starting with a letter",
            path.display()
        )
        .into());
    }
    // A project created on another system should still build on Windows.
    let upper = name.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        );
    // The executable must not shadow a directory in target/release, including
    // the one this command creates. Account for case-insensitive filesystems.
    let directory = matches!(
        upper.as_str(),
        "DEPS" | "EXAMPLES" | "BUILD" | "INCREMENTAL" | "BUNDLE"
    );
    if device || directory || name == "rxui" {
        return Err(format!("`{name}` is a reserved project name; choose another name").into());
    }
    Ok(name)
}

// A published candidate must select the matching library even after a newer
// candidate or the stable release appears. Local snapshots require --path.
fn registry_dependency(version: &str) -> Result<String, Failure> {
    match version.split_once('-') {
        None => Ok(format!("\"{version}\"")),
        Some((_, pre)) if pre.starts_with("rc.") => Ok(format!("\"={version}\"")),
        _ => Err("this CLI is a development build. Pass --path /path/to/rxui/crates/rxui".into()),
    }
}

#[test]
fn starter_matches_the_cli_release_channel() {
    assert!(registry_dependency("0.3.0-dev").is_err());
    assert!(registry_dependency("0.3.0-dev.1").is_err());
    assert_eq!(
        registry_dependency("0.3.0-rc.1").unwrap(),
        r#""=0.3.0-rc.1""#
    );
    assert_eq!(registry_dependency("0.3.0").unwrap(), r#""0.3.0""#);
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
                .map_err(|e| format!("cannot resolve --path `{}`: {e}", path.display()))?;
            let manifest = path.join("Cargo.toml");
            if !manifest.is_file()
                || !packages(&metadata_in(&path)?).any(|p| {
                    p["name"] == "rxui" && p["version"] == version && is_manifest(p, &manifest)
                })
            {
                return Err(format!(
                    "--path needs the rxui {version} crate directory, usually crates/rxui; got `{}`",
                    path.display()
                )
                .into());
            }
            format!(
                "{{ path = {}, version = \"={version}\" }}",
                serde_json::to_string(&path)?
            )
        }
        None => registry_dependency(version)?,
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
    if let Some(parent) = dir.parent().filter(|path| !path.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create parent directory `{}`: {e}", parent.display()))?;
    }
    // Create the destination separately so concurrent commands never reuse it.
    fs::create_dir(dir).map_err(|e| {
        if e.kind() == io::ErrorKind::AlreadyExists {
            format!("`{}` already exists; choose a new directory", dir.display())
        } else {
            format!("cannot create `{}`: {e}", dir.display())
        }
    })?;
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

#[derive(PartialEq)]
enum Bundle {
    Local,
    Archive,
    Installer,
}

fn bundle(mode: Bundle) -> Result<PathBuf, Failure> {
    let directory = env::current_dir()?;
    let manifest = directory
        .ancestors()
        .map(|path| path.join("Cargo.toml"))
        .find(|path| path.is_file())
        .ok_or("no Cargo.toml found; run rxui bundle inside the application's Cargo package")?;
    let data = metadata()?;
    let package = packages(&data)
        .find(|p| is_manifest(p, &manifest))
        .ok_or("run rxui bundle inside the application's Cargo package")?;
    let id = package["metadata"]["rxui"]["id"]
        .as_str()
        .ok_or("set package.metadata.rxui.id in Cargo.toml to the ID passed to App::new")?;
    if !id
        .split('.')
        .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
    {
        return Err("use letters, digits, dashes and dots in package.metadata.rxui.id".into());
    }
    let assets = Assets::read(
        manifest.parent().ok_or("missing package directory")?,
        &package["metadata"]["rxui"],
    )?;
    let documents = document_types(&package["metadata"]["rxui"]["document_types"])?;
    let name = name(Path::new(
        package["name"].as_str().ok_or("missing package name")?,
    ))?;
    let has_binary = package["targets"].as_array().is_some_and(|targets| {
        targets.iter().any(|target| {
            target["name"] == name
                && target["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
        })
    });
    if !has_binary {
        return Err(format!(
            "package `{name}` needs a binary target named `{name}`; set the binary name in Cargo.toml"
        )
        .into());
    }
    let version = package["version"]
        .as_str()
        .ok_or("missing package version")?;
    let resource = assets.windows_icon()?;
    let mut build = Command::new("cargo");
    build.args([
        if resource.is_some() { "rustc" } else { "build" },
        "--release",
        "--bin",
        name,
        "--message-format=json-render-diagnostics",
    ]);
    // Match the archive label to the actual build even with a Cargo default target.
    let host = if mode != Bundle::Local {
        let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let output = Command::new(rustc)
            .args(["--print", "host-tuple"])
            .output()?;
        if !output.status.success() {
            return Err("rustc could not report the host target".into());
        }
        let host = String::from_utf8(output.stdout)?.trim().to_owned();
        build.args(["--locked", "--target", &host]);
        Some(host)
    } else {
        None
    };
    if let Some(resource) = &resource {
        let mut arg = std::ffi::OsString::from("link-arg=");
        arg.push(resource.path().join("app.res"));
        build.args(["--", "-C"]).arg(arg);
    }
    let output = build
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| format!("cannot run cargo build: {error}"))?;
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
            if mode != Bundle::Local {
                return Err(
                    "disable devtools and hot-reload before creating a distribution archive".into(),
                );
            }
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
    let out = binary
        .parent()
        .ok_or("missing executable directory")?
        .join("bundle");
    // Build locally and for distribution in a fresh tree. The packaged
    // application may omit files that were present on the previous run.
    fs::create_dir_all(&out)?;
    let stage = tempfile::tempdir_in(&out)?;
    let app = package_binary(
        stage.path(),
        &binary,
        name,
        id,
        version,
        &documents,
        &assets,
    )?;
    let root = if cfg!(windows) && assets.has_files() {
        app.parent()
            .ok_or("missing Windows application directory")?
    } else {
        &app
    };
    if host.is_none() {
        if app == binary {
            // Windows without assets now uses the Cargo executable directly.
            let old = out.join(name);
            if is_local_bundle(&old, name) {
                fs::rename(old, stage.path().join(".previous"))?;
            }
            return Ok(binary);
        }
        let marker = local_marker(root);
        fs::create_dir_all(marker.parent().ok_or("missing marker directory")?)?;
        fs::write(marker, name)?;
    }
    if cfg!(target_os = "macos") {
        // The linker signs only the executable. Adding Info.plist requires a new, local
        // ad hoc signature over the whole bundle. Never select a distribution identity.
        let signed = Command::new("codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(&app)
            .status()?;
        if !signed.success() {
            return Err("codesign could not sign the local application".into());
        }
    }
    let Some(host) = host else {
        return install_local(stage, &out, &app, name);
    };
    let stem = format!("{name}-{version}-{host}");
    let file = if mode == Bundle::Installer {
        installer::create(stage.path(), root, &stem, package, &host)?
    } else {
        archive_bundle(stage.path(), root, &stem)?
    };
    let destination = out.join(file.file_name().ok_or("missing package filename")?);
    fs::rename(file, &destination)?;
    Ok(destination)
}

/// Local bundles are replaceable build outputs. Never mark archives or installers.
fn local_marker(root: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        root.join("Contents/Resources/.rxui-bundle")
    } else {
        root.join(".rxui-bundle")
    }
}

fn is_local_bundle(root: &Path, name: &str) -> bool {
    let marker = local_marker(root);
    // A link at any level could borrow another application's marker.
    !root.is_symlink()
        && !marker
            .ancestors()
            .take_while(|path| *path != root)
            .any(Path::is_symlink)
        && marker.is_file()
        && fs::read_to_string(marker).is_ok_and(|owner| owner == name)
}

/// Replace only this project's generated directory. Keep the last successful
/// build if signing, copying or moving the new bundle fails.
fn install_local(
    stage: tempfile::TempDir,
    out: &Path,
    app: &Path,
    name: &str,
) -> Result<PathBuf, Failure> {
    let relative = app.strip_prefix(stage.path())?;
    let root = relative.components().next().ok_or("missing bundle name")?;
    let destination = out.join(root);
    let result = out.join(relative);
    let prepared = stage.path().join(root);
    if !destination.try_exists()? {
        fs::rename(prepared, destination)?;
        return Ok(result);
    }
    if !is_local_bundle(&destination, name) {
        return Err(format!(
            "move {} aside before rebuilding. It has no matching RXUI bundle marker",
            destination.display()
        )
        .into());
    }
    let previous = stage.path().join(".previous");
    fs::rename(&destination, &previous)?;
    if let Err(error) = fs::rename(prepared, &destination) {
        if fs::rename(&previous, &destination).is_err() {
            let _ = stage.keep();
            return Err(format!(
                "cannot install bundle: {error}. Previous bundle saved at {}",
                previous.display()
            )
            .into());
        }
        return Err(error.into());
    }
    Ok(result)
}

#[cfg(target_os = "macos")]
#[test]
fn a_link_to_another_bundle_cannot_supply_the_marker() {
    let out = tempfile::tempdir().unwrap();
    let real = out.path().join("real.app");
    let marker = local_marker(&real);
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(marker, "sample").unwrap();
    for (i, link) in [
        "Contents",
        "Contents/Resources",
        "Contents/Resources/.rxui-bundle",
    ]
    .into_iter()
    .enumerate()
    {
        let other = out.path().join(format!("other-{i}.app"));
        fs::create_dir_all(other.join(link).parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(real.join(link), other.join(link)).unwrap();
        assert!(!is_local_bundle(&other, "sample"));
    }
}

#[test]
fn a_failed_replacement_keeps_the_previous_bundle() {
    let out = tempfile::tempdir().unwrap();
    let old = out.path().join("sample");
    fs::create_dir(&old).unwrap();
    fs::write(old.join("original"), "keep").unwrap();
    let stage = tempfile::tempdir_in(out.path()).unwrap();
    let app = stage.path().join("sample");
    fs::create_dir(&app).unwrap();
    assert!(install_local(stage, out.path(), &app, "sample").is_err());
    assert!(old.join("original").is_file());

    let marker = local_marker(&old);
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    fs::write(marker, "sample").unwrap();
    let stage = tempfile::tempdir_in(out.path()).unwrap();
    // The prepared directory disappeared before the rename.
    let missing = stage.path().join("sample");
    assert!(install_local(stage, out.path(), &missing, "sample").is_err());
    assert!(is_local_bundle(&old, "sample"));
    assert!(old.join("original").is_file());
}

fn archive_bundle(stage: &Path, app: &Path, stem: &str) -> Result<PathBuf, Failure> {
    let extension = if cfg!(target_os = "linux") {
        "tar.gz"
    } else {
        "zip"
    };
    let file = format!("{stem}.{extension}");
    let archive = stage.join(&file);
    let mut command = if cfg!(target_os = "macos") {
        let mut ditto = Command::new("ditto");
        ditto
            .args(["-c", "-k", "--sequesterRsrc", "--keepParent"])
            .arg(app)
            .arg(&archive);
        ditto
    } else {
        let mut tar = Command::new("tar");
        // Ask for ZIP explicitly. A different tar on PATH must not silently
        // produce a tarball with a .zip suffix.
        if cfg!(windows) {
            tar.args(["-c", "--format", "zip", "-f"]);
        } else {
            tar.arg("-czf");
        }
        tar.current_dir(app.parent().ok_or("missing bundle directory")?)
            .arg(&archive)
            .arg(app.file_name().ok_or("missing bundle name")?);
        tar
    };
    let status = command
        .status()
        .map_err(|e| format!("cannot archive {}: {e}", app.display()))?;
    if !status.success() {
        return Err(format!("archiving {} failed ({status})", app.display()).into());
    }
    Ok(archive)
}

// Uniform type identifiers are safe to insert only after validation.
fn document_types(types: &Value) -> Result<String, Failure> {
    if types.is_null() {
        return Ok(String::new());
    }
    let types = types
        .as_array()
        .ok_or("package.metadata.rxui.document_types must be an array of type identifiers")?;
    if types.is_empty() {
        return Ok(String::new());
    }
    let mut xml = String::from(
        "<key>CFBundleDocumentTypes</key><array><dict><key>CFBundleTypeRole</key><string>Viewer</string><key>LSHandlerRank</key><string>Alternate</string><key>LSItemContentTypes</key><array>",
    );
    for kind in types {
        let id = kind.as_str().ok_or("expected a document type identifier")?;
        if !id.contains('.')
            || !id.split('.').all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
        {
            return Err(format!("invalid document type {id:?}").into());
        }
        xml.push_str(&format!("<string>{id}</string>"));
    }
    xml.push_str("</array></dict></array>");
    Ok(xml)
}
#[test]
fn document_registration_requires_valid_type_identifiers() {
    use serde_json::json;
    assert!(document_types(&Value::Null).unwrap().is_empty());
    assert!(
        document_types(&json!(["public.png", "public.plain-text"]))
            .unwrap()
            .contains("<string>public.png</string>")
    );
    for bad in [
        json!("public.text"),
        json!(["bad.<>"]),
        json!([".txt"]),
        json!([1]),
    ] {
        assert!(document_types(&bad).is_err());
    }
}

fn package_binary(
    out: &Path,
    binary: &Path,
    name: &str,
    id: &str,
    version: &str,
    documents: &str,
    assets: &Assets,
) -> Result<PathBuf, Failure> {
    if cfg!(target_os = "macos") {
        let app = out.join(format!("{name}.app"));
        let contents = app.join("Contents");
        let resources = contents.join("Resources");
        assets.install(&resources)?;
        let icon = assets.mac_icon(&resources)?;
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
    {icon}
    {documents}
</dict>
</plist>
"#
            ),
        )?;
        Ok(app)
    } else if cfg!(target_os = "linux") {
        let root = out.join(name);
        assets.install(&root.join("share").join(name))?;
        let icon = assets.linux_icon(&root, id)?;
        let apps = root.join("share/applications");
        fs::create_dir_all(root.join("bin"))?;
        fs::create_dir_all(&apps)?;
        fs::copy(binary, root.join("bin").join(name))?;
        fs::write(
            apps.join(format!("{id}.desktop")),
            format!(
                "[Desktop Entry]\nType=Application\nName={name}\nExec={name}\nStartupWMClass={id}\nTerminal=false\n{icon}"
            ),
        )?;
        Ok(root)
    } else if assets.has_files() {
        let root = out.join(name);
        assets.install(&root)?;
        let exe = root.join(format!("{name}.exe"));
        fs::copy(binary, &exe)?;
        Ok(exe)
    } else {
        Ok(binary.to_owned())
    }
}
