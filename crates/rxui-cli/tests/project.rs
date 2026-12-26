//! The starter is a downstream crate. In particular it gets none of our dev dependencies.
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn create(dir: &Path) -> bool {
    Command::new(env!("CARGO_BIN_EXE_rxui"))
        .arg("new")
        .arg(dir)
        .arg("--path")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../rxui"))
        .status()
        .unwrap()
        .success()
}

#[test]
fn the_starter_has_an_app_id_and_never_replaces_files() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("my_notes");
    assert!(create(&dir));
    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    let main = dir.join("src/main.rs");
    for text in [manifest, fs::read_to_string(&main).unwrap()] {
        assert!(text.contains("org.example.my-notes"));
    }
    fs::write(&main, "my work").unwrap();
    assert!(!create(&dir));
    assert_eq!(fs::read_to_string(main).unwrap(), "my work");
    let bad = tmp.path().join("invalid name");
    assert!(!create(&bad));
    assert!(!bad.exists());
    let wrong = tmp.path().join("wrong");
    assert!(
        !Command::new(env!("CARGO_BIN_EXE_rxui"))
            .arg("new")
            .arg(&wrong)
            .arg("--path")
            .arg(env!("CARGO_MANIFEST_DIR"))
            .status()
            .unwrap()
            .success()
    );
    assert!(!wrong.exists());
}

#[test]
#[ignore = "compiles a standalone application in test and release profiles"]
fn a_standalone_project_tests_and_bundles() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("counter");
    assert!(create(&dir));
    let tests = Command::new("cargo")
        .arg("test")
        .current_dir(&dir)
        .status()
        .unwrap();
    assert!(tests.success());
    let bundle = Command::new(env!("CARGO_BIN_EXE_rxui"))
        .arg("bundle")
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(
        bundle.status.success(),
        "{}",
        String::from_utf8_lossy(&bundle.stderr)
    );
    let output = PathBuf::from(String::from_utf8(bundle.stdout).unwrap().trim());
    if cfg!(target_os = "macos") {
        assert!(output.join("Contents/MacOS/counter").is_file());
        assert!(
            Command::new("codesign")
                .args(["--verify", "--strict"])
                .arg(&output)
                .status()
                .unwrap()
                .success()
        );
    } else if cfg!(target_os = "linux") {
        assert!(output.join("bin/counter").is_file());
        let desktop =
            fs::read_to_string(output.join("share/applications/org.example.counter.desktop"))
                .unwrap();
        assert!(desktop.contains("Exec=counter\n"));
    } else if cfg!(windows) {
        assert!(output.ends_with("counter.exe") && output.is_file());
    }
}
