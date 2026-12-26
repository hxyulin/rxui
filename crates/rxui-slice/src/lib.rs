//! A trial of the 0.3 design, from state to pixels. See `docs/design-0.3.md`.
//!
//! The content of a window is a [`View`], which creates its elements once in [`View::build`].
//! After that, a [`Value`] updates the properties that follow it.
//!
//! `use rxui_slice::*` brings all names that an application needs. The other modules are for
//! special programs:
//!
//! - [`theme`] has the names of colors and sizes, and [`video`] has streams of pictures.
//! - [`controls`] has the ready-made controls.
//! - [`embed`] shows a view in a program with windows of its own.
//! - [`render`] has the fonts and the backends, for `embed` and for backends of your own.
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
pub mod controls;
mod cpu;
mod dialog;
mod drag;
mod each;
mod edit;
mod edit_range;
pub mod embed;
mod engine;
mod entity;
mod files;
mod focus;
mod follow;
mod heights;
mod history;
#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "window"))]
mod host;
mod hover;
mod icon;
mod image;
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
mod metal;
mod movable;
mod native;
mod notify;
mod open;
mod overlay;
mod paint;
mod places;
mod popup;
mod react;
mod record;
mod refs;
pub mod render;
mod rich;
mod rows;
mod scene;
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
mod standard_text;
mod style;
mod tasks;
mod test_ui;
#[cfg(test)]
mod tests;
mod text;
pub mod theme;
mod timer;
mod tooltip;
mod tree;
mod valid;
mod value;
pub mod video;
mod view;
#[cfg(all(feature = "web", any(target_arch = "wasm32", test)))]
#[path = "host/web/mod.rs"]
pub mod web;
#[cfg(feature = "wgpu")]
mod webgpu;
mod wheel;
mod window;
mod windows;
mod words;

pub use access::{AccessibilityItem, AccessibilityItems, Checked, Live, Role};
pub use animation::{Animate, Pose, Spring};
pub use app::{Rendering, WindowOptions};
pub use binding::Binding;
pub use canvas::{Canvas, Plot, Stroke, TextStyle, Transform};
pub use close::CloseRequest;
pub use commands::Command;
pub use drag::{DragEvent, Files};
pub use entity::{Cx, Entity, Listener, Setup, WeakEntity};
pub use files::FileDialog;
pub use focus::{Key, KeyCode, KeyEvent, Modifiers, RawKeyEvent};
pub use heights::RowHeight;
#[cfg(all(any(target_os = "macos", target_os = "linux"), feature = "window"))]
pub use host::{App, AppError, AppIcon};
pub use icon::{Icon, IconError};
pub use image::{Image, ImageError, ImageFit};
pub use input::{Cursor, PointerButton, PointerEvent, WheelEvent, WheelPhase};
pub use list::{DerivedList, ListValue, Row, RowId, StoredList};
pub use menu::{Menu, MenuBar, MenuEntry, MenuItem, MenuRole};
pub use movable::Movable;
pub use native::{MotionEvent, PointerLock, WindowEvent, WindowHandle, unlock_pointer};
pub use open::Opened;
pub use popup::Side;
pub use react::Reaction;
pub use record::{Background, Content, Prop, Text, Warning};
pub use refs::ElementRef;
pub use rich::Styled;
pub use rows::{AnyList, LazyList, RowSource};
pub use scene::Color;
pub use scroll::{ScrollAxes, ScrollBars, ScrollHandle};
pub use selection::{AnySelection, MultiSelection, Selection};
pub use send::{SendError, Sender};
pub use series::Series;
pub use settings::{ColorScheme, SystemSettings, SystemState};
pub use source::{DialogState, OpenState};
pub use standard_text::StandardText;
pub use style::{Align, Gradient, Justify, Shadow, Size, TextRole};
pub use tasks::{TaskError, TaskResult};
pub use test_ui::{Find, TestElement, TestPicture, TestUi, Wishes};
pub use text::FontFamily;
pub use theme::{Density, Theme, ThemeMode, ThemeSeed, Themes};
pub use timer::Task;
pub use value::{Derived, Source, Sources, Value, Writer, derive};
pub use view::{AnyUi, Control, Element, RowUi, Ui, View, kinds};
pub use windows::WindowId;
pub use words::Out;

// What only hosts and tests of RXUI name is in `embed` for others.
pub(crate) use window::{FrameCounts, Window};
pub(crate) use windows::Windows;
