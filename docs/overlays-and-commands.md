# Viewport overlays and typed commands

Open state and command availability belong to the application. RXUI supplies
placement, input defaults, focus, painting and portable/native semantics. The
standalone [desktop_window example](../crates/rxui/examples/desktop_window.rs)
combines anchored menus, dock-header context requests, confirmation dialogs,
window shortcuts and an application fallback:

```sh
cargo run -p rxui --example desktop_window --features native --locked
```

## Typed actions and scoped routing

Implement the `Command` marker for each action type. `cx.command(value, callback)`
creates an owned `CommandAction<C>` bound weakly to the current component/mount.
Payloads do not need Clone or Default. A callback receives current mutable owner
state and its ordinary context, using the same access/disposal rules as listeners.

```rust
use rxui::prelude::*;
struct Increment;
impl Command for Increment {}
struct Counter { value: usize }
impl View for Counter {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let increment = cx.command(Increment, |s, _, _| s.value += 1)
            .label("Increment")
            .enabled(self.value < 100);
        column()
            .on_command(increment.clone())
            .child(increment.button())
            .child(menu_button(cx, button("More"), || Menu::new("More").item(&increment)))
    }
}
```

```rust
cx.set_keymap(Keymap::new().bind::<Increment>(Shortcut::primary("k")));
```

`Element::on_command(action)` installs the action in that element's scope.
`Ui::dispatch_command::<C>` resolution walks from the focused element
through its logical ancestors, ending with the window root, then application
registrations. Each matching action uses its bound payload. A missing/disposed
binding falls through; the nearest disabled binding shadows outer matches.
Duplicate command types within one scope produce `UiError::AmbiguousCommand`. Separate nested scopes can deliberately override them.

`action.button()` and a menu's `.item(&action)` explicitly target that action instance;
they do not redirect according to incidental focus. Both share its caption,
availability and weak callback. `.checked(bool)` and `.radio(bool)` give the
action a mark that its menu items show. `action.invoke(cx)` provides explicit invocation
inside an update scope and returns Handled, Disabled or Unhandled. It is useful
for completions/application actions that already have an explicit target.

Description properties are snapshots. Reevaluate a view to change its caption or
enabled state. Availability is not a substitute for application checks
inside callbacks, such as checking that a document still exists.

Routed key listeners run first and may prevent defaults. Commands run before tab,
range and host editing/activation defaults. Only key-down invokes commands.
Native repeat is suppressed by default; `.repeat(true)` enables it. Matching
repeat events are consumed without an invocation when repeat is off.

Inside a modal, background and application bindings are suspended by default.
`.allow_in_modal(true)` explicitly enables an outer/global action such as Help or
Quit. Disabled matching actions still shadow outer bindings.

## Key bindings

A `Keymap` binds shortcuts to command types for the whole application. Actions carry
no keys of their own, so one value describes every binding and replacing it rebinds
keys at run time:

```rust
let keymap = Keymap::new()
    .bind::<Save>(Shortcut::primary("s"))
    .bind::<SaveAll>(Shortcut::primary("k").then(Shortcut::primary("s")))
    .bind_in::<Clear>("terminal", Shortcut::primary("k"));
cx.set_keymap(keymap);

// Later, from a settings view:
let keymap = cx.keymap().unbind(CommandId::of::<Save>()).bind::<Save>(chosen);
cx.set_keymap(keymap);
```

`set_keymap` evaluates every view again, so menus and key caps follow. Use
`Keymap::with(KeyBinding { shortcut, command, context })` for bindings built from a
settings file, and `cx.keymap().shortcut(CommandId::of::<Save>())` to show one.
A shortcut has one command per context. Binding it again replaces that command.

Chords match modifiers exactly; character keys compare ASCII case-insensitively.
`Shortcut::new(KeyboardKey, Modifiers)` supports named keys, and
`Shortcut::primary("k").shift()`/`.alt()` build common character chords. Primary
means Command on macOS and Control elsewhere. These are logical keys, not physical
scancodes or IME text insertion. `.then(next)` makes a sequence, and `.shift()` and
`.alt()` change its last chord.

### Contexts and precedence

`Element::key_context("terminal")` names a subtree. `bind_in` bindings apply only
while focus is inside a context of that name. With no focus, only the root's own
context applies. A binding also needs a live handler for its command, either in the
focus route or registered by the application. Bindings without one are skipped.

