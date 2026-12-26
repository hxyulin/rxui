//! `rxui dev`: builds an application, runs it, and applies edits while it runs. See
//! docs/hot-reload.md.
//!
//! The first build goes through Cargo, with this program as its rustc wrapper, which
//! records how rustc compiled each crate that has a path. After an edit, the recorded
//! commands compile the changed crates again without Cargo. Their object files become a
//! library that the application loads. If that cannot work, Cargo builds the application
//! again and it restarts.
mod app;
mod build;
mod code;
#[cfg(target_os = "linux")]
mod elf;
mod layout;
#[cfg(target_os = "macos")]
mod macho;
mod objects;
mod patch;
mod units;
mod watch;
pub(crate) mod wrapper;

#[cfg(target_os = "linux")]
use elf as format;
#[cfg(target_os = "macos")]
use macho as format;

use crate::arguments::Dev;
use app::App;
use build::{Built, Project};
use objects::Failure;
use patch::{Outcome, Patcher};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::Instant,
};
use units::Effect;
use watch::Watch;

pub(crate) fn main(options: &Dev) -> ExitCode {
    match run(options) {
        Ok(never) => match never {},
        Err(error) => {
            say(&error.to_string());
            ExitCode::FAILURE
        }
    }
}
fn say(message: &str) {
    eprintln!("rxui: {message}");
}

/// Ctrl+C ends it, and the application with it.
fn run(options: &Dev) -> Result<std::convert::Infallible, Failure> {
    let project = Project::find(options)?;
    let mut watch = Watch::default();
    let mut running: Option<App> = None;
    loop {
        // Files are compared with how they were before Cargo read them.
        watch.start(project.files());
        say(&format!("building {}", project.name));
        let started = Instant::now();
        let Some(built) = project.build()? else {
            say("waiting for a change");
            wait_for_source(&project, &mut watch);
            continue;
        };
        for file in project.files() {
            if file.ends_with("Cargo.lock") {
                watch.accept(&file);
            }
        }
        // The old one keeps running until there is a new one.
        drop(running.take());
        watch.extend(built.files());
        let (app, reason) = session(&project, &built, &mut watch, started)?;
        running = app;
        say(&format!("restarting: {reason}"));
    }
}
/// Waits for an edit that could repair a failed build.
fn wait_for_source(project: &Project, watch: &mut Watch) {
    watch.follow_sources(project.packages());
    while watch.wait(None).is_empty() {}
}

/// Runs one build until it has to restart, and returns the reason.
fn session(
    project: &Project,
    built: &Built,
    watch: &mut Watch,
    started: Instant,
) -> Result<(Option<App>, String), Failure> {
    let mut app = Some(App::start(&built.executable, &project.arguments)?);
    say(&format!(
        "running, built in {:.1} s",
        started.elapsed().as_secs_f32()
    ));
    let mut units = built.units().clone();
    watch.follow_sources(units.packages());
    let mut patcher = Patcher::new(&built.executable, &units);
    // Crates with edits that no patch has yet, because they did not compile.
    let mut waiting: Vec<usize> = Vec::new();
    loop {
        let changed = watch.wait(app.as_mut());
        if let Some(status) = app.as_mut().and_then(App::ended) {
            say(&format!(
                "the application ended ({status}), an edit starts it again"
            ));
            app = None;
        }
        if changed.is_empty() {
            continue;
        }
        let edited = Instant::now();
        let names = shown(&changed, project);
        if let Some(file) = changed.iter().find(|file| built.is_configuration(file)) {
            return Ok((app, format!("{} changed", project.short(file))));
        }
        let mut unused = Vec::new();
        for file in &changed {
            match units.effect(file) {
                Effect::Reload(units) => waiting.extend(units),
                Effect::Restart(reason) => return Ok((app, reason)),
                Effect::Unused => unused.push(project.short(file)),
            }
        }
        if waiting.is_empty() {
            say(&format!(
                "{} is not part of the running application",
                unused.join(", ")
            ));
            continue;
        }
        let Some(current) = &mut app else {
            return Ok((None, format!("{names} changed")));
        };
        waiting.sort_unstable();
        waiting.dedup();
        watch.begin();
        match patcher.patch(&mut units, &waiting, current) {
            Outcome::Loaded {
                restarted,
                old_methods,
                old_handlers,
                panicked,
            } => {
                let time = edited.elapsed().as_millis();
                say(&format!("reloaded in {time} ms ({names})"));
                if !restarted.is_empty() {
                    say(&format!(
                        "starts again from its first value: {}",
                        restarted.join(", ")
                    ));
                }
                if !old_methods.is_empty() {
                    say(&format!(
                        "trait objects from before this edit keep the old {}",
                        old_methods.join(", ")
                    ));
                }
                if !old_handlers.is_empty() {
                    say(&format!(
                        "entities from before this edit keep the old handlers of {}",
                        old_handlers.join(", ")
                    ));
                }
                if panicked > 0 {
                    say(&format!(
                        "{panicked} of the views and parts panicked and stay as they were"
                    ));
                }
                waiting.clear();
            }
            Outcome::DoesNotCompile => {}
            Outcome::Restart(reason) => return Ok((app, reason)),
        }
        watch.extend(
            units
                .list
                .iter()
                .flat_map(|unit| unit.files.iter().cloned()),
        );
    }
}
fn shown(files: &[PathBuf], project: &Project) -> String {
    let names: Vec<_> = files.iter().map(|file| project.short(file)).collect();
    names.join(", ")
}
/// A path as a developer would write it.
fn relative(file: &Path, root: &Path) -> String {
    file.strip_prefix(root)
        .unwrap_or(file)
        .display()
        .to_string()
}
