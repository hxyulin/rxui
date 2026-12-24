//! The selected element: what is wrong with it, its box and its position.
use super::*;

/// Names of the edges in top, right, bottom, left order.
const EDGES: [&str; 4] = ["top", "right", "bottom", "left"];

/// How far `b` reaches past the top, right, bottom and left edges of `outer`.
fn past(b: Bounds, outer: Bounds) -> [f32; 4] {
    [
        outer.y - b.y,
        b.x + b.width - outer.x - outer.width,
        b.y + b.height - outer.y - outer.height,
        outer.x - b.x,
    ]
}
impl Panel {
    /// The nearest element, or None for the window, whose edge `b` reaches past on this
    /// axis, the edge and by how much.
    fn crossed<'a>(
        &'a self,
        element: &'a InspectedElement,
        axis: usize,
    ) -> Option<(Option<&'a InspectedElement>, usize, f32)> {
        let crossing = |outer: Bounds| {
            let past = past(element.bounds, outer);
            let edges = if axis == 0 { [1, 3] } else { [2, 0] };
            let edge = edges.into_iter().find(|edge| past[*edge] > 0.5)?;
            Some((edge, past[edge]))
        };
        let [width, height] = self.inspection.viewport;
        let window = Bounds {
            width,
            height,
            ..Bounds::default()
        };
        self.parents(element)
            .find_map(|parent| {
                let (edge, by) = crossing(parent.bounds).or_else(|| crossing(content(parent)))?;
                Some((Some(parent), edge, by))
            })
            .or_else(|| crossing(window).map(|(edge, by)| (None, edge, by)))
    }
    /// The problem in a few words, for a row or the canvas.
    pub(super) fn short(&self, element: &InspectedElement, problem: &LayoutProblem) -> String {
        let hidden = match problem {
            LayoutProblem::CutOff(hidden) => *hidden,
            LayoutProblem::CannotScroll => return "cannot scroll".into(),
            LayoutProblem::NoWidth => return "no width".into(),
            LayoutProblem::NoHeight => return "no height".into(),
        };
        let whole = [element.bounds.width, element.bounds.height];
        if (0..2).any(|axis| hidden[axis] > whole[axis] - 0.5) {
            return "fully hidden".into();
        }
        let axis = match hidden.map(|part| part > 0.5) {
            [true, true] => return format!("{} hidden", size(hidden)),
            [true, false] => 0,
            _ => 1,
        };
        let edge = self
            .crossed(element, axis)
            .map_or("", |(_, edge, _)| EDGES[edge]);
        format!("{edge} {} px hidden", number(hidden[axis]))
    }
    /// What the problem is, where it comes from, and what to change.
    fn explain(
        &self,
        cx: &ViewContext<'_, Self>,
        element: &InspectedElement,
        problem: &LayoutProblem,
    ) -> Element {
        let Bounds { width, height, .. } = element.bounds;
        let color = marks::color(problem);
        let mut lines = column()
            .fill_width()
            .gap(2.)
            .padding_x(SPACE)
            .padding_y(6.)
            .radius(4.)
            .background(match problem {
                LayoutProblem::CutOff(_) => ThemeColor::DangerSubtle,
                _ => ThemeColor::WarningSubtle,
            })
            .border_left(3.)
            .border_color(color);
        let mut edge = |axis: usize, text: String| {
            let mut line = column().child(label(text));
            if let Some((parent, edge, _)) = self.crossed(element, axis) {
                let edge = EDGES[edge];
                line = line.child(match parent {
                    None => muted(format!("Past the {edge} edge of the window")),
                    Some(parent) => {
                        let line = row()
                            .key(axis)
                            .gap(5.)
                            .child(muted(format!("Past the {edge} edge of")).flex_shrink(0.))
                            .child(cut(title(parent)).color(ThemeColor::Focus));
                        self.selects(cx, line.cursor(Cursor::Pointer), parent.id)
                    }
                });
            }
            lines = std::mem::replace(&mut lines, column()).child(line);
        };
        let fix = match problem {
            LayoutProblem::CutOff(hidden) => {
                for (axis, (name, whole)) in [("width", width), ("height", height)]
                    .into_iter()
                    .enumerate()
                {
                    if hidden[axis] > 0.5 {
                        let (part, whole) = (number(hidden[axis]), number(whole));
                        let text = match part == whole {
                            true => format!("All of its {name} is hidden, {whole} px"),
                            false => format!("{part} of {whole} px {name} is hidden"),
                        };
                        edge(axis, text);
                    }
                }
                return lines;
            }
            LayoutProblem::CannotScroll => {
                edge(1, "Cannot scroll: it is as large as its content".into());
                "Remove its fixed size or flex_shrink(0.), or limit the size of its parent."
            }
            LayoutProblem::NoWidth => "No width, so its content cannot be seen",
            LayoutProblem::NoHeight => "No height, so its content cannot be seen",
        };
        lines.child(label(fix))
    }
    pub(super) fn details(&self, cx: &ViewContext<'_, Self>) -> Option<Element> {
        let element = self.selected()?;
        let problems = self.inspection.problems.iter();
        let problems = problems.filter(|(id, _)| *id == element.id);
        let explained = problems.map(|(_, problem)| self.explain(cx, element, problem));
        let b = element.bounds;
        let mut facts = vec![
            ("Size", size([b.width, b.height])),
            ("Position", format!("{}, {}", number(b.x), number(b.y))),
        ];
        let line = element.name.as_ref().and_then(|name| name.lines().next());
        if let (Some(_), Some(line)) = (&element.key, line) {
            facts.push(("Name", line.to_owned()));
        }
        let ([x, y], [width, height]) = (element.scroll_offset, element.scroll_range);
        if width > 0. {
            facts.push(("Scrolled x", format!("{} of {}", number(x), number(width))));
        }
        if height > 0. {
            facts.push(("Scrolled y", format!("{} of {}", number(y), number(height))));
        }
        if let Some(builds) = element.container_builds.or(element.part_builds) {
            facts.push(("Built", format!("{builds}×")));
        }
        if element.disabled {
            facts.push(("State", "Disabled".into()));
        }
        let facts = facts.into_iter().map(|(name, value)| {
            row()
                .key(name)
                .gap(SPACE)
                .child(muted(name).width(72.).flex_shrink(0.))
                .child(cut(value))
        });
        Some(
            column()
                .scroll_y()
                .padding(SPACE)
                .gap(SPACE)
                .child(heading(title(element)).fill_width())
                .children(explained)
                .child(box_model(element))
                .child(column().gap(2.).children(facts)),
        )
    }
}
/// Margin, border, padding and content as nested boxes, in the colors of the canvas.
fn box_model(element: &InspectedElement) -> Element {
    let Bounds { width, height, .. } = content(element);
    let inner = row()
        .flex_grow(1.)
        .height(24.)
        .align_items(AlignItems::CENTER)
        .justify_content(taffy::JustifyContent::CENTER)
        .background([0.022, 0.06, 0.24, 1.])
        .child(label(size([width, height])).font_weight(crate::FontWeight::SEMIBOLD));
    let rings = [
        ("padding", element.padding, [0.02, 0.085, 0.035, 1.]),
        ("border", element.border, [0.06, 0.06, 0.065, 1.]),
        ("margin", element.margin, [0.12, 0.052, 0.014, 1.]),
    ];
    let ring = |inner: Element, (name, edges, color): (&'static str, [f32; 4], Color)| {
        let [top, right, bottom, left] = edges.map(|edge| {
            let value = label(number(edge)).text_role(TextRole::Caption);
            match edge == 0. {
                true => value.color([0.6, 0.6, 0.6, 1.]),
                false => value,
            }
        });
        let line = || {
            row()
                .height(16.)
                .align_items(AlignItems::CENTER)
                .justify_content(taffy::JustifyContent::CENTER)
        };
        let side = |value: Element| {
            line()
                .width(30.)
                .height(24.)
                .align_self(AlignItems::CENTER)
                .child(value)
        };
        let caption = muted(name)
            .text_role(TextRole::Caption)
            .color([0.6, 0.6, 0.6, 1.]);
        column()
            .flex_grow(1.)
            .background(color)
            .child(line().child(top).child(caption.absolute().left(5.).top(0.)))
            .child(row().child(side(left)).child(inner).child(side(right)))
            .child(line().child(bottom))
    };
    rings
        .into_iter()
        .fold(inner, ring)
        .fill_width()
        .flex_grow(0.)
        .flex_shrink(0.)
}
