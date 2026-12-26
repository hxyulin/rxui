//! What the connection does on the thread of the windows. Each function is short work: anything
//! that waits runs in `session` on a connection's own thread.
use super::{
    geometry::{self, Hit, Spot},
    inspect::{Inspected, Inspection},
    keys::Press,
    protocol::{self, Details, Element, Failure, Problem, Sample, TreeEntry, Why, id},
    select::Selector,
};
use crate::{
    KeyCode, KeyEvent, Modifiers, PointerButton, RawKeyEvent, Window, WindowEvent, WindowId,
    Windows, embed, trace,
};
use serde::Serialize;
use std::{collections::HashMap, time::Duration};

/// What shows the windows, as the tools see it.
pub(crate) trait Access {
    fn contents(&mut self) -> &mut Windows;
    /// Nothing of it is on the screen, so it draws no frames.
    fn is_hidden(&mut self, id: WindowId) -> bool;
    /// Time between two frames of the display.
    fn interval(&mut self, id: WindowId) -> Duration;
    /// Asks the system for another size.
    fn resize(&mut self, id: WindowId, size: [f32; 2]);
    /// The time for input, on the clock of the windows.
    fn time(&self) -> Duration;
    /// Brings the elements up to date without drawing them.
    fn advance(&mut self, id: WindowId);
    /// All pixels of the window, see [`embed::picture`].
    fn picture(&mut self, id: WindowId) -> Vec<u8>;
}
/// The picture of a window for the tools. It does not count as a frame of the application.
pub(crate) fn picture(window: &mut Window, engine: &mut dyn crate::text::TextEngine) -> Vec<u8> {
    let pixels = trace::quietly(|| embed::picture(window, engine));
    engine.upload_again();
    // The window draws everything again, which nobody asked for.
    trace::asks_frame(window.identity);
    pixels
}

fn closed() -> Failure {
    Failure::new("closed", "the window has closed")
}
fn content(access: &mut dyn Access, id: WindowId) -> Result<&mut Window, Failure> {
    let time = access.time();
    let window = access.contents().get(id).ok_or_else(closed)?;
    window.set_time(time);
    Ok(window)
}
/// The windows of the application, without those of the inspector.
pub(super) fn ids(access: &mut dyn Access) -> Vec<WindowId> {
    let contents = access.contents();
    let all: Vec<_> = contents.ids().collect();
    let is_shown = |id: &WindowId| contents.get(*id).is_some_and(|window| !window.is_tool);
    all.into_iter().filter(is_shown).collect()
}

