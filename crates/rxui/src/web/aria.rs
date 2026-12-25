//! What an AccessKit node is in HTML and ARIA. Nothing here needs a browser, so native tests
//! cover it. [`super::mirror`] applies the result to the page.
use accesskit::{Action, Live, Node, NodeId, Orientation, Role, SortDirection, Toggled};

/// What a node takes from the nodes around it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Context {
    /// Number of items of the collection. ARIA has it on each item, AccessKit on the container.
    set_size: Option<usize>,
    /// Inside a table with a selection, whose cells have another role.
    grid: bool,
    /// Rows above the first data row. ARIA counts them, RXUI does not.
    header_rows: usize,
    /// Inside a control whose name says what its content shows.
    named: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Content {
    Text(String),
    Node(NodeId),
}
/// One element of the mirror.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Description {
    /// Value of an `<input type="range">`, which assistive technology can adjust. Other
    /// elements are a `<div>`.
    pub range: Option<String>,
    pub attributes: Vec<(&'static str, String)>,
    /// Left, top, width and height in CSS pixels, relative to the parent.
    pub place: [f64; 4],
    pub clips: bool,
    pub content: Vec<Content>,
    /// For the nodes in `content`.
    pub inner: Context,
}
impl Description {
    pub(super) fn attribute(&self, name: &str) -> Option<&str> {
        let mut all = self.attributes.iter();
        all.find(|(n, _)| *n == name).map(|(_, v)| v.as_str())
    }
}

fn role(node: &Node, context: Context) -> Option<&'static str> {
    Some(match node.role() {
        Role::Dialog => "dialog",
        Role::Menu => "menu",
        Role::MenuBar => "menubar",
        Role::MenuItem => "menuitem",
        Role::MenuItemCheckBox => "menuitemcheckbox",
        Role::MenuItemRadio => "menuitemradio",
        Role::Group => "group",
        Role::Form => "form",
        Role::List => "list",
        Role::ListItem => "listitem",
        Role::Heading => "heading",
        // Without a name there is nothing to say about an image.
        Role::Image => node.label().map(|_| "img")?,
        Role::Link => "link",
        Role::Button => "button",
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
        Role::ComboBox => "combobox",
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
        // An element without a role cannot have a name.
        Role::GenericContainer => node.label().map(|_| "group")?,
        _ => return None,
    })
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
pub(super) fn describe<'a>(
    node: &Node,
    context: Context,
    scale: f64,
    nodes: &impl Fn(NodeId) -> Option<&'a Node>,
    name: &impl Fn(NodeId) -> String,
) -> Description {
    use Role as R;
    let kind = node.role();
    let focusable = node.supports_action(Action::Focus) || node.supports_action(Action::Click);
    let silent = context.named && !focusable;
    let role = role(node, context).filter(|_| !silent);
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

    // A named control does not repeat its text, but `aria-labelledby` can still read it here.
    let hidden = silent && holds_text(kind) && children.is_empty();
    if hidden {
        (label, value) = (node.label(), self::value(node, nodes));
    }
    let is_link = |id: &NodeId| nodes(*id).is_some_and(|n| n.role() == R::Link);
    let linked = value.is_some() && !children.is_empty() && children.iter().all(is_link);

    let content = match kind {
        // An input has no content.
        _ if range.is_some() => Vec::new(),
        _ if linked && holds_text(kind) => {
            // A heading is named by its text.
            label = label.filter(|l| Some(*l) != value.as_deref());
            with_links(value.take().unwrap_or_default(), children, nodes)
        }
        // The value is what the content shows.
        R::ComboBox if value.as_ref().is_some_and(|v| !v.is_empty()) => {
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
    } else if let [source, ..] = node.labelled_by() {
        set("aria-labelledby", name(*source));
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
        help.extend(node.description());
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
    if hidden {
        set("aria-hidden", "true".into());
    }
    if silent {
        return Description {
            attributes,
            place: place(node, scale),
            clips: node.clips_children(),
            content,
            inner: context,
            range: None,
        };
    }

    let checkable = matches!(
        kind,
        R::CheckBox | R::RadioButton | R::Switch | R::MenuItemCheckBox | R::MenuItemRadio
    );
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
        None if kind == R::ComboBox => set("aria-expanded", "false".into()),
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
        R::TextInput | R::MultilineTextInput | R::PasswordInput | R::SpinButton | R::ComboBox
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
    let header_rows = usize::from(node.row_count().is_some());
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
    if let Some(direction) = node.sort_direction() {
        let direction = match direction {
            SortDirection::Ascending => "ascending",
            SortDirection::Descending => "descending",
            SortDirection::Other => "other",
        };
        set("aria-sort", direction.into());
    }
    if let [target, ..] = node.controls() {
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
        set("aria-valuenow", number(now));
        if let Some((min, max)) = limits {
            set("aria-valuemin", number(min));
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
            named: presentational && label.is_some(),
        },
        attributes,
        place: place(node, scale),
        clips: node.clips_children(),
        content,
    }
}
fn place(node: &Node, scale: f64) -> [f64; 4] {
    let bounds = node.bounds().unwrap_or_default();
    let [.., x, y] = node.transform().map_or([0.; 6], |t| t.as_coeffs());
    // Hundredths, so that rounding errors are not changes.
    [
        x + bounds.x0,
        y + bounds.y0,
        bounds.width(),
        bounds.height(),
    ]
    .map(|v| (v / scale * 100.).round() / 100.)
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
        describe(&nodes[&id], context, 1., &find, &|id| format!("n{}", id.0))
    }
    /// Attributes as `name=value`, and the content.
    fn show(node: Node) -> (Vec<String>, Vec<Content>) {
        let shown = show_in(&Nodes::from([(1, node)]), 1, Context::default());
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
        let shown = show_in(&Nodes::from([(1, input), (2, run)]), 1, Context::default());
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
        let shown = show_in(&nodes, 1, Context::default());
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
        let shown = show_in(&nodes, 1, Context::default());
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
            let other = show_in(&nodes, 1, Context::default());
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
        let inner = show_in(&nodes, 1, Context::default()).inner;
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
            let shown = show_in(&Nodes::from([(1, slider)]), 1, Context::default());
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
        let nodes = Nodes::from([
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
        let table = show_in(&nodes, 1, Context::default());
        assert_eq!(
            list(&table),
            [
                "role=grid",
                "tabindex=-1",
                "aria-rowcount=101",
                "aria-colcount=2"
            ]
        );
        // The header is the first row for ARIA.
        let row = show_in(&nodes, 2, table.inner);
        assert_eq!(
            list(&row),
            ["role=row", "aria-selected=false", "aria-rowindex=2"]
        );
        let cell = show_in(&nodes, 3, row.inner);
        assert_eq!(list(&cell), ["role=gridcell", "aria-colindex=2"]);
        let inner = show_in(&nodes, 4, Context::default()).inner;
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
        let shown = describe(&link, Context::default(), 2., &none, &|_| String::new());
        assert_eq!(shown.place, [12., 6., 50., 20.]);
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
