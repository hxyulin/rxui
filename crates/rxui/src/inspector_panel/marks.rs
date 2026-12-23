//! What the inspector paints over the content.
use super::*;
use crate::{CustomElement, FontWeight};

// Linear RGBA.
const OUTLINE: Color = [0.05, 0.26, 1., 1.];
const CONTENT: Color = [0.05, 0.26, 1., 0.27];
const PADDING: Color = [0.08, 0.58, 0.19, 0.3];
const MARGIN: Color = [1., 0.35, 0.05, 0.3];
pub(super) const FOCUS: Color = [0.58, 0.19, 1., 1.];
pub(super) const TARGET: Color = [0.02, 0.64, 0.72, 1.];
/// A control that is cut off.
const HIDDEN: Color = [1., 0.1, 0.09, 1.];
/// A layout mistake that can hide any content.
const BROKEN: Color = [1., 0.4, 0.02, 1.];

/// Tags on the canvas. More would cover what they describe.
const TAGS: usize = 24;
const TAG_HEIGHT: f32 = 16.;

pub(super) fn color(problem: &LayoutProblem) -> Color {
    match problem {
        LayoutProblem::CutOff(_) => HIDDEN,
        _ => BROKEN,
    }
}
/// Filled rectangles, in painting order.
#[derive(Default, PartialEq)]
pub(super) struct Marks(Vec<(Bounds, Color)>);
impl Marks {
    /// The area between two rectangles.
    fn ring(&mut self, outer: Bounds, inner: Bounds, color: Color) {
        let (right, bottom) = (outer.x + outer.width, outer.y + outer.height);
        let (inner_right, inner_bottom) = (inner.x + inner.width, inner.y + inner.height);
        for [x0, y0, x1, y1] in [
            [outer.x, outer.y, right, inner.y],
            [outer.x, inner_bottom, right, bottom],
            [outer.x, inner.y, inner.x, inner_bottom],
            [inner_right, inner.y, right, inner_bottom],
        ] {
            if x1 > x0 && y1 > y0 {
                let area = Bounds {
                    x: x0,
                    y: y0,
                    width: x1 - x0,
                    height: y1 - y0,
                };
                self.0.push((area, color));
            }
        }
    }
    fn outline(&mut self, outer: Bounds, width: f32, color: Color) {
        self.ring(outer, inset(outer, [width; 4]), color);
    }
    /// Only the corners, to stay apart from outlines around the same element.
    fn corners(&mut self, b: Bounds, color: Color) {
        let length = |side: f32| (side / 3.).min(9.);
        let (long, high) = (length(b.width), length(b.height));
        for x in [b.x, b.x + b.width - long] {
            for y in [b.y, b.y + b.height - 2.] {
                let (width, height) = (long, 2.);
                self.0.push((
                    Bounds {
                        x,
                        y,
                        width,
                        height,
                    },
                    color,
                ));
            }
        }
        for x in [b.x, b.x + b.width - 2.] {
            for y in [b.y, b.y + b.height - high] {
                let (width, height) = (2., high);
                self.0.push((
                    Bounds {
                        x,
                        y,
                        width,
                        height,
                    },
                    color,
                ));
            }
        }
    }
    /// Dashes along the edges.
    fn dashes(&mut self, b: Bounds, color: Color) {
        let (dash, gap, line) = (8., 5., 2.);
        let steps = |length: f32| {
            (0..(length / (dash + gap)).ceil() as usize).map(move |step| step as f32 * (dash + gap))
        };
        for x in steps(b.width) {
            for y in [b.y, b.y + b.height - line] {
                let width = dash.min(b.width - x);
                let area = Bounds {
                    x: b.x + x,
                    y,
                    width,
                    height: line,
                };
                self.0.push((area, color));
            }
        }
        for y in steps(b.height) {
            for x in [b.x, b.x + b.width - line] {
                let height = dash.min(b.height - y);
                let area = Bounds {
                    x,
                    y: b.y + y,
                    width: line,
                    height,
                };
                self.0.push((area, color));
            }
        }
    }
}
/// The part of `b` inside `area`, or none if it is elsewhere. At least a line, for an
/// element without a width or height.
fn part_inside(b: Bounds, area: Bounds) -> Option<Bounds> {
    // The start and length of the part along one axis.
    let along = |start: f32, length: f32, from: f32, space: f32| {
        let end = (start + length).min(from + space);
        let first = start.max(from);
        let inside = if length > 0. {
            end > first
        } else {
            end >= first
        };
        let length = (end - first).max(3.).min(space);
        (inside && space > 0.).then_some((first.min(from + space - length), length))
    };
    let (x, width) = along(b.x, b.width, area.x, area.width)?;
    let (y, height) = along(b.y, b.height, area.y, area.height)?;
    Some(Bounds {
        x,
        y,
        width,
        height,
    })
}
struct Tag {
    /// Its width is an estimate.
    area: Bounds,
    /// It ends at the right edge of the free space.
    ends_at_edge: bool,
    text: String,
    color: Color,
}
/// Places tags beside their elements and keeps them apart.
struct Tags {
    /// The window without the panel.
    free: Bounds,
    placed: Vec<Tag>,
}
impl Tags {
    fn add(&mut self, element: Bounds, text: String, color: Color) {
        let free = self.free;
        // Beside another element a tag would name the wrong one.
        let Some(element) = part_inside(element, free) else {
            return;
        };
        let width = (text.chars().count() as f32 * 5.4 + 10.).min(free.width);
        let above = element.y - TAG_HEIGHT - 1.;
        let below = element.y + element.height + 1.;
        let highest = (free.y + free.height - TAG_HEIGHT).max(free.y);
        let y = match () {
            () if above >= free.y => above,
            () if below <= highest => below,
            () => element.y,
        };
        let last = free.x + free.width - width;
        let area = Bounds {
            x: element.x.min(last),
            y: y.clamp(free.y, highest),
            width,
            height: TAG_HEIGHT,
        };
        let covered = |tag: &Tag| {
            let both = tag.area.intersection(area);
            both.width > 0. && both.height > 0.
        };
        if self.placed.len() < TAGS && !self.placed.iter().any(covered) {
            self.placed.push(Tag {
                area,
                ends_at_edge: element.x > last,
                text,
                color,
            });
        }
    }
}
impl Panel {
    /// The marks, and the tags that say what is marked. `panel` covers the content.
    pub(super) fn marks(&self, panel: Bounds) -> (Marks, Vec<Element>) {
        let shown = &self.inspection;
        let [width, height] = shown.viewport;
        let window = Bounds {
            width,
            height,
            ..Bounds::default()
        };
        let mut free = window;
        match self.shown.dock {
            _ if self.shown.picking => {}
            Dock::Left => (free.x, free.width) = (panel.width, width - panel.width),
            Dock::Right => free.width -= panel.width,
            Dock::Bottom => free.height -= panel.height,
        }
        let mut marks = Marks::default();
        let mut tags = Tags {
            free,
            placed: Vec::new(),
        };
        let highlighted = self.shown.highlighted.filter(|id| self.get(*id).is_some());
        let element = highlighted.or(self.shown.selected);
        let element = element.and_then(|id| self.get(id));
        if let Some(element) = element {
            let b = element.bounds;
            // Scrolled out of view, it lies over or under other content.
            let problem = self.problems.iter().any(|(id, _)| *id == element.id);
            let part = element.visible_bounds;
            let part = part.or_else(|| self.scrolled_part(element, window).filter(|_| problem));
            if let Some(part) = part {
                let title = self.short_title(element);
                let text = format!("{title}  {}", size([b.width, b.height]));
                tags.add(part, text, OUTLINE);
            }
        }
        if let Some(element) = element {
            let b = element.bounds;
            let content = content(element);
            let nothing = Bounds {
                width: 0.,
                height: 0.,
                ..content
            };
            // A negative margin pulls the neighbours in and has no area.
            let margin = inset(b, element.margin.map(|edge| -edge.max(0.)));
            marks.ring(margin, b, MARGIN);
            marks.ring(inset(b, element.border), content, PADDING);
            marks.ring(content, nothing, CONTENT);
            marks.outline(b, 1., OUTLINE);
        }
        // The highlighted element stands out from the others.
        let fade = |id: ElementId, [r, g, b, a]: Color| match highlighted {
            Some(highlighted) if highlighted != id => [r, g, b, a * 0.3],
            _ => [r, g, b, a],
        };
        let problems = self.problems.iter().filter(|_| !self.shown.picking);
        for (id, problem) in problems {
            let Some(marked) = self.get(*id) else {
                continue;
            };
            let Some(part) = self.scrolled_part(marked, window) else {
                continue;
            };
            let color = color(problem);
            match problem {
                LayoutProblem::CutOff(_) => {
                    let visible = marked.visible_bounds;
                    let hidden = visible.unwrap_or(Bounds {
                        width: 0.,
                        height: 0.,
                        ..part
                    });
                    // The part that nobody sees, and a bar where it is cut.
                    let [r, g, b, _] = color;
                    marks.ring(part, hidden, fade(*id, [r, g, b, 0.22]));
                    let v = visible.unwrap_or(part);
                    marks.outline(v, 1., fade(*id, color));
                    let m = marked.bounds;
                    let cut = |cut: bool| if cut { 3. } else { 0. };
                    let bar = [
                        cut(m.y < v.y - 0.5),
                        cut(m.x + m.width > v.x + v.width + 0.5),
                        cut(m.y + m.height > v.y + v.height + 0.5),
                        cut(m.x < v.x - 0.5),
                    ];
                    marks.ring(v, inset(v, bar), fade(*id, color));
                }
                LayoutProblem::CannotScroll => marks.dashes(part, fade(*id, color)),
                _ => marks.0.push((part, fade(*id, color))),
            }
            if highlighted.is_none() && self.shown.selected != Some(*id) {
                tags.add(part, self.short(marked, problem), color);
            }
        }
        let find = |id: Option<ElementId>| id.and_then(|id| self.get(id));
        if let Some(target) = find(shown.pointer_target).filter(|_| !self.shown.picking) {
            marks.corners(inset(target.bounds, [-1.; 4]), fade(target.id, TARGET));
        }
        if let Some(focus) = find(shown.focus).filter(|_| !self.shown.picking) {
            marks.outline(inset(focus.bounds, [-4.; 4]), 2., fade(focus.id, FOCUS));
        }
        let tags = tags.placed.into_iter().enumerate().map(|(index, tag)| {
            let label = label(tag.text).key(index).absolute();
            let label = match tag.ends_at_edge {
                true => label.right(width - free.x - free.width),
                false => label.left(tag.area.x),
            };
            label
                .top(tag.area.y)
                .height(TAG_HEIGHT)
                .max_width((free.x + free.width - tag.area.x).max(0.))
                .text_overflow(TextOverflow::Ellipsis)
                .padding_x(5.)
                .radius(3.)
                .text_role(TextRole::Caption)
                .font_weight(FontWeight::MEDIUM)
                .background(tag.color)
                .color(match tag.color == BROKEN {
                    true => [0.01, 0.01, 0.01, 1.],
                    false => [1.; 4],
                })
        });
        (marks, tags.collect())
    }
    /// The part of an element that no scroll area around it has scrolled away.
    fn scrolled_part(&self, element: &InspectedElement, window: Bounds) -> Option<Bounds> {
        let areas = self.parents(element).map(|parent| {
            let [x, y] = parent.scroll_range.map(|range| range > 0.);
            let (b, all) = (parent.bounds, window);
            let (x, width) = if x {
                (b.x, b.width)
            } else {
                (all.x, all.width)
            };
            let (y, height) = if y {
                (b.y, b.height)
            } else {
                (all.y, all.height)
            };
            Bounds {
                x,
                y,
                width,
                height,
            }
        });
        part_inside(element.bounds, areas.fold(window, Bounds::intersection))
    }
    fn short_title(&self, element: &InspectedElement) -> String {
        let title = title(element);
        match title.char_indices().nth(40) {
            Some((end, _)) => format!("{}…", &title[..end]),
            None => title,
        }
    }
}
impl CustomElement for Marks {
    type State = ();
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        (): &(),
        _: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError> {
        let rects = self.0.iter().map(|(b, color)| {
            rxui_draw::ShapeDraw::rect(rxui_draw::Rect::new(b.x, b.y, b.width, b.height), *color)
        });
        paint.draw_shapes(&rects.collect::<Vec<_>>())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds([x, y, width, height]: [f32; 4]) -> Bounds {
        Bounds {
            x,
            y,
            width,
            height,
        }
    }
    /// The area of the tag of an element, in a window that is 400 by 300 with the panel
    /// at the right from 250 on.
    fn tag(element: [f32; 4]) -> Option<Bounds> {
        let mut tags = Tags {
            free: bounds([0., 0., 250., 300.]),
            placed: Vec::new(),
        };
        tags.add(bounds(element), "fully hidden".into(), HIDDEN);
        tags.placed.pop().map(|tag| tag.area)
    }
    #[test]
    fn a_tag_touches_its_element() {
        for element in [
            [20., 100., 60., 20.],
            [20., 0., 60., 20.],
            [20., 0., 60., 300.],
            [20., 290., 60., 40.],
            [-50., 100., 60., 20.],
            // Partly under the panel.
            [240., 100., 60., 20.],
            // Without a height, at the edges of the window too.
            [20., 0., 60., 0.],
            [20., 300., 60., 0.],
        ] {
            let tag = tag(element).unwrap();
            let near = inset(bounds(element), [-5.; 4]).intersection(tag);
            assert!(near.width > 0. && near.height > 0., "{element:?} {tag:?}");
            assert!(tag.x >= 0. && tag.x + tag.width <= 250., "{tag:?}");
            assert!(tag.y >= 0. && tag.y + tag.height <= 300., "{tag:?}");
        }
    }
    #[test]
    fn an_element_out_of_view_or_under_the_panel_has_no_tag() {
        for element in [
            [20., -80., 60., 20.],
            [20., -20., 60., 20.],
            [20., 300., 60., 20.],
            [-80., 100., 60., 20.],
            [250., 100., 60., 20.],
            [500., 100., 60., 20.],
            [20., -1., 60., 0.],
        ] {
            assert_eq!(tag(element), None, "{element:?}");
        }
    }
}
