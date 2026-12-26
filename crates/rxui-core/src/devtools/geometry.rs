//! Where on the screen a command acts.
use super::{
    inspect::{Inspected, Inspection, Rect, contains},
    protocol::{Element, Failure, id},
    select::{Selector, Target, ambiguous, describe, within},
};

/// What gets pointer input at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Hit {
    Nothing,
    Element(u32),
}
pub(super) type HitTest<'a> = &'a dyn Fn([f32; 2]) -> Hit;

/// A point for the pointer, and what it is for.
#[derive(Debug)]
pub(super) struct Spot {
    pub(super) at: [f32; 2],
    pub(super) element: Option<Element>,
    /// What gets the input. None where nothing takes it.
    pub(super) receives: Option<Element>,
}

/// Points of `rect`, its center first.
fn points(rect: Rect) -> impl Iterator<Item = [f32; 2]> {
    let steps = [0.5, 0.3, 0.7, 0.1, 0.9];
    let grid = steps.into_iter().flat_map(move |y| steps.map(|x| [x, y]));
    grid.map(move |[x, y]| [rect[0] + rect[2] * x, rect[1] + rect[3] * y])
}
fn out_of_view(element: &Inspected) -> Failure {
    Failure::new(
        "out-of-view",
        format!(
            "{} is out of view; scroll it into view first, with `scroll {} --into-view`",
            describe(element),
            id(element.id)
        ),
    )
}
/// Where the pointer reaches `target`, as far as nothing covers it.
pub(super) fn locate(
    inspection: &Inspection,
    hit: HitTest<'_>,
    target: &str,
) -> Result<Spot, Failure> {
    let listed = |element| Element::new(element, inspection.focus);
    let receiver = |at| match hit(at) {
        Hit::Element(id) => inspection.element(id),
        Hit::Nothing => None,
    };
    let selector = match Target::parse(target)? {
        Target::Point(at) => {
            let [width, height] = inspection.viewport;
            if !(0. ..width).contains(&at[0]) || !(0. ..height).contains(&at[1]) {
                let message = format!("{target} is outside the window of {width} by {height}");
                return Err(Failure::new("out-of-view", message));
            }
            return Ok(Spot {
                at,
                element: None,
                receives: receiver(at).map(listed),
            });
        }
        Target::Element(selector) => selector,
    };
    let element = selector.find(target, inspection)?;
    if element.is_disabled {
        let message = format!("{} is disabled", describe(element));
        return Err(Failure::new("disabled", message));
    }
    let visible = element.visible.ok_or_else(|| out_of_view(element))?;
    // The caption of a button and the button around a caption are both fine.
    let reaches = |hit: &Inspected| {
        within(inspection, hit.id, element.id) || within(inspection, element.id, hit.id)
    };
    let mut points = points(visible);
    let Some(at) = points.find(|at| receiver(*at).is_none_or(reaches)) else {
        let center = [visible[0] + visible[2] / 2., visible[1] + visible[3] / 2.];
        let by = match receiver(center) {
            Some(receiver) => describe(receiver),
            None => "something else".into(),
        };
        let message = format!("{} is covered by {by}", describe(element));
        return Err(Failure::new("covered", message));
    };
    Ok(Spot {
        at,
        element: Some(listed(element)),
        receives: receiver(at).map(listed),
    })
}

fn scrolls(element: &Inspected, axes: [bool; 2]) -> bool {
    (0..2).any(|axis| axes[axis] && element.range[axis] > 0.)
}
/// The area that a scroll of `target` moves: the element, the only area inside it, or
/// the closest one around it. Without a target it is the only area in the window.
pub(super) fn scroll_area<'a>(
    inspection: &'a Inspection,
    target: Option<&str>,
    axes: [bool; 2],
) -> Result<&'a Inspected, Failure> {
    let areas = || {
        let areas = inspection.elements.iter();
        areas.filter(|e| scrolls(e, axes) && e.visible.is_some())
    };
    let (inside, what): (Vec<_>, _) = match target {
        None => (areas().collect(), "in the window".to_owned()),
        Some(target) => {
            let element = Selector::parse(target)?.find(target, inspection)?;
            if scrolls(element, axes) {
                return Ok(element);
            }
            let inside: Vec<_> = areas()
                .filter(|area| within(inspection, area.id, element.id))
                .collect();
            if inside.is_empty() {
                return scroll_parent(inspection, element, axes).ok_or_else(|| {
                    let message = format!("{} is not in a scroll area", describe(element));
                    Failure::new("not-scrollable", message)
                });
            }
            (inside, format!("in {}", describe(element)))
        }
    };
    match inside[..] {
        [area] => Ok(area),
        [] => Err(Failure::new(
            "not-scrollable",
            format!("nothing scrolls {what}"),
        )),
        _ => Err(ambiguous(
            format!("{} areas scroll {what}", inside.len()),
            &inside,
            inspection.focus,
        )),
    }
}
pub(super) fn scroll_parent<'a>(
    inspection: &'a Inspection,
    element: &Inspected,
    axes: [bool; 2],
) -> Option<&'a Inspected> {
    inspection
        .parents(element.id)
        .find(|parent| scrolls(parent, axes))
}
/// A point where the wheel moves `area` and no other area inside it.
pub(super) fn wheel_point(
    inspection: &Inspection,
    hit: HitTest<'_>,
    area: &Inspected,
    axes: [bool; 2],
) -> Result<[f32; 2], Failure> {
    let visible = area.visible.ok_or_else(|| out_of_view(area))?;
    let free = |at: &[f32; 2]| {
        let uncovered = match hit(*at) {
            Hit::Nothing => true,
            Hit::Element(hit) => {
                within(inspection, hit, area.id) || within(inspection, area.id, hit)
            }
        };
        let mut inner = inspection.elements.iter().filter(|element| {
            element.id != area.id
                && scrolls(element, axes)
                && element.visible.is_some_and(|b| contains(b, *at))
                && within(inspection, element.id, area.id)
        });
        uncovered && inner.next().is_none()
    };
    points(visible).find(free).ok_or_else(|| {
        let message = format!(
            "{} is covered, or filled by another scroll area",
            describe(area)
        );
        Failure::new("covered", message)
    })
}
/// The shortest scroll of `area` that shows `element`.
pub(super) fn into_view(area: &Inspected, element: &Inspected) -> [f32; 2] {
    let view = area.visible.unwrap_or(area.rect);
    let axis = |start: f32, length: f32, view_start: f32, view_length: f32| {
        let before = start - view_start;
        let after = start + length - (view_start + view_length);
        if before < 0. {
            before
        } else if after > 0. {
            after.min(before)
        } else {
            0.
        }
    };
    let b = element.rect;
    [
        axis(b[0], b[2], view[0], view[2]),
        axis(b[1], b[3], view[1], view[3]),
    ]
}