#[derive(Serialize)]
pub(super) struct WindowInfo {
    id: u64,
    title: String,
    /// In logical pixels.
    size: [f64; 2],
    scale: f64,
    active: bool,
    hidden: bool,
}
pub(super) fn windows(access: &mut dyn Access) -> Vec<WindowInfo> {
    let mut all = Vec::new();
    for id in ids(access) {
        let hidden = access.is_hidden(id);
        let Some(window) = access.contents().get(id) else {
            continue;
        };
        all.push(WindowInfo {
            id: id.number(),
            title: window.title_text.clone(),
            size: window.tree.scene.size.map(super::round),
            scale: super::round(window.tree.scene.scale_factor),
            active: window.known().has_focus,
            hidden,
        });
    }
    all
}
/// The window with this number, or the only one.
pub(super) fn window(access: &mut dyn Access, id: Option<u64>) -> Result<WindowId, Failure> {
    let mut open = ids(access);
    open.retain(|window| id.is_none_or(|id| window.number() == id));
    match (&open[..], id) {
        ([window], _) => Ok(*window),
        ([], Some(id)) => Err(Failure::new(
            "no-window",
            format!("there is no window {id}"),
        )),
        ([], None) => Err(Failure::new(
            "no-window",
            "the application has no open window",
        )),
        _ => {
            let list = windows(access);
            let list: Vec<_> = (list.iter())
                .map(|w| format!("{} {:?}", w.id, w.title))
                .collect();
            let message = format!("several windows are open, choose one: {}", list.join(", "));
            Err(Failure::new("ambiguous-window", message))
        }
    }
}
/// Whether the window shows the latest state. One that draws no frames gets there at once.
pub(super) fn settle(access: &mut dyn Access, window: WindowId) -> Result<bool, Failure> {
    if content(access, window)?.needs_frame() && access.is_hidden(window) {
        for _ in 0..8 {
            access.advance(window);
            if !content(access, window)?.needs_frame() {
                break;
            }
        }
    }
    Ok(!content(access, window)?.needs_frame())
}
/// `element` with the state that assistive technology gets.
fn listed(window: &Window, element: &Inspected, focus: Option<u32>, values: bool) -> Element {
    let mut listed = Element::new(element, focus);
    let e = element.e;
    let input = window.tree.input(e);
    let text = window.tree.texts[e as usize].as_str();
    let input = input.map(|input| (text, input.spec.is_password));
    listed.describe(&window.facts_now(e), input, values);
    listed
}
pub(super) fn tree(
    access: &mut dyn Access,
    window: WindowId,
    root: Option<&str>,
    all: bool,
    values: bool,
) -> Result<Vec<TreeEntry>, Failure> {
    let window = content(access, window)?;
    let inspection = window.inspect();
    let root = root
        .map(|text| Selector::parse(text)?.find(text, &inspection))
        .transpose()?;
    let root = root.map(|element| element.id);
    // Depth below each element, and the closest listed one.
    let mut places: HashMap<u32, (usize, Option<u32>)> = HashMap::new();
    let mut entries = Vec::new();
    for element in protocol::subtree(&inspection, root) {
        let place = element.parent.and_then(|parent| places.get(&parent));
        let (depth, parent) = place.copied().unwrap_or_default();
        if !all && root != Some(element.id) && !protocol::notable(element) {
            places.insert(element.id, (depth, parent));
            continue;
        }
        places.insert(element.id, (depth + 1, Some(element.id)));
        entries.push(TreeEntry {
            depth,
            parent: parent.map(id),
            element: listed(window, element, inspection.focus, values),
        });
    }
    Ok(entries)
}
pub(super) fn details(
    access: &mut dyn Access,
    window: WindowId,
    text: &str,
    values: bool,
) -> Result<Details, Failure> {
    let window = content(access, window)?;
    let inspection = window.inspect();
    let element = Selector::parse(text)?.find(text, &inspection)?;
    let facts = window.details(element.id).ok_or_else(closed)?;
    let listed = listed(window, element, inspection.focus, values);
    let mut details = Details::new(element, listed, &facts);
    let problems = inspection.problems.iter();
    let problems = problems.filter(|problem| problem.element == Some(element.id));
    details.problems = problems.map(|problem| problem.message.clone()).collect();
    details.parents = (inspection.parents(element.id))
        .map(|parent| Element::new(parent, inspection.focus))
        .collect();
    Ok(details)
}
pub(super) fn why(
    access: &mut dyn Access,
    window: WindowId,
    text: &str,
    values: bool,
) -> Result<Why, Failure> {
    let window = content(access, window)?;
    let inspection = window.inspect();
    let element = Selector::parse(text)?.find(text, &inspection)?;
    let facts = window.details(element.id).ok_or_else(closed)?;
    let listed = listed(window, element, inspection.focus, values);
    Ok(Why::new(element, listed, facts))
}
pub(super) fn problems(access: &mut dyn Access, window: WindowId) -> Result<Vec<Problem>, Failure> {
    let inspection = content(access, window)?.inspect();
    let element = |id| Some(Element::new(inspection.element(id)?, inspection.focus));
    let problems = inspection.problems.iter().map(|problem| Problem {
        problem: problem.kind,
        message: problem.message.clone(),
        place: problem.place.clone(),
        element: problem.element.and_then(element),
    });
    Ok(problems.collect())
}

