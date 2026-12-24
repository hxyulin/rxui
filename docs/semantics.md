# Semantics and accessibility

Status: portable semantic snapshots/actions are implemented with `layout`.
The optional `accessibility` feature adds AccessKit translation. `native` includes
that feature and manages desktop adapters through Application. State-only builds
remain independent of layout, AccessKit, windows and graphics.

## Application API

```rust
use rxui::prelude::*;

struct Form { name: String, saves: u32 }
impl View for Form {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        column().padding(24.).gap(12.)
            .accessibility_role(SemanticRole::Form)
            .accessibility_label("Profile")
            .child(label("Profile").accessibility_role(SemanticRole::Heading))
            .child(text_input(self.name.clone()).key("name")
                .accessibility_label("Name")
                .accessibility_description("Name shown to other users")
                .on_change(cx.listener(|this, edit: &TextChangeEvent, _| {
                    this.name = edit.value.clone();
                })))
            .child(button("Save").key("save")
                .on_click(cx.listener(|this, _, _| this.saves += 1)))
    }
}
```

Labels, buttons and text inputs infer their roles from the control kind; text
areas are MultilineTextInput and password inputs PasswordInput. A button
uses its caption as its name unless explicitly named. Text inputs require an
explicit accessible name; adjacent visual labels are not automatically associated.
An input's `.placeholder` is published as the AccessKit placeholder, separately
from its name and value.
`accessibility_description` supplies additional help separately from name/value.
`accessibility_shortcut` publishes a keyboard shortcut, such as a menu item's,
as the AccessKit keyboard shortcut rather than part of the name. The Separator
role, used by `separator()`, publishes as AccessKit's Splitter role without a
value or actions.
Containers can be marked Group, Form, List or ListItem. Heading is initially
published at level one. A role override describes an element; it does not add
button handlers, editing or focus behavior to an ordinary container.

## Labels, composite highlights and announcements

Create an `AccessibilityHandle`, bind it with `.accessibility_handle(handle.clone())`
and refer to it with `.accessibility_labelled_by(handle)`. This supports an adjacent
visual label without duplicating its text. Handles resolve independently in each
UI placement, including when one model is shared between windows. A missing,
removed, hidden or ambiguously bound target publishes no relationship. Bind each
handle to at most one element per placement. Explicit tab relationships continue
to work without handles. Bindings are indexed per placement after reconciliation;
resolution checks current visibility, including inert and modal exclusion, rather
than retaining a cached visible target.

Custom composites can use `.accessibility_controls(popup_handle)` and
`.accessibility_active_descendant(option_handle)` while keyboard focus stays on
the composite. Disabled targets cannot be active descendants. `accessibility_disabled` publishes
disabled state for custom widgets; their ordinary input listeners must enforce
the same policy. While
focus is on or inside the composite, a changed active descendant is scrolled into
view after layout. Reordering the same
target or resizing its viewport also reveals it. Manual scrolling stays in place
across unrelated evaluations when the target's layout geometry is unchanged. Keep references aligned with your widget's
keyboard highlight and clear them when its popup closes.

For status messages, keep a semantic element mounted with
`.accessibility_live(LivePoliteness::Polite)` and change its text/value when work
completes. `Assertive` requests interruption for urgent messages. AccessKit receives
the priority and atomic-region flag with changed content; no focus change is
needed. This is a declarative live-region API, not a queue: identical messages do
not force repeated announcements, and changes before one publication can coalesce.
Actual announcement delivery depends on the platform adapter and assistive
technology and still needs native screen-reader acceptance testing.

## Custom widget roles and state

Widgets built from containers or [custom elements](custom-elements.md) describe
themselves with roles and state builders:

