//! What belongs to the whole application.
use super::{AppError, Host};
use crate::{
    Cx, Density, FontFamily, Image, StandardText, ThemeMode, Themes, app::Rendering,
    engine::Engine, standard_text, theme,
};
use std::{borrow::Cow, fmt, path::PathBuf};

enum Font {
    Data(Cow<'static, [u8]>),
    File(PathBuf),
}

/// An application with windows, which holds what belongs to all of them.
///
/// ```no_run
/// # extern crate rxui_core as rxui;
/// use rxui::{App, Entity, Ui, View, WindowOptions};
///
/// struct Hello;
/// impl View for Hello {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.label("Hello");
///     }
/// }
/// fn main() -> Result<(), rxui::AppError> {
///     App::new("org.example.hello").run(|cx| {
///         cx.open_window(WindowOptions::new("Hello"), &Entity::new(Hello));
///     })
/// }
/// ```
#[must_use = "`run` starts it"]
pub struct App {
    id: String,
    #[cfg(target_os = "macos")]
    open_files: Option<super::OpenFiles>,
    icon: Option<Image>,
    fonts: Vec<Font>,
    families: Vec<(FontFamily, Vec<String>)>,
    has_system_fonts: Option<bool>,
    rendering: Rendering,
    has_shortcuts: bool,
    keeps_running: bool,
}
impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("id", &self.id)
            .field("rendering", &self.rendering)
            .finish_non_exhaustive()
    }
}
impl App {
    /// An application with this ID, such as `org.example.monitor`.
    ///
    /// Linux finds the `.desktop` file by it, with the name and the icon. Saved places of windows
    /// belong to it too, on Windows in a folder of this name in `%LOCALAPPDATA%`. It should never change, and has only letters, digits, dots, dashes and
    /// underscores.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            #[cfg(target_os = "macos")]
            open_files: None,
            icon: None,
            fonts: Vec::new(),
            families: Vec::new(),
            has_system_fonts: None,
            rendering: Rendering::Auto,
            has_shortcuts: true,
            keeps_running: false,
        }
    }
    /// Where to save state such as the last open document or a dock layout. The directory
    /// belongs to the ID passed to [`Self::new`]. RXUI reserves the file `windows` for window
    /// positions. This does not create the directory. Returns `None` if the ID is invalid or
    /// the user's state directory cannot be found.
    pub fn state_dir(&self) -> Option<PathBuf> {
        super::places::state_dir(&self.id)
    }
    /// The read-only directory installed by `rxui bundle` for `package.metadata.rxui.assets`.
    ///
    /// Locates the files relative to this executable even if the app was launched from
    /// another directory. Returns `None` when the directory does not exist. In a development
    /// build you can fall back to a path under `env!("CARGO_MANIFEST_DIR")`.
    pub fn assets_dir() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        let root = if cfg!(target_os = "macos") {
            dir.parent()?.join("Resources")
        } else if cfg!(target_os = "linux") {
            dir.parent()?.join("share").join(exe.file_name()?)
        } else {
            dir.to_owned()
        };
        let assets = root.join("assets");
        assets.is_dir().then_some(assets)
    }
    /// Sets the icon of the windows on X11 and Windows. Without it, Windows shows the icon with the
    /// number 1 in the resources of the program.
    ///
    /// macOS takes the icon of the bundle, and Wayland that of the `.desktop` file with the ID of the
    /// application.
    pub fn icon(mut self, icon: Image) -> Self {
        self.icon = Some(icon);
        self
    }
    /// Adds a TrueType or OpenType font. The first call turns the installed fonts off, and then a
    /// character that the font lacks shows a box. [`Self::system_fonts`] turns them on again.
    pub fn font(mut self, data: impl Into<Cow<'static, [u8]>>) -> Self {
        self.fonts.push(Font::Data(data.into()));
        self
    }
    /// Adds a font from a file, like [`Self::font`]. The file is mapped, so it takes no memory of
    /// its own, and it has to stay as it is while the application runs.
    pub fn font_file(mut self, path: impl Into<PathBuf>) -> Self {
        self.fonts.push(Font::File(path.into()));
        self
    }
    /// Selects the font of a family by its name. [`FontFamily::SANS_SERIF`] is the usual one of all
    /// text. With several names, the first one with a font counts.
    pub fn font_family<S: Into<String>>(
        mut self,
        family: FontFamily,
        names: impl IntoIterator<Item = S>,
    ) -> Self {
        let names = names.into_iter().map(Into::into).collect();
        self.families.push((family, names));
        self
    }
    /// The themes of all windows, instead of those of RXUI.
    pub fn themes(self, themes: Themes) -> Self {
        theme::set_themes(themes);
        self
    }
    /// Chooses among the themes. By default, they follow the system. See
    /// [`Cx::set_theme_mode`] for a change while the application runs.
    pub fn theme_mode(self, mode: ThemeMode) -> Self {
        theme::set_theme_mode(mode);
        self
    }
    /// How much room text and controls take. See [`Cx::set_density`] for a change while the
    /// application runs.
    pub fn density(self, density: Density) -> Self {
        theme::set_density(density);
        self
    }
    /// Texts in another language for what RXUI itself shows, such as "Dismiss" at a toast and "Quit"
    /// in the menu of macOS. `f` returns the text for each [`StandardText`], or its
    /// [`StandardText::english`]. See [`Cx::set_texts`] for a change while the application runs.
    pub fn texts<S: Into<String>>(self, f: impl Fn(StandardText) -> S + 'static) -> Self {
        standard_text::set_texts(f);
        self
    }
    /// Whether text can use the installed fonts. Without [`Self::font`], it does.
    ///
    /// This costs nothing until a text has a character or a style that the fonts so far lack. The
    /// first such text reads all installed fonts, which takes some milliseconds, and up to 150 if
    /// the system has not read the files since its start.
    pub fn system_fonts(mut self, are_used: bool) -> Self {
        self.has_system_fonts = Some(are_used);
        self
    }
    /// Selects what draws at startup. [`Cx::set_rendering`] changes it at run time.
    pub fn rendering(mut self, rendering: Rendering) -> Self {
        self.rendering = rendering;
        self
    }
    /// Whether Cmd+W and Cmd+Q on macOS, and Ctrl+W and Ctrl+Q elsewhere, close a window and quit.
    /// The default is `true`. A program that steers with the keyboard should turn this off.
    pub fn closing_shortcuts(mut self, are_on: bool) -> Self {
        self.has_shortcuts = are_on;
        self
    }
    /// Whether the application goes on without windows. By default it quits with the last one.
    pub fn keep_running(mut self, keeps_running: bool) -> Self {
        self.keeps_running = keeps_running;
        self
    }
    /// Receives batches of documents opened from Finder or the Dock after startup.
    /// On other desktops use the launch arguments. Non-file URLs are ignored.
    pub fn on_open_files(
        mut self,
        open: impl FnMut(Vec<PathBuf>, &mut Cx<'_, ()>) + 'static,
    ) -> Self {
        #[cfg(target_os = "macos")]
        {
            self.open_files = Some(Box::new(open));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (&mut self, open);
        }
        self
    }
    /// Opens a window for a view. Use [`Self::run`] for several windows or other startup work.
    ///
    /// # Errors
    ///
    /// As [`Self::run`].
    pub fn run_window(
        self,
        options: crate::WindowOptions,
        view: impl crate::View,
    ) -> Result<(), AppError> {
        self.run(move |cx| {
            cx.open_window(options, &crate::Entity::new(view));
        })
    }
    /// Calls `start` once on this thread when the system is ready, and returns when the application
    /// has quit. `start` usually opens the first window. An application that opens none waits for
    /// one.
    ///
    /// On macOS, the process can end without a return from here, at the end of the session. So an
    /// application stops a device in the [`Drop`] of the entity that has it, and saves files before
    /// its views agree to quit. `on_unmount` is the wrong place for a device: it also runs when a
    /// panel is hidden.
    ///
    /// # Errors
    ///
    /// Fails without a window system, outside of the main thread, with a font that cannot be used,
    /// and if the first window cannot open.
    pub fn run(self, start: impl FnOnce(&mut Cx<'_, ()>) + 'static) -> Result<(), AppError> {
        self.host()?.run(start)
    }
    /// Like [`Self::run`], with a startup callback that can fail.
    /// If it fails, RXUI discards pending window requests and exits the event loop.
    ///
    /// # Errors
    ///
    /// Returns [`AppError::Startup`] for an error from the callback. Host errors,
    /// including refusal of the first window after startup, are the same as in [`Self::run`].
    pub fn try_run(
        self,
        start: impl FnOnce(&mut Cx<'_, ()>) -> Result<(), super::SystemError> + 'static,
    ) -> Result<(), AppError> {
        self.host()?.run_boxed(Box::new(start))
    }
    /// Prepares everything, and returns what [`Self::run`] uses. An application only needs this to
    /// measure frames or to control the windows from another thread.
    ///
    /// # Errors
    ///
    /// As [`Self::run`].
    pub fn host(mut self) -> Result<Host, AppError> {
        let mut engine = Engine::new();
        if self.has_system_fonts.unwrap_or(self.fonts.is_empty()) {
            engine.load_system_fonts();
        }
        for (at, font) in std::mem::take(&mut self.fonts).into_iter().enumerate() {
            let loaded = match font {
                Font::Data(data) => engine.load_font(data),
                Font::File(path) => engine.load_font_file(path),
            };
            loaded.map_err(|_| AppError::InvalidFont(at))?;
        }
        for (family, names) in std::mem::take(&mut self.families) {
            engine.font_family(family, names);
        }
        let mut host = match self.rendering {
            Rendering::Gpu => Host::with_gpu(engine),
            Rendering::Auto | Rendering::Adaptive | Rendering::Cpu => {
                Host::new(engine, self.rendering)
            }
        }?;
        let shell = &mut host.state.shell;
        shell.life.keeps_running = self.keeps_running;
        shell.has_shortcuts = self.has_shortcuts;
        shell.id = self.id;
        shell.icon = self.icon;
        #[cfg(target_os = "macos")]
        {
            shell.open_files = self.open_files;
        }
        Ok(host)
    }
}
