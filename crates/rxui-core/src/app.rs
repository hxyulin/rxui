//! What an application asks for beside its elements: windows, closing them, and quitting.
//!
//! A call only leaves a request. Whatever shows the windows serves the requests in their order after
//! the current listener: a host, or [`TestUi`](crate::TestUi). So a request cannot meet a window
//! that is in use.
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
use crate::video::VideoStream;
use crate::{
    close,
    entity::{Cx, Entity},
    files::FileRequest,
    follow,
    native::{self, Place, Shared, WindowHandle},
    open::{OpenReply, Opened},
    record::{Fill, Text, TextSource},
    refs::ElementRef,
    scene::Color,
    theme::Theme,
    value::{Derived, derive},
    view::{View, build},
    windows::{WindowId, Windows},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    fmt, io,
    rc::{Rc, Weak},
};

/// How many requests can follow from each other before the rest is dropped.
const MOST_REQUESTS: usize = 1000;

/// What draws an application. It is a wish: without a usable GPU, the CPU draws.
/// [`Cx::rendering`] tells what became of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum Rendering {
    /// What suits most applications, which is the CPU. It needs much less memory and starts faster.
    #[default]
    Auto,
    /// Desktop windows start on the CPU, use the GPU for sustained large redraws, and return
    /// to the CPU when quiet. Without a usable GPU, in browsers and in custom hosts this uses
    /// the CPU. Video streams keep the current renderer.
    Adaptive,
    /// The CPU.
    Cpu,
    /// The GPU, for large windows that change completely in each frame. This is Metal on macOS, and
    /// wgpu elsewhere, with the feature `wgpu`. In a browser, the feature `webgl` adds WebGL2.
    Gpu,
}

thread_local! {
    static DRAWS: crate::Value<Rendering> = crate::Value::new(Rendering::Cpu);
}
impl Rendering {
    /// The renderer in use on this thread, [`Self::Cpu`] or [`Self::Gpu`].
    /// A binding that calls this follows changes, including those of [`Self::Adaptive`].
    pub fn current() -> Self {
        DRAWS.with(crate::Value::get)
    }
}
/// The host has its backend.
#[cfg(any(
    all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    ),
    all(target_arch = "wasm32", feature = "web")
))]
pub(crate) fn set_rendering(rendering: Rendering) {
    DRAWS.with(|draws| draws.set(rendering));
}

/// Why an application kept its current renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RenderingError {
    /// The requested device or a window surface was unavailable.
    Unavailable(String),
    /// A video stream still owns buffers for the current renderer.
    VideoInUse,
    /// Another request arrived before the GPU was ready.
    Superseded,
}
impl fmt::Display for RenderingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(reason) => f.write_str(reason),
            Self::VideoInUse => f.write_str("release video streams before changing the renderer"),
            Self::Superseded => f.write_str("a newer request replaced this one"),
        }
    }
}
impl std::error::Error for RenderingError {}

type Completion = Box<dyn FnOnce(Result<Rendering, RenderingError>)>;
pub(crate) struct Change {
    pub rendering: Rendering,
    done: Option<Completion>,
}
impl Change {
    pub fn new(rendering: Rendering) -> Self {
        Self {
            rendering,
            done: None,
        }
    }
    pub fn finish(self, result: Result<Rendering, RenderingError>) {
        if let Some(done) = self.done {
            done(result);
        } else if let Err(error) = result
            && error != RenderingError::Superseded
        {
            log::warn!("could not change the renderer: {error}");
        }
    }
}

impl<V: 'static> Cx<'_, V> {
    /// Requests a change for all desktop windows. The windows, their content and focus stay.
    /// The CPU keeps drawing while the GPU starts. A later request supersedes a pending one.
    /// `Auto` selects the CPU. A failure leaves the current renderer in use and logs a warning.
    /// See [`Self::try_set_rendering`] to handle a failure in the application.
    pub fn set_rendering(&mut self, rendering: Rendering) {
        request(Request::Render(Change::new(rendering)));
    }

