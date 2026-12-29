//! Windows that open and close while the application runs, for all systems.
use super::{AppError, Shell, State, files, places};
use crate::{
    ColorScheme, WindowId as ContentId, Windows,
    app::{self, Opening, Stage},
    files::FileRequest,
    open::{OpenReply, Opened},
};
use winit::event_loop::ActiveEventLoop;

/// The windows of one system.
pub(super) trait Screens {
    fn shell(&mut self) -> &mut Shell;
    /// Shows a window. After an error, a part of it can be there.
    fn open(&mut self, event_loop: &ActiveEventLoop, opening: Opening) -> Result<(), AppError>;
    /// The place of a window in the list of the system.
    fn place(&self, content: ContentId) -> Option<usize>;
    fn close(&mut self, at: usize);
    fn native(&self, at: usize) -> &winit::window::Window;
    /// Where the frame of a window is, in the units of [`super::places`], if the system tells it.
    fn position(&self, at: usize) -> Option<[f64; 2]>;
    /// Keeps a window until a dialog above it is closed. AppKit does that itself.
    #[cfg(target_os = "linux")]
    fn kept(&self, at: usize) -> std::sync::Arc<winit::window::Window>;
    /// Nobody can see the window.
    #[cfg(feature = "devtools")]
    fn is_hidden(&self, at: usize) -> bool;
    /// Seconds between two refreshes of the display, or zero if nobody knows.
    #[cfg(feature = "devtools")]
    fn interval(&self, at: usize) -> f64;
    /// Brings the elements up to date without drawing them.
    #[cfg(feature = "devtools")]
    fn advance(&mut self, at: usize);
    /// The window has another size, and no event tells it.
    #[cfg(feature = "devtools")]
    fn resized(&mut self, at: usize, size: winit::dpi::PhysicalSize<u32>);
    /// The application has quit.
    fn end(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.exit();
    }
}
struct Desk<'a> {
    screens: &'a mut State,
    event_loop: &'a ActiveEventLoop,
    /// An error of the first window ends the application.
    is_first: bool,
}
impl Stage for Desk<'_> {
    fn render(&mut self, change: app::Change) {
        self.screens.request_rendering(self.event_loop, change);
    }
    fn contents(&mut self) -> &mut Windows {
        &mut self.screens.shell().contents.0
    }
    fn open(&mut self, opening: Opening) -> std::io::Result<()> {
        let name = opening.options.saved_as.clone();
        let before: Vec<_> = self.contents().ids().collect();
        let result = self.screens.open(self.event_loop, opening);
        let is_first = std::mem::take(&mut self.is_first);
        let mut new: Vec<_> = self.contents().ids().collect();
        new.retain(|id| !before.contains(id));
        let Err(error) = result else {
            // Not every system tells where a new window is.
            self.screens.shell().places.is_changed = true;
            if let (Some(name), Some(&content)) = (name, new.first()) {
                let shell = self.screens.shell();
                shell.places.opened(&shell.id, content, name);
            }
            return Ok(());
        };
        for id in new {
            Stage::close(self, id);
        }
        if is_first {
            // Preserve the original error for App::run.
            let message = error.to_string();
            self.screens.shell().check(self.event_loop, Err(error));
            Err(std::io::Error::other(message))
        } else {
            Err(std::io::Error::other(error))
        }
    }
    fn close(&mut self, id: ContentId) {
        match self.screens.place(id) {
            Some(at) => {
                let mut places = std::mem::take(&mut self.screens.shell().places);
                places.closing(id, self.screens.native(at), self.screens.position(at));
                self.screens.shell().places = places;
                self.screens.close(at);
            }
            None => self.contents().close(id),
        }
    }
    fn bring_to_front(&mut self, id: ContentId) {
        let Some(at) = self.screens.place(id) else {
            return;
        };
        let native = self.screens.native(at);
        native.set_minimized(false);
        native.focus_window();
        // winit cannot do it on Wayland. This asks the compositor, which decides what happens.
        #[cfg(target_os = "linux")]
        if !native.has_focus() {
            native.request_user_attention(Some(winit::window::UserAttentionType::Informational));
        }
    }
    fn minimize(&mut self, id: ContentId) {
        if let Some(at) = self.screens.place(id) {
            self.screens.native(at).set_minimized(true);
        }
    }
    fn toggle_maximized(&mut self, id: ContentId) {
        if let Some(at) = self.screens.place(id) {
            let window = self.screens.native(at);
            if window.is_resizable() && window.fullscreen().is_none() {
                window.set_maximized(!window.is_maximized());
            }
        }
    }
    fn ask_for_files(&mut self, id: Option<ContentId>, request: FileRequest) {
        let at = id.and_then(|id| self.screens.place(id));
        let native = at.map(|at| self.screens.native(at));
        #[cfg(target_os = "linux")]
        let keep = at.map(|at| self.screens.kept(at));
        #[cfg(not(target_os = "linux"))]
        let keep = ();
        files::show(request, native, self.event_loop, keep);
    }
    fn show(&mut self, what: Opened, reply: OpenReply) {
        super::system::open(what, reply);
    }
}
/// A failed startup must release its requests before any window can appear.
fn run_start(root: &crate::Entity<()>, run: super::Start) -> Result<(), AppError> {
    root.update(|(), cx| run(cx)).map_err(|error| {
        app::forget_requests();
        AppError::Startup(error)
    })
}

