//! What the connection does on the UI thread. Each function is short work: anything
//! that waits runs in `session` on a connection's own thread.
use super::{
    super::{
        HostedUi, HostedWindow, Wake,
        window_input::{HostInput, KeyStroke},
    },
    geometry::{self, Hit, Spot},
    keys::{self, Press},
    protocol::{self, Details, Element, Failure, Problem, TreeEntry, id},
    select::{Selector, parents},
};
use crate::{ElementId, FrameTimes, InspectedElement, Inspection, Runtime, UiPainter};
use rxui_draw::{Framebuffer, FramebufferOptions, wgpu};
use rxui_host::{
    WindowContext,
    winit::{
        dpi::{LogicalSize, PhysicalPosition},
        event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
        keyboard::{Key, ModifiersState},
        window::WindowId as NativeWindowId,
    },
};
use serde::Serialize;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// The host, without its type parameter.
pub(super) trait Access {
    fn parts(&mut self) -> Parts<'_>;
    fn native(&self, id: NativeWindowId) -> Option<&WindowContext>;
    /// Delivers finished tasks, runs effects and lays the window out, until none of
    /// them causes another.
    fn update(&mut self, id: NativeWindowId);
    /// Sends input the way native input arrives. Nothing happens once the window closed.
    fn input(&mut self, id: NativeWindowId, input: HostInput<'_>);
}
pub(super) struct Parts<'a> {
    pub(super) runtime: &'a mut Runtime,
    pub(super) painter: Option<&'a mut UiPainter>,
    pub(super) windows: &'a mut HashMap<NativeWindowId, HostedWindow>,
    pub(super) requests: &'a mut FrameRequests,
    /// Finished tasks wait for their delivery.
    pub(super) tasks_behind: bool,
}
/// Since when views have asked for every frame.
#[derive(Default)]
pub(super) struct FrameRequests(HashMap<crate::MountId, (NativeWindowId, Instant)>);
/// A view that has asked for every frame for this long does not stop by itself.
const ENDLESS: Duration = Duration::from_secs(2);
impl FrameRequests {
    pub(super) fn observe(
        &mut self,
        window: NativeWindowId,
        requests: &[(crate::MountId, &'static str)],
        now: Instant,
    ) {
        let asks = |id: &crate::MountId| requests.iter().any(|(mount, _)| mount == id);
        self.0.retain(|id, (from, _)| *from != window || asks(id));
        for (mount, _) in requests {
            self.0.entry(*mount).or_insert((window, now));
        }
    }
    pub(super) fn endless(&self, mount: crate::MountId, now: Instant) -> bool {
        let since = self.0.get(&mount);
        since.is_some_and(|(_, since)| now.duration_since(*since) >= ENDLESS)
    }
}

fn closed() -> Failure {
    Failure::new("closed", "the window has closed")
}
fn failed(error: impl std::fmt::Display) -> Failure {
    Failure::new("failed", error.to_string())
}

#[derive(Serialize)]
pub(super) struct Window {
    id: u64,
    title: String,
    /// Logical size.
    size: [f64; 2],
    scale: f64,
    active: bool,
    /// Nothing of it is on the screen, so it draws no frames.
    hidden: bool,
}
pub(super) fn windows(access: &mut dyn Access) -> Vec<Window> {
    let open = access.parts().windows.iter();
    let open = open.filter(|(_, window)| !window.life.closing.get() && window.ui.is_some());
    let mut open: Vec<_> = open
        .map(|(native, window)| (*native, window.life.id.serial, window.life.active.get()))
        .collect();
    open.sort_unstable_by_key(|(_, id, _)| *id);
    open.into_iter()
        .filter_map(|(native, id, active)| {
            let native = access.native(native)?;
            let size = native.metrics().logical_size();
            Some(Window {
                id,
                title: native.window().title(),
                size: [size.width, size.height],
                scale: native.metrics().scale_factor(),
                active,
                hidden: !native.can_present(),
            })
        })
        .collect()
}
/// The window with this number, or the only one.
pub(super) fn window(access: &mut dyn Access, id: Option<u64>) -> Result<NativeWindowId, Failure> {
    let open = access.parts().windows.iter();
    let open: Vec<_> = open
        .filter(|(_, window)| !window.life.closing.get() && window.ui.is_some())
        .filter(|(_, window)| id.is_none_or(|id| window.life.id.serial == id))
        .map(|(native, _)| *native)
        .collect();
    match (&open[..], id) {
        ([native], _) => Ok(*native),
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
            let list: Vec<_> = list
                .iter()
                .map(|w| format!("{} {:?}", w.id, w.title))
                .collect();
            let message = format!("several windows are open, choose one: {}", list.join(", "));
            Err(Failure::new("ambiguous-window", message))
        }
    }
}
fn hosted(
    access: &mut dyn Access,
    window: NativeWindowId,
) -> Result<(&mut dyn HostedUi, &mut Runtime), Failure> {
    let parts = access.parts();
    let window = parts.windows.get_mut(&window).ok_or_else(closed)?;
    let ui = window.ui.as_mut().ok_or_else(closed)?;
    Ok((ui.as_mut(), parts.runtime))
}
/// The current state of a window.
pub(super) fn inspect(
    access: &mut dyn Access,
    window: NativeWindowId,
) -> Result<Inspection, Failure> {
    access.update(window);
    Ok(hosted(access, window)?.0.inspect())
}
/// `element` with the state from its accessibility node.
fn listed(
    ui: &dyn HostedUi,
    element: &InspectedElement,
    focus: Option<ElementId>,
    values: bool,
) -> Element {
    let mut listed = Element::new(element, focus);
    if let Some(node) = ui.semantic_node(element.id) {
        listed.describe(element.kind, &node, ui.input_value(element.id), values);
    }
    listed
}
pub(super) fn tree(
    access: &mut dyn Access,
    window: NativeWindowId,
    root: Option<&str>,
    all: bool,
    values: bool,
) -> Result<Vec<TreeEntry>, Failure> {
    let inspection = inspect(access, window)?;
    let root = root
        .map(|text| Selector::parse(text)?.find(text, &inspection))
        .transpose()?;
    let root = root.map(|element| element.id);
    let (ui, _) = hosted(access, window)?;
    // Depth below each element, and the closest listed one.
    let mut places: HashMap<ElementId, (usize, Option<ElementId>)> = HashMap::new();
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
            element: listed(ui, element, inspection.focus, values),
        });
    }
    Ok(entries)
}
pub(super) fn details(
    access: &mut dyn Access,
    window: NativeWindowId,
    text: &str,
    values: bool,
) -> Result<Details, Failure> {
    let inspection = inspect(access, window)?;
    let element = Selector::parse(text)?.find(text, &inspection)?;
    let (ui, _) = hosted(access, window)?;
    let mut details = Details::new(element, listed(ui, element, inspection.focus, values));
    if let Some(node) = ui.semantic_node(element.id) {
        details.description = node.description.map(str::to_owned);
        details.placeholder = node.placeholder.map(str::to_owned);
    }
    let problems = inspection.problems.iter();
    let problems = problems.filter(|(id, _)| *id == element.id);
    details.problems = problems.map(|(_, p)| protocol::problem(*p).1).collect();
    details.parents = parents(&inspection, element.id)
        .map(|parent| Element::new(parent, inspection.focus))
        .collect();
    Ok(details)
}
pub(super) fn problems(
    access: &mut dyn Access,
    window: NativeWindowId,
) -> Result<Vec<Problem>, Failure> {
    let inspection = inspect(access, window)?;
    let problem = |(id, problem): &(ElementId, _)| {
        let (kind, message) = protocol::problem(*problem);
        Some(Problem {
            problem: kind.to_owned(),
            message,
            element: Element::new(inspection.element(*id)?, inspection.focus),
        })
    };
    Ok(inspection.problems.iter().filter_map(problem).collect())
}