    /// Like [`Self::set_rendering`], but calls `done` with the actual renderer or the error.
    /// It runs after the listener, while the entity and application still exist. Release all
    /// video streams before changing renderers. Tests without a desktop host stay on the CPU.
    pub fn try_set_rendering(
        &mut self,
        rendering: Rendering,
        done: impl FnOnce(&mut V, Result<Rendering, RenderingError>, &mut Cx<'_, V>) + 'static,
    ) {
        let entity = self.entity().downgrade();
        let done = move |result| {
            if let Some(entity) = entity.upgrade() {
                entity.update(|view, cx| done(view, result, cx));
            }
        };
        request(Request::Render(Change {
            rendering,
            done: Some(Box::new(done)),
        }));
    }
}

/// The text in the title bar.
#[derive(Clone, Debug)]
pub(crate) enum Title {
    Fixed(String),
    Live(Derived<String>),
}
impl Title {
    fn new(text: Text) -> Self {
        match &text.0 {
            TextSource::Fixed(text) => Self::Fixed(text.as_str().to_owned()),
            TextSource::Bound(_) => Self::Live(derive(move || text.get())),
        }
    }
    pub fn get(&self) -> String {
        match self {
            Self::Fixed(text) => text.clone(),
            Self::Live(text) => text.get(),
        }
    }
}

/// How a window looks when it opens. All sizes are those of the content, in logical pixels.
///
/// ```
/// use rxui_core::*;
///
/// let name = Value::new("notes.txt".to_string());
/// let options = WindowOptions::new(&name) // the title follows the value
///     .size([800., 600.])
///     .min_size([400., 300.])
///     .saved_as("editor");
/// ```
#[derive(Clone, Debug)]
#[must_use = "`cx.open_window` takes them"]
pub struct WindowOptions {
    pub(crate) title: Title,
    pub(crate) size: [f32; 2],
    pub(crate) position: Option<[f32; 2]>,
    pub(crate) min_size: Option<[f32; 2]>,
    pub(crate) max_size: Option<[f32; 2]>,
    pub(crate) is_resizable: bool,
    pub(crate) is_fullscreen: bool,
    pub(crate) is_maximized: bool,
    pub(crate) has_frame: bool,
    pub(crate) is_on_top: bool,
    #[cfg_attr(
        not(all(
            any(target_os = "macos", target_os = "linux", windows),
            feature = "native"
        )),
        allow(dead_code, reason = "only windows of a system have a place")
    )]
    pub(crate) saved_as: Option<String>,
    pub(crate) commands_from: Option<ElementRef>,
    pub(crate) background: Option<Color>,
    pub(crate) theme: Option<Theme>,
    #[cfg(all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    ))]
    pub(crate) video: Option<Rc<VideoStream>>,
}
impl WindowOptions {
    /// A window of 800 by 600 with this title. The title can be a text, a [`Value`](crate::Value)
    /// or a [`Derived`], like that of a label, and then follows its changes.
    pub fn new(title: impl Into<Text>) -> Self {
        Self {
            title: Title::new(title.into()),
            size: [800., 600.],
            position: None,
            min_size: None,
            max_size: None,
            is_resizable: true,
            is_fullscreen: false,
            is_maximized: false,
            has_frame: true,
            is_on_top: false,
            saved_as: None,
            commands_from: None,
            background: None,
            theme: None,
            #[cfg(all(
                any(target_os = "macos", target_os = "linux", windows),
                feature = "native"
            ))]
            video: None,
        }
    }
    /// Width and height at the start.
    pub fn size(mut self, size: [f32; 2]) -> Self {
        self.size = size;
        self
    }
    /// Where the top left corner of the frame is at the start, in logical pixels from the top left
    /// of the main screen. If no screen is there, or not enough of one, the window moves into the
    /// nearest one. A place from [`Self::saved_as`] counts more.
    ///
    /// Without this, a window on macOS opens in the middle of the screen, or a little below and
    /// beside another one of the application that is there already. On X11, the window manager
    /// chooses, and so does Windows. Wayland gives no application a say, and it and a browser ignore this.
    pub fn position(mut self, position: [f32; 2]) -> Self {
        self.position = Some(position);
        self
    }
    /// Ask the desktop to open this window maximized. The default is `false`.
    /// A saved place from [`Self::saved_as`] takes precedence. A browser ignores this.
    pub fn maximized(mut self, is_maximized: bool) -> Self {
        self.is_maximized = is_maximized;
        self
    }
    /// The user cannot make the window smaller.
    pub fn min_size(mut self, size: [f32; 2]) -> Self {
        self.min_size = Some(size);
        self
    }
    /// The user cannot make the window larger.
    pub fn max_size(mut self, size: [f32; 2]) -> Self {
        self.max_size = Some(size);
        self
    }
    /// Whether the user can change the size. The default is `true`.
    pub fn resizable(mut self, is_resizable: bool) -> Self {
        self.is_resizable = is_resizable;
        self
    }
    /// Covers the whole screen. [`WindowHandle::set_fullscreen`] changes it later.
    pub fn fullscreen(mut self, is_fullscreen: bool) -> Self {
        self.is_fullscreen = is_fullscreen;
        self
    }
    /// Whether the system draws a title bar and a border. The default is `true`. Without them, the
    /// view needs its own place to move the window, see [`WindowHandle::drag`].
    pub fn frame(mut self, has_frame: bool) -> Self {
        self.has_frame = has_frame;
        self
    }
    /// Keeps the window above others, also while it does not have the keyboard. Wayland does not
    /// allow it, and ignores this.
    pub fn always_on_top(mut self, is_on_top: bool) -> Self {
        self.is_on_top = is_on_top;
        self
    }
    /// Opens the window where the last one with this name closed, with its size. Without a saved
    /// place, the other options count. The name belongs to the ID of the application.
    ///
    /// Wayland does not tell an application where its windows are, so there only the size comes
    /// back. A window that closed maximized opens so. A browser ignores this. A process that
    /// crashes saves nothing.
    pub fn saved_as(mut self, name: impl Into<String>) -> Self {
        let name: String = name.into();
        // A line of the file has one window, with tabs between its parts.
        self.saved_as = Some(name.replace(char::is_control, " "));
        self
    }
    /// Makes this window a part of another one for [commands](crate::Command), such as a palette or a
    /// panel that the user took out. A command that nothing in this window handles goes to this
    /// element of the other window, and to those around it. So its shortcut works in both windows,
    /// and menus and buttons show the same state.
    ///
    /// While a dialog covers the element in its window, it gets no commands from here.
    /// [`Element::on_key`](crate::Element::on_key) and
    /// [`Element::on_shortcut`](crate::Element::on_shortcut) get only the keys of their own window.
    pub fn commands_from(mut self, element: &ElementRef) -> Self {
        self.commands_from = Some(element.clone());
        self
    }
    /// Colors of its own for this window, for example a dark window of a light application. The title
    /// bar follows. The sizes stay those of the application.
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }
    /// The color behind everything. By default, it is
    /// [`theme::BACKGROUND`](crate::theme::BACKGROUND).
    pub fn background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }
    /// A video that fills the window below the elements.
    #[cfg(all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    ))]
    pub fn video(mut self, video: Rc<VideoStream>) -> Self {
        self.video = Some(video);
        self
    }
}

