//! Changes to an open window, and the window options that match them.
use super::*;
use rxui_host::winit::window::{Fullscreen, Icon, UserAttentionType};

/// How strongly [`WindowHandle::request_attention`] asks for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attention {
    /// Something finished or arrived. macOS bounces the Dock icon once, and Windows
    /// highlights the taskbar button.
    Informational,
    /// The application cannot continue without the user. macOS bounces the Dock icon
    /// until the application becomes active, and Windows flashes the window and its
    /// taskbar button until then.
    Critical,
}

/// One change requested through a [`WindowHandle`].
#[derive(Clone, Debug, PartialEq)]
enum Change {
    Title(String),
    Size([f64; 2]),
    Minimized(bool),
    Maximized(bool),
    Fullscreen(bool),
    Visible(bool),
    Focus,
    Attention(Option<Attention>),
}
impl Change {
    /// Whether the platform needs the window on screen for this change.
    fn needs_shown(&self) -> bool {
        match self {
            Self::Minimized(_) | Self::Focus | Self::Attention(_) => true,
            // X11 window managers ignore state requests for windows not yet mapped.
            Self::Maximized(_) => cfg!(target_os = "linux"),
            _ => false,
        }
    }
}

/// Requested changes of one window, in order, until the host applies them.
pub(super) struct Actions {
    title: RefCell<String>,
    queue: RefCell<VecDeque<Change>>,
    /// The last applied visibility.
    visible: Cell<bool>,
    /// The host finished showing the window, or finished creating a hidden one.
    shown: Cell<bool>,
    /// A request for attention is outstanding.
    attention: Cell<bool>,
}
impl Actions {
    pub(super) fn new(attributes: &WindowAttributes) -> Self {
        Self {
            title: RefCell::new(attributes.title.clone()),
            queue: RefCell::default(),
            visible: Cell::new(attributes.visible),
            shown: Cell::new(false),
            attention: Cell::new(false),
        }
    }
    pub(super) fn shown(&self) {
        self.shown.set(true);
    }
    /// Removes the first change that can apply now. Others keep waiting.
    fn next(&self) -> Option<Change> {
        let mut queue = self.queue.borrow_mut();
        let index = queue
            .iter()
            .position(|change| self.shown.get() || !change.needs_shown())?;
        queue.remove(index)
    }
    /// Moves changes made before native creation into the attributes for it.
    fn merge_into(&self, attributes: &mut WindowAttributes) {
        self.queue.borrow_mut().retain(|change| {
            match change {
                Change::Title(title) => attributes.title.clone_from(title),
                Change::Size([width, height]) => {
                    attributes.inner_size = Some(LogicalSize::new(*width, *height).into());
                }
                Change::Maximized(maximized) => attributes.maximized = *maximized,
                Change::Fullscreen(fullscreen) => attributes.fullscreen = borderless(*fullscreen),
                Change::Visible(visible) => attributes.visible = *visible,
                Change::Minimized(_) | Change::Focus | Change::Attention(_) => return true,
            }
            false
        });
        self.visible.set(attributes.visible);
        let maximize = Change::Maximized(true);
        if attributes.maximized && maximize.needs_shown() {
            self.queue.borrow_mut().push_front(maximize);
        }
    }
}

/// Fullscreen on the window's current monitor.
fn borderless(fullscreen: bool) -> Option<Fullscreen> {
    fullscreen.then_some(Fullscreen::Borderless(None))
}
/// winit panics on a NUL in an X11 title, and Windows ends the title there.
pub(super) fn native_title(mut title: String) -> String {
    title.retain(|c| c != '\0');
    title
}
/// `WM_CLASS` separates its parts with NUL.
pub(super) fn valid_app_id(id: &str) -> bool {
    !id.is_empty() && !id.contains('\0')
}
fn native_icon(icon: &crate::Image) -> Result<Icon, ApplicationError> {
    let (Some(pixels), Some([width, height])) = (icon.rgba8_pixels(), icon.pixel_size()) else {
        return Err(ApplicationError::InvalidWindowOptions);
    };
    Icon::from_rgba(pixels.to_vec(), width, height)
        .map_err(|error| ApplicationError::Native(Box::new(error)))
}

