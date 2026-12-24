//! The built-in inspector: a private placement painted over the inspected one.
//!
//! It has its own runtime, so nothing it does reaches the inspected layout, focus,
//! accessibility tree or counters. The inspected placement owns it, gives it an
//! `Inspection` after each preparation and hands it the pointer events over its panel.
use super::{
    inspection::{Phase, Recorder},
    *,
};
use crate::{
    CommandAction, CommandId, KeyChord, KeyEvent, KeyboardKey, PointerButton, Shortcut,
    commands::Action,
    inspector_panel::{Controls, Panel, Tab},
    standard_commands::ToggleInspector,
};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{cell::Cell, rc::Rc};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// What an inspected placement keeps.
#[derive(Default)]
pub(crate) struct State {
    /// Answers [`ToggleInspector`]; set once the inspector is enabled.
    action: Option<Box<Action>>,
    /// The command ran. The next preparation opens or closes the inspector.
    toggle: Rc<Cell<bool>>,
    /// Records frame times, also while the inspector is closed; set once it is enabled.
    pub(super) recorder: Option<Box<Recorder>>,
    open: Option<Box<Inspector>>,
    /// Where the panel was when it closed.
    controls: Controls,
    /// Closed, but the painter may still hold resources for it.
    #[cfg(feature = "rendering")]
    closed: std::cell::RefCell<Option<Box<Inspector>>>,
}
impl State {
    pub(crate) fn action(&self) -> Option<&Action> {
        self.action.as_deref()
    }
    /// The start of a timed phase, once the inspector is enabled.
    pub(crate) fn clock(&self) -> Option<Instant> {
        let recorder = self.recorder.as_ref();
        recorder.filter(|r| !r.paused.get()).map(|_| Instant::now())
    }
    pub(crate) fn record(&self, phase: Phase, started: Option<Instant>) {
        if let (Some(recorder), Some(started)) = (&self.recorder, started) {
            recorder.add(phase, started.elapsed());
        }
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn painted(&self) {
        if let Some(recorder) = self.recorder.as_ref().filter(|r| !r.paused.get()) {
            recorder.painted.set(Some(Instant::now()));
        }
    }
    /// The next frame shows a change of the panel, not of the content.
    fn own_frame(&mut self) {
        if let Some(recorder) = &mut self.recorder {
            recorder.own_next = true;
        }
    }
    /// The open panel, once it has a layout to paint.
    #[cfg(feature = "rendering")]
    pub(crate) fn panel(&self) -> Option<&Ui> {
        self.open
            .as_ref()
            .map(|open| &open.ui)
            .filter(|ui| ui.is_prepared())
    }
    #[cfg(feature = "rendering")]
    pub(crate) fn take_closed(&self) -> Option<Box<Inspector>> {
        self.closed.take()
    }
}

/// Who a pointer event is for.
#[derive(Clone, Copy, PartialEq)]
enum Owner {
    Content,
    Panel,
    /// The inspector, choosing an element of the content.
    Pick,
}
/// What the panel depends on. Elements and problems change only with `work`.
#[derive(Clone, Copy, PartialEq)]
struct Seen {
    work: [u64; 4],
    focus: Option<ElementId>,
    target: Option<ElementId>,
    picked: Option<ElementId>,
    controls: Controls,
}
pub(crate) struct Inspector {
    runtime: Runtime,
    pub(crate) ui: Ui,
    pub(crate) panel: Entity<Panel>,
    controls: Rc<Cell<Controls>>,
    /// Where the panel is.
    area: Bounds,
    /// Last pointer position over the content.
    pointer: Option<[f32; 2]>,
    held: Option<(Owner, PointerButton)>,
    hovered: Owner,
    seen: Option<Seen>,
    /// Asks the host for one more frame, to show the times of the one in progress.
    follow_up: Option<animation_dispatch::FrameRequest>,
}
/// A pointer event after the inspector has seen it.
struct Routed {
    content: Option<PointerEvent>,
    changed: bool,
    pick: bool,
}
impl Inspector {
    fn new(controls: Controls) -> Self {
        let mut runtime = Runtime::new();
        let controls = Rc::new(Cell::new(controls));
        let panel = runtime.update(|cx| cx.new(|_| Panel::new(controls.clone())));
        let mut ui = Ui::new(&mut runtime, panel.clone()).expect("a new entity can be mounted");
        ui.theme = Theme::dark().compact();
        // Like a window without the keyboard, until the user gives it to the panel.
        ui.set_active(false);
        Self {
            runtime,
            ui,
            panel,
            controls,
            area: Bounds::default(),
            pointer: None,
            held: None,
            hovered: Owner::Content,
            seen: None,
            follow_up: None,
        }
    }
    fn covers(&self, point: [f32; 2]) -> bool {
        self.area.contains(point)
    }
    fn picking(&self) -> bool {
        self.controls.get().picking
    }
    fn set_controls(&mut self, change: impl FnOnce(&mut Controls)) {
        let mut controls = self.controls.get();
        change(&mut controls);
        self.controls.set(controls);
    }
    fn set_keyboard(&mut self, keyboard: bool) {
        self.set_controls(|controls| controls.keyboard = keyboard);
        self.ui.set_active(keyboard || self.hovered == Owner::Panel);
        if !keyboard {
            // Hides the focus ring, but keeps the focus for the next time.
            self.ui.set_keyboard_modality(false);
        }
    }
    /// Gives the panel a key. Returns whether it is done with.
    fn key(&mut self, event: &KeyEvent) -> Result<bool, UiError> {
        let result = self.ui.key(&mut self.runtime, event.clone())?;
        if result.default_prevented {
            return Ok(true);
        }
        let modifiers = event.modifiers;
        // Shortcuts still reach the application.
        let shortcut = modifiers.control || modifiers.alt || modifiers.meta;
        if shortcut || !event.pressed {
            return Ok(!shortcut);
        }
        match event.key {
            KeyboardKey::Tab => {
                self.ui.focus_next(modifiers.shift);
            }
            KeyboardKey::Enter | KeyboardKey::Space if !event.repeat => {
                self.ui.activate_focused(&mut self.runtime)?;
            }
            _ => {
                let panel = self.panel.clone();
                self.runtime
                    .update(|cx| panel.update(cx, |panel, _| panel.key(event)));
                if !self.controls.get().keyboard {
                    self.set_keyboard(false);
                }
            }
        }
        Ok(true)
    }
    fn panel_pointer(&mut self, event: PointerEvent) -> Result<bool, UiError> {
        self.ui.pointer(&mut self.runtime, event)
    }
    /// `captured`: the content is in the middle of a press or drag.
    fn route(&mut self, event: PointerEvent, captured: bool) -> Result<Routed, UiError> {
        let (kind, point, button, _) = event.parts();
        let Some(point) = point else {
            // The pointer left the window, or its capture was cancelled.
            self.pointer = None;
            self.held = None;
            self.set_controls(|controls| controls.highlighted = None);
            self.hovered = Owner::Content;
            let changed = self.panel_pointer(event)?;
            self.ui.set_active(self.controls.get().keyboard);
            return Ok(Routed {
                changed,
                content: Some(event),
                pick: false,
            });
        };
        let owner = match self.held {
            Some((owner, _)) => owner,
            // An unmatched release ends a press from before the inspector opened.
            None if captured || kind == 2 => Owner::Content,
            None if self.covers(point) => Owner::Panel,
            None if self.picking() => Owner::Pick,
            None => Owner::Content,
        };
        if kind == 0 && self.held.is_none() {
            self.held = button.map(|button| (owner, button));
            match owner {
                Owner::Panel => self.set_keyboard(true),
                Owner::Content => self.set_keyboard(false),
                Owner::Pick => {}
            }
        } else if kind == 2 && self.held.is_some_and(|(_, held)| Some(held) == button) {
            self.held = None;
        }
        self.pointer = (owner != Owner::Panel).then_some(point);
        let previous = std::mem::replace(&mut self.hovered, owner);
        let mut routed = Routed {
            content: match owner {
                Owner::Content => Some(event),
                _ => (previous == Owner::Content).then_some(PointerEvent::Left),
            },
            changed: false,
            pick: owner == Owner::Pick && kind == 0,
        };
        if owner == Owner::Panel {
            // Without the keyboard too, else nothing reacts to the pointer.
            self.ui.set_active(true);
            routed.changed = self.panel_pointer(event)?;
        } else if previous == Owner::Panel {
            routed.changed = self.panel_pointer(PointerEvent::Left)?;
            self.set_controls(|controls| controls.highlighted = None);
            self.ui.set_active(self.controls.get().keyboard);
        }
        Ok(routed)
    }
    /// Lays the panel out. Not generic, so the panel is compiled once.
    fn prepare(
        &mut self,
        viewport: [f32; 2],
        measurer: &mut dyn TextMeasure,
    ) -> Result<(), UiError> {
        self.area = self.controls.get().panel_area(viewport);
        self.ui
            .prepare(&mut self.runtime, viewport, &mut Measurer(measurer))
    }
}
/// The host's measurer behind one type, for the panel.
struct Measurer<'a>(&'a mut dyn TextMeasure);
impl TextMeasure for Measurer<'_> {
    fn measure(&mut self, id: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        self.0.measure(id, request)
    }
    fn text_baseline(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
    ) -> Result<Option<f32>, UiError> {
        self.0.text_baseline(id, request)
    }
    fn measure_custom_text(
        &mut self,
        id: ElementId,
        index: usize,
        request: TextRequest<'_>,
    ) -> Result<crate::TextMetrics, UiError> {
        self.0.measure_custom_text(id, index, request)
    }
    fn generation(&self) -> u64 {
        self.0.generation()
    }
}

