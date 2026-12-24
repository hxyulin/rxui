use crate::{Bounds, ElementId, TextSelection};
use std::sync::Arc;

/// Cloneable reference to one semantic element per UI placement. Bind with
/// [`crate::Element::accessibility_handle`]; references resolve only to a unique,
/// visible semantic target in the same placement. Missing or ambiguous bindings
/// publish no relationship. Sharing a handle between windows is safe.
#[derive(Clone, Debug, Default)]
pub struct AccessibilityHandle(std::rc::Rc<()>);
impl AccessibilityHandle {
    /// Creates an unbound reference.
    pub fn new() -> Self {
        Self::default()
    }
    pub(crate) fn identity(&self) -> usize {
        std::rc::Rc::as_ptr(&self.0) as usize
    }
}
/// How assistive technology should announce changes to a live region. Keep the
/// region mounted and change its text/value; delivery depends on the platform
/// adapter and assistive technology. This does not move keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LivePoliteness {
    /// Announce when the user is idle.
    Polite,
    /// Interrupt the current announcement for urgent information.
    Assertive,
}
/// Meaning of an element independent of its visual layout kind.
/// Overriding a role changes metadata; it does not create new interaction behavior.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemanticRole {
    /// Modal dialog surface.
    Dialog,
    /// Popup menu.
    Menu,
    /// Row of menus, such as a [`crate::menu_bar`].
    MenuBar,
    /// Activatable menu command.
    MenuItem,
    /// On/off menu command; pair with `accessibility_checked`.
    MenuItemCheckBox,
    /// One choice of a group in a menu; pair with `accessibility_checked`.
    MenuItemRadio,
    /// Structural container, normally transparent to assistive navigation.
    Container,
    /// Named group of related elements.
    Group,
    /// Collection of form controls.
    Form,
    /// Ordered collection of items.
    List,
    /// One item in a semantic list.
    ListItem,
    /// Section heading; initially published at level one.
    Heading,
    /// Named raster or custom-rendered image.
    Image,
    /// Static text.
    Label,
    /// Activatable button. A toggle button pairs it with `accessibility_checked`
    /// for its pressed state.
    Button,
    /// Single-line text control.
    TextInput,
    /// Multiline text area.
    MultilineTextInput,
    /// Masked password input; its published value is the mask.
    PasswordInput,
    /// Tab group header strip.
    TabList,
    /// Selectable tab header.
    Tab,
    /// Content associated with a tab.
    TabPanel,
    /// Adjustable scroll viewport control.
    Scrollbar,
    /// Adjustable pane separator.
    Splitter,
    /// Static line between groups of content, such as a [`crate::separator`]. It is
    /// neither focusable nor adjustable.
    Separator,
    /// Two- or three-state check box; pair with `accessibility_checked`.
    CheckBox,
    /// One choice in a group; pair with `accessibility_checked`.
    RadioButton,
    /// Group of radio buttons with one choice selected, such as a
    /// [`crate::radio_group`] or [`crate::segmented`] control.
    RadioGroup,
    /// Row or column of controls with one Tab stop, such as a [`crate::toolbar`].
    Toolbar,
    /// On/off toggle; pair with `accessibility_checked`.
    Switch,
    /// Adjustable numeric value; pair with `accessibility_numeric_value`.
    Slider,
    /// Numeric text input with increment and decrement, such as a
    /// [`crate::number_field`]; pair with `accessibility_numeric_value`.
    SpinButton,
    /// Advisory message, such as a neutral or success [`crate::callout`].
    Status,
    /// Important message, such as a warning or danger [`crate::callout`].
    Alert,
    /// Read-only progress; pair with `accessibility_numeric_value`.
    ProgressIndicator,
    /// Collapsed choice with a popup list; pair with `accessibility_expanded` and
    /// `accessibility_value` for the current choice.
    ComboBox,
    /// List of selectable options, such as a combo box popup.
    ListBox,
    /// One option in a list box; pair with `accessibility_selected`.
    ListBoxOption,
    /// Hierarchical list.
    Tree,
    /// One tree node; pair with `accessibility_level` and `accessibility_expanded`.
    TreeItem,
    /// Table of rows and cells.
    Table,
    /// One table row.
    TableRow,
    /// One table cell.
    TableCell,
    /// Header cell labelling a table column.
    ColumnHeader,
}
/// Check state of a check box, radio button, switch or toggle button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checked {
    /// Not checked.
    False,
    /// Checked.
    True,
    /// Partially checked, such as a parent of mixed children.
    Mixed,
}
impl From<bool> for Checked {
    fn from(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }
}
/// Order of a table's rows by one column, ascending or descending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    /// Smallest value first.
    Ascending,
    /// Largest value first.
    Descending,
}
/// Numeric value of a slider, progress indicator or other adjustable element.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericValue {
    /// Current value.
    pub value: f32,
    /// Smallest value.
    pub min: f32,
    /// Largest value.
    pub max: f32,
    /// Increment and decrement step; assistive technology uses 1 when absent.
    pub step: Option<f32>,
}
/// A place in an [`AccessibleText`]: a line and a UTF-8 byte offset into it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct LinePosition {
    /// Line index, as in [`AccessibleText::line`].
    pub line: usize,
    /// Byte offset in the line's text, at a grapheme boundary.
    pub byte: usize,
}
impl LinePosition {
    /// Creates a position.
    pub const fn new(line: usize, byte: usize) -> Self {
        Self { line, byte }
    }
}
/// Where a line of an [`AccessibleText`] is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct LineGeometry {
    /// Line box in logical units, relative to the element's border box.
    pub bounds: Bounds,
    /// Distance of each grapheme boundary from the left edge of `bounds`: one more value
    /// than the line has graphemes, from the start of the line to its end. They fall in a
    /// right-to-left line.
    pub boundaries: Vec<f32>,
}
/// The text of an editor that paints itself, for assistive technology. Pass it to
/// [`crate::Element::accessibility_text`].
///
/// RXUI reads it only while assistive technology is active, and only the lines in
/// [`Self::lines`]. It keeps what it read while [`Self::revision`] stays the same.
pub trait AccessibleText {
    /// Changes whenever the text of a line or the number of lines changes. A selection
    /// from assistive technology for an older revision is dropped.
    fn revision(&self) -> u64;
    /// The lines to publish. Give a long document's visible lines and some around them,
    /// with the line of the caret if possible, so that only those are copied. An empty
    /// document has one empty line.
    fn lines(&self) -> std::ops::Range<usize>;
    /// Text of one line of [`Self::lines`], without its line break.
    fn line(&self, index: usize) -> std::borrow::Cow<'_, str>;
    /// The selection as `[anchor, focus]`. Both are the caret if nothing is selected,
    /// and the focus comes first in a selection made backwards. An end outside
    /// [`Self::lines`] is published at their nearest end. A selection completely above
    /// or below them is left out.
    fn selection(&self) -> Option<[LinePosition; 2]>;
    /// Whether the text cannot be changed. Assistive technology is then not offered
    /// [`SemanticAction::SetValue`].
    fn read_only(&self) -> bool {
        false
    }
    /// Where a line is drawn, for highlights and magnifiers that follow the text. The
    /// default None publishes no geometry, as for the built-in inputs. Return None for a
    /// line that wraps.
    ///
    /// It is read when the view around the element is evaluated, when the element moves
    /// or changes its size, and when the text, lines or selection change. That happens
    /// before `CustomElement::prepare`, so compute it from application state.
    fn line_geometry(&self, index: usize) -> Option<LineGeometry> {
        let _ = index;
        None
    }
}
/// What decides whether an [`AccessibleText`] has to be read again.
#[cfg(feature = "accessibility")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TextVersion {
    pub id: ElementId,
    pub revision: u64,
    pub lines: std::ops::Range<usize>,
    pub selection: Option<[LinePosition; 2]>,
}
#[derive(Clone, Default)]
pub(crate) struct Properties {
    pub text: Option<std::rc::Rc<dyn AccessibleText>>,
    pub handle: Option<AccessibilityHandle>,
    pub labelled_by: Option<AccessibilityHandle>,
    pub active_descendant: Option<AccessibilityHandle>,
    pub controls: Option<AccessibilityHandle>,
    pub live: Option<LivePoliteness>,
    pub label: Option<Arc<str>>,
    pub description: Option<Arc<str>>,
    pub shortcut: Option<Arc<str>>,
    pub value: Option<Arc<str>>,
    pub role: Option<SemanticRole>,
    pub hidden: bool,
    pub disabled: bool,
    pub invalid: bool,
    pub selected: Option<bool>,
    pub multiselectable: bool,
    pub checked: Option<Checked>,
    pub expanded: Option<bool>,
    pub level: Option<usize>,
    pub numeric: Option<NumericValue>,
    pub action: Option<crate::Listener<SemanticAction>>,
    pub set_size: Option<usize>,
    pub position_in_set: Option<usize>,
    pub orientation: Option<crate::Axis>,
    pub row_index: Option<usize>,
    pub column_index: Option<usize>,
    pub row_count: Option<usize>,
    pub column_count: Option<usize>,
    pub sort_direction: Option<SortDirection>,
}
/// Borrowed semantic snapshot for one retained element. It includes offscreen
/// scroll children, but excludes display:none and accessibility-hidden subtrees.
/// Coordinates are logical; native adapters apply the window's scale factor.
#[derive(Debug)]
#[non_exhaustive]
pub struct SemanticNode<'a> {
    /// Zero-based row index within a semantic table.
    pub row_index: Option<usize>,
    /// Zero-based column index within a semantic table.
    pub column_index: Option<usize>,
    /// Number of data rows of a [`crate::table`], including unmounted ones.
    pub row_count: Option<usize>,
    /// Number of columns of a [`crate::table`].
    pub column_count: Option<usize>,
    /// Order of the rows by this column header's column, absent if they are not sorted
    /// by it.
    pub sort_direction: Option<SortDirection>,
    /// Total number of items, including unmounted virtual rows, on a list container.
    pub set_size: Option<usize>,
    /// Zero-based logical index of a mounted list item within the total set.
    pub position_in_set: Option<usize>,
    /// Viewport overlay boundary. Native adapters attach this node to their window
    /// root rather than the logical parent to escape clipping/transforms.
    pub viewport_overlay: bool,
    /// True for a stock modal dialog surface.
    pub modal: bool,
    /// Explicit semantic selection state, including tab headers.
    pub selected: Option<bool>,
    /// Whether this collection accepts multiple selected items.
    pub multiselectable: bool,
    /// Check state of a check box, radio button, switch or toggle button.
    pub checked: Option<Checked>,
    /// Whether a combo box, tree item or other disclosure is expanded.
    pub expanded: Option<bool>,
    /// Hierarchy depth starting at 1, such as a tree item level or heading level.
    pub level: Option<usize>,
    /// Application-supplied numeric value, such as a slider's.
    pub numeric_value: Option<NumericValue>,
    /// Whether an `on_semantic_action` listener accepts numeric changes.
    pub adjustable: bool,
    /// Live semantic label source, such as the active panel's tab header.
    pub labelled_by: Option<ElementId>,
    /// Highlighted enabled semantic target of a composite control.
    pub active_descendant: Option<ElementId>,
    /// Announcement priority for changes to this region.
    pub live: Option<LivePoliteness>,
    /// Live associated content, such as the selected tab's panel.
    pub controls: Option<ElementId>,
    /// Composite navigation orientation.
    pub orientation: Option<crate::Axis>,
    /// Placement-scoped identity, stable across compatible keyed reconciliation.
    pub id: ElementId,
    /// Structural parent, absent for the UI root.
    pub parent: Option<ElementId>,
    /// Structural children; filter through the same snapshot when publishing a tree.
    pub children: &'a [ElementId],
    /// Semantic role, inferred from control kind unless explicitly overridden.
    pub role: SemanticRole,
    /// Accessible name. Text inputs require an application-provided name.
    pub label: Option<&'a str>,
    /// Additional help/description, separate from the name and value.
    pub description: Option<&'a str>,
    /// Keyboard shortcut that performs this element's action, in a human-friendly
    /// form such as [`crate::Shortcut::label`]; separate from the name.
    pub keyboard_shortcut: Option<&'a str>,
    /// Input placeholder hint, separate from the name and the (possibly empty) value.
    pub placeholder: Option<&'a str>,
    /// Full logical border bounds, preserving offscreen geometry.
    pub bounds: Bounds,
    /// Logical content bounds, excluding border/padding.
    pub content_bounds: Bounds,
    /// Effective ancestor clipping.
    pub clip_bounds: Bounds,
    /// Whether this element clips descendants.
    pub clips_children: bool,
    /// Static text or the displayed input value, including transient preedit.
    /// Password inputs expose one mask character per grapheme.
    pub value: Option<&'a str>,
    /// Current text revision for rejecting stale text-position requests; the
    /// [`AccessibleText::revision`] of an element that has one.
    pub text_revision: u64,
    /// Committed directional selection, omitted while composing. Offsets index
    /// `value`, so a password input's selection addresses its mask.
    pub selection: Option<TextSelection>,
    /// Whether interaction is disabled.
    pub disabled: bool,
    /// Whether the control's value is invalid, such as a [`crate::field`] with an error.
    pub invalid: bool,
    /// Whether this input accepts no committed changes.
    pub read_only: bool,
    /// Whether Focus is supported by the underlying control.
    pub focusable: bool,
    /// Whether activation is supported by the underlying control.
    pub activatable: bool,
    /// Whether SetValue is supported.
    pub editable: bool,
    /// Retained content offset on container axes.
    pub scroll_offset: [f32; 2],
    /// Maximum reachable offsets; positive axes support scrolling actions.
    pub scroll_range: [f32; 2],
    /// Input-local horizontal text offset.
    pub text_scroll_x: f32,
    /// Current adjustable control value/range/orientation.
    pub range: Option<crate::RangeInfo>,
    /// Number of Link children of rich text; see [`crate::Ui::semantic_links`].
    pub links: usize,
}
/// One link span of a rich text element, published to assistive technology as a
/// Link child of the element's Label node. Links are not elements: address them
/// with the element and index through [`SemanticAction::FocusLink`] and
/// [`SemanticAction::ActivateLink`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct SemanticLink<'a> {
    /// Rich text element containing the link.
    pub element: ElementId,
    /// Link index, as in [`crate::LinkEvent::index`].
    pub index: usize,
    /// Accessible name: the link's text.
    pub name: &'a str,
    /// Byte range of the link in the element's text.
    pub range: std::ops::Range<usize>,
    /// Application-supplied destination, see [`crate::TextSpan::link_url`].
    pub url: Option<&'a str>,
    /// Application-supplied help, see [`crate::TextSpan::link_description`].
    pub description: Option<&'a str>,
    /// Logical window bounds covering the link's text, or the element's content
    /// box when the measurer supplies no text geometry.
    pub bounds: Bounds,
    /// Whether this link holds focus in the semantic tree.
    pub focused: bool,
    /// Whether the element accepts focus and activation, for example outside an
    /// inert subtree.
    pub available: bool,
}
/// Backend-independent assistive action. Unsupported, disabled, hidden, removed,
/// foreign-placement and stale text targets are ignored with Ok(false).
#[derive(Clone, Debug, PartialEq)]
pub enum SemanticAction {
    /// Focus a control and reveal it through scroll ancestors.
    Focus(ElementId),
    /// Use the same button listener as pointer/keyboard activation, or the element's
    /// `on_semantic_action` listener.
    Activate(ElementId),
    /// Expand a collapsed element through its semantic listener, or by activating it
    /// when it is a button.
    Expand(ElementId),
    /// Collapse an expanded element, the same way as `Expand`.
    Collapse(ElementId),
    /// Select a mounted collection item (distinct from text SetSelection).
    Select(ElementId),
    /// Propose a complete controlled input value through its on_change listener, or a new
    /// text for the lines of an [`AccessibleText`] through `on_semantic_action`.
    SetValue {
        /// Input to update.
        target: ElementId,
        /// Proposed value; the input's user-input normalization rules apply.
        value: String,
    },
    /// Set the directional selection in the published committed text snapshot.
    SetSelection {
        /// Input to select.
        target: ElementId,
        /// Expected revision from SemanticNode, rejecting out-of-date offsets.
        text_revision: u64,
        /// Byte/grapheme endpoints in that snapshot.
        selection: TextSelection,
    },
    /// Set the selection of an [`AccessibleText`], through the element's
    /// `on_semantic_action` listener.
    SetLineSelection {
        /// Element with the text.
        target: ElementId,
        /// Expected [`AccessibleText::revision`], rejecting out-of-date positions.
        text_revision: u64,
        /// Where the selection starts.
        anchor: LinePosition,
        /// Where the caret goes. It comes before `anchor` in a backwards selection.
        focus: LinePosition,
    },
    /// Set container offsets, clamped to currently reachable ranges.
    Scroll {
        /// Scroll container.
        target: ElementId,
        /// Absolute logical content offsets.
        offset: [f32; 2],
    },
    /// Reveal a retained element without requiring it already be inside the viewport.
    ScrollIntoView(ElementId),
    /// Propose a finite numeric value to a scrollbar/splitter or an element with an
    /// `on_semantic_action` listener.
    SetNumericValue {
        /// Control identity.
        target: ElementId,
        /// Desired logical pixel value.
        value: f32,
    },
    /// Focus one link of a rich text element and reveal it.
    FocusLink {
        /// Rich text element.
        target: ElementId,
        /// Link index within the element.
        link: usize,
    },
    /// Dispatch one link's listener, as a click or Enter would.
    ActivateLink {
        /// Rich text element.
        target: ElementId,
        /// Link index within the element.
        link: usize,
    },
}
impl SemanticAction {
    pub(crate) fn target(&self) -> ElementId {
        match *self {
            Self::Focus(id)
            | Self::Activate(id)
            | Self::Expand(id)
            | Self::Collapse(id)
            | Self::Select(id)
            | Self::ScrollIntoView(id) => id,
            Self::SetValue { target, .. }
            | Self::SetSelection { target, .. }
            | Self::SetLineSelection { target, .. }
            | Self::Scroll { target, .. }
            | Self::SetNumericValue { target, .. }
            | Self::FocusLink { target, .. }
            | Self::ActivateLink { target, .. } => target,
        }
    }
}
#[cfg(feature = "accessibility")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Key {
    pub tree: u64,
    pub viewport: Option<[f32; 2]>,
    pub evaluations: u64,
    pub layouts: u64,
    pub geometry: u64,
    pub focus: Option<ElementId>,
    pub link_focus: Option<usize>,
    pub text_revision: Option<u64>,
    pub selection: Option<TextSelection>,
    pub composing: bool,
    pub texts: Vec<TextVersion>,
}
/// The part of an element's published semantics that is cheap to read. For a
/// `plain` element nothing else can change without changing one of these fields,
/// its visible children, or the active modal.
#[cfg(feature = "accessibility")]
#[derive(PartialEq)]
pub(crate) struct Base {
    /// Counts new descriptions and child lists.
    pub description: u64,
    pub text: u64,
    pub origin: [f64; 2],
    pub size: [f32; 2],
    pub scroll: [[f32; 2]; 2],
    pub clipped: bool,
    /// False for elements that also depend on interaction, a range, link geometry
    /// or other elements.
    pub plain: bool,
}