type WindowReply = Box<dyn FnOnce(io::Result<WindowHandle>)>;

/// A window that the application wants, until the host opens it.
pub(crate) struct Opening {
    pub options: WindowOptions,
    done: Option<WindowReply>,
    content: Fill,
    /// The number of the queue. The [`Window`] has it once it exists.
    id: Option<u16>,
    /// See [`Window::is_tool`].
    #[cfg(feature = "devtools")]
    pub is_tool: bool,
    shared: Rc<Shared>,
    place: Rc<Place>,
}
impl Opening {
    pub fn new<V: View>(options: WindowOptions, view: &Entity<V>) -> Self {
        let id = follow::open_queue();
        let (shared, place) = native::enter(id);
        Self {
            options,
            done: None,
            content: build(view),
            id: Some(id),
            #[cfg(feature = "devtools")]
            is_tool: false,
            shared,
            place,
        }
    }
    pub fn handle(&self) -> WindowHandle {
        WindowHandle::of(&self.place)
    }
    /// Makes the elements of the window.
    pub fn open(mut self, windows: &mut Windows, size: [f32; 2], scale: f32) -> WindowId {
        #[cfg(feature = "devtools")]
        let _quiet = crate::trace::Quiet::when(self.is_tool);
        let id = self.id.take().expect("it opens once");
        let parts = (id, self.shared.clone(), self.place.clone());
        let opened = windows.open_with(parts, self.content.clone(), size, scale);
        let window = windows.get(opened).expect("it opened now");
        window.set_theme(self.options.theme.clone());
        window.set_background(self.options.background);
        window.outer = self.options.commands_from.take();
        #[cfg(feature = "devtools")]
        {
            window.title_text = self.options.title.get();
        }
        if let Title::Live(title) = &self.options.title {
            window.title = Some(follow_title(title, &self.shared));
        }
        opened
    }
}
impl Drop for Opening {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            follow::close_queue(id);
        }
    }
}
/// Leaves each new title for the host, until the result is dropped.
fn follow_title(title: &Derived<String>, shared: &Rc<Shared>) -> Entity<()> {
    let follower = Entity::new(());
    let shared = Rc::downgrade(shared);
    follower.update(|(), cx| {
        cx.on_change(title, move |(), title, _| {
            if let Some(shared) = shared.upgrade() {
                shared.new_title.replace(Some(title));
            }
        });
    });
    follower
}

