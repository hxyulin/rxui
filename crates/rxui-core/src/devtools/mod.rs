//! What the inspector and the `rxui` command know, and the connection for the command.
//!
//! The inspector can keep source locations without recording changes while closed.
//! Starting with `RXUI_DEVTOOLS=1` always enables recording. Separate threads talk to clients. The thread of the
//! windows only runs their short jobs, one per turn.
//!
//! This is for the tools of RXUI and not for applications, so it can change with each version.
#![allow(missing_docs, reason = "only the tools of RXUI use it")]
#![cfg_attr(
    not(all(any(target_os = "macos", target_os = "linux"), feature = "native")),
    allow(
        dead_code,
        unused_imports,
        reason = "only windows of the system connect"
    )
)]
mod actions;
mod desk;
mod geometry;
mod inspect;
mod keys;
mod names;
mod protocol;
mod select;
#[cfg_attr(not(unix), path = "no_server.rs")]
mod server;
mod session;

pub use desk::{
    Desk, FrameInfo, Listed, Pointed, Tool, inside, install, install_on_demand, look_again, open,
    quietly, watch,
};
pub use inspect::{
    Change, Details, Inspected, Inspection, Problem, Property, Rect, SourceInfo, kebab, round,
    short_type, sources,
};

pub(crate) use actions::{Access, picture};
pub(crate) use desk::{Tools, serve, wakes_at};
use session::{Job, Remote};
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// Time between two frames of a display that does not tell it.
pub(crate) const USUAL_INTERVAL: Duration = Duration::from_micros(16_667);

/// The connection for the `rxui` command.
pub(crate) struct Devtools {
    /// Listens until it is dropped.
    _server: server::Server,
    jobs: mpsc::Receiver<Job>,
}
impl Devtools {
    /// Listens if the environment asks for it. A problem is reported, and the application runs
    /// without a connection. `wake` returns whether the thread of the windows still runs.
    pub fn from_environment(wake: impl Fn() -> bool + Send + Sync + 'static) -> Option<Self> {
        let setting = std::env::var_os(crate::trace::VARIABLE)?;
        match setting.to_str() {
            Some("1") => {}
            Some("" | "0") => return None,
            _ => {
                let name = crate::trace::VARIABLE;
                eprintln!("RXUI devtools: {name} is 1 to accept connections, or 0");
                return None;
            }
        }
        match server::private_directory().and_then(|directory| Self::start(&directory, wake)) {
            Ok(devtools) => {
                let path = devtools._server.path().display();
                eprintln!("RXUI devtools: accepting commands at {path}");
                Some(devtools)
            }
            Err(error) => {
                eprintln!("RXUI devtools: {error}");
                None
            }
        }
    }
    fn start(
        directory: &std::path::Path,
        wake: impl Fn() -> bool + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (sender, jobs) = mpsc::channel();
        let remote = Remote {
            jobs: sender,
            wake: Arc::new(wake),
        };
        let handler = move |line: &[u8]| remote.answer(protocol::parse(line)?);
        let server = server::Server::start(directory, Arc::new(handler))?;
        Ok(Self {
            _server: server,
            jobs,
        })
    }
    /// Runs the jobs that wait. Each client waits for its last one, so there are few.
    pub fn run(&mut self, access: &mut dyn Access) {
        while let Ok(job) = self.jobs.try_recv() {
            if job.expires > Instant::now() {
                (job.work)(access);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
