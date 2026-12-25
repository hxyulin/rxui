//! A trial of the 0.3 design, from state to pixels. See `docs/design-0.3.md`.
//!
//! The core (state, elements, layout) writes a [`scene::Frame`] and asks a [`text::TextEngine`]
//! for glyphs. A [`scene::Backend`] draws the frame and knows nothing about elements. These two
//! modules are the only connection between both sides.
//!
//! A [`Window`] holds the elements of one window. Its content is a [`View`], which creates its
//! elements once in [`View::build`]. After that, a [`Value`] updates the properties that follow
//! it.
#![cfg_attr(
    test,
    allow(
        clippy::single_range_in_vec_init,
        reason = "a frame has a list of changed ranges"
    )
)]
// The controls of the examples name this crate as an application does.
#[cfg(test)]
extern crate self as rxui_slice;

mod access;
mod animation;
mod app;
mod bars;
mod binding;
mod canvas;
mod check;
mod choose;
mod clipboard;
mod close;
mod commands;
pub mod cpu;
mod dialog;
mod drag;
mod each;
mod edit;
pub mod embed;
pub mod engine;
mod entity;
mod files;
mod focus;
mod follow;
mod heights;
mod history;
#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "window"))]
pub mod host;
mod hover;
mod icon;
mod input;
mod key;
mod layout;
mod lines;
mod list;
#[cfg_attr(
    not(all(target_os = "macos", feature = "window")),
    allow(dead_code, reason = "only macOS shows them")
)]
mod menu;
#[cfg(target_os = "macos")]
pub mod metal;
mod movable;
mod native;
mod notify;
mod paint;
mod places;
mod popup;
mod react;
mod record;
mod refs;
mod rich;
mod rows;
pub mod scene;
mod scroll;
mod seal;
mod select;
mod selection;
mod send;
mod series;
mod settings;
mod siblings;
mod source;
mod spaces;
mod style;
mod tasks;
mod test_ui;
#[cfg(test)]
mod tests;
pub mod text;
pub mod theme;
mod timer;
mod tooltip;
mod tree;
mod valid;
mod value;
mod view;
#[cfg(all(feature = "web", any(target_arch = "wasm32", test)))]
#[path = "host/web/mod.rs"]
pub mod web;
#[cfg(feature = "wgpu")]
pub mod webgpu;
mod wheel;
mod window;
mod windows;
mod words;

pub use access::{Checked, Item, Items, Live, Role};
pub use animation::{Animate, Pose, Spring};
pub use app::{Rendering, WindowOptions};
pub use binding::Binding;
pub use canvas::{Canvas, Lettering, MOST_POINTS, Plot, Stroke, Transform};
pub use close::CloseRequest;
pub use commands::Command;
pub use drag::{DragEvent, Files};
pub use edit::Clipboard;
pub use entity::{Cx, Entity, Handler, Setup, WeakEntity};
pub use files::FileDialog;
pub use focus::{Key, KeyCode, KeyEvent, Modifiers, RawKeyEvent};
pub use heights::RowHeight;
#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "window"))]
pub use host::{App, AppError, AppIcon};
pub use icon::{Icon, IconError};
pub use input::{Cursor, PointerButton, PointerEvent, WheelEvent};
pub use list::{DerivedList, ListSource, ListValue, Row, RowId, derive_list, derive_rows};
pub use menu::{Menu, MenuBar, MenuItem, MenuRole};
pub use movable::Movable;
pub use native::{MotionEvent, PointerLock, WindowEvent, WindowHandle, unlock_pointer};
pub use popup::{Place, Side};
pub use react::Reaction;
pub use record::{Background, InputText, IntoText, Prop, Property, Slot, Warning};
pub use refs::ElementRef;
pub use rich::{Span, Styled};
pub use rows::{ListRows, RowSource, Rows};
pub use scroll::{ScrollAxes, ScrollBars, ScrollHandle};
pub use selection::{MultiSelection, RowSelection, Selection};
pub use send::{SendError, Sender};
pub use series::Series;
pub use settings::{ColorScheme, SystemSettings, SystemState};
pub use source::{DialogState, OpenState};
pub use style::{Align, Gradient, Justify, Shadow, Size, TextRole};
pub use tasks::{TaskError, TaskResult};
pub use test_ui::{Find, FixedText, TestElement, TestPicture, TestUi, Wishes};
pub use text::FontFamily;
pub use theme::{Density, Theme, ThemeMode, ThemeSeed, Themes};
pub use timer::Task;
pub use value::{Derived, Source, Value, Values, Writer, derive};
pub use view::{Control, Element, RowUi, Surface, Ui, View, kinds};
pub use window::{FrameCounts, Window};
pub use windows::{WindowId, Windows};
pub use words::Out;