A binding applies at its context or at its command's handler, whichever is nearer to
focus. When several bindings match the same keys:

1. The one that applies nearest to focus wins.
2. At the same element, a context binding wins over one without a context.
3. If still equal, a longer sequence wins over its own prefix.

A disabled command keeps its place, so its key does nothing instead of running an
outer command. In the example, Primary+K clears a focused terminal at once and starts
the sequence elsewhere. Contexts behind an open modal do not apply.

### Pending sequences

A chord that starts a sequence is consumed, and the next key continues it. Bare
modifier keys and repeats of the held key do not count as the next key.

| Event | Result |
| --- | --- |
| The next key matches | The command runs, or the sequence waits for a further chord. |
| The next key does not match | The sequence ends and the key is consumed, Escape included. |
| No key for 5 seconds | The sequence ends. |
| The keys so far are bound too | That command runs after 1 second, or before a next key that does not match. That key then counts on its own. |
| Focus moves, the pointer is pressed or the window deactivates | The sequence ends and nothing runs. |
| A key listener calls `prevent_default()` | The sequence ends and nothing runs. |

Timeouts need a frame clock. A host that never calls `Runtime::begin_frame` has none.
`Runtime::next_wakeup` and `Ui::next_wakeup` include the deadline.

`Element::on_key_sequence` reports the chords pressed so far, to elements around the
focus, and `None` when the sequence ends:

```rust
column()
    .on_key_sequence(cx.listener(|s, e: &KeySequenceEvent, _| s.pending = e.pending.clone()))
    .children(self.pending.clone().map(kbd))
```

### Text input and native menus

In an editable text input or text input client, a character or Space without Control,
Alt or Command types. It starts a binding only when the focused element itself is
the binding's `key_context`, as a modal editor needs. Later chords of a sequence
never type. While an input method composes, keys without those modifiers belong to
it, and starting a composition ends a pending sequence.

Native menu entries take their accelerator from the keymap. An accelerator is
installed only for a single chord that would run that entry's command from the
current focus. Sequences have no accelerator but still run from the keyboard. While
a sequence is pending, all accelerators are removed so the menu cannot take
its next key. The host's standard Copy, Close and similar keys are fixed; a binding for
the same keys wins over them, but `Keymap` cannot move the host's own handling to
other keys.

## Application registration and source windows

`AppContext::command(value, callback)` creates an application action whose callback
receives `&C` and `&mut AppContext`. It checks runtime identity. Use weak entity
captures when the action should not retain documents or views.

`cx.register_command(&action)` returns a cloneable `CommandRegistration`. Keep it
alive; the runtime holds only a weak registration and dropping its last clone
unregisters it. Later registrations take precedence over earlier ones. Scoped
window actions precede all application registrations. `registration.replace`
refreshes its snapshot inside a context belonging to the registration's runtime.
Buttons referencing an older action retain that description until reevaluated.

UI dispatch supplies the source window's root mount for application callbacks;
component callbacks use their own bound source mount. Shared entities therefore
retain independent window focus/scroll destinations. Headless hosts can dispatch
through a prepared `Ui`; none of this requires a native window or GPU.

## Controlled popovers and dialogs

