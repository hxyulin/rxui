//! A declarative desktop UI framework with an embeddable wgpu renderer.
//!
//! The application owns its state as typed entities. A [`View`] describes the
//! interface from that state with builders. RXUI compares the description with the
//! last one by key, lays it out, routes input, publishes an accessibility tree and
//! paints. Listeners change the state, and only the views that read it run again.
//!
//! ```no_run
//! # #[cfg(feature = "native")]
//! # {
//! use rxui::prelude::*;
//!
//! struct Counter { value: i32 }
//!
//! impl View for Counter {
//!     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
//!         column().padding(24.).gap(12.)
//!             .child(label(format!("Count: {}", self.value)))
//!             .child(button("Increase").key("increase")
//!                 .on_click(cx.listener(|this, _, _| this.value += 1)))
//!     }
//! }
//!
//! fn main() -> Result<(), ApplicationError> {
//!     Application::new().run(|cx| {
//!         let counter = cx.new(|_| Counter { value: 0 });
//!         cx.open_window(WindowOptions::new().title("Counter"), counter)?;
//!         Ok(())
//!     })
//! }
//! # }
//! ```
//!
//! This needs the `native` feature. The [guide] tours every area with code, and the
//! [examples] are complete applications. [`prelude`] has the names most code needs.
//!
//! # Where to start
//!
//! - State: [`Runtime`], [`Entity`], [`View`] and [`ViewContext`].
//! - Layout: [`row`], [`column()`], [`stack`], [`scroll_area`], [`split_row`] and
//!   [`virtual_list`]. The methods of [`Element`] set sizes, spacing, colors and
//!   listeners.
//! - Controls: [`button`], [`text_input`], [`checkbox`], [`select`], [`combobox`],
//!   [`list_view`], [`table`], [`tabs`], [`toolbar`] and [`dock`].
//! - Commands and menus: [`Command`], [`Shortcut`], [`Keymap`] and [`Menu`].
//! - Look and motion: [`Theme`], [`ThemeColor`], [`Icon`] and [`Transition`].
//! - Your own controls: [`CustomElement`].
//! - Windows: [`Application`] and [`WindowOptions`].
//! - Tests: [`TestUi`] drives a view without a window.
//!
//! # Features
//!
//! | Feature | Adds |
//! | --- | --- |
//! | `layout` (default) | Elements, layout, input and [`TestUi`], without a window or GPU |
//! | `rendering` | [`UiPainter`], which paints with your own wgpu device |
//! | `native` | [`Application`], accessibility, clipboard and background tasks |
//! | `native-menus`, `native-dialogs`, `desktop-services` | Menu bars, file dialogs, and opening URLs and files |
//! | `image-decoding` | PNG and JPEG |
//! | `devtools` | The inspector and the connection for the `rxui` command |
//! | `hot-reload` | Edits to a running application; `rxui dev` turns it on |
//! | `web`, `webgl` | Experimental: one view on a WebGPU canvas, and WebGL2 where there is no WebGPU |
//! | `gles`, `native-docking` | The GLES backend, and dragging dock tabs between windows |
//! | `accessibility`, `tasks` | These parts of `native` for your own host |
//!
//! Without default features, only the state runtime remains.
//!
//! # State without an interface
//!
//! [`Runtime`] works alone. A mount records which entities an evaluation reads, and a
//! change to one of them makes the mount dirty:
//!
//! ```
//! use rxui::Runtime;
//! let mut runtime = Runtime::new();
//! let (counter, mount) = runtime.update(|cx| {
//!     let counter = cx.new(|_| 0_u32);
//!     let mount = cx.mount(&counter).unwrap();
//!     (counter, mount)
//! });
//! let increment = runtime.evaluate(&mount, |_, cx| {
//!     cx.listener(|count, _: &(), _| *count += 1)
//! }).unwrap();
//! assert!(!runtime.is_dirty(&mount).unwrap());
//! runtime.update(|cx| increment.dispatch(&(), cx)).unwrap();
//! assert!(runtime.is_dirty(&mount).unwrap());
//! runtime.flush().unwrap();
//! assert_eq!(runtime.evaluate(&mount, |count, _| *count).unwrap(), 1);
//! ```
//!
//! # Licenses
//!
//! The built-in icons are a subset of [Lucide](https://lucide.dev), under the ISC
//! license. `src/icons/LICENSE-lucide.txt` has its text.
//!
//! [guide]: https://github.com/hxyulin/rxui/blob/main/docs/guide.md
//! [examples]: https://github.com/hxyulin/rxui/tree/main/crates/rxui/examples