/// A drawn window whose pixels are still on the GPU, so another thread can wait for them.
pub(super) struct Shot {
    pub(super) framebuffer: Framebuffer,
    pub(super) scale: f64,
    /// Left, top, right and bottom of the wanted part in pixels.
    pub(super) crop: [u32; 4],
    /// The window lets nothing shine through, whatever the alpha values are.
    pub(super) opaque: bool,
}
pub(super) fn screenshot(
    access: &mut dyn Access,
    window: NativeWindowId,
    element: Option<&str>,
) -> Result<Shot, Failure> {
    let inspection = inspect(access, window)?;
    let native = access.native(window).ok_or_else(closed)?;
    let metrics = native.metrics();
    let (size, scale) = (metrics.physical_size(), metrics.scale_factor());
    let graphics = native.graphics().clone();
    let format = native.render_format().cloned();
    let crop = match element {
        None => [0, 0, size.width, size.height],
        Some(text) => {
            let element = Selector::parse(text)?.find(text, &inspection)?;
            let Some(b) = element.visible_bounds else {
                return Err(Failure::new(
                    "out-of-view",
                    format!("{text} is out of view"),
                ));
            };
            let edge = |v: f32, limit: u32| (v.max(0.) as u32).min(limit);
            let scale = scale as f32;
            [
                edge((b.x * scale).floor(), size.width),
                edge((b.y * scale).floor(), size.height),
                edge(((b.x + b.width) * scale).ceil(), size.width),
                edge(((b.y + b.height) * scale).ceil(), size.height),
            ]
        }
    };
    if crop[0] >= crop[2] || crop[1] >= crop[3] {
        return Err(Failure::new("empty", "there is nothing to draw"));
    }
    // The format of the window, so blending gives the same colors.
    use wgpu::TextureFormat as F;
    let readable = [
        F::Rgba8Unorm,
        F::Rgba8UnormSrgb,
        F::Bgra8Unorm,
        F::Bgra8UnormSrgb,
    ];
    let color = format
        .as_ref()
        .and_then(|f| f.colors.first().copied().flatten());
    let mut options = FramebufferOptions::new(size.width, size.height)
        .format(
            color
                .filter(|f| readable.contains(f))
                .unwrap_or(F::Bgra8UnormSrgb),
        )
        .usage(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    if let Some(format) = &format {
        options = options.sample_count(format.sample_count);
        if let Some(depth_stencil) = format.depth_stencil {
            options = options.depth_stencil(depth_stencil);
        }
    }
    let mut framebuffer = graphics.create_framebuffer(options).map_err(failed)?;
    let parts = access.parts();
    let hosted = parts.windows.get_mut(&window).ok_or_else(closed)?;
    let (Some(ui), Some(painter)) = (&hosted.ui, parts.painter) else {
        return Err(closed());
    };
    ui.pause_recording(true);
    let drawn = draw(hosted, ui.as_ref(), painter, &mut framebuffer, scale as f32);
    ui.pause_recording(false);
    drawn?;
    Ok(Shot {
        framebuffer,
        scale,
        crop,
        opaque: !hosted.transparent,
    })
}
fn draw(
    window: &HostedWindow,
    ui: &dyn HostedUi,
    painter: &mut UiPainter,
    target: &mut Framebuffer,
    scale: f32,
) -> Result<(), Failure> {
    ui.prepare_painter(painter, &target.render_format(), scale)
        .map_err(failed)?;
    let mut frame = target.begin_frame().map_err(failed)?;
    ui.compose(painter, &mut frame, scale, window.clear_color())
        .map_err(failed)?;
    frame.finish().map_err(failed)?;
    Ok(())
}

fn hit(ui: &dyn HostedUi, at: [f32; 2], inspector: bool) -> Hit {
    if inspector {
        return Hit::Inspector;
    }
    ui.pointer_target(at).map_or(Hit::Nothing, Hit::Element)
}
/// Finds `target` for the pointer.
pub(super) fn locate(
    access: &mut dyn Access,
    window: NativeWindowId,
    target: &str,
) -> Result<Spot, Failure> {
    let inspection = inspect(access, window)?;
    let (ui, _) = hosted(access, window)?;
    geometry::locate(
        &inspection,
        &|at| hit(ui, at, ui.inspector_covers(at)),
        target,
    )
}
/// Input reaches only a window that is active. A script must not take the keyboard from
/// the user, so the application is told that the window has focus and the window system
/// is not.
fn activate(access: &mut dyn Access, window: NativeWindowId) {
    let active = |(id, hosted): (&NativeWindowId, &HostedWindow)| {
        (*id != window && hosted.life.active.get()).then_some(*id)
    };
    let others: Vec<_> = access.parts().windows.iter().filter_map(active).collect();
    for other in others {
        access.input(other, HostInput::Window(&WindowEvent::Focused(false)));
    }
    let hosted = access.parts().windows.get(&window);
    if hosted.is_some_and(|hosted| !hosted.life.active.get()) {
        access.input(window, HostInput::Window(&WindowEvent::Focused(true)));
    }
}
pub(super) fn move_pointer(access: &mut dyn Access, window: NativeWindowId, at: [f32; 2]) {
    let Some(native) = access.native(window) else {
        return;
    };
    let scale = native.metrics().scale_factor();
    let position = PhysicalPosition::new(f64::from(at[0]) * scale, f64::from(at[1]) * scale);
    let event = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position,
    };
    access.input(window, HostInput::Window(&event));
}
pub(super) fn button(
    access: &mut dyn Access,
    window: NativeWindowId,
    button: MouseButton,
    state: ElementState,
) {
    let event = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        state,
        button,
    };
    access.input(window, HostInput::Window(&event));
}
pub(super) fn click(
    access: &mut dyn Access,
    window: NativeWindowId,
    target: &str,
    which: protocol::Button,
    count: u8,
) -> Result<Spot, Failure> {
    let spot = locate(access, window, target)?;
    let which = match which {
        protocol::Button::Left => MouseButton::Left,
        protocol::Button::Middle => MouseButton::Middle,
        protocol::Button::Right => MouseButton::Right,
    };
    activate(access, window);
    move_pointer(access, window, spot.at);
    for _ in 0..count {
        button(access, window, which, ElementState::Pressed);
        button(access, window, which, ElementState::Released);
    }
    Ok(spot)
}
/// Presses the left button on `target` and leaves it down.
pub(super) fn grab(
    access: &mut dyn Access,
    window: NativeWindowId,
    target: &str,
) -> Result<Spot, Failure> {
    let spot = locate(access, window, target)?;
    activate(access, window);
    move_pointer(access, window, spot.at);
    button(access, window, MouseButton::Left, ElementState::Pressed);
    Ok(spot)
}

