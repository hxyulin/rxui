//! The starter is a downstream crate. In particular it gets none of our dev dependencies.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn rxui() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rxui"))
}

#[test]
fn reports_the_installed_release() {
    for flag in ["--version", "-V"] {
        let result = rxui().arg(flag).output().unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            String::from_utf8_lossy(&result.stdout).trim(),
            concat!("rxui ", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn flux_explains_its_arguments_and_missing_build_tools() {
    let help = rxui().args(["web", "--help"]).output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("--flux FILE.rs TYPE CONSTRUCTOR"));
    assert!(String::from_utf8_lossy(&help.stdout).contains("--host"));
    for args in [
        &["--wasm", "engine.wasm"][..],
        &["--host"],
        &["--host", "host.mjs", "--wasm"],
    ] {
        let result = rxui()
            .args(["web", "--flux", "input.rs", "App", "new", "out.html"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
    }
    let missing = rxui().args(["web", "--flux", "input.rs"]).output().unwrap();
    assert_eq!(missing.status.code(), Some(2));
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("input.rs");
    fs::write(&source, "").unwrap();
    let result = rxui()
        .env("RXUI_SOURCE", tmp.path())
        .args(["web", "--flux"])
        .arg(source)
        .args(["App", "new", "output.html"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("RXUI_SOURCE"));
}

fn create(dir: &Path) -> Output {
    rxui()
        .arg("new")
        .arg(dir)
        .arg("--path")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../rxui"))
        .output()
        .unwrap()
}

#[test]
fn the_starter_has_an_app_id_and_never_replaces_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("desktop apps/notes/my_notes-app");
    let created = create(&dir);
    assert!(created.status.success(), "{created:?}");
    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("name = \"my_notes-app\""));
    let main = dir.join("src/main.rs");
    for text in [manifest, fs::read_to_string(&main).unwrap()] {
        assert!(text.contains("org.example.my-notes-app"));
    }
    fs::write(&main, "my work").unwrap();
    let existing = create(&dir);
    assert!(!existing.status.success());
    assert!(String::from_utf8_lossy(&existing.stderr).contains("already exists"));
    assert_eq!(fs::read_to_string(main).unwrap(), "my work");
}

#[test]
fn new_explains_invalid_arguments_before_creating_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let bad = create(&tmp.path().join("nested/invalid name"));
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("invalid name"));
    assert!(!tmp.path().join("nested").exists());

    for name in [
        "Con", "pRn", "aux", "NUL", "com1", "Lpt9", "bundle", "Bundle", "Build", "Examples",
    ] {
        let bad = create(&tmp.path().join("nested").join(name));
        assert!(!bad.status.success());
        assert!(String::from_utf8_lossy(&bad.stderr).contains("reserved project name"));
        assert!(!tmp.path().join("nested").exists());
    }
    assert!(create(&tmp.path().join("com10")).status.success());
    let wrong = rxui()
        .args(["new", "nested/app", "--path", env!("CARGO_MANIFEST_DIR")])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("crates/rxui"));
    assert!(!tmp.path().join("nested").exists());

    let missing = rxui()
        .args(["new", "app", "--path"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("--path needs a directory"));
}

#[test]
fn bundle_explains_missing_manifest_settings_and_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("main.rs"), "fn main() {}\n").unwrap();
    let bundle = || rxui().arg("bundle").current_dir(&src).output().unwrap();

    let outside = bundle();
    assert!(!outside.status.success());
    assert!(String::from_utf8_lossy(&outside.stderr).contains("Cargo.toml"));

    let manifest = tmp.path().join("Cargo.toml");
    let package = "[package]\nname = \"my-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n";
    fs::write(&manifest, package).unwrap();
    let no_id = bundle();
    assert!(!no_id.status.success());
    assert!(String::from_utf8_lossy(&no_id.stderr).contains("package.metadata.rxui.id"));

    fs::write(
        manifest,
        format!(
            "{package}\n[package.metadata.rxui]\nid = \"org.example.my-app\"\n\n\
             [[bin]]\nname = \"other-bin\"\npath = \"src/main.rs\"\n"
        ),
    )
    .unwrap();
    let no_binary = bundle();
    assert!(!no_binary.status.success());
    assert!(String::from_utf8_lossy(&no_binary.stderr).contains("binary target named `my-app`"));
}