/// The pixels of a window.
pub(super) struct Shot {
    pub(super) pixels: Vec<u8>,
    pub(super) width: usize,
    pub(super) scale: f64,
    /// Left, top, right and bottom of the wanted part in pixels.
    pub(super) crop: [usize; 4],
}
pub(super) fn screenshot(
    access: &mut dyn Access,
    window: WindowId,
    element: Option<&str>,
) -> Result<Shot, Failure> {
    let content = content(access, window)?;
    let [width, height] = content.physical_size();
    let scale = content.tree.scene.scale_factor;
    let crop = match element {
        None => [0, 0, width, height],
        Some(text) => {
            let inspection = content.inspect();
            let element = Selector::parse(text)?.find(text, &inspection)?;
            let Some([x, y, w, h]) = element.visible else {
                return Err(Failure::new(
                    "out-of-view",
                    format!("{text} is out of view"),
                ));
            };
            let edge = |v: f32, limit: usize| (v.max(0.) as usize).min(limit);
            [
                edge((x * scale).floor(), width),
                edge((y * scale).floor(), height),
                edge(((x + w) * scale).ceil(), width),
                edge(((y + h) * scale).ceil(), height),
            ]
        }
    };
    if crop[0] >= crop[2] || crop[1] >= crop[3] {
        return Err(Failure::new("empty", "there is nothing to draw"));
    }
    Ok(Shot {
        pixels: access.picture(window),
        width,
        scale: super::round(scale),
        crop,
    })
}

fn hit(window: &Window, at: [f32; 2]) -> Hit {
    let element = window.tree.hit(at);
    element.map_or(Hit::Nothing, |e| {
        Hit::Element(window.tree.heads[e as usize].birth)
    })
}
/// Finds `target` for the pointer.
pub(super) fn locate(
    access: &mut dyn Access,
    window: WindowId,
    target: &str,
) -> Result<Spot, Failure> {
    let window = content(access, window)?;
    geometry::locate(&window.inspect(), &|at| hit(window, at), target)
}
/// Input reaches only a window that is active. A script must not take the keyboard from the user,
/// so the application is told that the window has the focus, and the system is not.
fn activate(access: &mut dyn Access, window: WindowId) -> Result<(), Failure> {
    let has_focus = |window: &mut Window| window.known().has_focus;
    if has_focus(content(access, window)?) {
        return Ok(());
    }
    for other in ids(access) {
        if other != window
            && let Ok(other) = content(access, other)
            && has_focus(other)
        {
            other.window_event(WindowEvent::Focus(false));
        }
    }
    content(access, window)?.window_event(WindowEvent::Focus(true));
    Ok(())
}
pub(super) fn move_pointer(
    access: &mut dyn Access,
    window: WindowId,
    at: [f32; 2],
) -> Result<(), Failure> {
    content(access, window)?.pointer_moved(at);
    Ok(())
}
pub(super) fn release(
    access: &mut dyn Access,
    window: WindowId,
    button: PointerButton,
) -> Result<(), Failure> {
    content(access, window)?.pointer_released(button);
    Ok(())
}
pub(super) fn click(
    access: &mut dyn Access,
    window: WindowId,
    target: &str,
    which: protocol::Button,
    count: u8,
) -> Result<Spot, Failure> {
    let spot = locate(access, window, target)?;
    let which = match which {
        protocol::Button::Left => PointerButton::Primary,
        protocol::Button::Middle => PointerButton::Middle,
        protocol::Button::Right => PointerButton::Secondary,
    };
    activate(access, window)?;
    let window = content(access, window)?;
    window.pointer_moved(spot.at);
    for _ in 0..count {
        window.pointer_pressed(which);
        window.pointer_released(which);
    }
    Ok(spot)
}
/// Presses the left button on `target` and leaves it down.
pub(super) fn grab(
    access: &mut dyn Access,
    window: WindowId,
    target: &str,
) -> Result<Spot, Failure> {
    let spot = locate(access, window, target)?;
    activate(access, window)?;
    let window = content(access, window)?;
    window.pointer_moved(spot.at);
    window.pointer_pressed(PointerButton::Primary);
    Ok(spot)
}