/// Presses and releases keys one after the other. Returns whether the panel of the
/// inspector had the keyboard for one that is not a shortcut.
pub(super) fn press(access: &mut dyn Access, window: NativeWindowId, presses: &[Press]) -> bool {
    activate(access, window);
    let mut inspector = false;
    for press in presses {
        inspector |= (press.modifiers - ModifiersState::SHIFT).is_empty()
            && hosted(access, window).is_ok_and(|(ui, _)| ui.inspector_keyboard());
        let mut held = ModifiersState::empty();
        let modifiers = keys::MODIFIERS;
        let used = || {
            modifiers
                .iter()
                .filter(|(m, ..)| press.modifiers.contains(*m))
        };
        let mut stroke = |held, key: &Key, physical, text, pressed| {
            access.input(
                window,
                HostInput::Window(&WindowEvent::ModifiersChanged(held)),
            );
            let key = KeyStroke {
                logical: key,
                physical,
                text,
                pressed,
                repeat: false,
                synthetic: false,
            };
            access.input(window, HostInput::Key(key));
        };
        for (modifier, name, code) in used() {
            held |= *modifier;
            stroke(held.into(), &Key::Named(*name), (*code).into(), None, true);
        }
        let text = press.text.as_deref();
        stroke(held.into(), &press.key, press.physical, text, true);
        stroke(held.into(), &press.key, press.physical, None, false);
        for (modifier, name, code) in used() {
            held -= *modifier;
            stroke(held.into(), &Key::Named(*name), (*code).into(), None, false);
        }
    }
    inspector
}
/// Fails unless typed text goes somewhere.
pub(super) fn require_text_focus(
    access: &mut dyn Access,
    window: NativeWindowId,
) -> Result<(), Failure> {
    let (ui, _) = hosted(access, window)?;
    if ui.inspector_keyboard() {
        return Err(Failure::new(
            "inspector-focus",
            "the inspector has the keyboard; name a text input with `into`, or give the \
             keyboard back with `key f6`",
        ));
    }
    if ui.has_text_focus() || ui.has_text_client_focus() {
        return Ok(());
    }
    Err(Failure::new(
        "no-text-focus",
        "no text input has focus; name one with `into`, or send keys with `key`",
    ))
}