impl WindowOptions {
    /// Icon of the window, from [`Image::from_rgba8`](crate::Image::from_rgba8) or a
    /// decoded image. An image on the GPU is rejected as
    /// [`ApplicationError::InvalidWindowOptions`].
    ///
    /// Windows shows it in the title bar, the taskbar and the window switcher, scaled
    /// from this one image. X11 desktops show it where they show window icons. macOS
    /// takes the icon from the application bundle and Wayland from the `.desktop` file
    /// that [`Application::app_id`] names, so both ignore this one.
    #[must_use]
    pub fn icon(mut self, icon: crate::Image) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Opens the window maximized (default false). [`Self::size`] stays the size it
    /// returns to. [`Self::geometry`] sets this too.
    #[must_use]
    pub fn maximized(mut self, maximized: bool) -> Self {
        self.attributes = self.attributes.with_maximized(maximized);
        self
    }
    /// Opens the window fullscreen on its monitor (default false), without a change of
    /// the display mode. See [`WindowHandle::set_fullscreen`].
    #[must_use]
    pub fn fullscreen(mut self, fullscreen: bool) -> Self {
        self.attributes = self.attributes.with_fullscreen(borderless(fullscreen));
        self
    }
    /// Whether the window appears once it is ready (default true). Show a hidden one
    /// with [`WindowHandle::set_visible`].
    #[must_use]
    pub fn visible(mut self, visible: bool) -> Self {
        self.attributes = self.attributes.with_visible(visible);
        self
    }
    /// Completes the attributes right before native creation.
    pub(super) fn prepare_actions(
        &mut self,
        life: &Life,
        app_id: Option<&str>,
    ) -> Result<(), ApplicationError> {
        life.actions.merge_into(&mut self.attributes);
        if let Some(icon) = &self.icon {
            let icon = native_icon(icon)?;
            #[cfg(target_os = "windows")]
            {
                use rxui_host::winit::platform::windows::WindowAttributesExtWindows;
                self.attributes = self
                    .attributes
                    .clone()
                    .with_taskbar_icon(Some(icon.clone()));
            }
            self.attributes.window_icon = Some(icon);
        }
        #[cfg(target_os = "linux")]
        if let Some(id) = app_id {
            // Sets the X11 class as well: both backends read one name.
            use rxui_host::winit::platform::wayland::WindowAttributesExtWayland;
            self.attributes = self.attributes.clone().with_name(id, id);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = app_id;
        Ok(())
    }
}

/// # Changing the window
///
/// The methods from [`set_title`](Self::set_title) to
/// [`request_attention`](Self::request_attention) queue a change. The host applies the
/// changes in order when the current update or hook ends, and those made before native
/// creation as the window opens. A closed window ignores them.
///
/// [`is_maximized`](Self::is_maximized) and [`is_fullscreen`](Self::is_fullscreen) ask
/// the platform. They do not include a queued change, and the platform can apply a
/// change later or refuse it. They are false before creation and after closing.
impl WindowHandle {
    fn change(&self, change: Change) {
        if !self.is_closed() {
            self.life.actions.queue.borrow_mut().push_back(change);
        }
    }
    /// Updates the geometry that [`Self::geometry`] reports before native creation.
    fn change_requested_geometry(&self, change: impl FnOnce(&mut WindowGeometry)) {
        if !self.is_closed()
            && self.life.native.borrow().is_none()
            && let Some(mut geometry) = self.life.geometry.get()
        {
            change(&mut geometry);
            self.life.geometry.set(Some(geometry));
        }
    }
    /// The title from [`WindowOptions::title`] or the last [`Self::set_title`], also
    /// before creation and after closing. A title set through [`Self::native_window`]
    /// is not included.
    pub fn title(&self) -> String {
        self.life.actions.title.borrow().clone()
    }
    /// Changes the title. NUL characters are removed. An unchanged title does nothing,
    /// so a view model can set it on every update.
    pub fn set_title(&self, title: impl Into<String>) {
        let title = native_title(title.into());
        if self.is_closed() || *self.life.actions.title.borrow() == title {
            return;
        }
        self.life.actions.title.replace(title.clone());
        self.change(Change::Title(title));
    }
    /// Changes the logical size of the content. A maximized window returns to its
    /// normal state first, and a fullscreen window keeps its size. The window manager
    /// can choose another size, and a Wayland compositor decides the size of a
    /// maximized or tiled window.
    ///
    /// # Errors
    ///
    /// `InvalidWindowOptions` unless both dimensions are finite and positive, and
    /// `ClosedWindow` for a closed window.
    pub fn set_size(&self, width: f64, height: f64) -> Result<(), ApplicationError> {
        if [width, height].iter().any(|v| !v.is_finite() || *v <= 0.) {
            return Err(ApplicationError::InvalidWindowOptions);
        }
        if self.is_closed() {
            return Err(ApplicationError::ClosedWindow);
        }
        self.change_requested_geometry(|geometry| geometry.inner_size = [width, height]);
        self.change(Change::Size([width, height]));
        Ok(())
    }
    /// Minimizes the window, or restores a minimized one. Show a hidden window first.
    /// Wayland can minimize but not restore. macOS does not minimize a fullscreen
    /// window.
    pub fn set_minimized(&self, minimized: bool) {
        self.change(Change::Minimized(minimized));
    }
    /// Maximizes the window, or returns it to its normal size. macOS calls this zoom.
    /// A fullscreen window ignores it.
    pub fn set_maximized(&self, maximized: bool) {
        self.change_requested_geometry(|geometry| geometry.maximized = maximized);
        self.change(Change::Maximized(maximized));
    }
    /// Whether the window is maximized. macOS and Windows change this at once. On
    /// Linux it changes when the window manager answers. Leave fullscreen before you
    /// rely on it: a fullscreen window can report either value.
    pub fn is_maximized(&self) -> bool {
        self.native_window().is_some_and(|w| w.is_maximized())
    }
    /// Covers the monitor the window is on, or returns to the state before. The display
    /// mode stays. macOS moves the window to its own space with an animation. A request
    /// during it takes effect when it ends.
    /// [`Self::geometry`] keeps the normal bounds meanwhile.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        self.change(Change::Fullscreen(fullscreen));
    }
    /// Whether the window is fullscreen. macOS reports true from the start of the
    /// animation into fullscreen to the end of the one out of it, and false again if
    /// the system refuses. Windows and X11 report the last request, so a fullscreen
    /// state that an X11 window manager chose is not included. Wayland reports what
    /// the compositor confirmed.
    pub fn is_fullscreen(&self) -> bool {
        self.native_window()
            .is_some_and(|w| w.fullscreen().is_some())
    }
    /// Shows or hides the window. A window that appears has its content already on
    /// macOS and Windows, and macOS also focuses it. A hidden window stays open and
    /// draws no frames. Wayland cannot hide a window that has appeared, so there only
    /// a window opened with [`WindowOptions::visible`] false is hidden, until its first
    /// `set_visible(true)`.
    pub fn set_visible(&self, visible: bool) {
        self.change(Change::Visible(visible));
    }
    /// Brings the window to the front and gives it keyboard focus, taking it from other
    /// applications. A minimized window is restored first, and a hidden one stays
    /// hidden. The system can refuse. Wayland has no such request.
    /// [`Self::is_active`] tells when the window has focus.
    pub fn focus(&self) {
        self.change(Change::Focus);
    }
    /// Asks for the user while the window is in the background, or withdraws that with
    /// `None`. The active window ignores it, and a request ends when the window becomes
    /// active. macOS and Wayland cannot withdraw a request.
    pub fn request_attention(&self, attention: Option<Attention>) {
        self.change(Change::Attention(attention));
    }
}
impl Life {
    /// Ends a request for attention. X11 keeps it until the application does.
    pub(super) fn withdraw_attention(&self) {
        if self.actions.attention.replace(false)
            && let Some(native) = self.native.borrow().as_ref()
        {
            native.request_user_attention(None);
        }
    }
}