Bind `AnchorHandle::new()` with `.anchor_handle(handle.clone())` on any element.
`popover(handle, content)` follows its window-local border bounds.
`popover([x, y], content)` uses a logical point, suitable for context menus.
`popover(OverlayAnchor::Area(handle, bounds), content)` follows a rectangle inside an
element, in logical units from its border-box origin, such as the token at an
editor's caret. It is unavailable while that rectangle is scrolled out of view.
[Hover cards](controls.md#hover-cards) are popovers that open and close by themselves.
`modal(content)` centers a dialog in the viewport. Mount overlays conditionally
while open and give them stable keys:

```rust
use rxui::prelude::*;
struct Page { anchor: AnchorHandle, open: bool }
impl View for Page {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut root = column().child(button("Actions")
            .anchor_handle(self.anchor.clone())
            .on_click(cx.listener(|s, _, _| s.open = true)));
        if self.open {
            root = root.child(popover(self.anchor.clone(), label("Actions"))
                .key("actions")
                .width(240.)
                .placement(PopoverPlacement::BottomStart)
                .on_dismiss(cx.listener(|s, _: &DismissEvent, _| s.open = false)));
        }
        root
    }
}
```

Popovers prefer BottomStart, with a 4-unit gap and 8-unit viewport margin.
BottomEnd, TopStart, TopEnd, RightStart and LeftStart are supported. Placement flips
along its main axis if the opposite side fits, then clamps to the viewport.
Requested surface width/height are bounded against viewport space; oversized
content scrolls vertically within the clipped surface. Application content can
provide explicit scroll areas/bars for both axes. Spacing/point coordinates must
be finite; gaps/margins must be nonnegative. Duplicate anchor bindings within one
Ui are diagnosed. `Ui::anchor_bounds` exposes current visible anchor geometry to
custom hosts; it neither subscribes nor resolves another window's placement.

An element anchor that is removed, hidden, inert or completely clipped suppresses
its overlay and proposes AnchorUnavailable once until the anchor recovers.
Scrolling updates anchor placement without rerunning Taffy layout or evaluating
the owner. Such unavailability contributes to `needs_prepare` so the application
receives the proposal at preparation. Point anchors are independent of elements.
An overlay cannot anchor to a descendant of itself.

`DismissEvent` proposes Escape, OutsidePointer or AnchorUnavailable, and from a
[menu popover](#menus) also Selected. The listener
owns open state and may reject the proposal. Escape/outside presses still stay
within the overlay when no listener is supplied. Outside presses are consumed,
including the associated release, rather than clicking a control behind the
closing overlay. Routed prevention can override these defaults. Captured gestures
receive Escape cancellation before a subsequent Escape dismisses the overlay.

`.passive()` leaves the window behind a popover interactive. A press outside the
surface then goes to what is under it and proposes no dismissal; Escape still does.
Combine it with `.autofocus(false)` for a completion list that opens while the user
types. `.surface(|surface| ...)` changes the element that holds the content, for example
to give it the ListBox role or a listener.

## Reading where an element is

`handle.bounds(cx)` tells a view or listener where the element with that `AnchorHandle`
is, for drawing in relation to it: an insertion line while dragging, a connector between
two nodes, or a spotlight in a guided tour.

```rust
struct Spotlight { target: AnchorHandle }
impl View for Spotlight {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        // Fills the window, so window coordinates are its own.
        let frame = self.target.bounds(cx).map(|b| {
            column()
                .absolute()
                .left(b.visible.x)
                .top(b.visible.y)
                .size(b.visible.width, b.visible.height)
                .border(2., ThemeColor::Accent)
        });
        stack().fill_width().fill_height().children(frame)
    }
}
```

`full` is the whole border box and `visible` the part that no scroll area hides, both in
logical window coordinates. If the reading view is not at the window's origin, give its
root an anchor as well and subtract that position. There are no bounds before the first
layout, or while the element is removed, hidden, inert or scrolled out of view.

The view is evaluated again when the bounds change, in the same frame. That includes every
scroll step, so read them in a small view of its own. The result must not move the element,
or preparation fails with `UiError::UnstableControlLayout`. Popovers and hover cards follow
their anchor without an evaluation. Prefer them for menus and help.

### A spotlight that lets clicks through

To dim the whole window, put the spotlight in a passive popover. The surface of a popover
takes the focus, which also makes it a pointer target. Turn that off, or it stops every
click:

```rust
popover(OverlayAnchor::Point([0.; 2]), shade)
    .passive()
    .autofocus(false)
    .gap(0.)
    .viewport_margin(0.)
    // The raised card of a popover would hide the page.
    .surface(|s| {
        s.padding(0.)
            .border(0., ThemeColor::Border)
            .radius(0.)
            .background([0.; 4])
            .shadow(BoxShadow::new([0.; 4]))
    })
    .surface(|s| s.focusable(false))
```

`shade` has the size of `cx.window_size()`. Its buttons work, and clicks beside them reach
the page. The wheel still stops at the overlay. If the overlay has no controls, add
`.pointer_events(PointerEvents::None)` to the surface, and the wheel reaches the page too.

## Focus and modal boundaries

Opening acquires the first eligible surface descendant, with the surface itself
as a fallback. Popovers can opt out with `.autofocus(false)`; modal dialogs always
acquire focus. Tab traversal cycles within the surface. Closing restores a live,
eligible previous focus destination, falling back to a focusable element anchor
when activation supplied no focused opener. Explicit queued focus requests take precedence.
Nested dialogs restore their parent dialog, and a menu-to-dialog handoff retains
the original opener for restoration after the dialog closes. Removed or disabled
openers do not receive focus.

The innermost visible modal blocks background pointer, wheel, keyboard focus,
programmatic focus and assistive actions. Background painting continues beneath
the scrim, which has the theme's [Scrim](styling.md) color. Background nodes are excluded from actionable semantic output while
structural ancestors remain available to connect the tree. Nonmodal popovers
consume outside pointer presses but do not disable background programmatic or
assistive focus. State remains application-owned: sharing a view entity also
shares its open state. Use separate per-window view entities referring to shared
document entities when menus/dialogs should be independent.

## Menus

A `Menu` is a titled list of items, and one description serves every place a menu
can appear:

| Surface | Builder |
| --- | --- |
| Bar in the window | `menu_bar(cx, MenuBar)` |
| Native bar on macOS and Windows | [`Application::menu_bar(MenuBar)`](native-menus.md) |
| Below a button | `menu_button(cx, button, \|\| menu)` |
| Secondary press, Shift+F10 or Menu key | `context_menu(cx, target, \|\| menu)` |
| Open state owned by the application | `menu_popover(cx, anchor, menu)` |

```rust
menu_button(cx, button("Chart"), || {
    Menu::new("Chart")
        .item(MenuItem::from(&rename).icon(Icon::PENCIL))
        .submenu(Menu::new("Move to").items(self.pages.iter().enumerate().map(|(i, page)| {
            MenuItem::new(page).on_click(cx.listener(move |s, _, _| s.move_to(i)))
        })))
        .separator()
        .item(MenuItem::new("Grid").checked(self.grid)
            .on_click(cx.listener(|s, _, _| s.grid = !s.grid)))
        .section("Scale")
        .item(MenuItem::new("Linear").radio(!self.log).on_click(linear))
        .item(MenuItem::new("Logarithmic").radio(self.log).on_click(logarithmic))
        .separator()
        .item(MenuItem::from(&delete).icon(Icon::TRASH).danger())
})
```

There are three kinds of item:

- `.command::<C>("Fallback")`, or `MenuItem::command::<C>(..)`, runs the action that
  handles `C` where the focus was before the menu opened. That action supplies the
  caption, availability, mark and shortcut, and changes to it show while the menu is
  open. Without a handler the item shows its fallback caption, disabled. The native
  host adds the [standard commands](native-menus.md#shortcuts-and-editing) such as
  Copy, so an Edit menu needs no code.
- `.item(&action)` runs that `CommandAction`, wherever the focus is.
- `MenuItem::new("Caption").on_click(listener)` runs a listener.

`MenuItem` also has `.icon(..)`, `.enabled(..)`, `.checked(..)`, `.radio(..)`,
`.shortcut(..)` and `.danger()`. A mark takes the icon's place, and when any item has
either, all captions align past them. A command's first shortcut in the [keymap](#key-bindings)
trails its caption as a [key cap](controls.md#key-caps) and is published as the item's
keyboard shortcut. `.shortcut(..)` is only a label, shown when the keymap has none. Separators that separate nothing are left out, and a submenu without items
is disabled, so a description can add groups conditionally.

`menu_button` and `context_menu` keep their own open state and call their closure
only while the menu is open. A closed menu costs nothing, and an open one requests no
frames at rest. The menu closes before its item runs. `menu_popover` is for open
state that is application data, such as a dock header's request below: include it
while it is open, and close it in `.on_dismiss(..)`, which also receives
`DismissReason::Selected` before a chosen item runs.

Keys:

| Key | Effect |
| --- | --- |
| Enter, Space, Down on a menu button | Opens it with the first item highlighted |
| Up, Down | Previous or next item that can be chosen, wrapping |
| Home, End | First or last item |
| Letters | Next item that starts with what was typed within a second |
| Right | Opens the submenu; otherwise the bar's next menu |
| Left | Closes the submenu; otherwise the bar's previous menu |
| Enter, Space | Opens the submenu or chooses the item |
| Escape | Closes one menu |
| F10, or Alt pressed and released alone | Opens or closes the menu bar |

A [key binding](#key-bindings) on F10, Shift+F10, the Menu key or a menu button's keys
wins, and none of these keys opens a menu while a key sequence is pending. Alt alone
cannot be bound.

Alt does not open the bar on macOS, where Option types characters. Other keys do not
reach what is behind an open menu, but chords with Control, Alt or Command do.

A press on a bar title opens its menu, and moving over another title switches to that
one. Items highlight under the pointer and submenus open at once. While the pointer
heads for an open submenu, crossing other items does not close it; resting on one for
300 ms does. Submenus open at the right, or at the left without room, and a menu
taller than the window scrolls.

The menu takes focus and returns it when it closes. The menu bar itself is never
focused and is not a Tab stop. Losing the window's focus closes a menu. A context
menu's commands resolve from its target outward, or from the focused element when
that is inside the target. Nested targets each get their own menu, and the innermost
wins.

The bar, menus and items publish MenuBar, Menu, MenuItem, MenuItemCheckBox and
MenuItemRadio roles with their checked, expanded and disabled state. The highlighted
item is the menu's active descendant.

Limits: menus have no mnemonics, and a secondary press-drag-release does not choose.

### Dock headers

`Dock::on_context_menu` supplies a `DockContextEvent` with group, panel and logical
position. Secondary presses on actual dock headers, Shift+F10 and ContextMenu keys
request a menu without changing selection or beginning a drag. Close controls and
nested ordinary tabs retain their own behavior. Applications show a
`menu_popover(cx, event.position, ..)` and validate any deferred/stale panel operation through checked `DockTree` edits.

## Rendering and accessibility

An overlay retains its logical parent, component mount, inherited theme and event
route. Its independent Taffy root does not consume parent layout space. Its viewport
paint layer escapes ancestor clipping and group opacity; local/content opacity
still uses ordinary isolated composition. Normal popovers paint above ordinary
content regardless of sibling z. Modal scopes and their child portals paint above
unrelated popovers. Geometry/hit testing use the same order and viewport clipping.
No extra framebuffer/pass is needed for ordinary opaque overlays.

Opening and closing fade (popovers also slide) over the theme's motion durations;
`Overlay::transition(Transition::None)` snaps. Focus, semantics, dismissal and modal
blocking change immediately in both directions. A closed overlay's subtree is
removed as before, and only a paint-only snapshot fades out through an isolated
layer. See [the animation contract](animation.md).

`ElementInfo::viewport_overlay` marks the boundary for custom painters. Keep
logical ownership distinct from visual parentage when implementing composition.
`SemanticNode::viewport_overlay` marks native adapter boundaries: AccessKit attaches
these to the window root and publishes the surface's positioned transform. Dialog,
menu bar, menu and menu item roles, marks and modal state are published. Custom hosts still honor
`Ui::key`'s default_prevented before text/control defaults and apply queued focus
commands during preparation.

Headless tests cover routing/availability, registration disposal/runtime checks,
modifier/repeat/prevention, placement/focus/cancellation, nested dialogs, anchor
scrolling and context requests. Menu tests cover lazy building, marks, shortcuts
and captions, keys through submenus and type-ahead, the bar with keys, F10, Alt and
the pointer, live command state and dispatch for the former focus, context menu
placement and scope, dismissal reasons, the diagonal path into a submenu, window
edges, assistive actions, roles and idle frames. An AccessKit consumer validates lifted coordinates
and modal trees. A native GPU readback checks clipping/z/opacity escape, backdrop
pixels, 4x MSAA, 2x DPI and caller viewport/scissor preservation. Native macOS
computer-use checks exercise menus, keyboard activation, context-targeted closing,
window/application shortcuts and modal input/focus. Temporary probe windows use
normal attributes with background creation and are closed afterward. These are
functional checks, not frame-pacing measurements or full screen-reader certification.

Native menu bars use the same [menu description](#menus), typed actions and scopes. See
[native menus and desktop requests](native-menus.md) for the optional Muda adapter,
command queries, standard editing and vetoable Close/Quit.

`Element::raw_keyboard(true)` suppresses shortcut defaults throughout its focused
subtree, including registered application shortcuts. Root key capture listeners
can also prevent individual keys. The native standard desktop table is separately
configurable with `WindowOptions::standard_shortcuts(false)` (custom hosts use
`WindowInput::set_standard_shortcuts`). Explicit command invocation and menu
selection keep their existing behavior. See [raw keyboard input](interaction.md#raw-keyboard-input-and-deactivation).