// The front page links to items of optional features.
#![cfg_attr(
    not(all(feature = "native", feature = "rendering")),
    allow(rustdoc::broken_intra_doc_links)
)]

/// Checks that the borrow rules of contexts hold at compile time.
///
/// Read access cannot overlap a subsequent mutable context operation:
///
/// ```compile_fail
/// use rxui::Runtime;
/// let mut runtime = Runtime::new();
/// let count = runtime.update(|cx| cx.new(|_| 0_u32));
/// runtime.update(|cx| {
///     let read = count.read(cx);
///     count.update(cx, |count, _| *count += 1);
///     println!("{}", *read);
/// });
/// ```
///
/// Evaluation contexts do not provide mutation capability:
///
/// ```compile_fail
/// use rxui::Runtime;
/// let mut runtime = Runtime::new();
/// let (count, mount) = runtime.update(|cx| {
///     let count = cx.new(|_| 0_u32);
///     let mount = cx.mount(&count).unwrap();
///     (count, mount)
/// });
/// runtime.evaluate(&mount, |_, cx| count.update(cx, |count, _| *count += 1));
/// ```
///
/// A listener cannot capture the borrowed owner from evaluation:
///
/// ```compile_fail
/// use rxui::Runtime;
/// let mut runtime = Runtime::new();
/// let mount = runtime.update(|cx| {
///     let count = cx.new(|_| 0_u32);
///     cx.mount(&count).unwrap()
/// });
/// runtime.evaluate(&mount, |borrowed, cx| {
///     cx.listener(move |state, _: &(), _| *state = *borrowed)
/// });
/// ```
#[cfg(doctest)]
struct BorrowRules;

#[cfg(feature = "accessibility")]
mod accessibility;
mod animation;
#[cfg(feature = "layout")]
mod appearance;
#[cfg(all(feature = "rendering", feature = "tasks"))]
mod application_error;
#[cfg(feature = "layout")]
mod commands;
mod context;
#[cfg(feature = "layout")]
mod controls;
#[cfg(feature = "layout")]
mod conventions;
#[cfg(feature = "layout")]
mod custom;
#[cfg(feature = "layout")]
mod dock;
#[cfg(feature = "layout")]
mod dock_policy;
#[cfg(feature = "layout")]
mod dock_transfer;
#[cfg(feature = "layout")]
mod dock_view;
#[cfg(feature = "layout")]
mod dock_workspace;
#[cfg(feature = "layout")]
mod drag;
#[cfg(feature = "layout")]
mod editing;
#[cfg(feature = "layout")]
mod element;
mod entity;
mod error;
#[cfg(feature = "layout")]
mod gradient;
#[cfg(feature = "layout")]
mod icons;
mod id;
#[cfg(feature = "layout")]
mod image;
#[cfg(feature = "layout")]
mod input;
#[cfg(feature = "layout")]
mod layout_tree;
// Only the connection in `native` needs them, and a feature cannot ask for two others.
#[cfg(all(feature = "devtools", unix, not(feature = "native")))]
use {rustix as _, serde as _, serde_json as _};
#[cfg(feature = "layout")]
mod anchors;
#[cfg(feature = "devtools")]
mod inspector_panel;
#[cfg(feature = "layout")]
mod keymap;
mod listener;
#[cfg(feature = "layout")]
mod menus;
#[cfg(feature = "native")]
mod native;
#[cfg(feature = "layout")]
mod overlay;
#[cfg(feature = "rendering")]
mod painting;
mod runtime;
#[cfg(feature = "layout")]
mod scrolling;
#[cfg(feature = "layout")]
mod selection;
#[cfg(feature = "layout")]
mod semantics;
#[cfg(feature = "layout")]
mod standard;
#[cfg(feature = "layout")]
mod tabs;
#[cfg(feature = "tasks")]
mod tasks;
#[cfg(feature = "layout")]
mod testing;
#[cfg(feature = "layout")]
mod theme;
#[cfg(feature = "layout")]
mod theme_seed;
#[cfg(feature = "layout")]
mod tree;
#[cfg(feature = "layout")]
mod typography;
#[cfg(feature = "layout")]
mod ui;
#[cfg(feature = "layout")]
mod virtual_list;
#[cfg(feature = "layout")]
mod virtual_rows;