/// Presses and releases keys one after the other, as a keyboard does.
pub(super) fn press(
    access: &mut dyn Access,
    window: WindowId,
    presses: &[Press],
) -> Result<(), Failure> {
    activate(access, window)?;
    let window = content(access, window)?;
    for press in presses {
        let wanted = press.modifiers;
        let held = [
            (wanted.control, KeyCode::ControlLeft),
            (wanted.alt, KeyCode::AltLeft),
            (wanted.shift, KeyCode::ShiftLeft),
            (wanted.meta, KeyCode::Other),
        ];
        let held = || held.iter().filter(|(is_held, _)| *is_held);
        let event = KeyEvent {
            key: press.key,
            modifiers: wanted,
            is_repeat: false,
        };
        if window.tool_key(event) {
            continue;
        }
        window.set_modifiers(wanted);
        for (_, code) in held() {
            window.raw_key(RawKeyEvent::new(*code, true));
        }
        if !window.raw_key(RawKeyEvent::new(press.code, true)) {
            let used = window.key_pressed(event);
            if let Some(text) = press.text.as_deref().filter(|_| !used) {
                window.text_committed(text);
            }
        }
        window.raw_key(RawKeyEvent::new(press.code, false));
        for (_, code) in held() {
            window.raw_key(RawKeyEvent::new(*code, false));
        }
        window.set_modifiers(Modifiers::default());
    }
    Ok(())
}
/// Fails unless typed text goes somewhere.
pub(super) fn require_text_focus(access: &mut dyn Access, window: WindowId) -> Result<(), Failure> {
    let window = content(access, window)?;
    // A view that draws its own text takes compositions too.
    if window.focused_input().is_some() || window.takes_composition() {
        return Ok(());
    }
    Err(Failure::new(
        "no-text-focus",
        "no text input has the focus; name one with `into`, or send keys with `key`",
    ))
}

/// A scroll area and the pointer position that scrolls it.
#[derive(Clone, Debug)]
pub(super) struct Area {
    pub(super) id: u32,
    pub(super) element: Element,
    pub(super) at: [f32; 2],
    pub(super) offset: [f32; 2],
    pub(super) range: [f32; 2],
}
pub(super) fn scroll_area(
    access: &mut dyn Access,
    window: WindowId,
    target: Option<&str>,
    axes: [bool; 2],
) -> Result<Area, Failure> {
    let window = content(access, window)?;
    let inspection = window.inspect();
    let area = geometry::scroll_area(&inspection, target, axes)?;
    area_at(&inspection, window, area, axes)
}
fn area_at(
    inspection: &Inspection,
    window: &Window,
    area: &Inspected,
    axes: [bool; 2],
) -> Result<Area, Failure> {
    Ok(Area {
        id: area.id,
        element: Element::new(area, inspection.focus),
        at: geometry::wheel_point(inspection, &|at| hit(window, at), area, axes)?,
        offset: area.offset,
        range: area.range,
    })
}
/// Offset and range of an area, as far as it is still there.
pub(super) fn scroll_state(
    access: &mut dyn Access,
    window: WindowId,
    area: u32,
) -> Result<([f32; 2], [f32; 2]), Failure> {
    let inspection = content(access, window)?.inspect();
    let gone = || Failure::new("not-found", "the scroll area was removed");
    let area = inspection.element(area).ok_or_else(gone)?;
    Ok((area.offset, area.range))
}
/// Turns the wheel at `at` as a trackpad does, by logical pixels.
pub(super) fn wheel(
    access: &mut dyn Access,
    window: WindowId,
    at: [f32; 2],
    delta: [f32; 2],
) -> Result<(), Failure> {
    activate(access, window)?;
    let window = content(access, window)?;
    window.pointer_moved(at);
    window.wheel(delta);
    Ok(())
}
/// The areas around `target`, from the inside out, and its number.
pub(super) fn areas_around(
    access: &mut dyn Access,
    window: WindowId,
    target: &str,
) -> Result<(Vec<u32>, u32), Failure> {
    let inspection = content(access, window)?.inspect();
    let element = Selector::parse(target)?.find(target, &inspection)?.id;
    let areas = inspection
        .parents(element)
        .filter(|parent| parent.scrolls());
    Ok((areas.map(|parent| parent.id).collect(), element))
}
/// Scrolls one area until `element` is inside of what it shows.
pub(super) fn scroll_to(
    access: &mut dyn Access,
    window: WindowId,
    area: u32,
    element: u32,
) -> Result<Area, Failure> {
    let content = content(access, window)?;
    let inspection = content.inspect();
    let gone = || Failure::new("not-found", "the element was removed");
    let element = inspection.element(element).ok_or_else(gone)?;
    let area = inspection.element(area).ok_or_else(gone)?;
    let delta = geometry::into_view(area, element);
    let place = area_at(&inspection, content, area, [true; 2])?;
    if delta != [0.; 2] {
        wheel(access, window, place.at, delta)?;
    }
    Ok(place)
}

