//! A trial of the 0.3 design, from state to pixels. See `docs/design-0.3.md`.
//!
//! The core (state, elements, layout) writes a [`scene::Frame`] and asks a [`text::TextEngine`]
//! for glyphs. A [`scene::Backend`] draws the frame and knows nothing about elements. These two
//! modules are the only connection between both sides.
//!
//! A [`Window`] holds the elements of one window. Its content is a [`View`], which creates its
//! elements once in [`View::build`]. After that, a [`Value`] updates the properties that follow
//! it.
// The controls of the examples name this crate as an application does.
#[cfg(test)]
extern crate self as rxui_slice;

mod check;
mod each;
mod edit;
pub mod engine;
mod entity;
mod focus;
mod follow;
#[cfg(all(feature = "hal", any(target_os = "macos", target_os = "linux")))]
pub mod hal;
#[cfg(all(target_os = "macos", feature = "window"))]
pub mod host;
mod input;
mod layout;
mod list;
#[cfg(target_os = "macos")]
pub mod metal;
mod paint;
mod popup;
mod record;
mod refs;
pub mod scene;
mod selection;
mod style;
#[cfg(test)]
mod tests;
pub mod text;
mod tree;
mod value;
mod view;
#[cfg(feature = "wgpu")]
pub mod webgpu;
#[cfg(any(
    feature = "wgpu",
    all(feature = "hal", any(target_os = "macos", target_os = "linux"))
))]
mod webgpu_common;
mod window;
mod words;

pub use edit::{Clipboard, TextChange};
pub use entity::{Cx, Entity, Handler, WeakEntity};
pub use focus::{Key, KeyEvent, Modifiers};
pub use input::{PointerButton, PointerEvent, WheelEvent};
pub use list::{DerivedList, ListSource, ListValue, Row, RowId, derive_list};
pub use popup::{Place, Side};
pub use record::{InputText, IntoText, Prop, Property, Slot};
pub use refs::ElementRef;
pub use selection::Selection;
pub use style::{Align, Justify};
pub use value::{Derived, Map, Value, Values, Writer, derive, set_waker};
pub use view::{Element, RowUi, Surface, Ui, View, kinds};
pub use window::{FrameCounts, Window};
pub use words::Out;
