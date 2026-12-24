//! A dock layout like that of an editor: files, code, problems and output. The panels'
//! models outlive the layout, so closing and restoring a panel keeps its state.
use rxui::{Element, prelude::*};
use std::collections::HashMap;

const FILES: [&str; 12] = [
    "Cargo.toml",
    "README.md",
    "src/main.rs",
    "src/lexer.rs",
    "src/parser.rs",
    "src/syntax.rs",
    "src/tree.rs",
    "src/error.rs",
    "tests/lexer.rs",
    "tests/parser.rs",
    "benches/parse.rs",
    "examples/print.rs",
];
const PROBLEMS: [(Tone, &str, &str); 3] = [
    (
        Tone::Danger,
        "expected `Token`, found `Option<Token>`",
        "src/parser.rs:14",
    ),
    (Tone::Warning, "unused variable: `span`", "src/lexer.rs:52"),
    (
        Tone::Warning,
        "field `width` is never read",
        "src/tree.rs:9",
    ),
];
const CODE: &str = r#"use crate::{lexer::Lexer, syntax::{Kind, Node}};

/// Builds a tree from the tokens of one file.
pub struct Parser<'a> {
    lexer: Lexer<'a>,
    errors: Vec<Error>,
}

impl<'a> Parser<'a> {
    pub fn new(text: &'a str) -> Self {
        Self { lexer: Lexer::new(text), errors: Vec::new() }
    }

    pub fn expression(&mut self) -> Node {
        let left = self.term();
        // A sign continues the expression.
        while let Some(sign) = self.eat(Kind::Sign) {
            let right = self.term();
            left = Node::binary(sign, left, right);
        }
        left
    }

    fn eat(&mut self, kind: Kind) -> Option<Token> {
        self.lexer.next_if(|token| token.kind == kind)
    }
}
"#;
const OUTPUT: &str = "\
$ cargo test
   Compiling calc v0.3.0
    Finished `test` profile in 1.24s
     Running tests/lexer.rs
test numbers ... ok
test strings ... ok
test spans ... ok
     Running tests/parser.rs
test precedence ... ok
test recovers_after_an_error ... ok

test result: ok. 5 passed; 0 failed";

