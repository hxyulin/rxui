//! State, elements, layout, text, drawing and windows of RXUI.
//!
//! Applications use the crate `rxui`, which has all of this and the ready-made controls. This one
//! exists so that a change in a control does not compile the rest again.
#![cfg_attr(
    test,
    allow(
        clippy::single_range_in_vec_init,
        reason = "a frame has a list of changed ranges"
    )
)]
// The controls of the examples name this crate as an application does.
#[cfg(test)]
extern crate self as rxui;
// Some tests need the ready-made controls and what is private here.
#[cfg(test)]
#[path = "../../rxui/src/controls/mod.rs"]
#[allow(dead_code, unused_imports, reason = "the tests use only some of them")]
mod controls;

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
mod cpu;
#[cfg(feature = "devtools")]
#[doc(hidden)]
pub mod devtools;
mod dialog;
#[cfg(all(target_arch = "wasm32", feature = "dom"))]
pub mod dom;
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
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
mod host;
mod hot;
mod hover;
mod icon;
mod image;
mod input;
mod key;
mod layout;
mod lines;
mod list;
#[cfg_attr(
    not(all(target_os = "macos", feature = "native")),
    allow(dead_code, reason = "only macOS shows them")
)]
mod menu;
mod menu_keys;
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
mod rounds;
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
#[cfg(all(
    unix,
    any(
        feature = "devtools",
        all(feature = "native", any(target_os = "macos", target_os = "linux"))
    )
))]
mod socket_dir;
mod source;
mod spaces;
mod standard_text;
mod style;
mod tasks;
mod test_ui;
#[cfg(test)]
mod tests;
mod text;
mod text_line;
mod text_target;
#[cfg(any(feature = "dom", test))]
mod text_window;
pub mod theme;
mod timer;
mod tooltip;
#[cfg_attr(feature = "devtools", path = "devtools/trace.rs")]
#[cfg_attr(not(feature = "devtools"), path = "devtools/no_trace.rs")]
mod trace;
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

#[cfg(feature = "accessibility")]
pub use access::SemanticAction;
pub use access::{AccessibilityItem, AccessibilityItems, Checked, Live, Role};
pub use animation::{Animate, Easing, Pose, Spring};
pub use app::{Rendering, RenderingError, WindowOptions};
pub use binding::Binding;
pub use canvas::{
    Affine, Canvas, CanvasPath, Dash, MeshVertex, Plot, Stroke, StrokeJoin, SvgPathError,
    TextStyle, TextureVertex, Transform,
};
pub use close::CloseRequest;
pub use commands::Command;
pub use drag::{DragEvent, Files};
pub use entity::{Cx, Entity, Listener, Listens, Setup, WeakEntity};
pub use files::FileDialog;
pub use focus::{Key, KeyCode, KeyEvent, Modifiers, RawKeyEvent};
pub use heights::RowHeight;
#[cfg(all(
    any(target_os = "macos", target_os = "linux", windows),
    feature = "native"
))]
pub use host::{App, AppError, Launch};
pub use icon::{Icon, IconError};
pub use image::{Image, ImageError, ImageFit};
pub use input::{
    Cursor, PinchEvent, PinchPhase, PointerButton, PointerEvent, WheelEvent, WheelPhase,
};
pub use list::{DerivedList, ListValue, Row, RowId, StoredList};
pub use menu::{Menu, MenuBar, MenuEntry, MenuItem, MenuRole};
pub use menu_keys::MenuKey;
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
pub use style::{Align, Ellipsis, Gradient, Justify, Shadow, Size, TextRole};
pub use tasks::{TaskError, TaskResult};
pub use test_ui::{Find, Requested, TestElement, TestPicture, TestUi};
pub use text::FontFamily;
pub use text_line::TextLine;
pub use text_target::{TextContext, TextEvent};
#[cfg(any(feature = "dom", test))]
pub use text_window::{TextProjection, TextWindow};
pub use theme::{Density, Theme, ThemeMode, ThemeSeed, Themes};
pub use timer::Task;
#[cfg(any(not(target_arch = "wasm32"), feature = "web", feature = "dom"))]
pub use timer::sleep;
pub use value::{Derived, Source, Sources, Value, Writer, derive};
pub use view::{AnyUi, Control, Element, RowUi, Ui, View, kinds};
pub use windows::WindowId;
pub use words::Out;

// What only hosts and tests of RXUI name is in `embed` for others.
pub(crate) use window::{FrameCounts, Window};
pub(crate) use windows::Windows;
