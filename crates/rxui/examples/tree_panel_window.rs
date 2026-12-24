//! A controlled hierarchy: 100 folders, each containing 1,000 files.
//! Arrow keys navigate; Right/Left expand/collapse; Shift extends selection;
//! Command/Control-click toggles selection; Enter or a double click opens. All rows keep focus on the tree root.
use rxui::prelude::*;
struct Tree {
    scroll: ScrollHandle,
    state: TreeState,
    opened: Option<Key>,
}
impl View for Tree {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        // Slots match the theme's `list_row` height, following density switches.
        let height = cx.theme().sizes().row_height;
        let change = cx.listener(move |s, proposal: &TreeProposal, cx| {
            // Applications may reject a proposal by leaving accepted state unchanged.
            proposal
                .accept(&mut s.state, &s.scroll, height, cx)
                .unwrap();
        });
        let opened = self.opened.as_ref().and_then(|k| self.state.data().node(k));
        column()
            .fill_width()
            .fill_height()
            .padding(16.)
            .gap(8.)
            .child(label("Files").text_role(TextRole::Heading))
            .child(
                label(format!(
                    "{} rows, {} selected",
                    self.state.rows().len(),
                    self.state.selected().len()
                ))
                .color(ThemeColor::TextMuted),
            )
            .children(opened.map(|node| label(format!("Opened {}", node.label))))
            .child(
                virtual_tree(
                    &self.state,
                    height,
                    &self.scroll,
                    cx,
                    change,
                    |_, node, _| {
                        // Render passive content; the tree supplies indentation,
                        // disclosure and the theme's row selection.
                        let symbol = if node.branch {
                            Icon::FOLDER
                        } else {
                            Icon::FILE_TEXT
                        };
                        row()
                            .gap(6.)
                            .align_items(AlignItems::CENTER)
                            .child(icon(symbol).size(14., 14.).color(ThemeColor::TextMuted))
                            .child(
                                label(node.label.clone())
                                    .min_width(0.)
                                    .text_overflow(TextOverflow::Ellipsis),
                            )
                    },
                )
                .on_open(cx.listener(|s, e: &OpenEvent, _| s.opened = Some(e.key.clone())))
                .accessibility_label("Files")
                .fill_width()
                .fill_height()
                // Leaves room for the labels above.
                .into_element()
                .flex_shrink(1.)
                .min_height(0.),
            )
    }
}
fn main() -> Result<(), ApplicationError> {
    Application::new().run(|cx| {
        let mut nodes = Vec::new();
        let names = [
            "parser", "lexer", "layout", "syntax", "search", "theme", "events",
        ];
        for folder in 0..100usize {
            let key = folder * 1001;
            nodes.push(TreeNode {
                key: key.into(),
                parent: None,
                label: format!("{}-{folder:02}", names[folder % names.len()]),
                branch: true,
            });
            for child in 1..=1000 {
                nodes.push(TreeNode {
                    key: (key + child).into(),
                    parent: Some(key.into()),
                    label: format!("{}_{child:04}.rs", names[(folder + child) % names.len()]),
                    branch: false,
                });
            }
        }
        let mut state = TreeState::new(TreeData::new(nodes).unwrap(), SelectionMode::Multiple);
        state.set_expanded((0..100usize).map(|folder| (folder * 1001).into()));
        let root = cx.new(|_| Tree {
            scroll: ScrollHandle::new(),
            state,
            opened: None,
        });
        cx.open_window(
            WindowOptions::new()
                .title("RXUI — virtual tree (100,100 nodes)")
                .size(520., 480.),
            root,
        )?;
        Ok(())
    })
}