impl Ui {
    /// Lets the [`ToggleInspector`] command open and close the inspector in this
    /// placement, and records frame times for [`Self::inspect`] from now on.
    /// `Application::inspector` does this for every native window.
    ///
    /// Hosts that route input and frames as `Ui` describes need nothing else. The
    /// inspector is painted by `UiPainter` with the placement.
    pub fn enable_inspector(&mut self) {
        let Some(runtime) = self.runtime.upgrade() else {
            return;
        };
        let toggle = self.inspector.toggle.clone();
        let action = CommandAction::<ToggleInspector>::new(&runtime, move |_| {
            toggle.set(!toggle.get());
            Ok(Dispatch::Handled)
        });
        let action = action.label("Inspector").allow_in_modal(true).action;
        self.inspector.action = Some(Box::new(action));
        if self.inspector.recorder.is_none() {
            let recorder = Recorder::new(self.work(), self.stats.component_evaluations);
            self.inspector.recorder = Some(Box::new(recorder));
        }
    }
    fn toggle_inspector(&mut self) {
        match self.inspector.open.take() {
            Some(mut open) => {
                self.inspector.controls = open.controls.get().reopened();
                open.follow_up = None;
                #[cfg(feature = "rendering")]
                self.inspector.closed.get_mut().get_or_insert(open);
            }
            None => {
                let open = Inspector::new(self.inspector.controls);
                self.inspector.open = Some(Box::new(open));
            }
        }
    }
    /// Whether the recorder should hear the refresh rate again. Closed, the first one
    /// has to do, because asking the window system takes time.
    #[cfg(feature = "native")]
    pub(crate) fn wants_refresh_rate(&self) -> bool {
        let recorder = self.inspector.recorder.as_ref();
        recorder.is_some_and(|r| r.interval.is_none() || self.inspector.open.is_some())
    }
    #[cfg(feature = "native")]
    pub(crate) fn set_inspector_refresh_rate(&mut self, millihertz: u32) {
        if let Some(recorder) = &mut self.inspector.recorder {
            let thousand = std::time::Duration::from_secs(1000);
            recorder.interval = Some(thousand / millihertz.max(1000));
        }
    }
    /// Counters that change with every evaluation, layout, restyling or scroll.
    pub(super) fn work(&self) -> [u64; 4] {
        [
            self.stats.component_evaluations,
            self.stats.layout_passes,
            self.stats.style_resolutions,
            self.geometry_revision,
        ]
    }
    fn seen(&self, open: &Inspector) -> Seen {
        let controls = open.controls.get();
        let picked = open.pointer.filter(|_| controls.picking).and_then(|point| {
            let mut order = self.painting_order().iter().rev().copied();
            order.find(|id| Self::node_contains(&self.nodes[id], point))
        });
        Seen {
            work: self.work(),
            focus: self.focused,
            target: open.pointer.and_then(|point| self.pointer_target(point)),
            picked,
            controls,
        }
    }
    /// Whether the panel shows something else than it should. Needs geometry.
    pub(super) fn inspector_stale(&self) -> Result<bool, AccessError> {
        if self.inspector.toggle.get() {
            return Ok(true);
        }
        let Some(open) = &self.inspector.open else {
            return Ok(false);
        };
        Ok(open.seen != Some(self.seen(open)) || open.ui.needs_prepare(&open.runtime)?)
    }
    /// Paint revision of the open panel.
    pub(super) fn panel_revision(&mut self) -> Option<u64> {
        Some(self.inspector.open.as_mut()?.ui.paint_revision())
    }
    /// Whether the inspector asks for a frame of its own.
    pub(super) fn inspector_pending(&self) -> bool {
        let open = self.inspector.open.as_ref();
        open.is_some_and(|open| open.follow_up.is_some())
    }
    /// Whether the inspector and not the content gets the pointer at `point`.
    pub(crate) fn inspector_covers(&self, point: [f32; 2]) -> bool {
        let open = self.inspector.open.as_ref();
        open.is_some_and(|open| open.covers(point) || open.picking())
    }
    /// Whether the panel gets the wheel at `point`. Picking leaves it to the content.
    #[cfg(all(feature = "native", unix))]
    pub(crate) fn inspector_scrolls(&self, point: [f32; 2]) -> bool {
        let open = self.inspector.open.as_ref();
        open.is_some_and(|open| open.covers(point))
    }
    /// Whether keys go to the panel. Shortcuts still reach the content.
    pub(crate) fn inspector_keyboard(&self) -> bool {
        let open = self.inspector.open.as_ref();
        open.is_some_and(|open| open.controls.get().keyboard)
    }
    pub(super) fn inspector_cursor(&self) -> Option<crate::Cursor> {
        match self.inspector.open.as_ref()? {
            open if open.hovered == Owner::Panel => Some(open.ui.cursor()),
            open if open.picking() => Some(crate::Cursor::Crosshair),
            _ => None,
        }
    }
    /// The default keys, for a key that nothing else took: F6 gives the keyboard to an
    /// open panel, and the default chord opens and closes it, unless the keymap binds
    /// the command.
    pub(super) fn inspector_default_key(&mut self, runtime: &Runtime, event: &KeyEvent) -> bool {
        if let Some(open) = &mut self.inspector.open
            && event.pressed
            && event.key == KeyboardKey::Function(6)
            && event.modifiers == crate::Modifiers::default()
        {
            open.set_keyboard(true);
            open.ui.set_keyboard_modality(true);
            if open.ui.focused_element().is_none() {
                open.ui.focus_next(false);
            }
            self.inspector.own_frame();
            return true;
        }
        let default = |chord: &KeyChord| chord.matches(event);
        if self.inspector.action.is_none()
            || !event.pressed
            || !Shortcut::primary("i").shift().chords().iter().all(default)
        {
            return false;
        }
        let keymap = runtime.inner.keymap.borrow().keymap.clone();
        if keymap
            .shortcut(CommandId::of::<ToggleInspector>())
            .is_some()
        {
            return false;
        }
        if !event.repeat {
            self.inspector.toggle.set(!self.inspector.toggle.get());
        }
        true
    }
    /// Takes Escape while picking, and the keys while the panel has the keyboard.
    pub(super) fn inspector_key(&mut self, event: &KeyEvent) -> Result<bool, UiError> {
        let Some(open) = &mut self.inspector.open else {
            return Ok(false);
        };
        let taken = if open.picking() && event.pressed && event.key == KeyboardKey::Escape {
            open.set_controls(|controls| controls.picking = false);
            true
        } else {
            open.controls.get().keyboard && open.key(event)?
        };
        if taken {
            self.inspector.own_frame();
            self.close_inspector();
        }
        Ok(taken)
    }
    /// Closes the inspector if the panel asked for it.
    fn close_inspector(&mut self) -> bool {
        let open = self.inspector.open.as_ref();
        let closed = open.is_some_and(|open| open.controls.get().closed);
        if closed {
            self.toggle_inspector();
        }
        closed
    }
    /// Whether a pointer event needs a frame. Frames that show only a change of the
    /// panel, such as another pointer target, are not recorded.
    pub(super) fn inspector_after_pointer(
        &mut self,
        content: bool,
        panel: bool,
    ) -> Result<bool, UiError> {
        let panel = panel || self.inspector_stale()?;
        if panel && !content {
            self.inspector.own_frame();
        }
        Ok(content || panel)
    }
    /// Handles a pointer event over the panel or while picking. Returns the event
    /// for the content, if it gets one, and whether something changed.
    pub(super) fn inspector_pointer(
        &mut self,
        event: PointerEvent,
    ) -> Result<(Option<PointerEvent>, bool), UiError> {
        let captured = self.pressed.is_some()
            || self.input.capture.is_some()
            || self.dock_drag.is_some()
            || self.drag_active();
        let Some(open) = &mut self.inspector.open else {
            return Ok((Some(event), false));
        };
        let mut routed = open.route(event, captured)?;
        if routed.changed || routed.pick {
            self.inspector.own_frame();
        }
        if !self.is_prepared() {
            return Ok((routed.content, routed.changed));
        }
        if routed.pick {
            let picked = self.inspector.open.as_ref().map(|open| self.seen(open));
            let picked = picked.and_then(|seen| seen.picked);
            if let Some(open) = &mut self.inspector.open {
                open.set_controls(|controls| controls.pick(picked));
            }
        }
        routed.changed |= self.close_inspector();
        routed.changed |= self.inspector_stale()?;
        Ok((routed.content, routed.changed))
    }
    pub(super) fn inspector_wheel(
        &mut self,
        position: [f32; 2],
        delta: [f32; 2],
        source: crate::WheelSource,
    ) -> Option<Result<crate::InputResult, UiError>> {
        let open = self.inspector.open.as_mut()?;
        if !open.covers(position) {
            return None;
        }
        let modifiers = crate::Modifiers::default();
        let (ui, runtime) = (&mut open.ui, &mut open.runtime);
        let result = ui.wheel_with_source(runtime, position, delta, modifiers, source);
        self.inspector.own_frame();
        Some(result)
    }
    pub(super) fn begin_inspected_prepare(&mut self) -> Option<Instant> {
        if let Some(recorder) = &mut self.inspector.recorder {
            recorder.begin();
        }
        if self.inspector.toggle.take() {
            self.toggle_inspector();
            if let Some(recorder) = &mut self.inspector.recorder {
                recorder.own = true;
            }
        }
        self.inspector.clock()
    }
    /// Records the preparation that just ended, and shows its result if the inspector
    /// is open.
    pub(super) fn update_inspector(
        &mut self,
        runtime: &Runtime,
        viewport: [f32; 2],
        measurer: &mut impl TextMeasure,
        started: Option<Instant>,
    ) -> Result<(), UiError> {
        let Some(started) = started else {
            return Ok(());
        };
        let elapsed = started.elapsed();
        let continues = self.content_animating()
            || self
                .mount_ids()
                .any(|mount| runtime.inner.frame_requested(mount));
        let (work, evaluations) = (self.work(), self.stats.component_evaluations);
        let Some(recorder) = &mut self.inspector.recorder else {
            return Ok(());
        };
        let recorded = recorder.prepared(elapsed, work, evaluations, continues);
        let Some(mut open) = self.inspector.open.take() else {
            return Ok(());
        };
        let graph = open.controls.get().tab == Some(Tab::Frames);
        // A recorded frame needs a further one that shows it in the graph.
        let recorded = recorded && graph;
        recorder.own_next = recorded;
        if recorded != open.follow_up.is_some() {
            open.follow_up = recorded.then(|| animation_dispatch::FrameRequest::new(&self.runtime));
        }
        let seen = self.seen(&open);
        let before = open.seen.replace(seen);
        let tree = before.is_none_or(|before| before.work != seen.work);
        let panel = open.panel.clone();
        open.runtime.update(|cx| {
            panel.update(cx, |panel, cx| {
                let changed = self.inspect_into(&mut panel.inspection, open.pointer, tree);
                if before == Some(seen) && !(changed && graph) {
                    cx.unchanged();
                }
                let mut shown = seen.controls;
                shown.highlighted = seen.picked.or(shown.highlighted);
                panel.show(shown, tree);
            })
        });
        let result = open.prepare(viewport, measurer);
        self.inspector.open = Some(open);
        result
    }
}

#[cfg(test)]
#[path = "inspector_tests.rs"]
mod tests;
