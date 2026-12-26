//! Where windows were when they closed, so that they open there again.
//!
//! Each application has a small text file with a line per window. Another process of the same
//! application can write it too, so it is read again for each change.
use crate::{WindowId as ContentId, app::WindowOptions};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
};
use winit::{
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition, Position},
    event_loop::ActiveEventLoop,
    window::{Window, WindowAttributes},
};

/// Room for the title bar and the border, in logical pixels. No system tells it before a window
/// opens.
const FRAME: [f64; 2] = [32., 64.];

/// A window that is not maximized. Positions are in the units of the desktop: logical pixels on
/// macOS, where each screen has a scale of its own, and physical ones elsewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    /// Of the content, in logical pixels.
    size: [f64; 2],
    /// Of the frame. Wayland does not tell it.
    position: Option<[f64; 2]>,
    is_maximized: bool,
}
/// Units of the desktop per logical pixel.
fn unit(scale: f64) -> f64 {
    if cfg!(target_os = "macos") { 1. } else { scale }
}
#[derive(Clone, Copy, Debug)]
struct Monitor {
    position: [f64; 2],
    size: [f64; 2],
    unit: f64,
}
impl Monitor {
    fn all(event_loop: &ActiveEventLoop) -> Vec<Self> {
        let first = event_loop.primary_monitor().into_iter();
        first
            .chain(event_loop.available_monitors())
            .map(|m| {
                let (at, size, scale) = (m.position(), m.size(), m.scale_factor());
                let unit = unit(scale);
                let desktop = |physical: f64| physical / scale * unit;
                Self {
                    position: [at.x.into(), at.y.into()].map(desktop),
                    size: [size.width.into(), size.height.into()].map(desktop),
                    unit,
                }
            })
            .filter(|m| m.unit > 0. && m.size.iter().all(|side| *side > 0.))
            .collect()
    }
    fn distance(&self, at: [f64; 2]) -> f64 {
        let part = |i: usize| {
            let start = self.position[i];
            at[i] - at[i].clamp(start, start + self.size[i])
        };
        part(0).hypot(part(1))
    }
}
/// Units of the desktop per logical pixel of the main screen, which counts for
/// [`WindowOptions::position`].
pub(super) fn main_unit(event_loop: &ActiveEventLoop) -> f64 {
    let first = Monitor::all(event_loop).first().map(|main| main.unit);
    first.unwrap_or(1.)
}
/// A place in the units of the desktop, for winit.
pub(super) fn desktop([x, y]: [f64; 2]) -> Position {
    match cfg!(target_os = "macos") {
        true => Position::Logical(LogicalPosition::new(x, y)),
        false => Position::Physical(PhysicalPosition::new(x as i32, y as i32)),
    }
}
/// Moves a window down and to the right until it covers none of the others exactly.
#[cfg_attr(
    not(target_os = "macos"),
    allow(dead_code, reason = "a window manager does it")
)]
pub(super) fn beside(mut at: [f64; 2], others: &[[f64; 2]]) -> [f64; 2] {
    /// About the height of a title bar, so that the one below stays visible.
    const STEP: f64 = 28.;
    let covers = |at: [f64; 2]| {
        let is_near = |other: &[f64; 2]| (0..2).all(|i| (other[i] - at[i]).abs() < STEP / 2.);
        others.iter().any(is_near)
    };
    while covers(at) {
        at = at.map(|v| v + STEP);
    }
    at
}
impl Place {
    /// What an application chose, in logical pixels of the first screen.
    fn chosen(at: [f32; 2], size: [f32; 2], monitors: &[Monitor]) -> Self {
        let unit = monitors.first().map_or(1., |main| main.unit);
        let place = Self {
            size: size.map(f64::from),
            position: Some(at.map(|v| f64::from(v) * unit)),
            is_maximized: false,
        };
        place.fit(monitors)
    }
    /// Moves it into the nearest screen, because the one that it was on can be gone.
    fn fit(mut self, monitors: &[Monitor]) -> Self {
        let nearest = match self.position {
            Some(at) => (monitors.iter()).min_by(|a, b| a.distance(at).total_cmp(&b.distance(at))),
            None => monitors.first(),
        };
        let Some(monitor) = nearest else { return self };
        for i in 0..2 {
            let room = (monitor.size[i] / monitor.unit - FRAME[i]).max(1.);
            self.size[i] = self.size[i].min(room);
            if let Some(position) = &mut self.position {
                let start = monitor.position[i];
                let end = start + monitor.size[i] - (self.size[i] + FRAME[i]) * monitor.unit;
                position[i] = position[i].clamp(start, end.max(start));
            }
        }
        self
    }
    /// The place after a change. A window that is maximized, minimized or in fullscreen keeps the
    /// one that it had before.
    fn next(before: Option<Self>, now: Self, is_away: bool) -> Option<Self> {
        if is_away || now.size.iter().any(|side| *side <= 0.) {
            return before;
        }
        if now.is_maximized {
            return before.map(|place| Self {
                is_maximized: true,
                ..place
            });
        }
        Some(now)
    }
    fn look(before: Option<Self>, window: &Window, position: Option<[f64; 2]>) -> Option<Self> {
        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
        let now = Self {
            size: size.into(),
            position,
            is_maximized: window.is_maximized(),
        };
        let is_away = window.is_minimized() == Some(true) || window.fullscreen().is_some();
        Self::next(before, now, is_away)
    }
    fn write(&self, name: &str) -> String {
        let [width, height] = self.size;
        let position = match self.position {
            Some([x, y]) => format!("{x}\t{y}"),
            None => "-\t-".into(),
        };
        let is_maximized = u8::from(self.is_maximized);
        format!("{name}\t{width}\t{height}\t{position}\t{is_maximized}\n")
    }
    /// Reads a line. Somebody can have changed it, so everything can be missing or wrong.
    fn read(line: &str) -> Option<(&str, Self)> {
        let mut parts = line.split('\t');
        let name = parts.next()?;
        let mut number = || {
            let number = parts.next()?.parse::<f64>().ok();
            number.filter(|n| n.abs() < 1e6)
        };
        let size = [number()?, number()?];
        let [x, y] = [number(), number()];
        let place = Self {
            size,
            position: x.zip(y).map(|(x, y)| [x, y]),
            is_maximized: number() == Some(1.),
        };
        (size.iter().all(|side| *side >= 1.)).then_some((name, place))
    }
}