impl Host<'_> {
    /// Reports that a window appeared. The host shows windows after its callbacks
    /// return, and before it delivers this wake.
    pub(super) fn wake_when_shown(
        cx: &NativeContext<'_, Wake>,
        id: NativeWindowId,
    ) -> Result<(), ApplicationError> {
        cx.proxy().send_event(Wake::Shown(id)).map_err(|_| {
            ApplicationError::Native(Box::new(std::io::Error::other("native show wake failed")))
        })
    }
    pub(super) fn apply_window_actions(
        &mut self,
        cx: &mut NativeContext<'_, Wake>,
    ) -> Result<(), ApplicationError> {
        let changed: Vec<_> = self
            .windows
            .iter()
            .filter(|(_, window)| !window.life.actions.queue.borrow().is_empty())
            .map(|(id, window)| (*id, window.life.clone()))
            .collect();
        for (id, life) in changed {
            // Absent before the window is ready and while it closes.
            let handle = WindowHandle { life };
            let Some(native) = handle.native_window().filter(|_| cx.window(id).is_some()) else {
                continue;
            };
            while let Some(change) = handle.life.actions.next() {
                self.apply_window_change(cx, id, &handle.life, &native, change)?;
            }
        }
        Ok(())
    }
    fn apply_window_change(
        &mut self,
        cx: &mut NativeContext<'_, Wake>,
        id: NativeWindowId,
        life: &Life,
        native: &Window,
        change: Change,
    ) -> Result<(), ApplicationError> {
        let fullscreen = native.fullscreen().is_some();
        match change {
            Change::Title(title) => native.set_title(&title),
            Change::Size(_) | Change::Maximized(_) if fullscreen => {}
            Change::Size([width, height]) => {
                // Windows would return to the old normal size after the resize.
                if native.is_maximized() {
                    native.set_maximized(false);
                }
                if let Some(size) = native.request_inner_size(LogicalSize::new(width, height)) {
                    self.resized_without_event(cx, id, size)?;
                }
            }
            Change::Maximized(maximized) => native.set_maximized(maximized),
            Change::Minimized(minimized) => native.set_minimized(minimized),
            Change::Fullscreen(fullscreen) => cx
                .set_fullscreen(id, fullscreen)
                .map_err(|error| ApplicationError::Native(Box::new(error)))?,
            Change::Visible(visible) => {
                // Only Wayland cannot tell. A mapped window would stay there, frozen.
                let cannot_hide = life.actions.shown.get() && native.is_visible().is_none();
                if life.actions.visible.get() != visible && (visible || !cannot_hide) {
                    life.actions.visible.set(visible);
                    cx.set_visible(id, visible)
                        .map_err(|error| ApplicationError::Native(Box::new(error)))?;
                    if visible {
                        life.actions.shown.set(false);
                        Self::wake_when_shown(cx, id)?;
                    }
                }
            }
            Change::Focus => {
                if native.is_minimized() == Some(true) {
                    native.set_minimized(false);
                }
                native.focus_window();
            }
            Change::Attention(None) => life.withdraw_attention(),
            Change::Attention(Some(attention)) => {
                if !life.active.get() {
                    life.actions.attention.set(true);
                    native.request_user_attention(Some(match attention {
                        Attention::Informational => UserAttentionType::Informational,
                        Attention::Critical => UserAttentionType::Critical,
                    }));
                }
            }
        }
        Ok(())
    }
    /// Wayland applies a requested size at once and need not report it.
    fn resized_without_event(
        &mut self,
        cx: &mut NativeContext<'_, Wake>,
        id: NativeWindowId,
        size: rxui_host::winit::dpi::PhysicalSize<u32>,
    ) -> Result<(), ApplicationError> {
        if let Some(context) = cx.window_mut(id) {
            context
                .process_event(&WindowEvent::Resized(size))
                .map_err(|error| ApplicationError::Native(Box::new(error)))?;
        }
        if let Some(ui) = self.windows.get_mut(&id).and_then(|w| w.ui.as_mut()) {
            ui.invalidate_geometry();
        }
        self.queue_geometry(cx, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Image, IntoElement, ViewContext, label};

    struct Page;
    impl View for Page {
        fn view(&self, _: &mut ViewContext<'_, Self>) -> impl IntoElement {
            label("Page")
        }
    }
    fn open(options: WindowOptions) -> (Runtime, Result<WindowHandle, ApplicationError>) {
        let mut runtime = Runtime::new();
        let commands = Rc::new(Commands::new(runtime.inner.id));
        *runtime.inner.native.borrow_mut() = Some(commands);
        let window = runtime.update(|cx| {
            let root = cx.new(|_| Page);
            cx.open_window(options, root)
        });
        (runtime, window)
    }
    fn queued(window: &WindowHandle) -> Vec<Change> {
        window.life.actions.queue.borrow().iter().cloned().collect()
    }

    #[test]
    fn changes_before_creation_become_native_attributes() {
        let mut options = WindowOptions::new().title("Old").size(640., 480.);
        let (_runtime, window) = open(options.clone());
        let window = window.unwrap();
        assert_eq!(window.title(), "Old");
        window.set_title("New\0 title");
        assert_eq!(window.title(), "New title");
        window.set_size(800., 600.).unwrap();
        window.set_maximized(true);
        window.set_fullscreen(true);
        window.set_visible(false);
        window.set_minimized(true);
        window.focus();
        window.request_attention(Some(Attention::Critical));
        // Requests are not claimed as native state.
        assert!(!window.is_maximized() && !window.is_fullscreen());
        assert_eq!(
            window.geometry(),
            Some(WindowGeometry {
                maximized: true,
                ..WindowGeometry::new(800., 600.)
            })
        );

        options.prepare_actions(&window.life, None).unwrap();
        let attributes = &options.attributes;
        assert_eq!(attributes.title, "New title");
        assert_eq!(
            attributes.inner_size,
            Some(LogicalSize::new(800., 600.).into())
        );
        assert!(attributes.maximized && !attributes.visible);
        assert_eq!(attributes.fullscreen, Some(Fullscreen::Borderless(None)));
        let mut waiting = vec![
            Change::Minimized(true),
            Change::Focus,
            Change::Attention(Some(Attention::Critical)),
        ];
        if cfg!(target_os = "linux") {
            waiting.insert(0, Change::Maximized(true));
        }
        assert_eq!(queued(&window), waiting);
    }

    #[test]
    fn changes_that_need_a_shown_window_wait_without_blocking_others() {
        let (_runtime, window) = open(WindowOptions::new());
        let window = window.unwrap();
        window.set_minimized(true);
        window.set_title("Ready");
        window.set_fullscreen(true);
        window.focus();
        let actions = &window.life.actions;
        assert_eq!(actions.next(), Some(Change::Title("Ready".into())));
        assert_eq!(actions.next(), Some(Change::Fullscreen(true)));
        assert_eq!(actions.next(), None);
        actions.shown();
        assert_eq!(actions.next(), Some(Change::Minimized(true)));
        assert_eq!(actions.next(), Some(Change::Focus));
        assert_eq!(actions.next(), None);
    }

    #[test]
    fn set_size_rejects_invalid_dimensions() {
        let (_runtime, window) = open(WindowOptions::new());
        let window = window.unwrap();
        for [width, height] in [[0., 10.], [10., -1.], [f64::NAN, 10.], [10., f64::INFINITY]] {
            assert!(matches!(
                window.set_size(width, height),
                Err(ApplicationError::InvalidWindowOptions)
            ));
        }
        assert_eq!(queued(&window), []);
        assert_eq!(window.geometry(), Some(WindowGeometry::new(640., 480.)));
    }

    #[test]
    fn an_unchanged_title_queues_nothing() {
        let (_runtime, window) = open(WindowOptions::new().title("Same"));
        let window = window.unwrap();
        window.set_title("Same");
        assert_eq!(queued(&window), []);
    }

    #[test]
    fn a_closed_window_ignores_changes_and_keeps_its_title() {
        let (mut runtime, window) = open(WindowOptions::new().title("Last"));
        let window = window.unwrap();
        runtime.update(|cx| cx.close_window(&window)).unwrap();
        let geometry = window.geometry();
        window.set_title("Later");
        window.set_minimized(true);
        window.set_maximized(true);
        window.set_fullscreen(true);
        window.set_visible(false);
        window.focus();
        window.request_attention(None);
        assert!(matches!(
            window.set_size(10., 10.),
            Err(ApplicationError::ClosedWindow)
        ));
        assert_eq!(queued(&window), []);
        assert_eq!(window.title(), "Last");
        assert_eq!(window.geometry(), geometry);
        assert!(!window.is_maximized() && !window.is_fullscreen());
    }

    #[test]
    fn an_icon_needs_pixels_of_its_size() {
        assert!(Image::from_rgba8(2, 2, vec![0; 15]).is_err());
        assert!(Image::from_rgba8(0, 2, vec![]).is_err());
        let icon = Image::from_rgba8(2, 1, vec![255; 8]).unwrap();
        assert!(native_icon(&icon).is_ok());
        assert!(open(WindowOptions::new().icon(icon)).1.is_ok());
        let gpu = Image::from_external_texture(
            crate::ExternalTexture::suspended(),
            crate::ImageAlpha::Straight,
        );
        assert!(matches!(
            open(WindowOptions::new().icon(gpu)).1,
            Err(ApplicationError::InvalidWindowOptions)
        ));
    }

    #[test]
    fn initial_state_options_set_native_attributes() {
        let options = WindowOptions::new()
            .maximized(true)
            .fullscreen(true)
            .visible(false);
        assert!(options.attributes.maximized && !options.attributes.visible);
        assert!(options.attributes.fullscreen.is_some());
        assert!(options.fullscreen(false).attributes.fullscreen.is_none());
    }

    #[test]
    fn an_invalid_app_id_fails_before_the_event_loop_starts() {
        for id in ["", "com.example\0Editor"] {
            let result = Application::new()
                .app_id(id)
                .run(|_| panic!("the application must not start"));
            assert!(matches!(result, Err(ApplicationError::InvalidAppId)));
        }
        assert!(valid_app_id("com.example.Editor"));
    }
}
