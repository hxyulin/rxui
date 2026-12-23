//! The connection for the `rxui` command: scripts and coding agents see, drive and
//! measure a running application through it. See docs/devtools-cli.md.
//!
//! Nothing here runs unless the process starts with `RXUI_DEVTOOLS=1`. Threads of their
//! own talk to the clients. The UI thread only runs their short jobs, one per wake.
use super::{
    AppContext, ApplicationError, Handler, Host, HostInput, HostedWindow, NativeContext, Wake,
    record_mounts,
};
use rxui_host::{
    WindowContext,
    winit::{event::WindowEvent, event_loop::EventLoopProxy, window::WindowId as NativeWindowId},
};
use std::{
    sync::{Arc, mpsc},
    time::Instant,
};

mod actions;
mod geometry;
mod keys;
mod protocol;
mod select;
mod server;
mod session;
use actions::{Access, FrameRequests, Parts};
use session::{Job, Remote};

const VARIABLE: &str = "RXUI_DEVTOOLS";

pub(super) struct Devtools {
    /// Listens until it is dropped.
    _server: server::Server,
    jobs: mpsc::Receiver<Job>,
    requests: FrameRequests,
}
impl Devtools {
    /// Listens if the environment asks for it. A problem is reported and the application
    /// runs without a connection.
    pub(super) fn from_environment(proxy: EventLoopProxy<Wake>) -> Option<Box<Self>> {
        let setting = std::env::var_os(VARIABLE)?;
        match setting.to_str() {
            Some("1") => {}
            Some("" | "0") => return None,
            _ => {
                eprintln!("RXUI devtools: {VARIABLE} is 1 to accept connections, or 0");
                return None;
            }
        }
        let (sender, jobs) = mpsc::channel();
        let remote = Remote {
            jobs: sender,
            wake: Arc::new(move || proxy.send_event(actions::wake()).is_ok()),
        };
        let handler = move |line: &[u8]| remote.answer(protocol::parse(line)?);
        let server = server::private_directory()
            .and_then(|directory| server::Server::start(&directory, Arc::new(handler)));
        match server {
            Ok(server) => {
                let path = server.path().display();
                eprintln!("RXUI devtools: accepting commands at {path}");
                Some(Box::new(Self {
                    _server: server,
                    jobs,
                    requests: FrameRequests::default(),
                }))
            }
            Err(error) => {
                eprintln!("RXUI devtools: {error}");
                None
            }
        }
    }
    pub(super) fn window_created(window: &mut HostedWindow) {
        if let Some(ui) = &mut window.ui {
            ui.record_frames(session::KEPT);
        }
    }
}
struct Hosted<'a, 'b, F> {
    host: &'a mut Host<F>,
    cx: &'a mut NativeContext<'b, Wake>,
    /// For the state that jobs need while the host is borrowed.
    requests: &'a mut FrameRequests,
    result: Result<(), ApplicationError>,
}
impl<F> Hosted<'_, '_, F> {
    fn try_update(&mut self, id: NativeWindowId) -> Result<(), ApplicationError> {
        let Self { host, cx, .. } = self;
        // Views and effects that change each other forever stay dirty; `wait` says so.
        for _ in 0..8 {
            host.progress(cx, None)?;
            let Some(native) = cx.window(id) else {
                return Ok(());
            };
            let Some(window) = host.windows.get_mut(&id) else {
                return Ok(());
            };
            let (Some(ui), Some(painter)) = (&mut window.ui, &mut host.painter) else {
                return Ok(());
            };
            if window.life.closing.get() {
                return Ok(());
            }
            if !ui.prepare_input(&mut host.runtime, native.metrics(), painter)? {
                return Ok(());
            }
            record_mounts(&host.commands, window.life.id, ui.as_ref());
            // The window still has to show this layout.
            cx.request_redraw(id)
                .map_err(|error| ApplicationError::Native(Box::new(error)))?;
        }
        Ok(())
    }
}
impl<F: FnOnce(&mut AppContext<'_>) -> Result<(), ApplicationError>> Access for Hosted<'_, '_, F> {
    fn parts(&mut self) -> Parts<'_> {
        Parts {
            runtime: &mut self.host.runtime,
            painter: self.host.painter.as_mut(),
            windows: &mut self.host.windows,
            requests: self.requests,
            tasks_behind: self.host.tasks_behind,
        }
    }
    fn native(&self, id: NativeWindowId) -> Option<&WindowContext> {
        self.cx.window(id)
    }
    fn update(&mut self, id: NativeWindowId) {
        if self.result.is_ok() {
            self.result = self.try_update(id);
        }
    }
    fn input(&mut self, id: NativeWindowId, input: HostInput<'_>) {
        if self.result.is_err() || self.cx.window(id).is_none() {
            return;
        }
        let open = |host: &Host<F>| {
            let window = host.windows.get(&id);
            window.is_some_and(|window| !window.life.closing.get())
        };
        if !open(self.host) || self.host.commands.exited.get() {
            return;
        }
        self.result = match input {
            HostInput::Window(event) => {
                Handler::window_event(self.host, self.cx, id, WindowEvent::clone(event))
            }
            HostInput::Key(_) => self.host.window_input(self.cx, id, input),
        };
    }
}
impl<F: FnOnce(&mut AppContext<'_>) -> Result<(), ApplicationError>> Host<F> {
    /// Runs one job of a client. A failing listener is an error of the application, as
    /// it is for native input.
    pub(super) fn run_devtools_job(
        &mut self,
        cx: &mut NativeContext<'_, Wake>,
    ) -> Result<(), ApplicationError> {
        let Some(mut devtools) = self.devtools.take() else {
            return Ok(());
        };
        let mut result = Ok(());
        if let Ok(job) = devtools.jobs.try_recv()
            && job.expires > Instant::now()
            && !self.commands.exited.get()
        {
            let mut hosted = Hosted {
                host: self,
                cx,
                requests: &mut devtools.requests,
                result: Ok(()),
            };
            (job.work)(&mut hosted);
            result = hosted.result;
        }
        self.devtools = Some(devtools);
        result?;
        self.progress(cx, None)
    }
    /// Notes which views asked for another frame, for `wait`.
    pub(super) fn observe_frame_requests(&mut self, id: NativeWindowId) {
        if let Some(devtools) = &mut self.devtools
            && let Some(ui) = self.windows.get(&id).and_then(|window| window.ui.as_ref())
        {
            let requests = ui.frame_requests(&self.runtime);
            devtools.requests.observe(id, &requests, Instant::now());
        }
    }
}

#[cfg(test)]
#[path = "devtools/tests.rs"]
mod tests;
