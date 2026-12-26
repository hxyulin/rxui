//! The windows of a system, as the inspector and the `rxui` command see them.
use super::{Shell, life::Screens, time};
use crate::{
    WindowId, Windows,
    devtools::{self, Access, Devtools},
};
use std::time::Duration;
use winit::dpi::LogicalSize;

struct Seen<'a, S>(&'a mut S);
impl<S: Screens> Access for Seen<'_, S> {
    fn contents(&mut self) -> &mut Windows {
        &mut self.0.shell().contents.0
    }
    fn is_hidden(&mut self, id: WindowId) -> bool {
        self.0.place(id).is_none_or(|at| self.0.is_hidden(at))
    }
    fn interval(&mut self, id: WindowId) -> Duration {
        let interval = self.0.place(id).map_or(0., |at| self.0.interval(at));
        match interval > 0. {
            true => Duration::from_secs_f64(interval),
            false => devtools::USUAL_INTERVAL,
        }
    }
    fn resize(&mut self, id: WindowId, [width, height]: [f32; 2]) {
        if let Some(at) = self.0.place(id) {
            let size = LogicalSize::new(width, height);
            // The new size comes as an event, except where the window decides alone, as on Wayland.
            if let Some(size) = self.0.native(at).request_inner_size(size) {
                self.0.resized(at, size);
            }
        }
    }
    fn time(&self) -> Duration {
        time()
    }
    fn advance(&mut self, id: WindowId) {
        if let Some(at) = self.0.place(id) {
            self.0.advance(at);
        }
    }
    fn picture(&mut self, id: WindowId) -> Vec<u8> {
        let Shell {
            renderer, contents, ..
        } = self.0.shell();
        renderer.picture(contents.get(id))
    }
}
/// Runs what the clients of the connection and the inspector want.
pub(super) fn serve(screens: &mut impl Screens) {
    let Some(mut devtools) = screens.shell().devtools.take() else {
        devtools::serve(&mut Seen(screens), false);
        return;
    };
    devtools.run(&mut Seen(screens));
    devtools::serve(&mut Seen(screens), false);
    screens.shell().devtools = Some(devtools);
}
/// Listens if the environment asks for it.
pub(super) fn listen(shell: &mut Shell) {
    let proxy = shell.proxy.clone();
    let wake = move || proxy.send_event(super::Message::Wake).is_ok();
    shell.devtools = Devtools::from_environment(wake).map(Box::new);
}
