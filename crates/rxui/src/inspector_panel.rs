//! The view of the inspector: marks over the content and a panel beside them. It reads
//! an [`Inspection`] and nothing else about the content.
use crate::{
    Bounds, ButtonVariant, Color, CustomElement, Element, ElementId, FrameTimes, Icon,
    InspectedElement, Inspection, IntoElement, Key, LayoutProblem, PointerEvents, TextOverflow,
    TextRole, ThemeColor, View, ViewContext, button, column, custom, icon_button, id::IdMap, label,
    row, stack,
};
use std::{cell::Cell, rc::Rc, time::Duration};
use taffy::{AlignItems, prelude::percent};

const WIDTH: f32 = 300.;

/// Rows of one list. The counts in the headings include the rest.
const LISTED: usize = 20;

/// What the user set, shared with the inspector that routes the input.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct Controls {
    pub(crate) picking: bool,
    pub(crate) selected: Option<ElementId>,
    /// The panel is on the left.
    pub(crate) left: bool,
    pub(crate) closed: bool,
}
impl Controls {
    pub(crate) fn panel_area(&self, [width, height]: [f32; 2]) -> Bounds {
        let panel = WIDTH.min(width);
        Bounds {
            x: if self.left { 0. } else { width - panel },
            y: 0.,
            width: panel,
            height,
        }
    }
}
pub(crate) struct Panel {
    controls: Rc<Cell<Controls>>,
    /// The controls as they were for `inspection`, with the element to show as selected.
    pub(crate) shown: Controls,
    pub(crate) inspection: Inspection,
    /// Positions in the elements of `inspection`.
    positions: IdMap<ElementId, usize>,
}
impl Panel {
    pub(crate) fn new(controls: Rc<Cell<Controls>>) -> Self {
        Self {
            controls,
            shown: Controls::default(),
            inspection: Inspection::default(),
            positions: IdMap::default(),
        }
    }
    /// Call after the elements of the inspection changed.
    pub(crate) fn index(&mut self) {
        let elements = self.inspection.elements.iter().enumerate();
        self.positions = elements.map(|(index, e)| (e.id, index)).collect();
    }
    fn get(&self, id: ElementId) -> Option<&InspectedElement> {
        self.inspection.elements.get(*self.positions.get(&id)?)
    }
    fn change(&self, change: impl FnOnce(&mut Controls)) {
        let mut controls = self.controls.get();
        change(&mut controls);
        self.controls.set(controls);
    }
    fn header(&self, cx: &mut ViewContext<'_, Self>) -> Element {
        let Controls { picking, left, .. } = self.shown;
        let (side, name) = if left {
            (Icon::ARROW_RIGHT, "Move right")
        } else {
            (Icon::ARROW_LEFT, "Move left")
        };
        row()
            .padding(8.)
            .gap(4.)
            .align_items(AlignItems::CENTER)
            .child(
                button("Pick element")
                    .key("pick")
                    .variant(if picking {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Default
                    })
                    .on_click(cx.listener(|this, _, _| this.change(|c| c.picking = !c.picking))),
            )
            .child(column().flex_grow(1.))
            .child(
                icon_button(side)
                    .key("side")
                    .accessibility_label(name)
                    .on_click(cx.listener(|this, _, _| this.change(|c| c.left = !c.left))),
            )
            .child(
                icon_button(Icon::X)
                    .key("close")
                    .accessibility_label("Close")
                    .on_click(cx.listener(|this, _, _| this.change(|c| c.closed = true))),
            )
    }
    /// A row that selects its element.
    fn entry(
        cx: &ViewContext<'_, Self>,
        element: &InspectedElement,
        value: Option<String>,
    ) -> Element {
        let id = element.id;
        let line = row()
            .fill_width()
            .gap(8.)
            .align_items(AlignItems::CENTER)
            .child(cut(title(element)).flex_grow(1.).flex_basis(0.));
        button(match value {
            Some(value) => line.child(muted(value)),
            None => line,
        })
        .variant(ButtonVariant::Quiet)
        .padding_x(8.)
        .fill_width()
        .on_click(cx.listener(move |this, _, _| this.change(|c| c.selected = Some(id))))
    }
    fn element(&self, cx: &ViewContext<'_, Self>, selected: &InspectedElement) -> Element {
        let Bounds {
            x,
            y,
            width,
            height,
        } = selected.bounds;
        let section = section("element", title(selected))
            .child(property("Size", size([width, height])))
            .child(property(
                "Position",
                format!("{}, {}", number(x), number(y)),
            ))
            .child(property("Padding", edges(selected.padding)).child(swatch(PADDING)))
            .child(property("Margin", edges(selected.margin)).child(swatch(MARGIN)));
        let mut problems = self.inspection.problems.iter();
        let hidden = problems.find_map(|(id, problem)| match problem {
            LayoutProblem::CutOff(hidden) if *id == selected.id => Some(*hidden),
            _ => None,
        });
        let section = match hidden {
            Some(hidden) => section.child(property("Cut off", size(hidden)).child(swatch(CLIPPED))),
            None => section,
        };
        let parent = |element: &&InspectedElement| self.get(element.parent?);
        let parents = std::iter::successors(parent(&selected), parent).enumerate();
        section.child(
            column()
                .key("parents")
                .children(parents.map(|(index, parent)| Self::entry(cx, parent, None).key(index))),
        )
    }
    /// A counted section with a row for each of the first elements, or nothing without
    /// any.
    fn list(
        &self,
        cx: &ViewContext<'_, Self>,
        key: &'static str,
        title: &str,
        elements: &[(ElementId, String)],
    ) -> Option<Element> {
        let rows = elements.iter().take(LISTED).enumerate();
        let rows = rows.filter_map(|(index, (id, value))| {
            Some(Self::entry(cx, self.get(*id)?, Some(value.clone())).key(index))
        });
        let title = format!("{title} ({})", elements.len());
        (!elements.is_empty()).then(|| section(key, title).children(rows))
    }
    fn frames(&self) -> Element {
        let frames = &self.inspection.frames;
        let last = frames.last().copied().unwrap_or_default();
        let dropped: u32 = frames.iter().map(|frame| frame.dropped).sum();
        section("frames", "Frame times")
            .child(
                custom(Graph {
                    frames: frames.clone(),
                    interval: self.inspection.display_interval,
                })
                .key("graph")
                .margin_x(8.)
                .height(48.),
            )
            .children(
                phases(&last).map(|(name, time, color)| {
                    property(name, milliseconds(time)).child(swatch(color))
                }),
            )
            .child(property("Total", milliseconds(last.total())))
            .child(property("Views evaluated", last.evaluations.to_string()))
            .child(property("Dropped frames", dropped.to_string()))
    }
}
impl View for Panel {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let shown = &self.inspection;
        let find = |id: Option<ElementId>| id.and_then(|id| self.get(id));
        let mut body = column()
            .key("body")
            .flex_grow(1.)
            .flex_basis(0.)
            .min_height(0.)
            .scroll_y();
        if let Some(selected) = find(self.shown.selected) {
            body = body.child(self.element(cx, selected));
        }
        let target = find(shown.pointer_target);
        let mut pointer = named_property("Pointer", target, TARGET).key("target");
        if target.is_some_and(|target| target.disabled) {
            pointer = pointer.child(muted("disabled"));
        }
        let focus = named_property("Focus", find(shown.focus), FOCUS).key("focus");
        body = body
            .child(
                column()
                    .key("input")
                    .padding_y(8.)
                    .child(focus)
                    .child(pointer),
            )
            .child(self.frames());
        let (mut clipped, mut problems) = (Vec::new(), Vec::new());
        for (id, problem) in &shown.problems {
            match problem {
                LayoutProblem::CutOff(hidden) => clipped.push((*id, size(*hidden))),
                LayoutProblem::CannotScroll => problems.push((*id, "cannot scroll".into())),
                LayoutProblem::NoWidth => problems.push((*id, "has no width".into())),
                LayoutProblem::NoHeight => problems.push((*id, "has no height".into())),
            }
        }
        let mut containers: Vec<_> = shown
            .elements
            .iter()
            .filter_map(|element| Some((element, element.container_builds?)))
            .collect();
        containers.sort_by_key(|(_, builds)| std::cmp::Reverse(*builds));
        let containers: Vec<_> = containers
            .into_iter()
            .map(|(element, builds)| {
                let Bounds { width, height, .. } = content(element);
                (
                    element.id,
                    format!("{}, built {builds}×", size([width, height])),
                )
            })
            .collect();
        body = body
            .children(self.list(cx, "clipped", "Cut off", &clipped))
            .children(self.list(cx, "problems", "Layout problems", &problems))
            .children(self.list(cx, "containers", "Containers", &containers));
        let panel = column()
            .key("panel")
            .absolute()
            .top(0.)
            .bottom(0.)
            .width(WIDTH)
            .layout(|style| style.max_size.width = percent(1.))
            .background(ThemeColor::Surface)
            .border_color(ThemeColor::Border)
            .pointer_events(PointerEvents::Block)
            .child(self.header(cx))
            .child(body);
        stack()
            .fill_width()
            .fill_height()
            .child(custom(self.marks()).absolute().inset(0.))
            .child(if self.shown.left {
                panel.left(0.).border_right(1.)
            } else {
                panel.right(0.).border_left(1.)
            })
    }
}