/// The lines of the other windows, and the place with this name.
fn read(path: &Path, name: &str) -> (String, Option<Place>) {
    let (mut others, mut place) = (String::new(), None);
    for line in fs::read_to_string(path).unwrap_or_default().lines() {
        match Place::read(line) {
            Some((of, found)) if of == name => place = Some(found),
            Some((of, found)) => others.push_str(&found.write(of)),
            None => {}
        }
    }
    (others, place)
}
fn write(path: &Path, name: &str, place: &Place) -> io::Result<()> {
    let text = read(path, name).0 + &place.write(name);
    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    // Never leaves half of a file.
    let new = path.with_extension(format!("{}.new", std::process::id()));
    fs::write(&new, text)?;
    fs::rename(new, path)
}
/// The file of an application, below the directory that the system has for such things.
fn file(id: &str) -> Option<PathBuf> {
    Some(state_dir(id)?.join("windows"))
}

pub(super) fn state_dir(id: &str) -> Option<PathBuf> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || ".-_".contains(c);
    if id.is_empty() || id.starts_with('.') || !id.chars().all(is_name) {
        log::warn!("windows cannot save their places, because {id:?} is no ID of an application");
        return None;
    }
    let home = || env::home_dir().filter(|home| home.is_absolute());
    let base = if cfg!(target_os = "macos") {
        home()?.join("Library/Application Support")
    } else if cfg!(windows) {
        let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
        match local.filter(|path| path.is_absolute()) {
            Some(local) => local,
            None => home()?.join(r"AppData\Local"),
        }
    } else {
        let state = env::var_os("XDG_STATE_HOME").map(PathBuf::from);
        match state.filter(|path| path.is_absolute()) {
            Some(state) => state,
            None => home()?.join(".local/state"),
        }
    };
    Some(base.join(id))
}