| Role | State builders |
| --- | --- |
| CheckBox, RadioButton, Switch | `accessibility_checked(bool or Checked::Mixed)` |
| Slider, ProgressIndicator, SpinButton | `accessibility_numeric_value(NumericValue { value, min, max, step })` |
| Status, Alert | none; the role marks an advisory or important message |
| ComboBox | `accessibility_expanded(open)`, `accessibility_value(current choice)` |
| ListBox, ListBoxOption | `accessibility_multiselectable(bool)` on the list; `accessibility_selected(selected)`, `accessibility_position_in_set(index)` and `accessibility_set_size(count)` on options |
| Tree, TreeItem | `accessibility_level(depth)`, `accessibility_expanded(open)` on items |
| Table, TableRow, TableCell, ColumnHeader | `accessibility_row_index(index)` on rows and cells, `accessibility_column_index(index)` on cells and headers |

`accessibility_invalid(true)` publishes an invalid value on any control, and draws
a text input's or button's border in `Danger`; [fields](forms-and-feedback.md#fields)
set it while they show an error. `accessibility_value(text)` sets the value text of any element other than labels
and text inputs, which expose their own text. `accessibility_level` also overrides a
heading's default level of one. Positions start at zero and count unmounted items.
`accessibility_orientation(axis)` gives the direction of a composite control. Numeric values must be finite, with `min <= max` and
a positive step; invalid ones fail preparation with `UiError::InvalidStyle`.

These builders publish state only. `on_semantic_action(listener)` lets assistive
technology operate the widget: it receives `SemanticAction::Activate` for a click
and `SemanticAction::SetNumericValue` for a new value, including increments and
decrements by the numeric step. With a listener, the node advertises the Click
action and, when it has a numeric value, SetValue/Increment/Decrement. Pointer and
keyboard input keep using the ordinary listeners, so a custom check box usually
binds the same toggle to `on_pointer_up`, a key listener and `on_semantic_action`.

### Text that an element paints itself

An editor or log that paints its own text publishes it with
`accessibility_text(Rc<dyn AccessibleText>)`. The role defaults to
MultilineTextInput. RXUI asks the source for a range of lines, the text of each line,
the selection and a revision:

```rust
use rxui::{AccessibleText, LinePosition};
use std::{borrow::Cow, ops::Range, rc::Rc};

/// A snapshot that is cheap to clone, such as a rope.
struct Document {
    lines: Rc<Vec<String>>,
    revision: u64,
    visible: Range<usize>,
    selection: [LinePosition; 2],
}
impl AccessibleText for Document {
    fn revision(&self) -> u64 { self.revision }
    fn lines(&self) -> Range<usize> { self.visible.clone() }
    fn line(&self, index: usize) -> Cow<'_, str> { self.lines[index].as_str().into() }
    fn selection(&self) -> Option<[LinePosition; 2]> { Some(self.selection) }
}
```

- RXUI reads the source only while assistive technology is active, and only the lines in
  `lines()`. For a long document return the visible lines and some around them, so the
  rest is never copied. Assistive technology does not see the lines outside the range.
- Change `revision` with every edit of the text. RXUI reads lines again only when the
  revision or the range changes. It is separate from painting: a changed revision alone
  draws no frame.
- The selection is `[anchor, focus]`, each a line and a UTF-8 byte offset. The focus comes
  first in a selection made backwards.
- With `on_semantic_action`, assistive technology can also set the selection
  (`SemanticAction::SetLineSelection`) and, unless `read_only()`, replace the text
  (`SemanticAction::SetValue`), whose value is a new text for the lines in `lines()`.
  RXUI drops a selection for an older revision. A selection focuses the element first.
- `line_geometry(index)` is optional. It gives the box of a line and the position of each
  grapheme boundary, for magnifiers and highlights that follow the text. A range that
  touches a line without geometry has no boxes at all. Lines that wrap cannot be described,
  and a line that mixes directions is described only roughly.
- RXUI reads the geometry before `CustomElement::prepare`, so compute it from application
  state.

Changes are published after the view that holds the element is evaluated. The text is not
part of `Ui::semantics()`; a custom host reads it with `Ui::accessible_text`.

`accessibility_hidden(true)` excludes the whole subtree from assistive navigation
and assistive actions, without changing paint or ordinary pointer/keyboard input.
Display:none also excludes a subtree. Children outside a scroll viewport remain
in the semantic tree with their full bounds, allowing navigation and reveal.
Custom consumers must filter structural child IDs through the same snapshot.

## Identity and actions

`Ui::semantics()` returns borrowed SemanticNode snapshots; `semantic_node(id)`
looks up one retained element. They expose role, name, help, displayed text,
selection, disabled/read-only state, supported behavior and logical geometry.
`semantic_focus()` returns focus eligible for semantic navigation. Prepare the UI
successfully before publishing or using geometry-based actions.

Element identity belongs to a Ui placement and survives compatible keyed
reconciliation. Sharing one Entity<View> between windows shares model fields,
while selection, composition, focus, scrolling and native accessibility identity
remain independent. Removed IDs are never reassigned to new elements.

`Ui::semantic_action(runtime, action, measurer)` routes portable actions:

| Action | Behavior |
| --- | --- |
| Focus | Focus the underlying control and reveal it through scroll ancestors. |
| Activate | Dispatch the same button listener as pointer/keyboard activation. |
| SetValue | Propose a complete value through the existing on_change listener, normalized as typed input. |
| SetSelection | Apply directional byte/grapheme endpoints to the expected text revision. |
| SetLineSelection | Send directional line/byte endpoints of an [accessible text](#text-that-an-element-paints-itself) to `on_semantic_action`. |
| Scroll | Clamp absolute logical offsets to reachable container ranges. |
| ScrollIntoView | Reveal a retained element even when it is outside the current clip. |

Unsupported, hidden, removed, foreign-placement and stale text actions return
Ok(false). Activation, focus and editing respect the control's disabled/read-only
policy; revealing an element does not require it to be enabled. Invalid selection
endpoints are rejected. Nonfinite scroll
offsets are ignored. Dirty controlled descriptions are reconciled before dispatch,
so queued text actions cannot silently apply old offsets to a replacement value.
Application normalization and rejection work exactly as with keyboard edits.
Assistive SetValue can operate while the native window is inactive. Listener
updates retain the event's source window, including nested updates.

## AccessKit translation and custom hosts

Use `accessibility_role(SemanticRole::Table)`, `TableRow` and `TableCell` to
describe a table. Set `accessibility_row_index` on rows and cells, and
`accessibility_column_index` on cells. Both indices start at zero and describe
logical positions, including rows and columns outside a virtualized viewport.
The semantic snapshot and AccessKit publication preserve these indices.
[`table`](tables.md) sets the roles and indices, and publishes the number of all rows and
columns and the sort direction of its headers, as `SemanticNode::row_count`,
`column_count` and `sort_direction`.

`AccessKitTree` owns one placement's translation/publication cache and no window or
GPU. Construct a separate cache for each Ui. `update(&ui, title, scale)` requires
prepared geometry and a finite positive DPI scale. It returns a complete initial
TreeUpdate, a changed-node update, or None when semantics are unchanged. Nodes
are encoded again only when their description revision, retained interaction
state or local geometry changes. Unchanged nodes and their text runs reuse the
previous encoding. Showing or hiding an element also rebuilds the nodes that list
or refer to it.
Snapshot discovery still walks the retained tree; it does not yet maintain a
queue of changed subtrees. Its bounds
and parent-relative transforms compose into physical window coordinates; scroll
properties use physical units. Local positions come from layout coordinates, so
fractional scrolling changes a content container's transform without republishing
all descendant positions. Offscreen nodes remain available to assistive navigation.
Input values use TextRun
children when representable; the consumer derives the value from those children.
This avoids duplicating whole input values in selection-only parent updates.

A custom host should:

1. Install its platform adapter before showing the window and forward native window
   events to it before routing application input.
2. Handle the adapter's activation event through the UI event loop. Mark the cache
   active and call `reset()` to request a complete tree.
3. Flush updates and prepare CPU layout with the current logical viewport, then
   call `update`. Publish each returned update through the active platform adapter.
   This step must progress independently of acquiring a renderable surface.
4. Decode native ActionRequest with `tree.action(request)`. Bring controlled state
   current before decoding, dispatch a returned SemanticAction through Ui, then
   prepare and publish again. Forward focus to the native window as appropriate.
5. On deactivation call `deactivate()` and stop constructing snapshots. On window
   removal drop the platform adapter before releasing its native window.

AccessKitTree rejects reuse with another placement. Native structural IDs are
stable, monotonically allocated and never reused. A TextRun ID changes whenever
its paragraph's text changes, so stale native selections cannot address
replacement text. Decoding
rejects unknown/subtree IDs and unsupported actions, and validates text/value/scroll
payloads. Native
selection indices map through cached grapheme boundaries; SetScrollOffset converts
physical offsets back to logical units. Scroll Item moves 40 logical units;
Scroll Page, or a directional scroll with no unit, uses the viewport dimension.

The integration follows the versioned
[AccessKit TreeUpdate contract](https://docs.rs/accesskit/0.25.1/accesskit/struct.TreeUpdate.html)
and [accesskit_winit adapter lifecycle](https://docs.rs/accesskit_winit/0.34.1/accesskit_winit/struct.Adapter.html).
Application uses asynchronous initial-tree requests; the platform adapter can
supply its own temporary placeholder until the event loop publishes the real tree.

Application installs one adapter per window by default, before its hidden
window_created hook. `.accessibility(false)` disables this integration when a
custom hook will own an adapter. Native activation, actions and deactivation use
an event-loop proxy. Model/task progress prepares active semantic trees without
waiting for GPU acquisition. Adapter lifetimes are bounded by native windows,
including creation failure and final host teardown.

## Text scope and performance boundary

Text values and committed directional selections are exposed. Preedit contributes
to the displayed value; selection publication/actions are suppressed while
composition is active. Text units follow extended grapheme boundaries, preserving
combining accents and emoji sequences. AccessKit character lengths are u8 byte
counts; if a single grapheme exceeds 255 bytes, the field falls back to its full
value without character-selection actions. Focus, read-only state and controlled
SetValue still work. The fallback is retained by revision and retried when text
changes.

Text areas publish one TextRun per paragraph, each ending with its line break, so
consumers derive line and paragraph boundaries; the parent's value comes from the
runs. When text changes, runs of unchanged paragraphs keep their identity and
encoding, and only edited paragraphs get new runs, so a queued native selection
cannot address replaced text. Password inputs publish the mask, one bullet per
grapheme, as their value; their selections address the mask. Selectable labels
publish their selection through a text run.

Rich text links publish Link children of their label, with names, bounds, URLs and
Focus/Click actions; see [rich text](rich-text.md#semantics).
An element with an expanded state that can be activated publishes Expand while
collapsed and Collapse while expanded. That covers tree items, selects, comboboxes
with a popover, disclosures, and application buttons with `accessibility_expanded`.
An `on_semantic_action` listener receives the action; without one, the action runs
the button's click listener, which must toggle the state. A request that no longer
matches the state is ignored. Expanding or activating a combo box also focuses it,
so arrow keys reach the open list. An inline combobox has no actions because its
list cannot close.

For the built-in controls, per-character bounds/advances, text-range geometry, rich text
attributes and runs per soft-wrapped visual line are not implemented yet. Shaped pointer/caret/selection geometry used
for rendering remains available through UiPainter, but it is not yet exported as
AccessKit character geometry. Exporting it requires revision-aligned shaped runs,
visual-line mapping, coordinate transforms and range hit-testing contracts.
Native value/selection support does not establish
full screen-reader, magnifier or every text-range interaction behavior.

Explicit metadata is allocated only when an accessibility builder is used. Native
publication is inactive until requested. An unchanged cache update checks a small
retained revision key; hover/capture and caret blinking cause no node/text work.
Selection-only updates reuse the existing text encoding and publish the field
parent without copying the text run. A meaningful semantic change currently
examines the retained semantic tree before diffing nodes, so publication of one
changed node is not a claim of constant-time changed-tree construction. Scroll
geometry and initial trees also scale with retained content. See the
[measurement report](performance/accessibility.md) for timings and scope.

## Verification

Portable tests cover inferred roles/names, offscreen children, hidden subtrees,
focus/reveal, shared listener activation, controlled normalization, revision and
Unicode validation, removal, foreign identities, disabled/read-only state and
scroll clamping without text/layout work. AccessKit consumer tests validate full
and delta trees, reorder/removal/reactivation, separate placements, text-derived
values, preedit, empty text, oversized graphemes and stale native text-run IDs.
They also assert unchanged publication counters on hover/blink and reuse of text
runs during selection updates.

A separate macOS native probe was queried through System Events accessibility.
Its named AXTextField and AXButtons were visible. AXPress incremented the model;
AXValue passed through the controlled uppercase handler and returned NATIVE EDIT.
AXPress on its close button exited cleanly. This verifies those native actions and
adapter teardown on macOS; it is not a full VoiceOver or Windows/Linux acceptance
pass. Existing user windows were not focused or edited during the probe.

```sh
cargo test -p rxui --all-features semantic_tests --locked
cargo bench -p rxui --bench elements --features accessibility --locked
cargo run -p rxui --example text_input_window --features native --locked
```

## Image and composed-control names

Images infer Image role. Supply `accessibility_label` for meaningful content and
hide decorative icons. Composed buttons infer their name from visible, non-hidden
label descendants, including component descriptions; an explicit name overrides
it. Their content is not separately focusable. Nested interactive controls are
rejected to keep activation and focus unambiguous. Native AccessKit maps images
to its Image role and button actions keep using the existing listener path.

## Layout ordering and inert subtrees

Visual z order does not change description/semantic child order or sequential focus.
Pointer transparency/blocking is independent of assistive and keyboard focus.
An inert subtree is excluded from semantics and cannot receive actions while its
geometry and painting remain present. Inertness crosses component boundaries and
is local to each placement. See [the layout contract](layout.md).

## Numeric range controls

Scrollbars and split dividers publish a `RangeInfo` snapshot with logical values,
min/max/step, axis and read-only state. `SemanticAction::SetNumericValue` updates
scroll geometry or dispatches a controlled resize proposal. AccessKit adds numeric
SetValue/Increment/Decrement actions and physical control orientation. Read-only
ranges omit those actions. [The interaction contract](interaction.md) records the
CPU, GPU and native action checks and the remaining screen-reader usability scope.

## Controlled tab groups

Tab groups publish TabList, Tab and TabPanel roles, selected state, strip orientation,
and live header-to-panel `controls` and panel-to-header `labelled_by` references.
Hidden panels have no semantic nodes or references. AccessKit maps these properties
to its tab roles and relationships. Activation still uses source-window listeners,
and `.tab_stop(false)` preserves assistive focus and activation. See
[focus groups and controlled tabs](focus-and-tabs.md) for keyboard and lifetime
contracts and the native/automated checks.

## Virtual lists

Fixed-height virtual lists publish only mounted viewport/overscan rows. Their List
container has `set_size` for the complete item count; ListItem wrappers have a
zero-based `position_in_set`. AccessKit translates these to SizeOfSet on the
container and PositionInSet on each mounted item. Removed identities reject stale
assistive actions. Ordinary retained scroll containers still publish all children.

An unmounted row has no Focus or ScrollIntoView target. Scroll actions on the
viewport/scrollbar mount another range; applications can use `reveal_row` for a
known data index. Indexed assistive navigation to unmounted rows and focus pinning
are not implemented. An offscreen provider needs stable logical row identities,
an indexed action/materialization protocol, focus lifetime rules and a bounded
publication policy; mounted-row metadata alone does not supply those contracts.
Metadata/consumer validation does not establish complete
screen-reader usability for arbitrarily large lists.
