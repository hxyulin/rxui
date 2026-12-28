//! Measure the boundary on a local Flux checkout.
use crate::{binary, compile};
use flux_syntax::ast::{AstNode, Item};
use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

#[derive(Default)]
struct Counts {
    total: usize,
    emitted: usize,
    reasons: BTreeMap<String, usize>,
}

impl Counts {
    fn add(&mut self, result: Result<(), String>) {
        self.total += 1;
        match result {
            Ok(()) => self.emitted += 1,
            Err(error) => {
                let reason = if error.starts_with("at ") {
                    "Flux diagnostic"
                } else if let Some((_, cause)) = error.split_once(": ") {
                    let cause = cause.split_once(" for local").map_or(cause, |(s, _)| s);
                    cause.split_once(" with [").map_or(cause, |(s, _)| s)
                } else {
                    &error
                };
                *self.reasons.entry(reason.into()).or_default() += 1;
            }
        }
    }

    fn report(&self, kind: &str) {
        println!("{kind}: {}/{} emitted", self.emitted, self.total);
        let mut reasons: Vec<_> = self.reasons.iter().collect();
        reasons.sort_by_key(|(_, count)| std::cmp::Reverse(**count));
        let limit = env::var("SURVEY_REASONS").map_or(10, |n| n.parse().unwrap());
        for (reason, count) in reasons.into_iter().take(limit) {
            println!("  {count} {}", reason.chars().take(100).collect::<String>());
        }
    }
}

fn fixtures() -> Vec<PathBuf> {
    let dir = env::var_os("FLUX_RUN_DIR").expect("set FLUX_RUN_DIR");
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect();
    paths.sort();
    assert!(!paths.is_empty());
    paths
}

/// Limit concurrent rustc and Node processes on shared machines.
fn each(paths: &[PathBuf], work: impl Fn(&Path) + Sync) {
    let next = AtomicUsize::new(0);
    let cores = thread::available_parallelism().map_or(1, |n| n.get());
    let jobs = env::var("SURVEY_JOBS").map_or(cores, |n| n.parse().unwrap());
    thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, cores) {
            scope.spawn(|| {
                while let Some(path) = paths.get(next.fetch_add(1, Ordering::Relaxed)) {
                    work(path);
                }
            });
        }
    });
}

/// Emission only. No generated module is executed.
#[test]
#[ignore = "set FLUX_RUN_DIR to the pinned Flux tests/run directory"]
fn survey() {
    let files = Mutex::new((Counts::default(), Vec::new()));
    let functions = Mutex::new(Counts::default());
    each(&fixtures(), |path| {
        let source = fs::read_to_string(path).unwrap();
        let result = binary(&source).map(|_| ());
        {
            let mut files = files.lock().unwrap();
            if result.is_ok() {
                files.1.push(path.file_name().unwrap().to_owned());
            }
            files.0.add(result);
        }
        // A function cut out of a test may require its surrounding declarations.
        // Keep these diagnostics visible instead of dropping them from the total.
        let parsed = flux_syntax::parse_source_file(&source);
        for item in parsed.source_file().items() {
            if let Item::Fn(f) = item
                && f.name().is_some_and(|name| name.text() != "main")
            {
                let result = compile(f.syntax().text()).map(|_| ());
                functions.lock().unwrap().add(result);
            }
        }
    });
    let (files, mut names) = files.into_inner().unwrap();
    names.sort();
    println!("emitted files: {names:?}");
    files.report("complete files");
    functions
        .into_inner()
        .unwrap()
        .report("isolated top-level functions other than main");
}

/// Runs the complete files that compile, in Node and as native programs.
#[test]
#[ignore = "set FLUX_RUN_DIR to the pinned Flux tests/run directory"]
fn emitted_files_print_what_rustc_builds_print() {
    let temp = env::temp_dir().join(format!("flux-js-survey-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let (agreed, skipped) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let different = Mutex::new(Vec::new());
    each(&fixtures(), |path| {
        let source = fs::read_to_string(path).unwrap();
        let Ok(module) = binary(&source) else { return };
        let name = path.file_stem().unwrap().to_str().unwrap();
        let native = temp.join(name);
        let built = Command::new("rustc")
            .args(["--edition=2024", "-O", "--cap-lints=allow"])
            // Flux sets the first; integers in its code wrap.
            .args(["-Cdebug-assertions=on", "-Coverflow-checks=off", "-o"])
            .args([&native, path])
            .output()
            .expect("rustc");
        if !built.status.success() {
            skipped.lock().unwrap().push(format!(
                "{name}: {}",
                String::from_utf8_lossy(&built.stderr)
            ));
            return;
        }
        let expected = Command::new(&native).output().unwrap();
        let script = temp.join(format!("{name}.mjs"));
        fs::write(&script, module).unwrap();
        let actual = Command::new("node").arg(&script).output().expect("node");
        let same = |a: &Output, b: &Output| {
            a.stdout == b.stdout && a.status.success() == b.status.success()
        };
        if same(&expected, &actual) {
            agreed.fetch_add(1, Ordering::Relaxed);
        } else {
            let text = |bytes: &[u8]| {
                String::from_utf8_lossy(bytes)
                    .chars()
                    .take(600)
                    .collect::<String>()
            };
            different.lock().unwrap().push(format!(
                "{name}\n--- rustc\n{}\n--- node\n{}{}",
                text(&expected.stdout),
                text(&actual.stdout),
                text(&actual.stderr)
            ));
        }
    });
    fs::remove_dir_all(&temp).unwrap();
    let agreed = agreed.into_inner();
    println!("{agreed} files agree");
    assert!(agreed > 0, "no runnable fixtures");
    let skipped = skipped.into_inner().unwrap();
    assert!(
        skipped.is_empty(),
        "rustc build failed for {}",
        skipped.join("\n")
    );
    let different = different.into_inner().unwrap();
    assert!(different.is_empty(), "{}", different.join("\n\n"));
}