fn section(key: &'static str, title: impl Into<String>) -> Element {
    column()
        .key(key)
        .padding_y(8.)
        .border_top(1.)
        .border_color(ThemeColor::Border)
        .child(
            cut(title)
                .text_role(TextRole::Subheading)
                .padding_x(8.)
                .padding_y(4.),
        )
}
fn property(name: &'static str, value: impl Into<String>) -> Element {
    row()
        .fill_width()
        .padding_x(8.)
        .padding_y(2.)
        .gap(8.)
        .align_items(AlignItems::CENTER)
        .child(muted(name).width(104.))
        .child(cut(value).flex_grow(1.).flex_basis(0.))
}
fn named_property(name: &'static str, element: Option<&InspectedElement>, color: Color) -> Element {
    let value = element.map_or_else(|| "None".into(), title);
    property(name, value).child(swatch(color))
}
/// Kind and key of an element, or its name when it has no key.
fn title(element: &InspectedElement) -> String {
    let kind = match element.view.map(short_type_name) {
        Some(view) if element.container_builds.is_some() => format!("Container in {view}"),
        Some(view) => view.to_owned(),
        None => format!("{:?}", element.kind),
    };
    let name = element.name.as_deref().and_then(|name| name.lines().next());
    match (&element.key, name) {
        (Some(Key::String(key)), _) => format!("{kind} #{key}"),
        (Some(Key::Integer(key)), _) => format!("{kind} #{key}"),
        (None, Some(name)) => {
            let name: String = name.chars().take(40).collect();
            format!("{kind} \"{name}\"")
        }
        (None, None) => kind,
    }
}
/// `app::panels::List<app::Row>` as `List`.
fn short_type_name(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}
/// The box inside border and padding.
fn content(element: &InspectedElement) -> Bounds {
    inset(inset(element.bounds, element.border), element.padding)
}
fn cut(text: impl Into<String>) -> Element {
    label(text).text_overflow(TextOverflow::Ellipsis)
}
fn muted(text: impl Into<String>) -> Element {
    label(text).color(ThemeColor::TextMuted)
}
/// The color that marks this in the content or the graph.
fn swatch(color: Color) -> Element {
    let [r, g, b, _] = color;
    column().size(8., 8.).background([r, g, b, 1.])
}
fn number(value: f32) -> String {
    let value = (value * 10.).round() / 10.;
    // Avoids "-0".
    (value + 0.).to_string()
}
fn size([width, height]: [f32; 2]) -> String {
    format!("{} × {}", number(width), number(height))
}
/// One number if all edges are equal, else top, right, bottom and left.
fn edges(edges: [f32; 4]) -> String {
    if edges.iter().all(|edge| *edge == edges[0]) {
        number(edges[0])
    } else {
        edges.map(number).join(" ")
    }
}
fn milliseconds(time: Duration) -> String {
    format!("{:.2} ms", time.as_secs_f64() * 1000.)
}