#[test]
#[ignore = "compiles a standalone application in test and release profiles"]
fn a_standalone_project_tests_and_bundles() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("desktop apps/my-counter");
    let created = create(&dir);
    assert!(created.status.success(), "{created:?}");
    let target = tmp.path().join("custom target");
    let tests = Command::new("cargo")
        .arg("test")
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", &target)
        .status()
        .unwrap();
    assert!(tests.success());
    let bundle = rxui()
        .arg("bundle")
        .current_dir(dir.join("src"))
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .unwrap();
    assert!(
        bundle.status.success(),
        "{}",
        String::from_utf8_lossy(&bundle.stderr)
    );
    let output = PathBuf::from(String::from_utf8(bundle.stdout).unwrap().trim());
    assert!(
        output
            .canonicalize()
            .unwrap()
            .starts_with(target.canonicalize().unwrap())
    );
    if cfg!(target_os = "macos") {
        assert!(output.join("Contents/MacOS/my-counter").is_file());
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(&output)
                .status()
                .unwrap()
                .success()
        );
    } else if cfg!(target_os = "linux") {
        assert!(output.join("bin/my-counter").is_file());
        let desktop =
            fs::read_to_string(output.join("share/applications/org.example.my-counter.desktop"))
                .unwrap();
        assert!(desktop.contains("Exec=my-counter\n"));
    } else if cfg!(windows) {
        assert!(output.ends_with("my-counter.exe") && output.is_file());
    }
    // The installed application must find its assets from an unrelated working directory.
    let manifest = dir.join("Cargo.toml");
    let config = fs::read_to_string(&manifest).unwrap().replace(
        "[package.metadata.rxui]",
        "[package.metadata.rxui]\nassets = \"data\"\nicon = \"my icon.png\"",
    );
    fs::write(manifest, config).unwrap();
    fs::create_dir_all(dir.join("data/nested")).unwrap();
    fs::write(dir.join("data/nested/greeting.txt"), "Hello").unwrap();
    image::RgbaImage::from_pixel(256, 256, image::Rgba([0, 80, 255, 255]))
        .save(dir.join("my icon.png"))
        .unwrap();
    fs::write(
        dir.join("src/main.rs"),
        r#"fn main() {
        let root = rxui::App::assets_dir().expect("assets beside executable");
        assert_eq!(std::fs::read_to_string(root.join("nested/greeting.txt")).unwrap(), "Hello");
    }"#,
    )
    .unwrap();
    let archive = rxui()
        .args(["bundle", "--archive"])
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", &target)
        .output()
        .unwrap();
    assert!(archive.status.success(), "{archive:?}");
    let file = PathBuf::from(String::from_utf8(archive.stdout).unwrap().trim());
    assert!(file.is_file());
    assert!(
        file.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("my-counter-0.1.0-")
    );
    let unpack = tmp.path().join("installed app");
    extract(&file, &unpack);
    let executable = if cfg!(target_os = "macos") {
        let app = unpack.join("my-counter.app");
        assert!(app.join("Contents/Resources/App.icns").is_file());
        assert!(
            fs::read_to_string(app.join("Contents/Info.plist"))
                .unwrap()
                .contains("CFBundleIconFile")
        );
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
        app.join("Contents/MacOS/my-counter")
    } else if cfg!(windows) {
        unpack.join("my-counter/my-counter.exe")
    } else {
        let root = unpack.join("my-counter");
        assert!(
            root.join("share/icons/hicolor/256x256/apps/org.example.my-counter.png")
                .is_file()
        );
        assert!(
            fs::read_to_string(root.join("share/applications/org.example.my-counter.desktop"))
                .unwrap()
                .contains("Icon=org.example.my-counter")
        );
        root.join("bin/my-counter")
    };
    assert!(
        Command::new(executable)
            .current_dir(tmp.path())
            .status()
            .unwrap()
            .success()
    );
}

#[test]
fn rebuilding_a_local_bundle_removes_old_assets_and_preserves_siblings() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::create_dir(dir.join("src")).unwrap();
    fs::create_dir(dir.join("data")).unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
    fs::write(dir.join("data/old"), "hello").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "sample"