/// What a panel shows.
#[derive(Clone, Copy)]
enum Content {
    Files,
    Code,
    Problems,
    Output,
}
struct Document {
    title: String,
    content: Content,
    selection: ListSelection,
    scroll: ScrollHandle,
}
impl Document {
    fn new(title: impl Into<String>, content: Content) -> Self {
        Self {
            title: title.into(),
            content,
            selection: ListSelection::new(SelectionMode::Single),
            scroll: ScrollHandle::new(),
        }
    }
}
/// Colors keywords and comments, which is enough for an example.
fn code_line(line: &str) -> Element {
    const KEYWORDS: [&str; 11] = [
        "use", "crate", "pub", "struct", "impl", "fn", "let", "while", "mut", "Self", "self",
    ];
    if line.trim_start().starts_with("//") {
        return rich_text([span(line).color(ThemeColor::TextMuted)]);
    }
    // Splits after each word and after each sign.
    let words = line.split_inclusive(|c: char| !c.is_alphanumeric());
    rich_text(words.flat_map(|word| {
        let name = word.trim_end_matches(|c: char| !c.is_alphanumeric());
        let (name, sign) = word.split_at(name.len());
        let color = if KEYWORDS.contains(&name) {
            ThemeColor::Accent
        } else {
            ThemeColor::Text
        };
        [span(name).color(color), span(sign)]
    }))
}
impl View for Document {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let select = cx.listener(|s, e: &ListSelectionEvent, _| s.selection = e.selection.clone());
        let lines = |text: &str, line: &dyn Fn(usize, &str) -> Element| {
            let lines = column()
                .padding(12.)
                .font_family(FontFamily::Monospace)
                .children(
                    text.lines()
                        .enumerate()
                        .map(|(i, text)| line(i, text).key(i)),
                );
            scroll_area(lines)
                .handle(self.scroll.clone())
                .into_element()
        };
        match self.content {
            Content::Files => list_view(cx)
                .fill_height()
                .accessibility_label("Files")
                .selection(&self.selection)
                .items(FILES.len(), |i| {
                    ListItem::new(i, FILES[i]).icon(Icon::FILE_TEXT)
                })
                .on_change(select)
                .into_element(),
            Content::Problems => table(cx)
                .fill_height()
                .accessibility_label("Problems")
                .columns([
                    TableColumn::new("kind", "Kind").width(90.),
                    TableColumn::new("message", "Message").fill(),
                    TableColumn::new("place", "Place").width(150.),
                ])
                .rows(PROBLEMS.len(), |i| {
                    let (tone, message, place) = PROBLEMS[i];
                    let kind = if tone == Tone::Danger {
                        "error"
                    } else {
                        "warning"
                    };
                    [
                        badge(kind).tone(tone).into_element(),
                        label(message),
                        label(place).color(ThemeColor::TextMuted),
                    ]
                })
                .selection(&self.selection)
                .on_change(select)
                .into_element(),
            Content::Code => lines(CODE, &|i, text| {
                row()
                    .gap(16.)
                    .child(
                        label(format!("{:>2}", i + 1))
                            .color(ThemeColor::TextDisabled)
                            .accessibility_hidden(true),
                    )
                    .child(code_line(text))
            }),
            Content::Output => lines(OUTPUT, &|_, text| label(text)),
        }
    }
}
struct Workspace {
    layout: DockTree,
    documents: HashMap<Key, Entity<Document>>,
    order: Vec<Key>,
    next: u32,
    policy: TabContentPolicy,
    status: String,
}
fn first_group(node: &DockNode) -> DockNodeId {
    match node {
        DockNode::Tabs(n) => n.id(),
        DockNode::Split(n) => first_group(n.first()),
    }
}
impl Workspace {
    fn reset(&mut self) {
        self.layout = DockTree::from_panels(self.order.clone()).expect("unique document keys");
        let main = self.layout.root().id();
        self.layout
            .dock_panel(
                &Key::from("output"),
                main,
                DockSide::Bottom,
                SplitPosition::Fraction(0.68),
            )
            .unwrap();
        self.layout
            .dock_panel(
                &Key::from("files"),
                main,
                DockSide::Left,
                SplitPosition::Pixels(200.),
            )
            .unwrap();
        let output = self.layout.group_for(&Key::from("output")).unwrap();
        self.layout
            .move_panel(&Key::from("problems"), output, 1)
            .unwrap();
        self.layout.select(output, &Key::from("output")).unwrap();
        self.layout.select(main, &Key::from("editor")).unwrap();
        self.status = "Layout restored".into();
    }
    fn add(&mut self, cx: &mut Context<'_, Self>) {
        let id = self.next;
        self.next += 1;
        let key = Key::from(id);
        self.documents.insert(
            key.clone(),
            cx.new(|_| Document::new(format!("scratch_{id}.rs"), Content::Code)),
        );
        self.order.push(key.clone());
        let target = self
            .layout
            .group_for(&Key::from("editor"))
            .unwrap_or_else(|| first_group(self.layout.root()));
        let index = self
            .layout
            .node(target)
            .unwrap()
            .tabs()
            .unwrap()
            .panels()
            .len();
        self.layout.insert(target, index, key.clone()).unwrap();
        self.layout.select(target, &key).unwrap();
        self.status = "Added a tab".into();
    }
}
impl View for Workspace {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let content = dock(&self.layout, |key| {
            let document = self.documents[key].clone();
            let title = document.read(cx).title.clone();
            dock_panel(title, document).closable(true)
        })
        .key("workspace")
        .min_pane_size(150., 100.)
        .content_policy(self.policy)
        .on_event(cx.listener(|s, e: &DockEvent, _| match s.layout.apply(e) {
            Ok(_) => match e {
                DockEvent::Close { .. } => {
                    s.status = "Closed a panel; Restore layout brings it back".into();
                }
                DockEvent::Drop { .. } => s.status = "Moved a panel".into(),
                _ => {}
            },
            Err(error) => s.status = error.to_string(),
        }));
        let add = button("New tab")
            .leading_icon(Icon::PLUS)
            .on_click(cx.listener(|s, _, cx| s.add(cx)));
        // The application can change the tree by itself too.
        let split = button("Split right")
            .leading_icon(Icon::COLUMNS_2)
            .on_click(cx.listener(|s, _, _| {
                let Some(editor) = s.layout.group_for(&Key::from("editor")) else {
                    return;
                };
                let half = SplitPosition::Fraction(0.5);
                let side = DockSide::Right;
                if let Err(error) = s.layout.dock_panel(&"lexer".into(), editor, side, half) {
                    s.status = error.to_string();
                }
            }));
        let restore = button("Restore layout")
            .leading_icon(Icon::ROTATE_CCW)
            .on_click(cx.listener(|s, _, _| s.reset()));
        // Pressed keeps every tab's panel mounted; released mounts the selected one.
        let keep = toggle_button(self.policy == TabContentPolicy::KeepMounted, "Keep mounted")
            .on_change(cx.listener(|s, e: &ToggleEvent, _| {
                s.policy = if e.checked {
                    TabContentPolicy::KeepMounted
                } else {
                    TabContentPolicy::MountSelected
                };
            }));
        let window = button("Second window").on_click(cx.listener(|_, _, cx| {
            let workspace = cx.entity().upgrade().expect("live workspace");
            let options = WindowOptions::new()
                .title("RXUI — shared dock")
                .size(1000., 740.);
            cx.open_window(options, workspace).unwrap();
        }));
        let tools = toolbar()
            .accessibility_label("Layout")
            .child(add)
            .child(split)
            .child(restore)
            .child(separator())
            .child(keep)
            .child(window)
            .overflow_menu(cx);
        column()
            .fill_width()
            .fill_height()
            .min_width(0.)
            .min_height(0.)
            .child(row().fill_width().padding(8.).child(tools))
            .child(content)
            .child(
                // Status bar: a hint and the latest result.
                row()
                    .fill_width()
                    .padding_x(12.)
                    .padding_y(6.)
                    .gap(16.)
                    .border_top(1.)
                    .border_color(ThemeColor::Divider)
                    .child(
                        label("Drag a tab to another group, or to an edge to split it.")
                            .color(ThemeColor::TextMuted),
                    )
                    .child(
                        label(self.status.clone())
                            .color(ThemeColor::TextMuted)
                            .margin_left_auto(),
                    ),
            )
    }
}
fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        let mut documents = HashMap::new();
        let mut order = Vec::new();
        for (key, title, content) in [
            ("editor", "parser.rs", Content::Code),
            ("lexer", "lexer.rs", Content::Code),
            ("problems", "Problems", Content::Problems),
            ("output", "Output", Content::Output),
            ("files", "Files", Content::Files),
        ] {
            let key = Key::from(key);
            order.push(key.clone());
            documents.insert(key, cx.new(|_| Document::new(title, content)));
        }
        let mut state = Workspace {
            layout: DockTree::new(),
            documents,
            order,
            next: 0,
            policy: TabContentPolicy::KeepMounted,
            status: String::new(),
        };
        state.reset();
        let workspace = cx.new(|_| state);
        cx.open_window(
            WindowOptions::new()
                .title("RXUI — docking")
                .size(1100., 720.),
            workspace,
        )?;
        Ok(())
    })
}