/// A window can end before its request is served. Then nothing happens.
pub(crate) enum Request {
    Render(Change),
    Open(Box<Opening>),
    Close(Weak<Shared>),
    /// The user or the application wants to close a window, and its views can refuse.
    AskToClose(Weak<Shared>),
    BringToFront(Weak<Shared>),
    Minimize(Weak<Shared>),
    ToggleMaximized(Weak<Shared>),
    AskToQuit,
    Quit,
    /// Wants a dialog of the system.
    Files(Box<FileRequest>),
    /// Gives something to another program.
    Show(Opened, OpenReply),
}
thread_local! {
    static REQUESTS: RefCell<VecDeque<Request>> = const { RefCell::new(VecDeque::new()) };
}
pub(crate) fn request(request: Request) {
    REQUESTS.with_borrow_mut(|all| all.push_back(request));
    // Any code of a page can call this, and no event loop looks afterwards.
    #[cfg(target_arch = "wasm32")]
    crate::value::wake();
}
/// Whether something waits for [`Life::serve`].
pub(crate) fn has_requests() -> bool {
    REQUESTS.with_borrow(|all| !all.is_empty())
}
/// For `who` has one window, which belongs to somebody else.
pub(crate) fn refuse_requests(who: &str) {
    for _ in 0..MOST_REQUESTS {
        match next_request() {
            None => return,
            Some(Request::Render(change)) => change.finish(Err(RenderingError::Unavailable(
                format!("{who} cannot change its renderer"),
            ))),
            Some(Request::Open(mut opening)) => {
                let done = opening.done.take();
                drop(opening);
                let error = format!("{who} cannot open another window");
                if let Some(done) = done {
                    done(Err(io::Error::new(io::ErrorKind::Unsupported, error)));
                } else {
                    log::warn!("{error}");
                }
            }
            Some(Request::Show(_, reply)) => reply.finish(Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!("{who} cannot open files"),
            ))),
            Some(Request::Files(request)) => request.answer.send(Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                format!("{who} has no file dialogs"),
            ))),
            Some(_) => log::warn!(
                "{who} has no other windows, no dialogs for files, opens no files, and cannot quit"
            ),
        }
    }
    forget_requests();
}
fn next_request() -> Option<Request> {
    REQUESTS.with_borrow_mut(VecDeque::pop_front)
}
/// Ends all requests. Dropping them can run code of the application, which can ask again.
pub(crate) fn forget_requests() {
    for _ in 0..MOST_REQUESTS {
        if next_request().is_none() {
            return;
        }
    }
}

