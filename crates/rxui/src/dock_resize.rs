//! Dividers of a dock push each other. Splits of one axis that are nested directly in
//! one another form a run of panes in a row, whichever way the tree nests them. Moving
//! a divider shrinks the pane it moves toward, and once that has its minimum, the
//! next one. Each split whose position changes proposes it through its own listener.
use super::*;
use crate::{Axis, Listener, PointerButton, RangeInfo, ResizeEvent, ResizePhase, SplitPosition};

#[derive(Clone)]
struct Pane {
    size: f32,
    min: f32,
}
/// Divider `n` of a run separates panes `n` and `n + 1`.
#[derive(Clone, PartialEq)]
struct Divider {
    id: ElementId,
    size: f32,
    /// First and last pane of its split.
    panes: [usize; 2],
    position: SplitPosition,
}
#[derive(Clone)]
struct Run {
    axis: Axis,
    panes: Vec<Pane>,
    dividers: Vec<Divider>,
}
/// A divider drag in progress. Every step starts from the sizes at press, so panes
/// get their space back when the pointer returns.
pub(super) struct Resize {
    run: Run,
    pointer: f32,
    /// Splits told that a drag began, with their state at press.
    begun: Vec<(ElementId, ResizeEvent)>,
}
type Proposals = Vec<(Listener<ResizeEvent>, ResizeEvent)>;