#[cfg(feature = "accessibility")]
pub use accessibility::{AccessKitStats, AccessKitTree};
#[cfg(feature = "accessibility")]
pub use accesskit;
#[cfg(feature = "layout")]
pub use anchors::{AnchorBounds, AnchorHandle};
pub use animation::{Animated, Easing, Interpolate, Spring, ThemeMotion, Transition};
#[cfg(feature = "layout")]
pub use appearance::{ColorScheme, SystemPreferences, ThemeMode, ThemeSet};
#[cfg(all(feature = "rendering", feature = "tasks"))]
pub use application_error::ApplicationError;
#[cfg(feature = "layout")]
pub use commands::{
    Command, CommandAction, CommandId, CommandInfo, CommandRegistration, CommandStatus, KeyChord,
    MenuMark, Shortcut, standard_commands,
};
pub use context::{AppContext, Context, ReadContext, ViewContext};
#[cfg(feature = "layout")]
pub use controls::{
    Axis, RangeInfo, ResizeEvent, ResizePhase, ScrollArea, ScrollbarStyle, Split, SplitPosition,
    scroll_area, scrollbar, split_column, split_row,
};
#[cfg(feature = "layout")]
pub use conventions::{
    DialogButtonOrder, DialogButtonRole, FocusRingPolicy, system_ui_font_families,
};
#[cfg(feature = "rendering")]
pub use custom::CustomPrepare;
#[cfg(feature = "layout")]
pub use custom::{CustomElement, CustomMeasure, TextMetrics, custom};
#[cfg(feature = "layout")]
pub use dock::{
    DockDropTarget, DockError, DockEvent, DockNode, DockNodeId, DockSide, DockSplit, DockTabs,
    DockTree,
};
#[cfg(feature = "layout")]
pub use dock_policy::DockDropQuery;
#[cfg(feature = "layout")]
pub use dock_transfer::{DockDetachEvent, DockTransferEvent};
#[cfg(feature = "layout")]
pub use dock_view::{Dock, DockContextEvent, DockPanel, dock, dock_panel, dock_panel_lazy};
#[cfg(feature = "layout")]
pub use dock_workspace::{DockSurfaceId, DockTransfer, DockWorkspace, DockWorkspaceError};
#[cfg(feature = "layout")]
pub use drag::{DragEndEvent, DragEvent, DragLeaveEvent, DragStartEvent, drag_preview};
#[cfg(feature = "layout")]
pub use editing::SubmitShortcut;
#[cfg(feature = "layout")]
pub use editing::{
    TextAffinity, TextChangeEvent, TextInputEvent, TextInputInfo, TextMovement, TextPosition,
    TextSelection, TextSubmitEvent,
};
#[cfg(feature = "layout")]
pub use element::rich_text;
#[cfg(feature = "layout")]
pub use element::text_area;
#[cfg(feature = "layout")]
pub use element::{
    ButtonVariant, ClickEvent, Color, Element, IntoElement, Key, PointerEvents, ScrollAxes, View,
    button, column, image, label, row, stack, text_input,
};
pub use entity::{Entity, Read, WeakEntity};
pub use error::{AccessError, EffectCycle};
#[cfg(feature = "layout")]
pub use gradient::LinearGradient;
#[cfg(feature = "layout")]
pub use icons::{Icon, IconError, IconPaint, icon, icon_button};
pub use id::{EntityId, MountId};
#[cfg(feature = "layout")]
pub use image::{Image, ImageAlpha, ImageFilter, ImageFit, ImageId, ImageInfo};
#[cfg(feature = "layout")]
pub use input::{
    Cursor, EventPhase, FocusEvent, HoverEvent, ImeCancelReason, ImeEvent, ImeInput, InputResult,
    KeyEvent, KeyInput, KeyboardKey, Modifiers, PhysicalKey, PinchInput, PinchPhase, PointerButton,
    PointerButtons, PointerCancelReason, PointerInput, TextInsertInput, TextInsertSource,
    WheelInput, WheelSource,
};
#[cfg(feature = "layout")]
pub use keymap::{KeyBinding, KeySequenceEvent, Keymap};
pub use listener::{Dispatch, Listener};
#[cfg(feature = "layout")]
pub use menus::{Menu, MenuBar, MenuItem, NativeMenuRole};
#[cfg(feature = "native")]
pub use native::{
    Application, ApplicationWakeHandle, Attention, GraphicsPrepareContext, PointerLock,
    PointerLockState, WindowHandle, WindowId, WindowOptions,
};
#[cfg(feature = "native")]
pub use native::{FileDropEvent, WindowGeometry, WindowInput, WindowInputResult};
#[cfg(feature = "layout")]
pub use overlay::{
    DismissEvent, DismissReason, Overlay, OverlayAnchor, PopoverPlacement, modal, popover,
};
#[cfg(feature = "rendering")]
pub use painting::{ComposedUi, ImageStats, LayerStats, UiPainter};
pub use runtime::{Mount, Runtime, Subscription};
/// OS close-request policy used by Application's lifecycle hook.
#[cfg(feature = "native")]
pub use rxui_host::CloseResponse;
#[cfg(feature = "layout")]
pub use scrolling::{ScrollBehavior, ScrollError, ScrollHandle, ScrollPlacement, ScrollState};
#[cfg(feature = "layout")]
pub use selection::{OpenEvent, SelectionMode};
#[cfg(feature = "layout")]
pub use semantics::{
    AccessibilityHandle, AccessibleText, Checked, LineGeometry, LinePosition, LivePoliteness,
    NumericValue, SemanticAction, SemanticLink, SemanticNode, SemanticRole, SortDirection,
};
#[cfg(feature = "layout")]
pub use standard::{
    Badge, Choice, ChoiceEvent, ProgressBar, RadioGroup, Segmented, Select, Separator, Slider,
    SliderEvent, SliderPhase, Toggle, ToggleButton, ToggleContent, ToggleEvent, Tone, Toolbar,
    badge, checkbox, choice, kbd, progress_bar, radio_group, segmented, select, select_keyed,
    separator, slider, spinner, switch, toggle_button, toolbar, tooltip,
};
#[cfg(feature = "layout")]
pub use standard::{
    Callout, Disclosure, Field, NumberEvent, NumberField, NumberPhase, Toast, ToastAction,
    ToastDismiss, ToastPosition, Toasts, callout, disclosure, disclosure_keyed, field,
    number_field, number_field_keyed, toasts,
};
#[cfg(feature = "layout")]
pub use standard::{
    ChooseEvent, ComboItem, Combobox, FuzzyMatcher, Match, Matcher, PassthroughMatcher, QueryEvent,
    SubstringMatcher, combobox, combobox_keyed,
};
#[cfg(feature = "layout")]
pub use standard::{
    HOVER_CLOSE_DELAY, HOVER_OPEN_DELAY, HoverArea, HoverCard, OpenCard, hover_card, hover_card_at,
};
#[cfg(feature = "layout")]
pub use standard::{
    ListItem, ListSelection, ListSelectionEvent, ListView, list_view, list_view_keyed,
};
#[cfg(feature = "layout")]
pub use standard::{MenuPopover, context_menu, menu_bar, menu_button, menu_popover};
#[cfg(feature = "layout")]
pub use standard::{Table, TableColumn, TableResizeEvent, TableSort, table, table_keyed};
#[cfg(feature = "layout")]
pub use tabs::{
    Tab, TabActivation, TabChangeEvent, TabCloseEvent, TabContentPolicy, Tabs, tab, tabs,
};
#[cfg(all(feature = "tasks", not(target_arch = "wasm32")))]
pub use tasks::ThreadPoolExecutor;
#[cfg(all(feature = "tasks", any(feature = "web", not(target_arch = "wasm32"))))]
pub use tasks::sleep;
#[cfg(feature = "tasks")]
pub use tasks::{
    BackgroundFuture, BlockingJob, LocalFuture, LocalTask, LocalTaskExecutor, SpawnError, Task,
    TaskError, TaskExecutor, TaskResult, TaskScope,
};
#[cfg(feature = "layout")]
pub use testing::{FixedMeasure, TestUi};
#[cfg(feature = "layout")]
pub use theme::{
    BoxShadow, Elevation, PaintStyle, ResolvedPaint, ResolvedShadow, StyleColor, StyleShadow,
    TextShadow, Theme, ThemeColor, ThemeColors, ThemeMetrics, ThemeShadows, rgb8, rgba8,
};
#[cfg(feature = "layout")]
pub use theme_seed::ThemeSeed;
#[cfg(feature = "layout")]
pub use tree::{
    TreeCommand, TreeData, TreeDataError, TreeNode, TreeProposal, TreeRow, TreeState, VirtualTree,
    virtual_tree,
};
#[cfg(feature = "layout")]
pub use typography::{FontFace, LinkEvent, ResolvedSpan, TextSpan, link, span};
#[cfg(feature = "layout")]
pub use typography::{
    FontFamily, FontStyle, FontWeight, TextAlign, TextOverflow, TextRole, TextStyle,
};
#[cfg(feature = "layout")]
pub use ui::dock_dispatch::{DockDragInfo, DockDragSession, DockDropPreview};
#[cfg(feature = "layout")]
pub use ui::editing_transfer::{
    TextEditingCapture, TextEditingError, TextEditingHandle, TextEditingIdentity,
    TextEditingSnapshot,
};
#[cfg(feature = "layout")]
pub use ui::focus::{FocusError, FocusHandle, FocusPlacement, FocusScope};
#[cfg(feature = "devtools")]
pub use ui::inspection::{FrameTimes, InspectedElement, Inspection, LayoutProblem};
#[cfg(feature = "layout")]
pub use ui::{
    Bounds, ClippedControl, ElementId, ElementInfo, ElementType, LinkInfo, PointerEvent,
    RoundedClip, TextMeasure, TextRequest, TextWidth, Ui, UiError, UiStats,
};
#[cfg(feature = "layout")]
pub use virtual_list::{VariableList, VirtualList, variable_list, virtual_list};
#[cfg(feature = "layout")]
pub use virtual_rows::VirtualRows;