/// A scroll area and the pointer position that scrolls it.
#[derive(Clone, Debug)]
pub(super) struct Area {
    pub(super) id: ElementId,
    pub(super) element: Element,
    pub(super) at: [f32; 2],
    pub(super) offset: [f32; 2],
    pub(super) range: [f32; 2],
}
pub(super) fn scroll_area(
    access: &mut dyn Access,
    window: NativeWindowId,
    target: Option<&str>,
    axes: [bool; 2],
) -> Result<Area, Failure> {
    let inspection = inspect(access, window)?;
    let (ui, _) = hosted(access, window)?;
    let area = geometry::scroll_area(&inspection, target, axes)?;
    area_at(&inspection, ui, area, axes)
}
fn area_at(
    inspection: &Inspection,
    ui: &dyn HostedUi,
    area: &InspectedElement,
    axes: [bool; 2],
) -> Result<Area, Failure> {
    let hit = |at| hit(ui, at, ui.inspector_scrolls(at));
    Ok(Area {
        id: area.id,
        element: Element::new(area, inspection.focus),
        at: geometry::wheel_point(inspection, &hit, area, axes)?,
        offset: area.scroll_offset,
        range: area.scroll_range,
    })
}
/// Offset and range of an area, as far as it is still there.
pub(super) fn scroll_state(
    access: &mut dyn Access,
    window: NativeWindowId,
    area: ElementId,
) -> Result<([f32; 2], [f32; 2]), Failure> {
    let inspection = inspect(access, window)?;
    let gone = || Failure::new("not-found", "the scroll area was removed");
    let area = inspection.element(area).ok_or_else(gone)?;
    Ok((area.scroll_offset, area.scroll_range))
}
/// Turns the wheel at `at` as a trackpad does, by logical units.
pub(super) fn wheel(
    access: &mut dyn Access,
    window: NativeWindowId,
    at: [f32; 2],
    delta: [f32; 2],
) {
    let Some(native) = access.native(window) else {
        return;
    };
    let scale = native.metrics().scale_factor();
    let delta = delta.map(|delta| -f64::from(delta) * scale);
    activate(access, window);
    move_pointer(access, window, at);
    let event = WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(delta[0], delta[1])),
        phase: TouchPhase::Moved,
    };
    access.input(window, HostInput::Window(&event));
}
/// Scrolls the areas around `target`, from the inside out, until it shows. Returns the
/// closest one.
pub(super) fn scroll_into_view(
    access: &mut dyn Access,
    window: NativeWindowId,
    target: &str,
) -> Result<Area, Failure> {
    let both = [true; 2];
    let mut closest = None;
    let mut inspection = inspect(access, window)?;
    let selector = Selector::parse(target)?;
    let element = selector.find(target, &inspection)?.id;
    let areas: Vec<_> = parents(&inspection, element)
        .filter(|parent| parent.scroll_range.iter().any(|range| *range > 0.))
        .map(|parent| parent.id)
        .collect();
    for area in areas {
        let gone = || Failure::new("not-found", format!("{target} was removed"));
        let found = inspection.element(element).ok_or_else(gone)?;
        let parent = inspection.element(area).ok_or_else(gone)?;
        let delta = geometry::into_view(parent, found);
        let (ui, _) = hosted(access, window)?;
        let place = area_at(&inspection, ui, parent, both)?;
        if delta != [0.; 2] {
            wheel(access, window, place.at, delta);
            inspection = inspect(access, window)?;
        }
        closest.get_or_insert(place);
    }
    closest.ok_or_else(|| {
        Failure::new(
            "not-scrollable",
            format!("{target} is not in a scroll area"),
        )
    })
}