/// What shows the windows of an application.
pub(crate) trait Stage {
    fn render(&mut self, change: Change) {
        let result = match change.rendering {
            Rendering::Auto | Rendering::Adaptive | Rendering::Cpu => Ok(Rendering::Cpu),
            Rendering::Gpu => Err(RenderingError::Unavailable(
                "tests draw with the CPU".into(),
            )),
        };
        change.finish(result);
    }
    fn contents(&mut self) -> &mut Windows;
    /// Shows a window, or reports why it cannot.
    fn open(&mut self, opening: Opening) -> io::Result<()>;
    fn close(&mut self, id: WindowId);
    fn bring_to_front(&mut self, id: WindowId);
    fn minimize(&mut self, id: WindowId);
    fn toggle_maximized(&mut self, id: WindowId);
    /// Shows a dialog above a window, or above nothing.
    fn ask_for_files(&mut self, window: Option<WindowId>, request: FileRequest);
    /// Gives something to another program. Replies when the system accepts or refuses.
    fn show(&mut self, what: Opened, reply: OpenReply);
}
/// Whether the application goes on.
#[derive(Debug, Default)]
pub(crate) struct Life {
    /// It goes on without windows.
    pub keeps_running: bool,
    /// The number of windows that were there at any time.
    pub opened: usize,
    /// All windows are closed, and no other one opens.
    pub is_over: bool,
}
impl Life {
    /// Does what the application asked for, in order. Returns whether it asked for anything.
    pub fn serve(&mut self, stage: &mut dyn Stage) -> bool {
        if !has_requests() && !self.is_out_of_windows(stage) {
            return false;
        }
        let mut count = 0;
        while !self.is_over
            && let Some(request) = next_request()
        {
            count += 1;
            if count > MOST_REQUESTS {
                log::error!("listeners ask again and again for windows, for closing or quitting");
                forget_requests();
                break;
            }
            self.serve_one(stage, request);
            if !has_requests() && self.is_out_of_windows(stage) {
                self.is_over = true;
            }
        }
        self.is_over |= self.is_out_of_windows(stage) && !has_requests();
        #[cfg(feature = "devtools")]
        if self.is_over {
            // Only that of the inspector can be left.
            self.quit(stage);
        }
        if self.is_over {
            forget_requests();
        }
        true
    }
    fn is_out_of_windows(&self, stage: &mut dyn Stage) -> bool {
        !self.is_over
            && !self.keeps_running
            && self.opened > 0
            && !stage.contents().has_app_window()
    }
    fn serve_one(&mut self, stage: &mut dyn Stage, request: Request) {
        // The one with this content, if it is still there.
        let mut find = |shared: Weak<Shared>| {
            let id = shared.upgrade()?.id;
            stage.contents().get(id).is_some().then_some(id)
        };
        match request {
            Request::Render(change) => stage.render(change),
            Request::Open(mut opening) => {
                let done = opening.done.take().map(|done| (done, opening.handle()));
                let result = stage.open(*opening);
                self.opened += 1;
                if let Some((done, handle)) = done {
                    done(result.map(|()| handle));
                } else if let Err(error) = result {
                    log::error!("a window did not open: {error}");
                }
            }
            Request::Close(window) => {
                if let Some(id) = find(window) {
                    stage.close(id);
                }
            }
            Request::AskToClose(window) => {
                if let Some(id) = find(window)
                    // A listener cannot close another window at once, but that is no refusal.
                    && (stage.contents().get(id)).is_none_or(|w| close::can_close(&w.handle()))
                {
                    stage.close(id);
                }
            }
            Request::BringToFront(window) => {
                if let Some(id) = find(window) {
                    stage.bring_to_front(id);
                }
            }
            Request::Minimize(window) => {
                if let Some(id) = find(window) {
                    stage.minimize(id);
                }
            }
            Request::ToggleMaximized(window) => {
                if let Some(id) = find(window) {
                    stage.toggle_maximized(id);
                }
            }
            Request::AskToQuit => {
                if self.all_agree(stage) {
                    self.quit(stage);
                }
            }
            Request::Quit => self.quit(stage),
            Request::Show(what, reply) => stage.show(what, reply),
            Request::Files(mut request) => {
                let window = request.window.take().map(find);
                // Without its window, nobody waits for the answer.
                if window != Some(None) {
                    stage.ask_for_files(window.flatten(), *request);
                } else {
                    request.answer.send(Err(std::io::Error::new(
                        std::io::ErrorKind::Interrupted,
                        "the dialog window closed",
                    )));
                }
            }
        }
    }
    /// Asks the views, the ones of the window with the focus first. The first one that refuses ends
    /// it, and its window comes to the front.
    fn all_agree(&mut self, stage: &mut dyn Stage) -> bool {
        let windows = stage.contents();
        let mut ids: Vec<_> = windows.ids().collect();
        ids.sort_by_key(|id| !windows.get(*id).is_some_and(|w| w.known().has_focus));
        let mut handles = Vec::new();
        for id in ids {
            handles.extend(windows.get(id).map(|w| w.handle()));
        }
        let Err(window) = close::can_quit(&handles) else {
            return true;
        };
        if let Some(window) = window {
            window.focus();
        }
        false
    }
    fn quit(&mut self, stage: &mut dyn Stage) {
        self.is_over = true;
        let next = |stage: &mut dyn Stage| stage.contents().ids().next();
        while let Some(id) = next(stage) {
            stage.close(id);
        }
    }
}

