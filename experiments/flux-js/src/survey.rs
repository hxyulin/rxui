//! Measure the boundary on a local Flux checkout. No fixture is executed.
use crate::compile;
use flux_syntax::ast::{AstNode, Item};
use std::{collections::BTreeMap, env, fs};

#[derive(Default)]
struct Counts {
    total: usize,
    emitted: usize,
    reasons: BTreeMap<String, usize>,
}

impl Counts {
    fn try_source(&mut self, source: &str) {
        self.total += 1;
        match compile(source) {
            Ok(_) => self.emitted += 1,
            Err(error) => {
                let reason = if error.starts_with("at ") {
                    "Flux diagnostic"
                } else if let Some((_, cause)) = error.split_once(": ") {
                    cause.split_once(" for local").map_or(cause, |(s, _)| s)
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
        for (reason, count) in reasons.into_iter().take(10) {
            println!("  {count} {}", reason.chars().take(100).collect::<String>());
        }
    }
}

#[test]
#[ignore = "set FLUX_RUN_DIR to the pinned Flux tests/run directory"]
fn survey() {
    let dir = env::var_os("FLUX_RUN_DIR").expect("set FLUX_RUN_DIR");
    let mut files = Counts::default();
    let mut functions = Counts::default();
    let mut paths = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        let before = files.emitted;
        files.try_source(&source);
        if files.emitted > before {
            println!("emitted {}", path.display());
        }
        // A function cut out of a test may require its surrounding declarations.
        // Keep these diagnostics visible instead of dropping them from the total.
        let parsed = flux_syntax::parse_source_file(&source);
        for item in parsed.source_file().items() {
            if let Item::Fn(f) = item
                && f.name().is_some_and(|name| name.text() != "main")
            {
                functions.try_source(f.syntax().text());
            }
        }
    }
    assert!(files.total > 0);
    files.report("complete files");
    functions.report("isolated top-level functions other than main");
}