/// Asks the window system for another size.
pub(super) fn resize(
    access: &mut dyn Access,
    window: NativeWindowId,
    size: [f32; 2],
) -> Result<(), Failure> {
    let native = access.native(window).ok_or_else(closed)?;
    let _ = native
        .window()
        .request_inner_size(LogicalSize::new(size[0], size[1]));
    Ok(())
}
pub(super) fn size(access: &mut dyn Access, window: NativeWindowId) -> Result<[f64; 2], Failure> {
    let native = access.native(window).ok_or_else(closed)?;
    let size = native.metrics().logical_size();
    Ok([size.width, size.height])
}

/// Work that has not finished.
#[derive(Default)]
pub(super) struct Pending {
    pub(super) what: Vec<String>,
    /// Views that animate without an end.
    pub(super) endless: Vec<&'static str>,
    /// Background tasks that have not finished.
    pub(super) tasks: usize,
}
pub(super) fn pending(
    access: &mut dyn Access,
    only: Option<NativeWindowId>,
) -> Result<Pending, Failure> {
    let mut pending = Pending::default();
    let windows: Vec<_> = match only {
        Some(window) => vec![window],
        None => access.parts().windows.keys().copied().collect(),
    };
    for window in windows {
        access.update(window);
        let hidden = access
            .native(window)
            .is_some_and(|native| !native.can_present());
        let hidden = if hidden {
            ", which cannot advance while the window is hidden"
        } else {
            ""
        };
        let parts = access.parts();
        let Some(hosted) = parts.windows.get(&window) else {
            continue;
        };
        let Some(ui) = hosted.ui.as_ref().filter(|_| !hosted.life.closing.get()) else {
            continue;
        };
        let number = hosted.life.id.serial;
        if ui.dirty(parts.runtime).unwrap_or(true) {
            pending.what.push(format!(
                "views of window {number} change on every evaluation"
            ));
        }
        if ui.content_animating() {
            pending
                .what
                .push(format!("an animation in window {number}{hidden}"));
        }
        let requests = ui.frame_requests(parts.runtime);
        let now = Instant::now();
        parts.requests.observe(window, &requests, now);
        for (mount, view) in requests {
            if parts.requests.endless(mount, now) {
                pending.endless.push(view);
            } else {
                pending
                    .what
                    .push(format!("{view} asks for another frame{hidden}"));
            }
        }
    }
    let parts = access.parts();
    if parts.tasks_behind {
        pending.what.push("results of finished tasks".into());
    }
    pending.tasks = parts.runtime.pending_tasks();
    Ok(pending)
}

pub(super) struct Recorded {
    pub(super) frames: Vec<FrameTimes>,
    /// Number of the next frame.
    pub(super) next: u64,
    pub(super) interval: Duration,
}
pub(super) fn frames(
    access: &mut dyn Access,
    window: NativeWindowId,
    since: u64,
) -> Result<Recorded, Failure> {
    let (ui, _) = hosted(access, window)?;
    let (frames, next) = ui.frames_since(since);
    Ok(Recorded {
        frames,
        next,
        interval: ui.display_interval(),
    })
}
/// Wakes the UI thread for one job.
pub(super) fn wake() -> Wake {
    Wake::Devtools
}
