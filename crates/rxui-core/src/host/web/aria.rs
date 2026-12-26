//! What a node of the tree for assistive technology is in HTML and ARIA. Nothing here needs a
//! browser, so other systems test it. [`super::mirror`] applies the result to the page.
use accesskit::{Action, Live, Node, NodeId, Orientation, Role, SortDirection, Toggled};

/// What a node takes from the nodes around it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Context {
    /// How many units of the parent are one CSS pixel.
    unit: f64,
    /// Width and height of all that the parent scrolls, if this node holds that.
    extent: Option<[f64; 2]>,
    /// Number of items of the collection. ARIA has it on each item, AccessKit on the container.
    set_size: Option<usize>,
    /// Inside a table with a selection, whose cells have another role.
    grid: bool,
    /// Rows above the first data row. ARIA counts them, RXUI does not.
    header_rows: usize,
    /// Inside a control whose name says what its content shows.
    named: bool,
}
impl Context {
    /// Of the window, whose place is in device pixels.
    pub fn window(scale: f64) -> Self {
        Self {
            unit: scale,
            extent: None,
            set_size: None,
            grid: false,
            header_rows: 0,
            named: false,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    Node(NodeId),
}
/// One element of the mirror.
#[derive(Clone, Debug, PartialEq)]
pub struct Description {
    /// Value of an `<input type="range">`, which assistive technology can adjust. Other
    /// elements are a `<div>`.
    pub range: Option<String>,
    pub attributes: Vec<(&'static str, String)>,
    /// Left, top, width and height in CSS pixels, relative to the parent.
    pub place: [f64; 4],
    /// How much larger the content is shown.
    pub zoom: f64,
    /// How far it is scrolled, if it can do that.
    pub scroll: Option<[f64; 2]>,
    pub content: Vec<Content>,
    /// For the nodes in `content`.
    pub inner: Context,
}
impl Default for Description {
    /// An element without anything, as the page makes it.
    fn default() -> Self {
        Self {
            range: None,
            attributes: Vec::new(),
            place: [0.; 4],
            zoom: 1.,
            scroll: None,
            content: Vec::new(),
            inner: Context::window(1.),
        }
    }
}
impl Description {
    #[cfg(test)]
    pub fn attribute(&self, name: &str) -> Option<&str> {
        let mut all = self.attributes.iter();
        all.find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

/// The nodes that a parent and its children know of each other.
struct Around {
    /// A field for a number. AccessKit has it as a text input.
    is_number: bool,
    is_header: bool,
}
fn role(node: &Node, context: Context, around: &Around) -> Option<&'static str> {
    Some(match node.role() {
        Role::Dialog => "dialog",
        Role::Menu => "menu",
        Role::MenuBar => "menubar",
        // The core has one role for all entries.
        Role::MenuItem if node.toggled().is_some() => "menuitemcheckbox",
        Role::MenuItem => "menuitem",
        Role::MenuItemCheckBox => "menuitemcheckbox",
        Role::MenuItemRadio => "menuitemradio",
        Role::Group => "group",
        Role::Form => "form",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::Heading => "heading",
        // Without a name there is nothing to say about an image.
        Role::Image | Role::Video => named(node).then_some("img")?,
        // Its items are inside.
        Role::Canvas => "group",
        Role::Link => "link",
        Role::Button => "button",
        Role::TextInput if around.is_number => "spinbutton",
        Role::TextInput | Role::MultilineTextInput | Role::PasswordInput => "textbox",
        Role::TabList => "tablist",
        Role::Tab => "tab",
        Role::TabPanel => "tabpanel",
        Role::ScrollBar => "scrollbar",
        Role::Splitter => "separator",
        Role::CheckBox => "checkbox",
        Role::RadioButton => "radio",
        Role::RadioGroup => "radiogroup",
        Role::Toolbar => "toolbar",
        Role::Switch => "switch",
        Role::Slider => "slider",
        Role::SpinButton => "spinbutton",
        Role::Status => "status",
        Role::Alert => "alert",
        Role::ProgressIndicator => "progressbar",
        Role::ComboBox | Role::EditableComboBox => "combobox",
        Role::ListBox => "listbox",
        Role::ListBoxOption => "option",
        Role::Tree => "tree",
        Role::TreeItem => "treeitem",
        Role::Table if selectable_table(node) => "grid",
        Role::Table => "table",
        Role::Row => "row",
        Role::Cell if context.grid => "gridcell",
        Role::Cell => "cell",
        Role::ColumnHeader => "columnheader",
        Role::GenericContainer if around.is_header => "row",
        // An element without a role cannot have a name.
        Role::GenericContainer | Role::ScrollView => named(node).then_some("group")?,
        _ => return None,
    })
}
fn named(node: &Node) -> bool {
    node.label().is_some_and(|l| !l.is_empty()) || !node.labelled_by().is_empty()
}
/// The row with the headers of a table. They are apart from the rows, so that they do not scroll
/// with them. Both are in the element that names the table.
fn header_of<'a>(table: &Node, nodes: &impl Fn(NodeId) -> Option<&'a Node>) -> Option<NodeId> {
    fn find<'a>(id: NodeId, nodes: &impl Fn(NodeId) -> Option<&'a Node>) -> Option<NodeId> {
        let node = nodes(id)?;
        if is_header(node, nodes) {
            return Some(id);
        }
        let mut inside = node.children().iter();
        (node.role() == Role::GenericContainer)
            .then(|| inside.find_map(|id| find(*id, nodes)))
            .flatten()
    }
    let around = nodes(*table.labelled_by().first()?)?;
    around.children().iter().find_map(|id| find(*id, nodes))
}
fn is_header<'a>(node: &Node, nodes: &impl Fn(NodeId) -> Option<&'a Node>) -> bool {
    let is_head = |id: &NodeId| nodes(*id).is_some_and(|n| n.role() == Role::ColumnHeader);
    node.role() == Role::GenericContainer && node.children().iter().any(is_head)
}
fn is_inside<'a>(id: NodeId, node: &Node, nodes: &impl Fn(NodeId) -> Option<&'a Node>) -> bool {
    let mut children = node.children().iter();
    children.any(|c| *c == id || nodes(*c).is_some_and(|node| is_inside(id, node, nodes)))
}
/// Only a `grid` can have selected rows and the focus.
fn selectable_table(node: &Node) -> bool {
    node.is_multiselectable() || node.supports_action(Action::Focus)
}
/// A number without the digits that `f32` values gain as `f64`.
fn number(value: f64) -> String {
    (value as f32).to_string()
}
/// ARIA's form of a shortcut label such as `⇧⌘P` or `Ctrl+Shift+P`. None for a sequence of key
/// presses, which ARIA cannot express.
fn key_shortcut(label: &str) -> Option<String> {
    if label.contains(' ') {
        return None;
    }
    let mut keys = String::new();
    for c in label.chars() {
        keys.push_str(match c {
            '⌃' => "Control+",
            '⌥' => "Alt+",
            '⇧' => "Shift+",
            '⌘' => "Meta+",
            '⎋' => "Escape",
            '↩' => "Enter",
            '⇥' => "Tab",
            '⌫' => "Backspace",
            '⌦' => "Delete",
            '←' => "ArrowLeft",
            '→' => "ArrowRight",
            '↑' => "ArrowUp",
            '↓' => "ArrowDown",
            c => {
                keys.push(c);
                continue;
            }
        });
    }
    let word = |key: &str| {
        match key {
            "Ctrl" => "Control",
            "Super" => "Meta",
            "Esc" => "Escape",
            "Del" => "Delete",
            "Left" => "ArrowLeft",
            "Right" => "ArrowRight",
            "Up" => "ArrowUp",
            "Down" => "ArrowDown",
            key => key,
        }
        .to_owned()
    };
    Some(keys.split('+').map(word).collect::<Vec<_>>().join("+"))
}
/// The value, also where AccessKit has it in text runs.
fn value<'a>(node: &Node, nodes: &impl Fn(NodeId) -> Option<&'a Node>) -> Option<String> {
    let text = match node.value() {
        Some(value) => value.to_owned(),
        None => {
            let runs = node.children().iter().filter_map(|id| nodes(*id));
            let mut runs = runs.filter(|n| n.role() == Role::TextRun).peekable();
            runs.peek()?;
            runs.filter_map(Node::value).collect()
        }
    };
    // RXUI publishes a mask. This holds even if an application gives the role to plain text.
    Some(if node.role() == Role::PasswordInput {
        text.chars().map(|_| '•').collect()
    } else {
        text
    })
}
/// Whether the content of a node is text, which its value has as a whole.
fn holds_text(role: Role) -> bool {
    matches!(
        role,
        Role::Label
            | Role::Heading
            | Role::Link
            | Role::Status
            | Role::Alert
            | Role::ListItem
            | Role::Cell
            | Role::ColumnHeader
            | Role::GenericContainer
    )
}
/// Puts links at their text, so a sentence is read in order.
fn with_links<'a>(
    text: String,
    links: Vec<NodeId>,
    nodes: &impl Fn(NodeId) -> Option<&'a Node>,
) -> Vec<Content> {
    let (mut content, mut rest) = (Vec::new(), text.as_str());
    for id in links {
        if let Some(name) = nodes(id).and_then(Node::label)
            && let Some(at) = rest.find(name)
        {
            if at > 0 {
                content.push(Content::Text(rest[..at].to_owned()));
            }
            rest = &rest[at + name.len()..];
        }
        content.push(Content::Node(id));
    }
    if !rest.is_empty() {
        content.push(Content::Text(rest.to_owned()));
    }
    content
}