// Linear RGBA.
const CONTENT: Color = [0.05, 0.26, 1., 0.27];
const OUTLINE: Color = [0.05, 0.26, 1., 1.];
const PADDING: Color = [0.08, 0.58, 0.19, 0.43];
const MARGIN: Color = [1., 0.35, 0.05, 0.43];
const CLIPPED: Color = [1., 0.06, 0.06, 1.];
const FOCUS: Color = [0.58, 0.19, 1., 1.];
const TARGET: Color = [0.02, 0.64, 0.72, 1.];
fn phases(frame: &FrameTimes) -> [(&'static str, Duration, Color); 4] {
    [
        ("Evaluation", frame.evaluation, [0.05, 0.26, 1., 1.]),
        ("Layout", frame.layout, [0.08, 0.58, 0.19, 1.]),
        ("Preparation", frame.preparation, [1., 0.35, 0.05, 1.]),
        ("Painting", frame.painting, [0.58, 0.19, 1., 1.]),
    ]
}

/// The area between two rectangles.
#[derive(PartialEq)]
struct Ring {
    outer: Bounds,
    inner: Bounds,
    color: Color,
}
impl Ring {
    fn outline(outer: Bounds, width: f32, color: Color) -> Self {
        Self {
            outer,
            inner: inset(outer, [width; 4]),
            color,
        }
    }
}
/// Moves the top, right, bottom and left edges inward, or outward if negative.
fn inset(b: Bounds, [top, right, bottom, left]: [f32; 4]) -> Bounds {
    Bounds {
        x: b.x + left,
        y: b.y + top,
        width: (b.width - left - right).max(0.),
        height: (b.height - top - bottom).max(0.),
    }
}
/// Paints rings over the content.
#[derive(PartialEq)]
struct Marks(Vec<Ring>);
impl Panel {
    fn marks(&self) -> Marks {
        let shown = &self.inspection;
        let find = |id: Option<ElementId>| id.and_then(|id| self.get(id));
        let mut rings = Vec::new();
        for (id, problem) in &shown.problems {
            let Some(element) = self.get(*id) else {
                continue;
            };
            let line = match problem {
                LayoutProblem::CutOff(_) => 1.,
                _ => 2.,
            };
            // Also shows where a container without a size is.
            let b = element.bounds;
            let (width, height) = (b.width.max(4.), b.height.max(4.));
            let outer = Bounds { width, height, ..b };
            rings.push(Ring::outline(outer, line, CLIPPED));
        }
        if let Some(target) = find(shown.pointer_target) {
            rings.push(Ring::outline(target.bounds, 1., TARGET));
        }
        if let Some(focus) = find(shown.focus) {
            rings.push(Ring::outline(focus.bounds, 2., FOCUS));
        }
        if let Some(selected) = find(self.shown.selected) {
            let bounds = selected.bounds;
            let content = content(selected);
            let nothing = Bounds {
                width: 0.,
                height: 0.,
                ..content
            };
            rings.push(Ring {
                // A negative margin pulls the neighbours in and has no area.
                outer: inset(bounds, selected.margin.map(|edge| -edge.max(0.))),
                inner: bounds,
                color: MARGIN,
            });
            rings.push(Ring {
                outer: inset(bounds, selected.border),
                inner: content,
                color: PADDING,
            });
            rings.push(Ring {
                outer: content,
                inner: nothing,
                color: CONTENT,
            });
            rings.push(Ring::outline(bounds, 1., OUTLINE));
        }
        Marks(rings)
    }
}
impl CustomElement for Marks {
    type State = ();
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        (): &(),
        _: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError> {
        for Ring {
            outer,
            inner,
            color,
        } in &self.0
        {
            let (right, bottom) = (outer.x + outer.width, outer.y + outer.height);
            let (inner_right, inner_bottom) = (inner.x + inner.width, inner.y + inner.height);
            for [x0, y0, x1, y1] in [
                [outer.x, outer.y, right, inner.y],
                [outer.x, inner_bottom, right, bottom],
                [outer.x, inner.y, inner.x, inner_bottom],
                [inner_right, inner.y, right, inner_bottom],
            ] {
                if x1 > x0 && y1 > y0 {
                    paint.fill_rect(rxui_draw::Rect::new(x0, y0, x1 - x0, y1 - y0), *color)?;
                }
            }
        }
        Ok(())
    }
}
/// Stacked phase times of the last frames, oldest first, with a line at the display
/// interval.
#[derive(PartialEq)]
#[cfg_attr(not(feature = "rendering"), allow(dead_code))]
struct Graph {
    frames: Vec<FrameTimes>,
    interval: Duration,
}
impl CustomElement for Graph {
    type State = ();
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        (): &(),
        element: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError> {
        use rxui_draw::Rect;
        let b = element.content_bounds;
        let slowest = self.frames.iter().map(FrameTimes::total).max();
        // A frame that takes the whole interval fills a quarter to half of the graph.
        // A very slow one, such as the first, is cut off to keep the others visible.
        let top = slowest.unwrap_or_default();
        let top = top.clamp(self.interval * 2, self.interval * 4);
        let scale = b.height / top.as_secs_f32();
        let width = b.width / crate::ui::inspection::INSPECTED_FRAMES as f32;
        let bottom = b.y + b.height;
        for (index, frame) in self.frames.iter().enumerate() {
            let mut y = bottom;
            let x = b.x + index as f32 * width;
            for (_, time, color) in phases(frame) {
                let height = (time.as_secs_f32() * scale).min(y - b.y);
                y -= height;
                // Below a fraction of a pixel nothing would show.
                if height > 0.1 {
                    paint.fill_rect(Rect::new(x, y, (width - 0.5).max(0.5), height), color)?;
                }
            }
            if frame.dropped > 0 {
                paint.fill_rect(Rect::new(x, b.y, (width - 0.5).max(0.5), 3.), CLIPPED)?;
            }
        }
        let y = bottom - self.interval.as_secs_f32() * scale;
        paint.fill_rect(Rect::new(b.x, y, b.width, 1.), [1., 1., 1., 0.35])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::short_type_name;

    #[test]
    fn type_names_lose_their_paths_and_parameters() {
        assert_eq!(short_type_name("app::panels::List<app::Row>"), "List");
        assert_eq!(short_type_name("App"), "App");
    }
}