/// Runs the function that starts the application.
pub(super) fn start(screens: &mut State, event_loop: &ActiveEventLoop) {
    let shell = screens.shell();
    if let Some(run) = shell.start.take()
        && let Err(error) = run_start(&shell.root, run)
    {
        shell.life.is_over = true;
        shell.check(event_loop, Err(error));
        return;
    }
    serve(screens, event_loop);
}
/// Opens, closes and quits as the application asked. Returns whether it asked for anything.
pub(super) fn serve(screens: &mut State, event_loop: &ActiveEventLoop) -> bool {
    if screens.shell().places.is_changed {
        let mut places = std::mem::take(&mut screens.shell().places);
        places.look(|id| {
            let at = screens.place(id)?;
            Some((screens.native(at), screens.position(at)))
        });
        screens.shell().places = places;
        note_positions(screens, event_loop);
    }
    #[cfg(feature = "devtools")]
    super::devtools::serve(screens);
    let mut life = std::mem::take(&mut screens.shell().life);
    let any = life.serve(&mut Desk {
        screens,
        event_loop,
        is_first: life.opened == 0,
    });
    let is_over = life.is_over;
    screens.shell().life = life;
    if is_over {
        screens.end(event_loop);
        return any;
    }
    screens.adapt(event_loop) || any
}
/// Tells the content of all windows where they are.
fn note_positions(screens: &mut impl Screens, event_loop: &ActiveEventLoop) {
    let unit = places::main_unit(event_loop);
    let ids: Vec<_> = screens.shell().contents.0.ids().collect();
    for id in ids {
        let at = screens.place(id);
        let is_maximized = at.is_some_and(|at| screens.native(at).is_maximized());
        let position = at.and_then(|at| screens.position(at));
        let position = position.map(|at| at.map(|v| (v / unit) as f32));
        screens
            .shell()
            .contents
            .get(id)
            .set_placement(position, is_maximized);
    }
}
/// Wakes the thread again if something is left to serve.
pub(super) fn wake_again(shell: &Shell) {
    if app::has_requests() {
        shell.proxy.send_event(super::Message::Wake).ok();
    }
}
/// Gives the title bar the colors of the content. `shown` is what it has.
pub(super) fn color_title(
    window: &crate::Window,
    native: &winit::window::Window,
    shown: &mut Option<ColorScheme>,
) {
    use winit::window::Theme;
    let scheme = window.title_scheme();
    // X11 has no way back to that of the system, but the theme follows it.
    #[cfg(target_os = "linux")]
    let scheme = scheme.or_else(|| Some(window.theme().scheme()));
    if std::mem::replace(shown, scheme) != scheme {
        native.set_theme(scheme.map(|scheme| match scheme {
            ColorScheme::Light => Theme::Light,
            ColorScheme::Dark => Theme::Dark,
        }));
    }
}
/// The part of the options that all systems have.
pub(super) fn attributes(
    shell: &Shell,
    event_loop: &ActiveEventLoop,
    opening: &Opening,
) -> winit::window::WindowAttributes {
    use winit::{
        dpi::LogicalSize,
        window::{Fullscreen, WindowLevel},
    };
    let options = &opening.options;
    let size = |[width, height]: [f32; 2]| LogicalSize::new(width, height);
    let mut attributes = winit::window::Window::default_attributes()
        .with_title(options.title.get())
        .with_inner_size(size(options.size))
        .with_resizable(options.is_resizable)
        .with_maximized(options.is_maximized)
        .with_fullscreen((options.is_fullscreen).then_some(Fullscreen::Borderless(None)))
        .with_decorations(options.has_frame)
        .with_window_level(match options.is_on_top {
            true => WindowLevel::AlwaysOnTop,
            false => WindowLevel::Normal,
        })
        .with_visible(false);
    if let Some(min) = options.min_size {
        attributes = attributes.with_min_inner_size(size(min));
    }
    if let Some(max) = options.max_size {
        attributes = attributes.with_max_inner_size(size(max));
    }
    (shell.places).restore(&shell.id, options, attributes, event_loop)
}

#[cfg(test)]
mod tests {
    use super::{AppError, app, run_start};
    use crate::{Entity, Ui, View, WindowOptions};
    use std::{error::Error, io};

    struct Page;
    impl View for Page {
        fn build(&self, _: &mut Ui<'_, Self>) {
            panic!("startup failed before opening windows");
        }
    }

    #[test]
    fn failed_startup_releases_unopened_windows_and_preserves_the_cause() {
        let root = Entity::new(());
        let page = Entity::new(Page);
        let weak = page.downgrade();
        let error = run_start(
            &root,
            Box::new(move |cx| {
                cx.try_open_window(WindowOptions::new("Page"), &page, |_, _, _| {
                    panic!("aborted")
                });
                Err(io::Error::new(io::ErrorKind::PermissionDenied, "session").into())
            }),
        )
        .unwrap_err();
        assert!(matches!(error, AppError::Startup(_)));
        let cause = error.source().unwrap().downcast_ref::<io::Error>().unwrap();
        assert_eq!(cause.kind(), io::ErrorKind::PermissionDenied);
        assert!(!app::has_requests());
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn successful_startup_leaves_requests_for_the_host() {
        run_start(
            &Entity::new(()),
            Box::new(|cx| {
                cx.quit();
                Ok(())
            }),
        )
        .unwrap();
        assert!(app::has_requests());
        app::forget_requests();
    }
}