struct Watched {
    content: ContentId,
    name: String,
    file: PathBuf,
    place: Option<Place>,
}
/// The places of all open windows with a name.
#[derive(Default)]
pub(super) struct Places {
    windows: Vec<Watched>,
    /// A window has another size or position. macOS tells it before the window knows whether it is
    /// maximized, so the look comes after the events.
    pub is_changed: bool,
}
impl Places {
    /// Changes where a window opens, if it has a saved place or the application chose one.
    pub fn restore(
        &self,
        id: &str,
        options: &WindowOptions,
        mut attributes: WindowAttributes,
        event_loop: &ActiveEventLoop,
    ) -> WindowAttributes {
        let saved = options.saved_as.as_ref().and_then(|name| {
            let place = read(&file(id)?, name).1?;
            Some((name, place))
        });
        let Some((name, place)) = saved else {
            if let Some(at) = options.position {
                let place = Place::chosen(at, options.size, &Monitor::all(event_loop));
                attributes.position = place.position.map(desktop);
            }
            return attributes;
        };
        let place = place.fit(&Monitor::all(event_loop));
        if options.is_resizable {
            let limit = |i: usize| {
                let min = options.min_size.map_or(1., |size| size[i].into());
                let max = options.max_size.map_or(f64::MAX, |size| size[i].into());
                place.size[i].min(max).max(min)
            };
            attributes = attributes
                .with_inner_size(LogicalSize::new(limit(0), limit(1)))
                .with_maximized(place.is_maximized);
        }
        // Two windows with one name would hide each other.
        let is_free = self.windows.iter().all(|w| w.name != *name);
        if let Some(at) = place.position.filter(|_| is_free) {
            attributes.position = Some(desktop(at));
        }
        attributes
    }
    /// Follows a new window until it closes.
    pub fn opened(&mut self, id: &str, content: ContentId, name: String) {
        let Some(file) = file(id) else { return };
        let place = read(&file, &name).1;
        self.windows.push(Watched {
            content,
            place,
            name,
            file,
        });
    }
    pub fn look<'a>(
        &mut self,
        window: impl Fn(ContentId) -> Option<(&'a Window, Option<[f64; 2]>)>,
    ) {
        if std::mem::take(&mut self.is_changed) {
            for watched in &mut self.windows {
                if let Some((window, position)) = window(watched.content) {
                    watched.place = Place::look(watched.place, window, position);
                }
            }
        }
    }
    /// Saves the place of a window that is about to close.
    pub fn closing(&mut self, content: ContentId, window: &Window, position: Option<[f64; 2]>) {
        let Some(at) = self.windows.iter().position(|w| w.content == content) else {
            return;
        };
        let watched = self.windows.remove(at);
        let Some(place) = Place::look(watched.place, window, position) else {
            return;
        };
        if let Err(error) = write(&watched.file, &watched.name, &place) {
            log::warn!("the place of a window was not saved: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(size: [f64; 2], position: Option<[f64; 2]>) -> Place {
        Place {
            size,
            position,
            is_maximized: false,
        }
    }
    const SCREENS: [Monitor; 2] = [
        Monitor {
            position: [0., 0.],
            size: [2560., 1440.],
            unit: 2.,
        },
        Monitor {
            position: [-1920., 0.],
            size: [1920., 1080.],
            unit: 1.,
        },
    ];

    #[test]
    fn a_place_moves_into_a_screen_that_exists() {
        let inside = place([600., 400.], Some([-1800., 100.]));
        assert_eq!(inside.fit(&SCREENS), inside);
        // Its screen was to the right.
        let gone = place([600., 400.], Some([4000., 100.])).fit(&SCREENS);
        assert_eq!(gone.position, Some([2560. - 632. * 2., 100.]));
        let large = place([9000., 9000.], Some([10., 10.])).fit(&SCREENS);
        assert_eq!(large, place([1248., 656.], Some([0., 0.])));
        let anywhere = place([9000., 300.], None).fit(&SCREENS);
        assert_eq!(anywhere, place([1248., 300.], None));
        assert_eq!(large.fit(&[]), large);
    }
    #[test]
    fn an_application_can_choose_a_place() {
        let at = |x, y| Place::chosen([x, y], [600., 400.], &SCREENS).position;
        assert_eq!(at(100., 50.), Some([200., 100.]));
        // To the left of the first screen is another one.
        assert_eq!(at(-500., 50.), Some([-1000., 100.]));
        assert_eq!(at(5000., 50.), Some([2560. - 632. * 2., 100.]));
        assert_eq!(
            Place::chosen([7., 8.], [1., 1.], &[]).position,
            Some([7., 8.])
        );
    }
    #[test]
    fn a_new_window_covers_no_other_one_exactly() {
        assert_eq!(beside([10., 10.], &[]), [10., 10.]);
        assert_eq!(beside([10., 10.], &[[10., 300.]]), [10., 10.]);
        // The first one was moved a little, and the third one is where the second would be.
        let others = [[12., 9.], [600., 0.], [38., 38.]];
        assert_eq!(beside([10., 10.], &others), [66., 66.]);
    }
    #[test]
    fn a_window_that_is_not_in_its_usual_state_keeps_the_place_before() {
        let before = place([600., 400.], Some([10., 20.]));
        let now = place([1900., 1000.], Some([0., 0.]));
        assert_eq!(Place::next(Some(before), now, false), Some(now));
        assert_eq!(Place::next(Some(before), now, true), Some(before));
        let maximized = Place {
            is_maximized: true,
            ..now
        };
        let next = Place::next(Some(before), maximized, false).unwrap();
        assert!(next.is_maximized);
        assert_eq!((next.size, next.position), (before.size, before.position));
        assert_eq!(Place::next(None, maximized, false), None);
    }
    #[test]
    fn a_file_keeps_the_windows_of_others_and_survives_wrong_lines() {
        let base = env::var_os("RAMTMP").map_or_else(env::temp_dir, PathBuf::from);
        let directory = base.join(format!("rxui-places-{}", std::process::id()));
        let path = directory.join("windows");
        let first = place([600.5, 400.], Some([-10., 20.]));
        let second = place([300., 200.], None);
        write(&path, "main", &first).unwrap();
        write(&path, "log of today", &second).unwrap();
        assert_eq!(read(&path, "main").1, Some(first));
        assert_eq!(read(&path, "log of today").1, Some(second));
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("main\nbad\tNaN\t1\t-\t-\t0\nzero\t0\t0\t-\t-\t0\n\n");
        fs::write(&path, text).unwrap();
        write(&path, "main", &second).unwrap();
        assert_eq!(read(&path, "main").1, Some(second));
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 2);
        assert_eq!(read(&path, "bad").1, None);
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn an_id_is_no_path() {
        for id in ["", "..", "a/b", "/etc", "a\0"] {
            assert_eq!(file(id), None);
        }
        assert!(
            file("org.example.test")
                .unwrap()
                .ends_with("org.example.test/windows")
        );
    }
}