version = "1.0.0"
edition = "2024"
[package.metadata.rxui]
id = "org.example.sample"
assets = "data"
"#,
    )
    .unwrap();
    let bundle = || {
        let result = rxui()
            .arg("bundle")
            .current_dir(dir)
            .env("CARGO_TARGET_DIR", dir.join("target"))
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        PathBuf::from(String::from_utf8(result.stdout).unwrap().trim())
    };
    let app = bundle();
    let (root, assets) = if cfg!(target_os = "macos") {
        (app.as_path(), app.join("Contents/Resources/assets"))
    } else if cfg!(target_os = "linux") {
        (app.as_path(), app.join("share/sample/assets"))
    } else {
        let root = app.parent().unwrap();
        (root, root.join("assets"))
    };
    let sibling = root.parent().unwrap().join("other");
    fs::write(&sibling, "keep").unwrap();
    assert!(assets.join("old").is_file());
    fs::rename(dir.join("data/old"), dir.join("data/new")).unwrap();
    assert_eq!(app, bundle());
    assert!(!assets.join("old").exists());
    assert_eq!(fs::read_to_string(assets.join("new")).unwrap(), "hello");
    assert_eq!(fs::read_to_string(sibling).unwrap(), "keep");
    #[cfg(target_os = "macos")]
    assert!(
        Command::new("codesign")
            .args(["--verify", "--strict"])
            .arg(root)
            .status()
            .unwrap()
            .success()
    );
    #[cfg(windows)]
    {
        let manifest = dir.join("Cargo.toml");
        let config = fs::read_to_string(&manifest).unwrap();
        fs::write(manifest, config.replace("assets = \"data\"", "")).unwrap();
        assert!(bundle().ends_with("release/sample.exe"));
        assert!(!root.exists());
    }
}

#[test]
fn archives_require_a_lock_and_contain_only_the_native_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("app with spaces");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "sample-app"
version = "1.2.3-rc.4"
edition = "2024"

[package.metadata.rxui]
id = "org.example.sample"
"#,
    )
    .unwrap();
    let archive = || {
        rxui()
            .args(["bundle", "--archive"])
            .current_dir(&dir)
            .env("CARGO_TARGET_DIR", tmp.path().join("custom target"))
            .output()
            .unwrap()
    };
    let missing = archive();
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("--locked"),
        "{missing:?}"
    );
    assert!(!dir.join("Cargo.lock").exists());
    assert!(
        Command::new("cargo")
            .arg("generate-lockfile")
            .current_dir(&dir)
            .status()
            .unwrap()
            .success()
    );
    let build = || {
        let result = archive();
        assert!(result.status.success(), "{result:?}");
        PathBuf::from(String::from_utf8(result.stdout).unwrap().trim())
    };
    if cfg!(target_os = "macos") {
        // AppleDouble files inside a signed bundle invalidate it after unzip.
        let manifest = dir.join("Cargo.toml");
        let config = fs::read_to_string(&manifest).unwrap();
        fs::write(manifest, format!("{config}assets = \"data\"\n")).unwrap();
        fs::create_dir(dir.join("data")).unwrap();
        let asset = dir.join("data/file");
        fs::write(&asset, "hello").unwrap();
        assert!(
            Command::new("xattr")
                .args(["-w", "org.example.test", "metadata"])
                .arg(asset)
                .status()
                .unwrap()
                .success()
        );
    }
    let file = build();
    assert!(
        file.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("sample-app-1.2.3-rc.4-")
    );
    assert_eq!(file, build());
    let bytes = fs::read(&file).unwrap();
    if cfg!(target_os = "linux") {
        assert!(bytes.starts_with(b"\x1f\x8b"));
    } else {
        assert!(bytes.starts_with(b"PK\x03\x04"));
    }
    let unpack = tmp.path().join("unpacked");
    extract(&file, &unpack);
    assert_eq!(fs::read_dir(&unpack).unwrap().count(), 1);
    let executable = if cfg!(target_os = "macos") {
        let plain = tmp.path().join("plain");
        assert!(
            Command::new("unzip")
                .arg("-q")
                .arg(&file)
                .arg("-d")
                .arg(&plain)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(plain.join("sample-app.app"))
                .status()
                .unwrap()
                .success()
        );
        let app = unpack.join("sample-app.app");
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(&app)
                .status()
                .unwrap()
                .success()
        );
        app.join("Contents/MacOS/sample-app")
    } else if cfg!(windows) {
        unpack.join("sample-app.exe")
    } else {
        assert!(
            unpack
                .join("sample-app/share/applications/org.example.sample.desktop")
                .is_file()
        );
        unpack.join("sample-app/bin/sample-app")
    };
    assert!(Command::new(executable).status().unwrap().success());

    // Simulate the feature information that Cargo reports for rxui-core.
    fs::write(dir.join("src/lib.rs"), "").unwrap();
    let manifest = dir.join("Cargo.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str(
        "\n[lib]\nname = \"rxui_core\"\n[features]\ndefault = [\"devtools\"]\ndevtools = []\n",
    );
    fs::write(manifest, text).unwrap();
    let unsafe_build = archive();
    assert!(!unsafe_build.status.success());
    assert!(String::from_utf8_lossy(&unsafe_build.stderr).contains("disable devtools"));
    assert_eq!(fs::read(file).unwrap(), bytes);
}