impl<V: 'static> Cx<'_, V> {
    /// Shows a view in a new window. This works in each listener and task, and in the function that
    /// starts the application.
    ///
    /// The window appears after the current listener. If the system refuses it, RXUI logs that, and
    /// the window counts as closed. The window keeps the view. In a browser, a page has one window,
    /// so this only writes to the log. Use [`Self::try_open_window`] to handle refusal.
    /// Failure of the first desktop window also ends the application.
    ///
    /// All windows share their elements, so a [`Movable`](crate::Movable) can go to the new one.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{Entity, TestUi, Ui, View, WindowOptions};
    ///
    /// struct Log;
    /// impl View for Log {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.label("Nothing happened");
    ///     }
    /// }
    /// struct Main;
    /// impl View for Main {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.button("Log").on_click(|_, cx| {
    ///             cx.open_window(WindowOptions::new("Log").size([500., 300.]), &Entity::new(Log));
    ///         });
    ///     }
    /// }
    /// let mut t = TestUi::new(Main, [400., 300.]);
    /// t.click("Log");
    /// t.switch_to(t.windows()[1]);
    /// assert!(t.has("Nothing happened"));
    /// assert_eq!(t.requested().title, "Log");
    /// ```
    pub fn open_window<W: View>(
        &mut self,
        options: WindowOptions,
        view: &Entity<W>,
    ) -> WindowHandle {
        self.ask_for_window(options, view, None)
    }
    /// Requests a window like [`Self::open_window`] and returns its handle immediately.
    /// After the listener, `done` gets the accepted handle or the reason for refusal.
    /// A browser or embedded view reports [`io::ErrorKind::Unsupported`].
    ///
    /// Failure of the first desktop window still ends the application with an error.
    /// Later refusals leave other windows open. If this entity ends or the application
    /// quits before the host serves the request, the callback does not run.
    pub fn try_open_window<W: View>(
        &mut self,
        options: WindowOptions,
        view: &Entity<W>,
        done: impl FnOnce(&mut V, io::Result<WindowHandle>, &mut Cx<'_, V>) + 'static,
    ) -> WindowHandle {
        let entity = self.entity().downgrade();
        let done = move |result| {
            if let Some(entity) = entity.upgrade() {
                entity.update(|view, cx| done(view, result, cx));
            }
        };
        self.ask_for_window(options, view, Some(Box::new(done)))
    }
    fn ask_for_window<W: View>(
        &mut self,
        options: WindowOptions,
        view: &Entity<W>,
        done: Option<WindowReply>,
    ) -> WindowHandle {
        let mut opening = Opening::new(options, view);
        opening.done = done;
        let handle = opening.handle();
        request(Request::Open(Box::new(opening)));
        handle
    }
    /// Ends the application if no view refuses it, see [`Self::on_close_request`]. RXUI first asks
    /// the views in the window with the focus, then those in the others, and then those that no
    /// window shows. The first refusal ends the attempt. Then no window has closed, and the one with
    /// the view that refused comes to the front.
    pub fn request_quit(&mut self) {
        request(Request::AskToQuit);
    }
    /// Ends the application without asking the views. All windows close, `on_unmount` runs, and
    /// `run` returns.
    pub fn quit(&mut self) {
        request(Request::Quit);
    }
}
impl fmt::Debug for Opening {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Opening").field(&self.options).finish()
    }
}
