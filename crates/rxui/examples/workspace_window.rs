//! Standalone scrolling and controlled splits. Shared model data has separate
//! scroll/capture/focus in each window. File rows can be dropped on the card. Resize listeners retain the requested sizes.
use rxui::{Element, prelude::*, taffy::prelude::AlignItems};

/// The payload of a dragged file row.
struct File(usize);

struct Workspace {
    sidebar: SplitPosition,
    console: SplitPosition,
    files: ScrollHandle,
    output: ScrollHandle,
    selected: usize,
    name: String,
    drag: [f32; 2],
    drag_origin: [f32; 2],
    dragging: bool,
    dragged_file: Option<usize>,
    over_card: bool,
}
impl Workspace {
    fn new() -> Self {
        Self {
            sidebar: SplitPosition::Pixels(240.),
            console: SplitPosition::Fraction(0.65),
            files: ScrollHandle::new(),
            output: ScrollHandle::new(),
            selected: 0,
            name: "Workspace".into(),
            drag: [24., 24.],
            drag_origin: [24., 24.],
            dragging: false,
            dragged_file: None,
            over_card: false,
        }
    }
    fn drag_canvas(&self, cx: &mut ViewContext<'_, Self>) -> Element {
        stack()
            .fill_width()
            .fill_height()
            .clip()
            .background(ThemeColor::Background)
            .child(
                label("Drag the card beyond this pane, or drop a file on it. Escape cancels.")
                    .absolute()
                    .left(16.)
                    .bottom(16.)
                    .right(16.)
                    .color(ThemeColor::TextMuted),
            )
            .child(
                column()
                    .key("card")
                    .absolute()
                    .left(self.drag[0])
                    .top(self.drag[1])
                    .size(200., 104.)
                    .padding(16.)
                    .gap(8.)
                    .raised(Elevation::Popover)
                    .focusable(true)
                    .cursor(if self.dragging {
                        Cursor::Grabbing
                    } else {
                        Cursor::Grab
                    })
                    .accessibility_role(SemanticRole::Group)
                    .accessibility_label("Draggable card")
                    .child(
                        label(format!("Selected file {:03}", self.selected))
                            .text_role(TextRole::Heading),
                    )
                    .child(label("Pointer capture demo").color(ThemeColor::TextMuted))
                    .border(
                        1.,
                        if self.over_card {
                            ThemeColor::Focus
                        } else {
                            ThemeColor::Border
                        },
                    )
                    .on_drag_over(cx.listener(|s, _: &DragEvent<File>, cx| {
                        if std::mem::replace(&mut s.over_card, true) {
                            cx.unchanged();
                        }
                    }))
                    .on_drag_leave(cx.listener(|s, _: &DragLeaveEvent, _| s.over_card = false))
                    .on_drop(cx.listener(|s, e: &DragEvent<File>, _| s.selected = e.payload.0))
                    .on_pointer_down(cx.listener(|s, e: &PointerInput, _| {
                        if e.button == Some(PointerButton::Primary) {
                            s.drag_origin = s.drag;
                            s.dragging = true;
                            e.capture_pointer();
                            e.focus();
                            e.prevent_default();
                        }
                    }))
                    .on_pointer_move(cx.listener(|s, e: &PointerInput, _| {
                        if s.dragging
                            && let Some(delta) = e.drag_delta()
                        {
                            s.drag = [s.drag_origin[0] + delta[0], s.drag_origin[1] + delta[1]];
                        }
                    }))
                    .on_pointer_up(cx.listener(|s, e: &PointerInput, _| {
                        if e.button == Some(PointerButton::Primary) {
                            s.dragging = false;
                        }
                    }))
                    .on_pointer_cancel(cx.listener(|s, e: &PointerInput, _| {
                        if e.cancel_reason == Some(rxui::PointerCancelReason::Escape) {
                            s.drag = s.drag_origin;
                        }
                        s.dragging = false;
                    })),
            )
    }
}
/// A pane title bar whose text lines up with the pane's rows.
fn pane_header(content: impl IntoElement) -> Element {
    row()
        .fill_width()
        .height(36.)
        .padding_x(12.)
        .align_items(AlignItems::CENTER)
        .child(content)
}
impl View for Workspace {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        // Virtual list slots match the theme's list row height.
        let row_height = cx.theme().sizes().row_height;
        let files = column()
            .fill_width()
            .fill_height()
            .min_width(0.)
            .min_height(0.)
            .background(ThemeColor::Surface)
            .child(pane_header(label("Files").text_role(TextRole::Subheading)))
            .child(virtual_list(160, row_height, &self.files, cx, |i| {
                // Each slot insets its row from the pane edges, as in desktop
                // sidebars, while the scrollbar stays at the pane's edge.
                column().padding_x(4.).child(
                    button(format!("File {i:03}"))
                        .key(i)
                        .list_row(self.selected == i)
                        .on_click(cx.listener(move |s, _, _| s.selected = i))
                        .on_drag_start(cx.listener(move |s, e: &DragStartEvent, _| {
                            s.dragged_file = Some(i);
                            e.start(File(i));
                        }))
                        .on_drag_end(cx.listener(|s, _: &DragEndEvent, _| s.dragged_file = None)),
                )
            }))
            .child(
                row()
                    .padding(12.)
                    .gap(8.)
                    .child(button("Top").on_click(cx.listener(|s, _, cx| {
                        s.files
                            .scroll_to(cx, [0., 0.])
                            .expect("live files viewport");
                    })))
                    .child(button("Bottom").on_click(cx.listener(|s, _, cx| {
                        if let Some(state) = s.files.state(cx) {
                            s.files
                                .scroll_to(cx, state.range)
                                .expect("live files viewport");
                        }
                    }))),
            );
        let output = column()
            .fill_width()
            .fill_height()
            .min_width(0.)
            .min_height(0.)
            .background(ThemeColor::Surface)
            .child(pane_header(
                row()
                    .fill_width()
                    .align_items(AlignItems::CENTER)
                    .child(
                        label("Output")
                            .text_role(TextRole::Subheading)
                            .flex_grow(1.),
                    )
                    .child(
                        button("Clear scroll")
                            .variant(ButtonVariant::Quiet)
                            .on_click(cx.listener(|s, _, cx| {
                                s.output
                                    .scroll_to(cx, [0.; 2])
                                    .expect("live output viewport");
                            })),
                    ),
            ))
            .child(virtual_list(120, row_height, &self.output, cx, |i| {
                row()
                    .key(i)
                    .padding_x(12.)
                    .align_items(AlignItems::CENTER)
                    .child(label(format!(
                        "{i:03}  Virtual output line — only nearby rows are mounted."
                    )))
            }));
        column()
            .fill_width()
            .fill_height()
            .min_height(0.)
            .child(
                row()
                    .fill_width()
                    .padding(12.)
                    .gap(12.)
                    .align_items(AlignItems::CENTER)
                    .child(
                        text_input(self.name.clone())
                            .width(200.)
                            .accessibility_label("Workspace name")
                            .on_change(
                                cx.listener(|s, e: &TextChangeEvent, _| s.name = e.value.clone()),
                            ),
                    )
                    .child(button("Shared window").on_click(cx.listener(|_, _, cx| {
                        let root = cx.entity().upgrade().expect("live view owner");
                        cx.open_window(
                            WindowOptions::new()
                                .title("RXUI — shared workspace")
                                .size(960., 680.),
                            root,
                        )
                        .expect("valid window options");
                    })))
                    .child(
                        label("Tab to dividers/scrollbars; arrows and Home/End adjust them.")
                            .color(ThemeColor::TextMuted),
                    ),
            )
            .child(
                split_row(
                    files,
                    split_column(self.drag_canvas(cx), output)
                        .position(self.console)
                        .min_first(160.)
                        .min_second(120.)
                        .on_resize(cx.listener(|s, e: &ResizeEvent, _| s.console = e.position)),
                )
                .position(self.sidebar)
                .min_first(160.)
                .min_second(400.)
                .on_resize(cx.listener(|s, e: &ResizeEvent, _| s.sidebar = e.position)),
            )
            .children(
                self.dragged_file
                    .map(|i| drag_preview(label(format!("File {i:03}"))).key("dragged file")),
            )
    }
}
fn main() -> Result<(), ApplicationError> {
    let application = Application::new();
    #[cfg(feature = "devtools")]
    let application = application.inspector();
    application.run(|cx| {
        let root = cx.new(|_| Workspace::new());
        cx.open_window(
            WindowOptions::new()
                .title("RXUI — workspace controls")
                .size(1040., 720.),
            root,
        )?;
        Ok(())
    })
}