/// Asks the system for another size.
pub(super) fn resize(
    access: &mut dyn Access,
    window: WindowId,
    size: [f32; 2],
) -> Result<(), Failure> {
    content(access, window)?;
    access.resize(window, size);
    Ok(())
}
pub(super) fn size(access: &mut dyn Access, window: WindowId) -> Result<[f32; 2], Failure> {
    Ok(content(access, window)?.tree.scene.size)
}

/// Work that has not finished.
#[derive(Default)]
pub(super) struct Pending {
    /// What waits, with the window that asks for frames because of it.
    pub(super) what: Vec<(Option<u64>, String)>,
    /// The windows that ask for a frame now.
    pub(super) busy: Vec<u64>,
    /// Background tasks that have not finished.
    pub(super) tasks: usize,
}
pub(super) fn pending(access: &mut dyn Access, only: Option<WindowId>) -> Result<Pending, Failure> {
    let mut pending = Pending::default();
    let windows = match only {
        Some(window) => vec![window],
        None => ids(access),
    };
    for id in windows {
        settle(access, id)?;
        let hidden = match access.is_hidden(id) {
            true => ", which cannot advance while the window is hidden",
            false => "",
        };
        let window = content(access, id)?;
        // One that starts later, such as the next step of an animation, counts too.
        if !window.needs_frame() && !window.has_motion() {
            continue;
        }
        let mut reasons = window.frame_reasons();
        if reasons.is_empty() {
            reasons.push("a change");
        }
        let number = id.number();
        pending.busy.push(number);
        let what = format!("window {number} draws for: {}{hidden}", reasons.join(", "));
        pending.what.push((Some(number), what));
    }
    pending.tasks = crate::tasks::running();
    Ok(pending)
}

pub(super) struct Recorded {
    pub(super) frames: Vec<Sample>,
    /// Number of the next frame.
    pub(super) next: u64,
    pub(super) interval: Duration,
}
pub(super) fn frames(
    access: &mut dyn Access,
    window: WindowId,
    since: u64,
    has_causes: bool,
) -> Result<Recorded, Failure> {
    content(access, window)?;
    let (frames, next) = trace::frames_since(window, since);
    Ok(Recorded {
        frames: (frames.iter())
            .map(|frame| Sample::new(frame, has_causes))
            .collect(),
        next,
        interval: access.interval(window),
    })
}