/// Describes one node. `nodes` finds the published nodes, and `name` makes the `id` attribute
/// of a node's element.
pub fn describe<'a>(
    id: NodeId,
    node: &Node,
    context: Context,
    nodes: &impl Fn(NodeId) -> Option<&'a Node>,
    name: &impl Fn(NodeId) -> String,
) -> Description {
    use Role as R;
    let kind = node.role();
    let focusable = node.supports_action(Action::Focus) || node.supports_action(Action::Click);
    let silent = context.named && !focusable;
    let around = Around {
        is_number: node.numeric_value().is_some(),
        is_header: is_header(node, nodes),
    };
    let header = (kind == R::Table).then(|| header_of(node, nodes)).flatten();
    let role = role(node, context, &around).filter(|_| !silent);
    let children: Vec<_> = (node.children().iter().copied())
        .filter(|id| nodes(*id).is_some_and(|n| n.role() != R::TextRun))
        .collect();
    let finite = |value: Option<f64>| value.filter(|v| v.is_finite());
    let numeric = finite(node.numeric_value());
    let limits = finite(node.min_numeric_value()).zip(finite(node.max_numeric_value()));
    let range = numeric.filter(|_| kind == R::Slider && limits.is_some() && !silent);

    let mut attributes = Vec::new();
    let mut set = |name, value: String| attributes.push((name, value));
    let mut label = node.label().filter(|l| !l.is_empty() && !silent);
    let mut value = value(node, nodes).filter(|_| !silent);

    // The table of the ready-made controls says its order as a value.
    let sort = match (kind, value.as_deref()) {
        (R::ColumnHeader, Some("ascending")) => Some(SortDirection::Ascending),
        (R::ColumnHeader, Some("descending")) => Some(SortDirection::Descending),
        _ => node.sort_direction(),
    };
    if sort.is_some() {
        value = None;
    }
    // A named control does not repeat its text, but `aria-labelledby` can still read it here.
    let hidden = silent && holds_text(kind) && children.is_empty();
    if hidden {
        (label, value) = (node.label(), self::value(node, nodes));
    }
    let is_link = |id: &NodeId| nodes(*id).is_some_and(|n| n.role() == R::Link);
    let linked = !children.is_empty() && children.iter().all(is_link);

    let content = match kind {
        // An input has no content.
        _ if range.is_some() => Vec::new(),
        _ if linked && holds_text(kind) => {
            // A heading has its text as a name.
            let text = value.take().or(label.map(str::to_owned));
            label = None;
            with_links(text.unwrap_or_default(), children, nodes)
        }
        // The value is what the content shows.
        R::ComboBox | R::EditableComboBox if value.as_ref().is_some_and(|v| !v.is_empty()) => {
            value.take().into_iter().map(Content::Text).collect()
        }
        R::TextInput | R::MultilineTextInput | R::PasswordInput | R::SpinButton => {
            let text = value.take().filter(|v| !v.is_empty());
            let text = text.into_iter().map(Content::Text);
            text.chain(children.into_iter().map(Content::Node))
                .collect()
        }
        // Text rather than a name: only text can be read in parts, and only a change of text is
        // announced in a live region.
        _ if holds_text(kind) && children.is_empty() => {
            let value = value.take();
            let text = label.take().map(str::to_owned).or(value);
            let text = text.filter(|t| !t.is_empty());
            text.into_iter().map(Content::Text).collect()
        }
        _ => children.into_iter().map(Content::Node).collect(),
    };

    if let Some(role) = role
        && range.is_none()
    {
        set("role", role.into());
    }
    if focusable || range.is_some() {
        // Assistive technology may focus it, and Tab does not.
        set("tabindex", "-1".into());
    }
    if let Some(label) = label {
        set("aria-label", label.into());
    } else if !silent {
        // Everybody reads the content of a row, so these need no name from it.
        // A combobox shows its value instead of its content.
        let reads_content = matches!(
            kind,
            R::ListItem | R::Row | R::Cell | R::ComboBox | R::EditableComboBox
        );
        let names = node.labelled_by().iter();
        let names = names.filter(|id| !reads_content || !is_inside(**id, node, nodes));
        let names: Vec<_> = names.map(|id| name(*id)).collect();
        if !names.is_empty() {
            set("aria-labelledby", names.join(" "));
        }
    }
    let mut help: Vec<&str> = Vec::new();
    if numeric.is_some() {
        if let Some(value) = &value {
            set("aria-valuetext", value.clone());
        }
    } else {
        // ARIA has no place for the value of, say, a button.
        help.extend(value.as_deref());
    }
    if !silent {
        // A tooltip can only repeat the name.
        help.extend(
            node.description()
                .filter(|text| node.label() != Some(*text)),
        );
        if let Some(shortcut) = node.keyboard_shortcut() {
            match key_shortcut(shortcut) {
                Some(keys) => set("aria-keyshortcuts", keys),
                None => help.push(shortcut),
            }
        }
    }
    help.retain(|h| !h.is_empty());
    if !help.is_empty() {
        set("aria-description", help.join(", "));
    }
    if let Some(live) = node.live() {
        let live = match live {
            Live::Assertive => "assertive",
            Live::Polite => "polite",
            Live::Off => "off",
        };
        set("aria-live", live.into());
        if node.is_live_atomic() {
            set("aria-atomic", "true".into());
        }
    }
    if hidden || node.is_hidden() {
        set("aria-hidden", "true".into());
    }
    let (place, zoom, scroll) = place(node, context);
    let inner = Context {
        // Only the window itself is in other units than its content.
        unit: match kind {
            R::Window => context.unit,
            _ => 1.,
        },
        extent: scroll.map(|_| {
            let more = [node.scroll_x_max(), node.scroll_y_max()].map(|v| v.unwrap_or(0.));
            [place[2] + more[0], place[3] + more[1]]
        }),
        ..context
    };
    if silent {
        return Description {
            attributes,
            place,
            zoom,
            scroll,
            content,
            inner,
            range: None,
        };
    }

    let checkable = matches!(
        kind,
        R::CheckBox | R::RadioButton | R::Switch | R::MenuItemCheckBox | R::MenuItemRadio
    ) || kind == R::MenuItem && node.toggled().is_some();
    match node.toggled() {
        Some(toggled) => {
            let mixed = !matches!(kind, R::RadioButton | R::Switch | R::MenuItemRadio);
            let state = match toggled {
                Toggled::True => "true",
                Toggled::Mixed if mixed => "mixed",
                _ => "false",
            };
            if checkable || matches!(kind, R::ListBoxOption | R::TreeItem) {
                set("aria-checked", state.into());
            } else if kind == R::Button {
                set("aria-pressed", state.into());
            }
        }
        None if checkable => set("aria-checked", "false".into()),
        None => {}
    }
    if let Some(selected) = node.is_selected() {
        if matches!(
            kind,
            R::ListBoxOption | R::Tab | R::TreeItem | R::ColumnHeader
        ) || context.grid && matches!(kind, R::Row | R::Cell)
        {
            set("aria-selected", selected.to_string());
        } else if selected {
            set("aria-current", "true".into());
        }
    }
    match node.is_expanded() {
        Some(expanded) => set("aria-expanded", expanded.to_string()),
        None if matches!(kind, R::ComboBox | R::EditableComboBox) => {
            set("aria-expanded", "false".into())
        }
        None => {}
    }
    if node.is_disabled() {
        set("aria-disabled", "true".into());
    }
    if node.is_modal() {
        set("aria-modal", "true".into());
    }
    if node.invalid().is_some() {
        set("aria-invalid", "true".into());
    }
    let edits = matches!(
        kind,
        R::TextInput
            | R::MultilineTextInput
            | R::PasswordInput
            | R::SpinButton
            | R::ComboBox
            | R::EditableComboBox
    );
    if node.is_read_only() && (edits || kind == R::Slider) {
        set("aria-readonly", "true".into());
    }
    if kind == R::MultilineTextInput {
        set("aria-multiline", "true".into());
    }
    if let Some(placeholder) = node.placeholder()
        && matches!(
            kind,
            R::TextInput | R::MultilineTextInput | R::PasswordInput
        )
    {
        set("aria-placeholder", placeholder.into());
    }
    if node.is_multiselectable() {
        set("aria-multiselectable", "true".into());
    }
    if let Some(orientation) = node.orientation()
        && !matches!(
            kind,
            R::GenericContainer | R::Group | R::List | R::RadioGroup
        )
    {
        let vertical = orientation == Orientation::Vertical;
        let axis = if vertical { "vertical" } else { "horizontal" };
        set("aria-orientation", axis.into());
    }
    if let Some(level) = node.level() {
        set("aria-level", level.to_string());
    }
    if let Some(position) = node.position_in_set() {
        set("aria-posinset", (position + 1).to_string());
        // -1 means that the size is unknown.
        let size = node.size_of_set().or(context.set_size);
        let size = size.map_or("-1".into(), |s| s.to_string());
        set("aria-setsize", size);
    }
    let header_rows = usize::from(header.is_some());
    if let Some(header) = header {
        // An element can own others that are elsewhere, and this is their order.
        let rows = node.children().iter();
        let all = [header].into_iter().chain(rows.copied());
        set("aria-owns", all.map(name).collect::<Vec<_>>().join(" "));
    }
    if around.is_header {
        set("aria-rowindex", "1".into());
    }
    if let Some(count) = node.row_count() {
        set("aria-rowcount", (count + header_rows).to_string());
    }
    if let Some(count) = node.column_count() {
        set("aria-colcount", count.to_string());
    }
    if let Some(row) = node.row_index() {
        set("aria-rowindex", (row + context.header_rows + 1).to_string());
    }
    if let Some(column) = node.column_index() {
        set("aria-colindex", (column + 1).to_string());
    }
    if let Some(direction) = sort {
        let direction = match direction {
            SortDirection::Ascending => "ascending",
            SortDirection::Descending => "descending",
            SortDirection::Other => "other",
        };
        set("aria-sort", direction.into());
    }
    if let [target, ..] = node.controls()
        // A tab strip controls itself, which says nothing.
        && *target != id
    {
        set("aria-controls", name(*target));
    }
    if let Some((min, max)) = limits
        && range.is_some()
    {
        set("type", "range".into());
        set("min", number(min));
        set("max", number(max));
        // The browser moves a value that is not on a step, and then a wrong one is read.
        let step = finite(node.numeric_value_step()).filter(|step| {
            let steps = (range.unwrap_or(min) - min) / step;
            *step > 0. && (steps - steps.round()).abs() < 1e-3
        });
        set("step", step.map_or("any".into(), number));
    } else if let Some(now) = numeric {
        // A splitter can stop at any pixel, and nobody wants to hear 20.02001953125 percent.
        let now = match kind {
            R::Splitter => (now * 100.).round() / 100.,
            _ => now,
        };
        set("aria-valuenow", number(now));
        // A number field can have only one limit.
        if let Some(min) = finite(node.min_numeric_value()) {
            set("aria-valuemin", number(min));
        }
        if let Some(max) = finite(node.max_numeric_value()) {
            set("aria-valuemax", number(max));
        }
    }

    let presentational = checkable
        || matches!(
            kind,
            R::Button
                | R::Image
                | R::Link
                | R::ListBoxOption
                | R::MenuItem
                | R::ProgressIndicator
                | R::ScrollBar
                | R::Splitter
                | R::Tab
                | R::TreeItem
        );
    Description {
        range: range.map(number),
        inner: Context {
            // An item has the size of the set it is in, which says nothing about its content.
            set_size: match node.position_in_set() {
                Some(_) => None,
                None => node.size_of_set().or(context.set_size),
            },
            grid: if kind == R::Table {
                selectable_table(node)
            } else {
                context.grid
            },
            header_rows: if kind == R::Table {
                header_rows
            } else {
                context.header_rows
            },
            named: presentational && named(node),
            ..inner
        },
        attributes,
        place,
        zoom,
        scroll,
        content,
    }
}
/// Place, scale of the content and scroll offset.
fn place(node: &Node, context: Context) -> ([f64; 4], f64, Option<[f64; 2]>) {
    // Hundredths, so that rounding errors are not changes.
    let round = |v: f64| (v * 100.).round() / 100.;
    if let Some([width, height]) = context.extent {
        // The browser scrolls it, so that it can tell when somebody else does.
        return ([0., 0., round(width), round(height)], 1., None);
    }
    let bounds = node.bounds().unwrap_or_default();
    let [zoom, .., x, y] = node
        .transform()
        .map_or([1., 0., 0., 1., 0., 0.], |t| t.as_coeffs());
    let (zoom, size) = match node.role() {
        Role::Window => (1., context.unit),
        _ => (zoom / context.unit, 1.),
    };
    let place = [
        x / context.unit + bounds.x0 * zoom / size,
        y / context.unit + bounds.y0 * zoom / size,
        bounds.width() / size,
        bounds.height() / size,
    ];
    let scroll = node
        .clips_children()
        .then(|| [node.scroll_x(), node.scroll_y()].map(|v| round(v.unwrap_or(0.))));
    (place.map(round), zoom, scroll)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    type Nodes = HashMap<u64, Node>;
    fn node(role: Role, change: impl FnOnce(&mut Node)) -> Node {
        let mut node = Node::new(role);
        change(&mut node);
        node
    }
    fn show_in(nodes: &Nodes, id: u64, context: Context) -> Description {
        let find = |id: NodeId| nodes.get(&id.0);
        describe(NodeId(id), &nodes[&id], context, &find, &|id| {
            format!("n{}", id.0)
        })
    }
    /// Attributes as `name=value`, and the content.
    fn show(node: Node) -> (Vec<String>, Vec<Content>) {
        let shown = show_in(&Nodes::from([(1, node)]), 1, Context::window(1.));
        (list(&shown), shown.content)
    }
    fn list(shown: &Description) -> Vec<String> {
        let all = shown.attributes.iter();
        all.map(|(name, value)| format!("{name}={value}")).collect()
    }
    fn text(text: &str) -> Vec<Content> {
        vec![Content::Text(text.into())]
    }

    #[test]
    fn controls_have_a_name_a_description_and_states() {
        let (attributes, content) = show(node(Role::Button, |n| {
            n.set_label("Bold");
            n.set_value("On");
            n.set_description("Makes text bold");
            n.set_keyboard_shortcut("⇧⌘B");
            n.set_toggled(Toggled::Mixed);
            n.set_disabled();
        }));
        assert_eq!(
            attributes,
            [
                "role=button",
                "aria-label=Bold",
                "aria-keyshortcuts=Shift+Meta+B",
                "aria-description=On, Makes text bold",
                "aria-pressed=mixed",
                "aria-disabled=true",
            ]
        );
        assert!(content.is_empty());
        // A switch has two states, and always one of them.
        let (attributes, _) = show(node(Role::Switch, |n| {
            n.set_toggled(Toggled::Mixed);
            n.add_action(Action::Click);
        }));
        assert_eq!(
            attributes,
            ["role=switch", "tabindex=-1", "aria-checked=false"]
        );
        let (attributes, _) = show(node(Role::CheckBox, |_| {}));
        assert_eq!(attributes, ["role=checkbox", "aria-checked=false"]);
        // No role takes `aria-selected` everywhere.
        let (attributes, _) = show(node(Role::Button, |n| n.set_selected(true)));
        assert_eq!(attributes, ["role=button", "aria-current=true"]);
    }
    #[test]
    fn text_is_content_and_not_a_name() {
        let live = |n: &mut Node| {
            n.set_value("Saved");
            n.set_live(Live::Polite);
            n.set_live_atomic();
        };
        let shown = show(node(Role::Label, live));
        assert_eq!(shown.0, ["aria-live=polite", "aria-atomic=true"]);
        assert_eq!(shown.1, text("Saved"));
        let shown = show(node(Role::Heading, |n| {
            n.set_label("Title");
            n.set_value("Title");
            n.set_level(2);
        }));
        assert_eq!(
            shown,
            (
                vec!["role=heading".into(), "aria-level=2".into()],
                text("Title")
            )
        );
    }
    #[test]
    fn a_password_is_masked_also_when_the_view_gives_it_away() {
        let run = node(Role::TextRun, |n| n.set_value("sécret"));
        let input = node(Role::PasswordInput, |n| n.set_children([NodeId(2)]));
        let shown = show_in(&Nodes::from([(1, input), (2, run)]), 1, Context::window(1.));
        assert_eq!(shown.content, text("••••••"));
        assert_eq!(list(&shown), ["role=textbox"]);
        let shown = show(node(Role::PasswordInput, |n| n.set_value("abc")));
        assert_eq!(shown.1, text("•••"));
    }
    #[test]
    fn text_fields_join_their_runs() {
        let nodes = Nodes::from([
            (
                1,
                node(Role::MultilineTextInput, |n| {
                    n.set_children([NodeId(2), NodeId(3)]);
                    n.set_read_only();
                    n.set_placeholder("Notes");
                    n.set_labelled_by([NodeId(9)]);
                }),
            ),
            (2, node(Role::TextRun, |n| n.set_value("one\n"))),
            (3, node(Role::TextRun, |n| n.set_value("two"))),
        ]);
        let shown = show_in(&nodes, 1, Context::window(1.));
        assert_eq!(shown.content, text("one\ntwo"));
        assert_eq!(
            list(&shown),
            [
                "role=textbox",
                "aria-labelledby=n9",
                "aria-readonly=true",
                "aria-multiline=true",
                "aria-placeholder=Notes",
            ]
        );
    }
    #[test]
    fn links_stand_in_their_sentence() {
        let link = |name: &str| node(Role::Link, |n| n.set_label(name));
        let nodes = Nodes::from([
            (
                1,
                node(Role::Label, |n| {
                    n.set_value("See a and b.");
                    n.set_children([NodeId(2), NodeId(3)]);
                }),
            ),
            (2, link("a")),
            (3, link("b")),
        ]);
        let shown = show_in(&nodes, 1, Context::window(1.));
        let part = |t: &str| Content::Text(t.into());
        let link = |id| Content::Node(NodeId(id));
        assert_eq!(
            shown.content,
            [part("See "), link(2), part(" and "), link(3), part(".")]
        );
        // Whatever the text is, and without its words as a name or description.
        for (role, attributes) in [
            (Role::Status, &["role=status"][..]),
            (Role::Alert, &["role=alert"]),
            (Role::ListItem, &["role=listitem"]),
            (Role::Cell, &["role=cell"]),
            (Role::Heading, &["role=heading"]),
        ] {
            let mut nodes = nodes.clone();
            nodes.get_mut(&1).unwrap().set_role(role);
            if role == Role::Heading {
                nodes.get_mut(&1).unwrap().set_label("See a and b.");
            }
            let other = show_in(&nodes, 1, Context::window(1.));
            assert_eq!(other.content, shown.content);
            assert_eq!(list(&other), attributes);
        }
    }
    #[test]
    fn a_named_control_silences_its_text_but_not_controls_in_it() {
        let nodes = Nodes::from([
            (
                1,
                node(Role::Tab, |n| {
                    n.set_label("main.rs");
                    n.set_children([NodeId(2), NodeId(3)]);
                }),
            ),
            (2, node(Role::Label, |n| n.set_value("main.rs"))),
            (
                3,
                node(Role::Button, |n| {
                    n.set_label("Close");
                    n.add_action(Action::Click);
                }),
            ),
        ]);
        let inner = show_in(&nodes, 1, Context::window(1.)).inner;
        let caption = show_in(&nodes, 2, inner);
        // It can still name something else.
        assert_eq!(list(&caption), ["aria-hidden=true"]);
        assert_eq!(caption.content, text("main.rs"));
        let close = show_in(&nodes, 3, inner);
        assert_eq!(
            list(&close),
            ["role=button", "tabindex=-1", "aria-label=Close"]
        );
    }
    #[test]
    fn ranges_that_can_be_adjusted_are_inputs() {
        let slider = |value: f32, step: Option<f64>| {
            let slider = node(Role::Slider, |n| {
                n.set_numeric_value(value.into());
                n.set_min_numeric_value(0.);
                n.set_max_numeric_value(1.);
                if let Some(step) = step {
                    n.set_numeric_value_step(step);
                }
            });
            let shown = show_in(&Nodes::from([(1, slider)]), 1, Context::window(1.));
            let step = shown.attribute("step").unwrap().to_owned();
            (shown.range.unwrap(), step)
        };
        assert_eq!(slider(0.4, Some(0.1)), ("0.4".into(), "0.1".into()));
        // The browser would round this one to 0.4.
        assert_eq!(slider(0.45, Some(0.1)), ("0.45".into(), "any".into()));
        assert_eq!(slider(0.4, None), ("0.4".into(), "any".into()));

        let (attributes, _) = show(node(Role::SpinButton, |n| {
            n.set_numeric_value(3.);
            n.set_min_numeric_value(f64::NEG_INFINITY);
            n.set_max_numeric_value(f64::INFINITY);
        }));
        assert_eq!(attributes, ["role=spinbutton", "aria-valuenow=3"]);
    }
    #[test]
    fn items_know_their_collection() {
        let mut nodes = Nodes::from([
            (
                1,
                node(Role::Table, |n| {
                    n.set_row_count(100);
                    n.set_column_count(2);
                    n.add_action(Action::Focus);
                }),
            ),
            (
                2,
                node(Role::Row, |n| {
                    n.set_row_index(0);
                    n.set_selected(false);
                }),
            ),
            (3, node(Role::Cell, |n| n.set_column_index(1))),
            (4, node(Role::List, |n| n.set_size_of_set(50))),
            (5, node(Role::ListItem, |n| n.set_position_in_set(0))),
        ]);
        let table = show_in(&nodes, 1, Context::window(1.));
        assert_eq!(
            list(&table),
            [
                "role=grid",
                "tabindex=-1",
                "aria-rowcount=100",
                "aria-colcount=2"
            ]
        );
        // With headers, as the ready-made table has them: beside the rows.
        let parent = |role, children: &[u64]| {
            let children: Vec<_> = children.iter().map(|id| NodeId(*id)).collect();
            node(role, |n| n.set_children(children))
        };
        nodes.extend([
            (6, parent(Role::Group, &[7, 1])),
            (7, parent(Role::GenericContainer, &[8])),
            (8, parent(Role::GenericContainer, &[9])),
            (
                9,
                node(Role::ColumnHeader, |n| {
                    n.set_label("Size");
                    n.set_value("descending");
                }),
            ),
        ]);
        let table = nodes.get_mut(&1).expect("it is there");
        table.set_labelled_by([NodeId(6)]);
        table.set_children([NodeId(2)]);
        let table = show_in(&nodes, 1, Context::window(1.));
        assert_eq!(table.attribute("aria-owns"), Some("n8 n2"));
        assert_eq!(table.attribute("aria-rowcount"), Some("101"));
        let header = show_in(&nodes, 8, Context::window(1.));
        assert_eq!(list(&header), ["role=row", "aria-rowindex=1"]);
        let head = show_in(&nodes, 9, header.inner);
        assert_eq!(list(&head), ["role=columnheader", "aria-sort=descending"]);
        assert_eq!(head.content, text("Size"));
        // The header is the first row for ARIA.
        let row = show_in(&nodes, 2, table.inner);
        assert_eq!(
            list(&row),
            ["role=row", "aria-selected=false", "aria-rowindex=2"]
        );
        let cell = show_in(&nodes, 3, row.inner);
        assert_eq!(list(&cell), ["role=gridcell", "aria-colindex=2"]);
        let inner = show_in(&nodes, 4, Context::window(1.)).inner;
        let item = show_in(&nodes, 5, inner);
        assert_eq!(
            list(&item),
            ["role=listitem", "aria-posinset=1", "aria-setsize=50"]
        );
        // Most standard controls have the size on each item.
        let (radio, _) = show(node(Role::RadioButton, |n| {
            n.set_position_in_set(1);
            n.set_size_of_set(3);
        }));
        assert_eq!(radio[2..], ["aria-posinset=2", "aria-setsize=3"]);
    }
    #[test]
    fn places_are_css_pixels_relative_to_the_parent() {
        let link = node(Role::Link, |n| {
            n.set_transform(accesskit::Affine::translate((20., 10.)));
            n.set_bounds(accesskit::Rect::new(4., 2., 104., 42.));
        });
        let none = |_| None;
        let shown = describe(NodeId(1), &link, Context::window(1.), &none, &|_| {
            String::new()
        });
        assert_eq!(shown.place, [24., 12., 100., 40.]);
    }
    #[test]
    fn the_window_is_in_device_pixels_and_its_content_is_not() {
        let nodes = Nodes::from([
            (
                0,
                node(Role::Window, |n| {
                    n.set_bounds(accesskit::Rect::new(0., 0., 800., 600.));
                    n.set_children([NodeId(1)]);
                }),
            ),
            (
                1,
                node(Role::GenericContainer, |n| {
                    n.set_bounds(accesskit::Rect::new(0., 0., 400., 300.));
                    n.set_transform(accesskit::Affine::scale(2.));
                }),
            ),
            (
                2,
                node(Role::GenericContainer, |n| {
                    let at = accesskit::Affine::translate((5., 6.));
                    n.set_transform(at * accesskit::Affine::scale(0.5));
                }),
            ),
        ]);
        let window = show_in(&nodes, 0, Context::window(2.));
        assert_eq!(window.place, [0., 0., 400., 300.]);
        let root = show_in(&nodes, 1, window.inner);
        assert_eq!((root.place, root.zoom), ([0., 0., 400., 300.], 1.));
        let scaled = show_in(&nodes, 2, root.inner);
        assert_eq!((scaled.place, scaled.zoom), ([5., 6., 0., 0.], 0.5));
    }
    #[test]
    fn the_browser_scrolls_the_content() {
        let nodes = Nodes::from([
            (
                1,
                node(Role::ScrollView, |n| {
                    n.set_bounds(accesskit::Rect::new(0., 0., 100., 50.));
                    n.set_clips_children();
                    n.set_scroll_y(30.);
                    n.set_scroll_y_max(200.);
                }),
            ),
            (
                2,
                node(Role::GenericContainer, |n| {
                    n.set_transform(accesskit::Affine::translate((0., -30.)));
                }),
            ),
        ]);
        let area = show_in(&nodes, 1, Context::window(1.));
        assert_eq!(area.scroll, Some([0., 30.]));
        assert!(area.attributes.is_empty());
        let content = show_in(&nodes, 2, area.inner);
        assert_eq!(content.place, [0., 0., 100., 250.]);
        assert_eq!(content.inner.extent, None);
    }
    #[test]
    fn names_come_from_other_elements() {
        let nodes = Nodes::from([
            (
                1,
                node(Role::CheckBox, |n| {
                    n.set_children([NodeId(2)]);
                    n.set_labelled_by([NodeId(2), NodeId(9)]);
                }),
            ),
            (2, node(Role::Label, |n| n.set_value("Wrap"))),
            (
                3,
                node(Role::ListItem, |n| {
                    n.set_children([NodeId(2)]);
                    n.set_labelled_by([NodeId(2)]);
                }),
            ),
        ]);
        let checkbox = show_in(&nodes, 1, Context::window(1.));
        assert_eq!(checkbox.attribute("aria-labelledby"), Some("n2 n9"));
        // It is read once, as the name.
        let label = show_in(&nodes, 2, checkbox.inner);
        assert_eq!(list(&label), ["aria-hidden=true"]);
        // An item of a list has its text as content.
        let item = show_in(&nodes, 3, Context::window(1.));
        assert_eq!(list(&item), ["role=listitem"]);
        assert!(list(&show_in(&nodes, 2, item.inner)).is_empty());
    }
    #[test]
    fn some_roles_depend_on_the_state() {
        let (entry, _) = show(node(Role::MenuItem, |n| n.set_toggled(Toggled::True)));
        assert_eq!(entry, ["role=menuitemcheckbox", "aria-checked=true"]);
        let (field, content) = show(node(Role::TextInput, |n| {
            n.set_numeric_value(12.5);
            n.set_min_numeric_value(6.);
            n.set_max_numeric_value(f64::INFINITY);
            n.set_value("12.5 pt");
        }));
        assert_eq!(
            field,
            ["role=spinbutton", "aria-valuenow=12.5", "aria-valuemin=6"]
        );
        assert_eq!(content, text("12.5 pt"));
        let (behind, _) = show(node(Role::Group, Node::set_hidden));
        assert_eq!(behind, ["role=group", "aria-hidden=true"]);
    }
    #[test]
    fn shortcuts_use_the_names_of_aria() {
        for (label, keys) in [
            ("Ctrl+Shift+P", Some("Control+Shift+P")),
            ("⌥⌫", Some("Alt+Backspace")),
            ("F5", Some("F5")),
            ("Ctrl+K Ctrl+S", None),
        ] {
            assert_eq!(key_shortcut(label).as_deref(), keys);
        }
    }
}
