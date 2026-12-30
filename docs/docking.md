# Docking

A dock shows panels that the user can arrange: beside each other, as tabs, or in windows of their own. A panel keeps
its text, its focus and its scroll offset when it moves.

![A dock with three groups of panels](images/gallery-dock-light.png)

```rust
use rxui::{controls::*, *};

struct Panel {
    text: Value<String>,
}

impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_area(&self.text).fill();
    }
}

struct Workspace {
    dock: DockState,
}

impl Workspace {
    fn new(stored: Option<&str>) -> Self {
        let dock = DockState::new(DockNode::row(
            SplitPosition::Pixels(240.),
            DockNode::tabs(["files", "search"]),
            DockNode::tabs(["editor"]),
        ));
        let panel = || Entity::new(Panel { text: Value::default() });
        dock.add("files", DockPanel::new("Files", &panel()).icon(Icon::FOLDER).closable(false));
        dock.add("search", DockPanel::new("Search", &panel()));
        dock.add("editor", DockPanel::new("Editor", &panel()));
        if let Some(layout) = stored.and_then(|text| text.parse().ok()) {
            dock.set_layout(&layout);
        }
        Self { dock }
    }
    fn store(&self, layout: &DockLayout) {
        println!("{layout}"); // an application writes this line into a file
    }
}

impl View for Workspace {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.add(dock(&self.dock).on_commit(ui, |this, layout, _| this.store(&layout)))
            .fill_height();
    }
}
```

- **A panel has a name,** which layouts use, and a view.
- **`DockState` holds the panels and their places.** `open`, `close`, `move_panel`, `set_maximized`, `set_layout` and
  `reset` change them from code. A closed panel remembers its place.
- **A `DockLayout` is one line of text.** Names that the application does not know do no harm, and panels that the
  text does not name come to their default places.
- **`on_commit` runs after the user changed something.** It does not run when a window moves, so also store
  `dock.layout()` when the application ends.

Keep the state and panel registrations across builds. If a panel needs `ui.content`, create the
state and register the panels inside `ui.keep` with a stable workspace key. Rebuilding the state
on every layout pass can prevent the dock from settling.

## Restoring an older layout

When a saved layout predates a new panel, `set_layout` adds the panel in its default place.
If the old format lists only open panels, use `set_layout_hiding_missing` instead
(available in 0.3.0-rc.2). It records omitted default panels in `closed` and gives them
a place to reopen. A panel in a detached window already has a place and stays open unless
it was explicitly closed.

```rust
use rxui::controls::*;

let dock = DockState::new(DockNode::tabs(["files", "editor", "console"]));
let imported = DockLayout::from(DockNode::tabs(["editor"]));
dock.set_layout_hiding_missing(&imported);
let saved = dock.layout();
assert_eq!(saved.closed, ["files", "console"]);
assert_eq!(saved.to_string().parse(), Ok(saved));
```

For an application-specific format, convert stable panel names and selected tab indices to
`DockLayout` first. Keep unknown names for optional panels that may return. Save the entire
result of `dock.layout()`, including closed panels and windows. Future loads of that saved
layout can use `set_layout`.

## Panels

| Method of `DockPanel` | Meaning |
| --- | --- |
| `icon(..)`, `modified(&is_modified)` | What the tab shows. The title can be a `&Value` too |
| `closable(false)`, `movable(false)`, `detachable(false)` | What the user can do |
| `keep_hidden(false)` | Ends the content while another tab is selected. By default it stays |
| `window(\|options\| ..)` | The options of the window that opens for this panel |

A panel is built when it is visible for the first time.

### Inline panels

In 0.3.0-rc.2, `Content` implements `View`. An inline panel can use the workspace's
fields and listeners directly. Create the dock and register the panel once with `ui.keep`.
Put that call outside the part that switches pages so the editor keeps its selection and undo
history. Each panel already owns a `Movable`.

```rust
use rxui::{controls::*, *};

struct Notes {
    visible: Value<bool>,
    text: Value<String>,
}

impl View for Notes {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let state = ui.keep("notes", || {
            let state = DockState::new(DockNode::tabs(["editor"]));
            let editor = ui.content(|this, ui| {
                ui.text_input(&this.text).accessibility_label("Note");
            });
            state.add("editor", DockPanel::new("Editor", &Entity::new(editor)));
            state
        });
        ui.when(|this| this.visible.get(), move |_, ui| {
            ui.add(dock(&state)).fill();
        });
    }
}
```

`ui.content` runs again after each `cx.notify()` of the workspace, for every open panel. If the workspace changes
often, use [`ui.content_from`](state.md#content-for-a-part-of-a-view), which depends only on the fields that it names.

The content retains its owner. Storing this dock in `Notes` would create a reference cycle.
A dock with separate panel entities, as in the first example, can live in the workspace itself.

## Settings of the dock

| Method of `dock(&state)` | Meaning |
| --- | --- |
| `on_close(ui, \|this, name, cx\| ..)` | Asks the application before a panel closes. It then calls `state.close(name)`, or does nothing |
| `empty(content)` | What an empty dock shows |
| `min_size([200., 120.])` | The smallest size of a group including the tab strip |
| `divider_size(5.)` | Thickness of the divider in logical pixels. Defaults to one |
| `tab_height(32.)` | Height of the tab strip and its actions. Defaults to `theme::CONTROL_HEIGHT` |
| `tab_menu(\|name, menu\| ..)`, `tab_actions(\|name\| ..)` | More entries in the menu of a tab, and buttons in its strip |
| `tab_content(\|name\| ..)` | Custom controls for the active panel, between the overflow menu and action buttons |

`divider_size`, `tab_height` and `tab_content` are available in 0.3.0-rc.2.
These settings also apply to detached windows. A fractional split divides the space left
after subtracting the divider. The grab area extends three pixels past each side of the divider
without taking space from either panel.

For example, add a search field only while the editor is active.

```rust
use rxui::{controls::*, *};

fn workspace<V: View>(ui: &mut Ui<'_, V>, state: &DockState, query: Value<String>) {
    let search = ui.content(move |_, ui| {
        ui.text_input(&query).width(120.).accessibility_label("Find");
    });
    ui.add(dock(state).tab_content(move |name| (name == "editor").then(|| search.clone())));
}
```

Switching tabs unmounts the controls. Keep the query in the view so it survives a switch.
For a wide toolbar, put the controls in a horizontal scroll area and use
`fill_width_weight` to divide the available width with the tabs.

Everything that the pointer does, the keys and the menu of a tab do too. The documentation of
[`dock`](https://docs.rs/rxui/0.3.0-rc.2/rxui/controls/fn.dock.html) lists the keys.

## Windows

A tab that is dropped outside of all windows gets a window of its own. When the user closes it, its panels come home.
A [command](interaction.md#commands) that nothing in this window handles goes to the dock in the main window.

| | Drop outside | The place in a stored layout |
| --- | --- | --- |
| macOS, X11 | Opens a window at the pointer | Yes |
| Wayland | Opens a window where the desktop wants | Only the size |
| Browsers | Nothing happens | The panels come home |

`ui.movable(&movable)` is the part below the dock. It shows a view that can move between places without losing its
state, for example into a full-screen window.