#[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
pub use native::{
    DialogError, DialogResult, DialogTask, FileDialog, MessageButtons, MessageDialog, MessageLevel,
    MessageResponse,
};

#[cfg(all(feature = "desktop-services", not(target_arch = "wasm32")))]
pub use native::{DesktopError, DesktopResult};

/// Common declarative application imports.
#[cfg(feature = "layout")]
pub mod prelude {
    #[cfg(all(feature = "rendering", feature = "tasks"))]
    pub use crate::ApplicationError;
    pub use crate::{
        AccessibilityHandle, BoxShadow, ButtonVariant, Checked, ClickEvent, Context, Cursor,
        DragEndEvent, DragEvent, DragLeaveEvent, DragStartEvent, Elevation, Entity, FocusEvent,
        FontFamily, FontStyle, FontWeight, HoverEvent, Icon, Image, ImageAlpha, ImageFilter,
        ImageFit, InputResult, IntoElement, KeyEvent, KeyInput, KeyboardKey, LinearGradient,
        Listener, LivePoliteness, Modifiers, PaintStyle, PhysicalKey, PinchInput, PinchPhase,
        PointerButton, PointerButtons, PointerCancelReason, PointerEvents, PointerInput, Runtime,
        SemanticRole, TextAlign, TextChangeEvent, TextOverflow, TextRole, TextShadow,
        TextSubmitEvent, Theme, ThemeColor, Ui, View, ViewContext, WheelInput, WheelSource, button,
        column, drag_preview, icon, icon_button, image, label, rgb8, rgba8, row, stack, text_input,
    };
    pub use crate::{AlignItems, AlignSelf, JustifyContent};
    pub use crate::{
        AnchorHandle, Command, CommandAction, CommandId, CommandInfo, CommandRegistration,
        CommandStatus, DismissEvent, DismissReason, KeyBinding, KeyChord, KeySequenceEvent, Keymap,
        OpenEvent, Overlay, OverlayAnchor, PopoverPlacement, Shortcut, modal, popover,
        standard_commands,
    };
    pub use crate::{Animated, Easing, Interpolate, Spring, Transition};
    #[cfg(feature = "native")]
    pub use crate::{
        Application, ApplicationWakeHandle, Attention, CloseResponse, FileDropEvent, PointerLock,
        PointerLockState, WindowGeometry, WindowHandle, WindowOptions,
    };
    pub use crate::{
        Axis, RangeInfo, ResizeEvent, ResizePhase, ScrollArea, ScrollAxes, ScrollBehavior,
        ScrollError, ScrollHandle, ScrollPlacement, ScrollState, SelectionMode, Split,
        SplitPosition, TreeCommand, TreeData, TreeDataError, TreeNode, TreeProposal, TreeRow,
        TreeState, VariableList, VirtualList, VirtualRows, VirtualTree, scroll_area, scrollbar,
        split_column, split_row, variable_list, virtual_list, virtual_tree,
    };
    pub use crate::{
        Badge, Choice, ChoiceEvent, ProgressBar, RadioGroup, Segmented, Select, Separator, Slider,
        SliderEvent, SliderPhase, Toggle, ToggleButton, ToggleContent, ToggleEvent, Tone, Toolbar,
        badge, checkbox, choice, kbd, progress_bar, radio_group, segmented, select, select_keyed,
        separator, slider, spinner, switch, toggle_button, toolbar, tooltip,
    };
    pub use crate::{
        Callout, Disclosure, Field, NumberEvent, NumberField, NumberPhase, Toast, ToastAction,
        ToastDismiss, ToastPosition, Toasts, callout, disclosure, disclosure_keyed, field,
        number_field, number_field_keyed, toasts,
    };
    pub use crate::{
        ChooseEvent, ComboItem, Combobox, FuzzyMatcher, Match, Matcher, PassthroughMatcher,
        QueryEvent, SubstringMatcher, combobox, combobox_keyed,
    };
    pub use crate::{
        ColorScheme, DialogButtonOrder, DialogButtonRole, FocusRingPolicy, ScrollbarStyle,
        SystemPreferences, ThemeMode, ThemeSet,
    };
    #[cfg(all(feature = "desktop-services", not(target_arch = "wasm32")))]
    pub use crate::{DesktopError, DesktopResult};
    #[cfg(all(feature = "native-dialogs", not(target_arch = "wasm32")))]
    pub use crate::{
        DialogError, DialogResult, DialogTask, FileDialog, MessageButtons, MessageDialog,
        MessageLevel, MessageResponse,
    };
    pub use crate::{
        Dock, DockContextEvent, DockDetachEvent, DockDragInfo, DockDragSession, DockDropPreview,
        DockDropQuery, DockDropTarget, DockError, DockEvent, DockNode, DockNodeId, DockPanel,
        DockSide, DockSplit, DockSurfaceId, DockTabs, DockTransfer, DockTransferEvent, DockTree,
        DockWorkspace, DockWorkspaceError, dock, dock_panel, dock_panel_lazy,
    };
    pub use crate::{
        FocusError, FocusHandle, FocusPlacement, FocusScope, Key, Tab, TabActivation,
        TabChangeEvent, TabCloseEvent, TabContentPolicy, Tabs, tab, tabs,
    };
    pub use crate::{
        FontFace, LinkEvent, SubmitShortcut, TextSpan, link, rich_text, span, text_area,
    };
    pub use crate::{HoverArea, HoverCard, OpenCard, hover_card, hover_card_at};
    pub use crate::{ImeCancelReason, ImeEvent, ImeInput, TextInsertInput, TextInsertSource};
    pub use crate::{
        ListItem, ListSelection, ListSelectionEvent, ListView, list_view, list_view_keyed,
    };
    #[cfg(feature = "tasks")]
    pub use crate::{LocalTask, Task, TaskError, TaskResult};
    pub use crate::{
        Menu, MenuBar, MenuItem, MenuPopover, NativeMenuRole, context_menu, menu_bar, menu_button,
        menu_popover,
    };
    pub use crate::{
        SortDirection, Table, TableColumn, TableResizeEvent, TableSort, table, table_keyed,
    };
    pub use crate::{
        TextEditingCapture, TextEditingError, TextEditingHandle, TextEditingIdentity,
        TextEditingSnapshot,
    };
}