fn extract(file: &Path, unpack: &Path) {
    fs::create_dir(unpack).unwrap();
    let status = if cfg!(target_os = "macos") {
        Command::new("ditto")
            .args(["-x", "-k"])
            .arg(file)
            .arg(unpack)
            .status()
    } else {
        Command::new("tar")
            .arg("-xf")
            .arg(file)
            .current_dir(unpack)
            .status()
    };
    assert!(status.unwrap().success());
}

#[test]
#[ignore = "runs hdiutil, dpkg-deb or WiX on the host"]
fn native_installer_contains_the_staged_app() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("sample app");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir(dir.join("data")).unwrap();
    fs::write(dir.join("data/message.txt"), "Hello").unwrap();
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            dir.join("data/message.txt"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
    }
    fs::write(dir.join("src/main.rs"), "fn main() {}").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "test-counter"
version = "1.2.3"
authors = ["Test <test@example.org>"]
edition = "2024"

[package.metadata.rxui]
id = "org.example.test-counter"
assets = "data"
msi_upgrade_code = "AEDF2553-FA5C-4BA1-B53A-85FEA05FE765"
"#,
    )
    .unwrap();
    assert!(
        Command::new("cargo")
            .arg("generate-lockfile")
            .current_dir(&dir)
            .status()
            .unwrap()
            .success()
    );
    let build = rxui()
        .args(["bundle", "--installer"])
        .current_dir(&dir)
        .env("CARGO_TARGET_DIR", tmp.path().join("custom target"))
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    let path = PathBuf::from(String::from_utf8(build.stdout).unwrap().trim());
    assert!(path.is_file());
    if cfg!(target_os = "macos") {
        assert_eq!(path.extension().unwrap(), "dmg");
        assert!(
            Command::new("hdiutil")
                .arg("verify")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
    } else if cfg!(target_os = "linux") {
        let root = tmp.path().join("extract");
        assert!(
            Command::new("dpkg-deb")
                .arg("-x")
                .arg(&path)
                .arg(&root)
                .status()
                .unwrap()
                .success()
        );
        assert!(root.join("usr/bin/test-counter").is_file());
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let asset = root.join("usr/share/test-counter/assets/message.txt");
            assert_eq!(
                fs::metadata(asset).unwrap().permissions().mode() & 0o777,
                0o644
            );
        }
        assert_eq!(
            fs::read_to_string(root.join("usr/share/test-counter/assets/message.txt")).unwrap(),
            "Hello"
        );
    } else if cfg!(windows) {
        // Read the embedded cabinet without starting Windows Installer on a
        // non-interactive runner. WiX exports files by ID, not by install path.
        let root = tmp.path().join("extracted image");
        let xml = tmp.path().join("package.wxs");
        let output = Command::new("wix")
            .args(["msi", "decompile"])
            .arg(&path)
            .arg("-x")
            .arg(&root)
            .arg("-o")
            .arg(&xml)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let manifest = fs::read_to_string(xml).unwrap();
        for name in ["test-counter.exe", "assets", "message.txt"] {
            assert!(manifest.contains(name), "MSI is missing {name}");
        }
        let files: Vec<_> = fs::read_dir(root.join("File"))
            .unwrap()
            .map(|entry| fs::read(entry.unwrap().path()).unwrap())
            .collect();
        let release = path.parent().unwrap().parent().unwrap();
        assert!(files.contains(&fs::read(release.join("test-counter.exe")).unwrap()));
        assert!(files.contains(&fs::read(dir.join("data/message.txt")).unwrap()));
    }
}