impl Run {
    /// Space from the start of pane `first` to the end of pane `last`.
    fn extent(&self, first: usize, last: usize, size: impl Fn(&Pane) -> f32) -> f32 {
        self.panes[first..=last].iter().map(size).sum::<f32>()
            + (self.dividers[first..last].iter())
                .map(|d| d.size)
                .sum::<f32>()
    }
    fn total(&self) -> f32 {
        self.extent(0, self.dividers.len(), |p| p.size)
    }
    fn index(&self, id: ElementId) -> Option<usize> {
        self.dividers.iter().position(|d| d.id == id)
    }
    /// Position of a divider in the run, with the range that pushing gives it.
    fn range(&self, index: usize) -> [f32; 3] {
        let value = self.extent(0, index, |p| p.size);
        let room = |panes: &[Pane]| panes.iter().map(|p| (p.size - p.min).max(0.)).sum::<f32>();
        let (before, after) = self.panes.split_at(index + 1);
        [value - room(before), value, value + room(after)]
    }
    /// The run after moving a divider by `delta`, as far as the minima allow.
    fn moved(&self, index: usize, delta: f32) -> Self {
        let mut run = self.clone();
        let (before, after) = run.panes.split_at_mut(index + 1);
        let shrink = |panes: &mut dyn Iterator<Item = &mut Pane>| {
            let mut rest = delta.abs();
            for pane in panes {
                let step = rest.min((pane.size - pane.min).max(0.));
                pane.size -= step;
                rest -= step;
            }
            delta.abs() - rest
        };
        if delta > 0. {
            let grown = shrink(&mut after.iter_mut());
            before[index].size += grown;
        } else {
            let grown = shrink(&mut before.iter_mut().rev());
            after[0].size += grown;
        }
        run
    }
    /// First pane extent and space of the split of a divider.
    fn split(&self, index: usize) -> [f32; 2] {
        let Divider {
            size,
            panes: [first, last],
            ..
        } = self.dividers[index];
        [
            self.extent(first, index, |p| p.size),
            self.extent(first, last, |p| p.size) - size,
        ]
    }
    fn event(&self, index: usize, phase: ResizePhase) -> ResizeEvent {
        let [first_size, available] = self.split(index);
        ResizeEvent {
            position: self.dividers[index].position,
            first_size,
            available,
            phase,
        }
    }
}
impl Ui {
    /// The divider of a dock split, from the root element of the split.
    fn dock_divider(
        &self,
        split: ElementId,
    ) -> Option<(ElementId, &crate::controls::SplitterProps)> {
        let id = *self.nodes.get(&split)?.children.get(1)?;
        match &self.nodes.get(&id)?.element.kind {
            ElementKind::Splitter(p) if p.dock => Some((id, p)),
            _ => None,
        }
    }
    /// The run a divider belongs to and its place there; `None` outside docks.
    fn dock_run(&self, id: ElementId) -> Option<(Run, usize)> {
        let ElementKind::Splitter(p) = &self.nodes.get(&id)?.element.kind else {
            return None;
        };
        if !p.dock {
            return None;
        }
        let axis = p.axis;
        let mut root = self.nodes[&id].parent?;
        // A nested split is the only child of the pane wrapper in its parent split.
        while let Some(parent) = (self.nodes[&root].parent)
            .and_then(|wrapper| self.nodes[&wrapper].parent)
            .filter(|split| {
                self.dock_divider(*split)
                    .is_some_and(|(_, p)| p.axis == axis)
            })
        {
            root = parent;
        }
        let mut run = Run {
            axis,
            panes: Vec::new(),
            dividers: Vec::new(),
        };
        self.collect_run(root, &mut run)?;
        let index = run.index(id)?;
        Some((run, index))
    }
    fn collect_run(&self, split: ElementId, run: &mut Run) -> Option<()> {
        let (id, p) = self.dock_divider(split)?;
        let first = run.panes.len();
        self.collect_pane(self.nodes[&split].children[0], p.min_first, run)?;
        let index = run.dividers.len();
        run.dividers.push(Divider {
            id,
            size: p.divider,
            panes: [first; 2],
            position: p.position,
        });
        self.collect_pane(*self.nodes[&split].children.get(2)?, p.min_second, run)?;
        run.dividers[index].panes[1] = run.panes.len() - 1;
        Some(())
    }
    fn collect_pane(&self, wrapper: ElementId, min: f32, run: &mut Run) -> Option<()> {
        let node = self.nodes.get(&wrapper)?;
        if let Some(&content) = node.children.first()
            && self
                .dock_divider(content)
                .is_some_and(|(_, p)| p.axis == run.axis)
        {
            return self.collect_run(content, run);
        }
        let size = [node.bounds.width, node.bounds.height][run.axis.index()];
        run.panes.push(Pane { size, min });
        Some(())
    }
    pub(super) fn dock_range_info(&self, id: ElementId) -> Option<RangeInfo> {
        let (run, index) = self.dock_run(id)?;
        let [min, value, max] = run.range(index);
        Some(RangeInfo {
            axis: run.axis,
            value,
            min,
            max,
            step: 8.,
            thumb_bounds: None,
            // Rounding in layout is no room.
            read_only: self.resize_listener(id).is_none() || max - min <= 0.01,
        })
    }
    fn resize_listener(&self, id: ElementId) -> Option<Listener<ResizeEvent>> {
        match &self.nodes.get(&id)?.element.kind {
            ElementKind::Splitter(p) => p.resize.clone(),
            _ => None,
        }
    }
    /// The configured position of a divider, which the application may have changed.
    fn split_position(&self, id: ElementId) -> Option<SplitPosition> {
        match &self.nodes.get(&id)?.element.kind {
            ElementKind::Splitter(p) => Some(p.position),
            _ => None,
        }
    }
    /// Events for the splits whose position differs after `from` became `to`, with the
    /// index of each.
    fn moved_splits(&self, from: &Run, to: &Run, phase: ResizePhase) -> Vec<(usize, ResizeEvent)> {
        (0..to.dividers.len())
            .filter_map(|index| {
                let mut event = to.event(index, phase);
                if from.split(index) != to.split(index) {
                    event.position = event.position.at(event.first_size, event.available);
                }
                let current = self.split_position(to.dividers[index].id)?;
                (event.position != current).then_some((index, event))
            })
            .collect()
    }
    fn propose(runtime: &mut Runtime, proposals: Proposals) -> Result<bool, UiError> {
        let mut changed = false;
        for (listener, event) in proposals {
            changed |= runtime.update(|cx| listener.dispatch(&event, cx))? == Dispatch::Handled;
        }
        Ok(changed)
    }
    /// Moves a divider to `value` in one step, from the keyboard or assistive
    /// technology. `None` outside docks.
    pub(super) fn dock_range_value(
        &mut self,
        runtime: &mut Runtime,
        id: ElementId,
        value: f32,
        phase: ResizePhase,
    ) -> Result<Option<bool>, UiError> {
        let Some((run, index)) = self.dock_run(id) else {
            return Ok(None);
        };
        let delta = value - run.range(index)[1];
        if delta == 0. {
            return Ok(Some(false));
        }
        let moved = run.moved(index, delta);
        let proposals = (self.moved_splits(&run, &moved, phase).into_iter())
            .filter_map(|(i, event)| Some((self.resize_listener(run.dividers[i].id)?, event)))
            .collect();
        Self::propose(runtime, proposals).map(Some)
    }
    /// Starts a drag of a captured divider. Returns false outside docks.
    pub(super) fn begin_dock_resize(
        &mut self,
        runtime: &mut Runtime,
        id: ElementId,
    ) -> Result<bool, UiError> {
        let Some((run, index)) = self.dock_run(id) else {
            return Ok(false);
        };
        let event = run.event(index, ResizePhase::Begin);
        self.input.resize = Some(Box::new(Resize {
            pointer: self.input.position[run.axis.index()],
            run,
            begun: vec![(id, event)],
        }));
        let listener = self.resize_listener(id);
        Self::propose(runtime, listener.map(|l| (l, event)).into_iter().collect())?;
        Ok(true)
    }
    /// Follows or ends a divider drag. `None` when no dock divider is dragged.
    pub(super) fn dock_resize_pointer(
        &mut self,
        runtime: &mut Runtime,
        id: ElementId,
        kind: usize,
        button: Option<PointerButton>,
    ) -> Result<Option<bool>, UiError> {
        let Some(mut drag) = self.input.resize.take() else {
            return Ok(None);
        };
        if kind == 2 && button == Some(PointerButton::Primary) {
            let ends = self.end_resize(&drag, ResizePhase::End);
            return Self::propose(runtime, ends).map(Some);
        }
        let mut proposals = Vec::new();
        if kind == 1
            && let Some((live, index)) = self.dock_run(id)
        {
            let pointer = self.input.position[live.axis.index()];
            let same = live.dividers.len() == drag.run.dividers.len()
                && (live.dividers.iter().zip(&drag.run.dividers))
                    .all(|(a, b)| a.id == b.id && a.panes == b.panes && a.size == b.size)
                && (live.panes.iter().zip(&drag.run.panes)).all(|(a, b)| a.min == b.min)
                && (live.total() - drag.run.total()).abs() < 0.5;
            if !same {
                // The window or the tree changed. Go on from the new sizes.
                drag.run = live;
                drag.pointer = pointer;
            }
            let moved = drag.run.moved(index, pointer - drag.pointer);
            for (i, event) in self.moved_splits(&drag.run, &moved, ResizePhase::Drag) {
                let id = moved.dividers[i].id;
                let Some(listener) = self.resize_listener(id) else {
                    continue;
                };
                if !drag.begun.iter().any(|(begun, _)| *begun == id) {
                    let begin = drag.run.event(i, ResizePhase::Begin);
                    drag.begun.push((id, begin));
                    proposals.push((listener.clone(), begin));
                }
                proposals.push((listener, event));
            }
        }
        self.input.resize = Some(drag);
        Self::propose(runtime, proposals).map(Some)
    }
    /// The last event for every split told of the drag, at its current state.
    fn end_resize(&self, drag: &Resize, phase: ResizePhase) -> Proposals {
        (drag.begun.iter())
            .filter_map(|(id, _)| {
                let (run, index) = self.dock_run(*id)?;
                Some((self.resize_listener(*id)?, run.event(index, phase)))
            })
            .collect()
    }
    /// Events that cancel the divider drag in progress, if any. Escape restores what
    /// every split had at press; other reasons leave them.
    pub(super) fn cancel_dock_resize(&mut self, restore: bool) -> Option<Proposals> {
        let drag = self.input.resize.take()?;
        Some(if restore {
            (drag.begun.iter())
                .filter_map(|(id, press)| {
                    let phase = ResizePhase::Cancel;
                    Some((self.resize_listener(*id)?, ResizeEvent { phase, ..*press }))
                })
                .collect()
        } else {
            self.end_resize(&drag, ResizePhase::Cancel)
        })
    }
}