/// The `rxui-draw` types that custom painters and hosts use with `UiPainter`.
#[cfg(feature = "rendering")]
pub mod drawing {
    pub use rxui_draw::{
        BoxShadow, Brush, BrushKind, BrushOptions, CornerRadii, DrawSpace, EdgeAntialiasing, Error,
        FillRule, FontFamily, FontId, FontInfo, FontSlant, FontStretch, Frame, FrameError,
        Framebuffer, FramebufferOptions, GeneratedGlyphs, GlyphPreparationLimits,
        GlyphPreparationRequest, GlyphUploadBudget, GlyphUploadProgress, GpuEvent, GradientSpread,
        GradientStop, GraphicsContext, LineCap, LineDraw, LineDrawSession, LineJoin, LineRenderer,
        MAX_ROUNDED_CLIPS, MarkerDraw, MarkerDrawSession, MarkerRenderer, MarkerShape, Material,
        MaterialOptions, MtsdfOptions, PaintSession, Painter, Path, PathBuilder, PathDraw,
        PathDrawSession, PathOptions, PathRenderer, PathStroke, PipelineCacheStats,
        PipelineOptions, Point2D, PointAppend, PointBuffer, PointBufferOptions, PolylineDraw,
        PolylineDrawSession, PolylineRenderer, PreparedPath, PreparedText, PreparedTextureDraw,
        PreparedTextureDrawSession, Recording, RecordingResources, Rect, RenderColorAttachment,
        RenderDepthStencilAttachment, RenderFormat, RenderPass, RenderPassBuilder,
        RenderPassDescriptor, RenderTarget, RoundedClip, SampledColor, SelectionRects, Shape,
        ShapeDraw, ShapeDrawSession, ShapeRenderer, Stroke, StrokePlacement, SurfaceOptions,
        SurfaceTarget, TextAffinity, TextAlign, TextBuffer, TextCaret, TextDecoration,
        TextDecorationKind, TextDraw, TextError, TextFont, TextGlyph, TextLayout, TextLine,
        TextLineMetrics, TextPosition, TextPreparation, TextRasterOptions, TextRenderError,
        TextRenderer, TextRendererOptions, TextRendererStats, TextShaping, TextSpan, TextStyle,
        TextSystem, TextTrim, TextUpload, TextWrap, Texture, TextureAlpha, TextureBinding,
        TextureBindingOptions, TextureBlend, TextureDraw, TextureDrawSession, TextureFilter,
        TextureMaterial, TextureMaterialOptions, TextureOptions, TextureRenderer, Trace,
        TraceSample, TraceSource, TraceView, Transform2D, UploadStats, UvRect, Vertex,
        VertexLayout, wgpu,
    };
}
/// Optional RXUI native lifecycle helpers used by Application and custom hosts.
#[cfg(feature = "native")]
pub use rxui_host as host;
#[cfg(feature = "web")]
pub mod web;
/// Selected flex layout solver and style customization types.
#[cfg(feature = "layout")]
pub use taffy;
/// Alignment values that the [`Element`] builders take.
#[cfg(feature = "layout")]
pub use taffy::{AlignItems, AlignSelf, JustifyContent};

