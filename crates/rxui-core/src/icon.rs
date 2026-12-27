//! Icons: 56 of [Lucide](https://lucide.dev) and those of an application, from the paths of SVG.
//!
//! Lucide has the ISC license, and some icons come from Feather with the MIT license. The text of
//! both is in `src/icon/LICENSE-lucide.txt`.
use std::{
    fmt,
    sync::{Arc, Mutex, OnceLock, PoisonError},
};

#[rustfmt::skip]
mod lucide;
mod svg_path;
#[cfg(test)]
mod tests;

use lucide::{Builtin, DATA};
pub use svg_path::IconError;
pub(crate) use svg_path::Segment;

/// Room between an icon and the text beside it.
pub(crate) const GAP: f32 = 6.;
/// Marks an icon whose shapes are filled.
const FILL: u16 = 1 << 15;
/// The largest number of icons.
const MOST: usize = FILL as usize - 1;

/// A small picture in one color, such as [`Icon::SEARCH`]. [`Ui::icon`](crate::Ui::icon) shows it.
///
/// It is only a number, so copies cost nothing. The icons here have lines with round ends, which
/// are two units wide in a box of 24 by 24.
///
/// ```
/// # extern crate rxui_core as rxui;
/// use rxui::{Icon, Ui, Value, View};
///
/// struct Bar(Value<bool>);
/// impl View for Bar {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.button("Save").leading_icon(Icon::SAVE);
///         ui.icon_button(Icon::X, "Close");
///         ui.icon(Icon::CHECK).size(20.);
///     }
/// }
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Icon(u16);

// Only reference the SVG path table from icon setters. An HTML app without icons can
// then omit all the paths, even though it shares the same element styling code.
#[cfg(all(target_arch = "wasm32", feature = "dom"))]
type Paths = &'static [(&'static str, &'static [&'static str])];
#[cfg(all(target_arch = "wasm32", feature = "dom"))]
thread_local! {
    static DOM_PATHS: std::cell::Cell<Paths> = const { std::cell::Cell::new(&[]) };
}
#[cfg(all(target_arch = "wasm32", feature = "dom"))]
#[inline]
pub(crate) fn register_dom_paths(target: crate::record::Target) {
    use crate::record::Target;
    if matches!(target, Target::LeadingIcon | Target::TrailingIcon) {
        DOM_PATHS.set(&DATA);
    }
}

/// The shapes of an icon.
#[derive(Debug, PartialEq)]
pub(crate) struct Shapes {
    pub view_box: [f32; 2],
    pub segments: Vec<Segment>,
}
/// The icons of the application, whose numbers follow the others.
static OWN: Mutex<Vec<Arc<Shapes>>> = Mutex::new(Vec::new());

impl Icon {
    const fn builtin(icon: Builtin) -> Self {
        Self(icon as u16)
    }
    /// Makes an icon from the `d` attribute of a `<path>` of an SVG file, in a box of this width
    /// and height. All commands of paths work. Convert other shapes to a path first.
    ///
    /// The shapes stay in memory until the program ends, and equal ones are there once. So make
    /// icons once, for example in a [`LazyLock`](std::sync::LazyLock), and not from data that
    /// always differs.
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::Icon;
    /// use std::sync::LazyLock;
    ///
    /// static PROBE: LazyLock<Icon> =
    ///     LazyLock::new(|| Icon::from_svg_path([24., 24.], "M4 12h16M12 4v16").unwrap());
    /// assert_eq!(*PROBE, Icon::from_svg_path([24., 24.], "M4 12h16M12 4v16").unwrap());
    /// ```
    ///
    /// # Errors
    ///
    /// Fails for data that is not a path, for a box whose sides are not positive numbers, and
    /// after 32,000 different icons.
    pub fn from_svg_path(view_box: [f32; 2], d: &str) -> Result<Self, IconError> {
        if !view_box.iter().all(|v| v.is_finite() && *v > 0.) {
            return Err(IconError::new(0, "view box must be finite and positive"));
        }
        let shapes = Shapes {
            view_box,
            segments: svg_path::parse(d)?,
        };
        let mut own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
        let at = own.iter().position(|known| **known == shapes);
        let at = at.unwrap_or(own.len());
        if DATA.len() + at >= MOST {
            return Err(IconError::new(0, "there are too many icons"));
        }
        if at == own.len() {
            own.push(Arc::new(shapes));
        }
        Ok(Self((DATA.len() + at) as u16))
    }
    /// The same shapes, filled instead of drawn as lines.
    pub const fn fill(self) -> Self {
        Self(self.0 | FILL)
    }
    /// The same shapes as lines, which is the usual case.
    pub const fn stroke(self) -> Self {
        Self(self.0 & !FILL)
    }
    /// The name at Lucide, such as `"chevron-down"`. An icon of the application has none.
    pub fn name(self) -> Option<&'static str> {
        DATA.get(self.at()).map(|(name, _)| *name)
    }
    /// All icons of Lucide that are here.
    pub fn built_in() -> impl ExactSizeIterator<Item = Self> {
        Builtin::ALL.into_iter().map(Self::builtin)
    }
    fn at(self) -> usize {
        usize::from(self.stroke().0)
    }
    /// The number in a style. Zero stands for no icon.
    pub(crate) fn code(icon: Option<Self>) -> u32 {
        icon.map_or(0, |icon| u32::from(icon.0) + 1)
    }
    pub(crate) fn from_code(code: u32) -> Option<Self> {
        code.checked_sub(1).map(|n| Self(n as u16))
    }
    pub(crate) fn is_filled(self) -> bool {
        self.0 & FILL != 0
    }
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    pub(crate) fn paths(self) -> Option<&'static [&'static str]> {
        DOM_PATHS.get().get(self.at()).map(|(_, paths)| *paths)
    }
    pub(crate) fn shapes(self) -> Arc<Shapes> {
        static BUILT_IN: [OnceLock<Arc<Shapes>>; DATA.len()] =
            [const { OnceLock::new() }; DATA.len()];
        match BUILT_IN.get(self.at()) {
            Some(place) => {
                let make = || {
                    let parts = DATA[self.at()].1.iter();
                    let parts = parts.map(|d| svg_path::parse(d).expect("the data is right"));
                    Arc::new(Shapes {
                        view_box: [24.; 2],
                        segments: parts.flatten().collect(),
                    })
                };
                place.get_or_init(make).clone()
            }
            None => {
                let own = OWN.lock().unwrap_or_else(PoisonError::into_inner);
                own[self.at() - DATA.len()].clone()
            }
        }
    }
}
impl fmt::Debug for Icon {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fill = if self.0 & FILL != 0 { ", filled" } else { "" };
        match self.name() {
            Some(name) => write!(f, "Icon({name}{fill})"),
            None => write!(f, "Icon({}{fill})", self.at()),
        }
    }
}