#[cfg(all(test, feature = "tasks"))]
mod task_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, feature = "layout"))]
mod ui_tests;

#[cfg(all(test, feature = "layout"))]
mod editing_tests;

#[cfg(all(test, feature = "layout"))]
mod semantic_tests;

#[cfg(all(test, feature = "layout"))]
mod default_paint_tests;
#[cfg(all(test, feature = "layout"))]
mod theme_tests;

#[cfg(all(test, feature = "layout"))]
mod image_tests;

#[cfg(all(test, feature = "layout"))]
mod container_tests;
#[cfg(all(test, feature = "layout"))]
mod layout_tests;

#[cfg(all(test, feature = "layout"))]
mod drag_tests;
#[cfg(all(test, feature = "layout"))]
mod input_tests;
#[cfg(all(test, feature = "layout"))]
mod keymap_tests;
#[cfg(all(test, feature = "layout"))]
mod overlay_command_tests;
#[cfg(all(test, feature = "layout"))]
mod text_client_tests;

#[cfg(all(test, feature = "layout"))]
mod control_tests;

#[cfg(all(test, feature = "layout"))]
mod dock_resize_tests;
#[cfg(all(test, feature = "layout"))]
mod dock_surface_drag_tests;
#[cfg(all(test, feature = "layout"))]
mod dock_tests;
#[cfg(all(test, feature = "layout"))]
mod dock_workspace_tests;
#[cfg(all(test, feature = "layout"))]
mod focus_tab_tests;

#[cfg(all(test, feature = "layout"))]
mod paint_state_tests;
#[cfg(all(test, feature = "layout"))]
mod virtual_list_tests;

#[cfg(all(test, feature = "layout"))]
mod platform_tests;

#[cfg(all(test, feature = "layout"))]
mod animation_tests;

#[cfg(all(test, feature = "layout"))]
mod scroll_motion_tests;
#[cfg(all(test, feature = "layout"))]
mod tree_tests;

/// Raw-wgpu rendering integration.
#[cfg(feature = "rendering")]
mod wgpu_rendering;
/// The wgpu version used by RXUI's renderer.
#[cfg(feature = "rendering")]
pub use rxui_draw::wgpu;
#[cfg(feature = "rendering")]
pub use rxui_draw::{RecordingResources, RenderFormat};
#[cfg(feature = "rendering")]
pub use wgpu_rendering::UiRenderTarget;

#[cfg(feature = "rendering")]
pub use image::ExternalTexture;
