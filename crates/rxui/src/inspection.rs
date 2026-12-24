//! What the inspector knows, as owned data without references into the placement.
//!
//! The panel shows only this. Everything but the frame times is collected on request.
use super::*;
use crate::SemanticRole;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use std::{cell::Cell, collections::VecDeque, time::Duration};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// Frames kept by the recorder.
pub(crate) const INSPECTED_FRAMES: usize = 240;
/// A longer gap between frames is a pause, such as a hidden window, not lost frames.
const PAUSE: Duration = Duration::from_secs(1);

/// The state of one placement at one moment, from [`Ui::inspect`].
///
/// It owns its data, so it can outlive the placement and move to another thread.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Inspection {
    /// Logical viewport size.
    pub viewport: [f32; 2],
    /// Displayed elements in tree order, each parent before its children. Empty before
    /// the first preparation.
    pub elements: Vec<InspectedElement>,
    /// The element with focus.
    pub focus: Option<ElementId>,
    /// The element that receives pointer input at the inspected point. A disabled
    /// control still covers what is below it.
    pub pointer_target: Option<ElementId>,
    /// Mistakes that hide content without an error.
    pub problems: Vec<(ElementId, LayoutProblem)>,
    /// Up to 240 painted frames, oldest first. Recorded from
    /// [`Ui::enable_inspector`] on.
    pub frames: Vec<FrameTimes>,
    /// Time between two frames of the display, 1/60 s if the host does not know it.
    pub display_interval: Duration,
}
impl Inspection {
    /// The element with this identity, found by a linear search.
    pub fn element(&self, id: ElementId) -> Option<&InspectedElement> {
        self.elements.iter().find(|element| element.id == id)
    }
}
/// One element in an [`Inspection`].
///
/// Edges are in top, right, bottom, left order, and lengths are logical.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct InspectedElement {
    /// Identity, for the methods of [`Ui`].
    pub id: ElementId,
    /// Parent in the tree. None for the root.
    pub parent: Option<ElementId>,
    /// Explicit sibling key, if provided.
    pub key: Option<Key>,
    /// Element kind.
    pub kind: ElementType,
    /// Type name of the view that a component or container belongs to.
    pub view: Option<&'static str>,
    /// Semantic role. None for elements hidden from accessibility.
    pub role: Option<SemanticRole>,
    /// Accessible name, or the text of a label. The value of a text input is never
    /// included.
    pub name: Option<String>,
    /// Whether the control is disabled.
    pub disabled: bool,
    /// Border box in the window.
    pub bounds: Bounds,
    /// The part of `bounds` that clipping leaves; see [`ElementInfo::visible_bounds`].
    pub visible_bounds: Option<Bounds>,
    /// Space between border and content.
    pub padding: [f32; 4],
    /// Border widths.
    pub border: [f32; 4],
    /// Space around the border box.
    pub margin: [f32; 4],
    /// Current scroll offset.
    pub scroll_offset: [f32; 2],
    /// Largest scroll offset.
    pub scroll_range: [f32; 2],
    /// How often the content of a `container_width` or `container_size` element was
    /// built. None for other elements.
    pub container_builds: Option<u32>,
    /// How often a part from [`ViewContext::memo`](crate::ViewContext::memo) was built.
    /// None for other elements. Debug builds build a part whenever its view is evaluated.
    pub part_builds: Option<u32>,
}
/// A layout mistake that hides content without an error.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum LayoutProblem {
    /// A control is cut off by this width and height; see [`Ui::clipped_controls`].
    CutOff([f32; 2]),
    /// A scroll area has nothing to scroll, but reaches past an ancestor or the
    /// viewport.
    CannotScroll,
    /// A container has no width, so its content cannot be seen.
    NoWidth,
    /// A container has no height, so its content cannot be seen.
    NoHeight,
}
/// CPU times of one painted frame, including the preparations for its input.
///
/// The work of the inspector itself is left out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct FrameTimes {
    /// Running views and matching their result with the retained elements.
    pub evaluation: Duration,
    /// Measuring and placing elements.
    pub layout: Duration,
    /// Everything else before painting: styles, text shaping and GPU resources.
    pub preparation: Duration,
    /// Recording draw commands. GPU time is not included.
    pub painting: Duration,
    /// Views and containers that were evaluated.
    pub evaluations: u64,
    /// Display intervals that passed without a new frame because of this one.
    pub dropped: u32,
}
impl FrameTimes {
    /// All phases together.
    pub fn total(&self) -> Duration {
        self.evaluation + self.layout + self.preparation + self.painting
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Evaluation,
    Layout,
    /// Follows the phases that are timed inside it.
    #[cfg_attr(not(feature = "rendering"), allow(dead_code))]
    Preparation,
    #[cfg_attr(not(feature = "rendering"), allow(dead_code))]
    Painting,
}
/// Collects the times of the frame in progress and keeps those of finished ones.
///
/// A frame runs from the first preparation after a painted frame until the next
/// one, so it includes the preparations that input causes.
pub(super) struct Recorder {
    history: VecDeque<FrameTimes>,
    /// Longest `history`.
    kept: usize,
    /// Frames that entered `history` so far. This is also the number of the next one.
    recorded: u64,
    /// Painting is for a screenshot, not for a frame.
    pub(super) paused: Cell<bool>,
    /// None until the host reports it.
    pub(super) interval: Option<Duration>,
    frame: Cell<FrameTimes>,
    /// Evaluation and layout time of this frame's preparations so far.
    inside: Duration,
    pub(super) painted: Cell<Option<Instant>>,
    /// When the previous frame was painted, if it asked for this one.
    previous: Option<Instant>,
    continues: bool,
    work: [u64; 4],
    evaluations: u64,
    worked: bool,
    /// Only the inspector asked for this frame, or for the next one. Without work
    /// by the content it is not worth recording.
    pub(super) own: bool,
    pub(super) own_next: bool,
}
impl Recorder {
    pub(super) fn new(work: [u64; 4], evaluations: u64) -> Self {
        Self {
            history: VecDeque::new(),
            kept: INSPECTED_FRAMES,
            recorded: 0,
            paused: Cell::new(false),
            interval: None,
            frame: Cell::default(),
            inside: Duration::ZERO,
            painted: Cell::new(None),
            previous: None,
            continues: false,
            work,
            evaluations,
            worked: false,
            own: false,
            own_next: false,
        }
    }
    fn interval(&self) -> Duration {
        self.interval.unwrap_or(Duration::from_secs(1) / 60)
    }
    pub(super) fn add(&self, phase: Phase, time: Duration) {
        let mut frame = self.frame.get();
        match phase {
            Phase::Evaluation => frame.evaluation += time,
            Phase::Layout => frame.layout += time,
            Phase::Preparation => frame.preparation += time,
            Phase::Painting => frame.painting += time,
        }
        self.frame.set(frame);
    }
    /// The frame in progress, once it is painted and if it is worth recording.
    fn finished(&self) -> Option<FrameTimes> {
        let painted = self.painted.get()?;
        let mut frame = self.frame.get();
        let gap = self.previous.map(|previous| painted - previous);
        frame.dropped = dropped(frame.total(), gap, self.interval());
        (self.worked || !self.own).then_some(frame)
    }
    fn frames(&self) -> Vec<FrameTimes> {
        let finished = self.finished();
        let count = self.history.len() + usize::from(finished.is_some());
        let frames = self.history.iter().copied().chain(finished);
        frames
            .skip(count.saturating_sub(INSPECTED_FRAMES))
            .collect()
    }
    /// The kept frames from number `since` on, and the number of the next frame.
    #[cfg(all(feature = "native", unix))]
    fn frames_since(&self, since: u64) -> (Vec<FrameTimes>, u64) {
        let finished = self.finished();
        let first = self.recorded - self.history.len() as u64;
        let next = self.recorded + u64::from(finished.is_some());
        let frames = self.history.iter().copied().chain(finished);
        let skipped = usize::try_from(since.saturating_sub(first)).unwrap_or(usize::MAX);
        (frames.skip(skipped).collect(), next)
    }
    /// Closes the last frame if it was painted.
    pub(super) fn begin(&mut self) {
        let Some(painted) = self.painted.get() else {
            return;
        };
        if let Some(frame) = self.finished() {
            if self.history.len() == self.kept {
                self.history.pop_front();
            }
            self.history.push_back(frame);
            self.recorded += 1;
        }
        self.painted.set(None);
        self.frame.take();
        self.inside = Duration::ZERO;
        self.previous = self.continues.then_some(painted);
        self.worked = false;
        self.own = std::mem::take(&mut self.own_next);
    }
    /// Ends a preparation that took `time` in total. Returns whether the frame will
    /// be recorded.
    pub(super) fn prepared(
        &mut self,
        time: Duration,
        work: [u64; 4],
        evaluations: u64,
        continues: bool,
    ) -> bool {
        let mut frame = self.frame.get();
        // Evaluation and layout were timed inside; the rest is preparation.
        let inside = frame.evaluation + frame.layout;
        let before = std::mem::replace(&mut self.inside, inside);
        frame.preparation += time.saturating_sub(inside - before);
        frame.evaluations += evaluations - self.evaluations;
        self.frame.set(frame);
        self.worked |= work != self.work;
        self.work = work;
        self.evaluations = evaluations;
        self.continues = continues;
        self.worked || !self.own
    }
}
/// Display intervals lost to a frame that kept the CPU busy for `busy`. `gap` is the
/// time since the previous frame if that one asked for this one at once.
fn dropped(busy: Duration, gap: Option<Duration>, interval: Duration) -> u32 {
    let intervals = |time: Duration| time.as_secs_f64() / interval.as_secs_f64();
    let late = gap
        .filter(|gap| *gap < PAUSE)
        .map_or(0., |gap| intervals(gap).round() - 1.);
    late.max(intervals(busy).floor()) as u32
}

impl Ui {
    /// Collects what the inspector shows as owned data, whether it is open or not.
    /// `point` is a position in the window, for [`Inspection::pointer_target`].
    ///
    /// This visits every element. Frame times need [`Self::enable_inspector`]; the rest
    /// does not.
    pub fn inspect(&self, point: Option<[f32; 2]>) -> Inspection {
        let mut inspection = Inspection::default();
        self.inspect_into(&mut inspection, point, true);
        inspection
    }
    /// Updates an inspection and returns whether it changed. Without `tree`, its
    /// elements and problems are still current.
    pub(super) fn inspect_into(
        &self,
        inspection: &mut Inspection,
        point: Option<[f32; 2]>,
        tree: bool,
    ) -> bool {
        if tree {
            inspection.viewport = self.viewport.unwrap_or_default();
            inspection.elements = self.inspected_elements();
            inspection.problems = self.layout_problems();
        }
        let recorder = self.inspector.recorder.as_deref();
        let focus = self.focused;
        let target = point
            .filter(|_| self.is_prepared())
            .and_then(|point| self.pointer_target(point));
        let frames = recorder.map(Recorder::frames).unwrap_or_default();
        let interval = recorder.map_or(Duration::from_secs(1) / 60, Recorder::interval);
        let changed = tree
            || inspection.focus != focus
            || inspection.pointer_target != target
            || inspection.frames != frames
            || inspection.display_interval != interval;
        inspection.focus = focus;
        inspection.pointer_target = target;
        inspection.frames = frames;
        inspection.display_interval = interval;
        changed
    }
    fn inspected_elements(&self) -> Vec<InspectedElement> {
        let element = |id: &ElementId| {
            // None for elements that are not displayed.
            let info = self.element(*id)?;
            let node = self.nodes.get(id)?;
            let layout = self.taffy.layout(node.layout);
            Some(InspectedElement::new(
                &info,
                self.semantic_node(*id).as_ref(),
                self.semantic_disabled(*id),
                node,
                layout,
            ))
        };
        self.order.iter().filter_map(element).collect()
    }
    fn layout_problems(&self) -> Vec<(ElementId, LayoutProblem)> {
        if !self.is_prepared() {
            return Vec::new();
        }
        let clipped = self.clipped_controls().into_iter();
        let clipped = clipped.map(|control| (control.id, LayoutProblem::CutOff(control.hidden)));
        let stuck = self.stuck_scroll_areas().into_iter();
        let stuck = stuck.map(|id| (id, LayoutProblem::CannotScroll));
        let containers = self.container_nodes.iter();
        let collapsed = containers.filter_map(|id| Some((*id, collapsed(&self.nodes, *id)?)));
        clipped.chain(stuck).chain(collapsed).collect()
    }
}
/// What the devtools connection needs besides [`Ui::inspect`].
#[cfg(all(feature = "native", unix))]
impl Ui {
    /// Records frame times without the inspector and keeps the last `kept`.
    pub(crate) fn record_frames(&mut self, kept: usize) {
        let (work, evaluations) = (self.work(), self.stats.component_evaluations);
        let recorder = self
            .inspector
            .recorder
            .get_or_insert_with(|| Box::new(Recorder::new(work, evaluations)));
        recorder.kept = kept;
    }
    pub(crate) fn frames_since(&self, since: u64) -> (Vec<FrameTimes>, u64) {
        let recorder = self.inspector.recorder.as_ref();
        recorder.map_or_else(Default::default, |r| r.frames_since(since))
    }
    pub(crate) fn display_interval(&self) -> Duration {
        let recorder = self.inspector.recorder.as_ref();
        recorder.map_or(Duration::from_secs(1) / 60, |r| r.interval())
    }
    pub(crate) fn pause_recording(&self, paused: bool) {
        if let Some(recorder) = &self.inspector.recorder {
            recorder.paused.set(paused);
        }
    }
    /// The value of a text input, and whether it is a password input. Others have none.
    pub(crate) fn input_value(&self, id: ElementId) -> Option<(&str, bool)> {
        let node = self.nodes.get(&id)?;
        matches!(node.element.kind, ElementKind::TextInput { .. })
            .then(|| (node.edit_value(), node.masked()))
    }
    /// Views in this placement that asked for the next frame.
    pub(crate) fn frame_requests(&self, runtime: &Runtime) -> Vec<(crate::MountId, &'static str)> {
        let nodes = self.component_nodes.iter().chain(&self.container_nodes);
        let nodes = nodes.filter_map(|id| {
            let node = self.nodes.get(id)?;
            let ElementKind::Component(component) = &node.element.kind else {
                return None;
            };
            Some((node.mounted.as_ref()?.mount_id(), component.view_name()))
        });
        std::iter::once((self.owner.mount_id(), self.root_name))
            .chain(nodes)
            .filter(|(mount, _)| runtime.inner.frame_requested(*mount))
            .collect()
    }
}
impl InspectedElement {
    fn new(
        info: &ElementInfo<'_>,
        semantics: Option<&crate::SemanticNode<'_>>,
        disabled: bool,
        node: &Node,
        layout: &taffy::Layout,
    ) -> Self {
        let edges = |edges: taffy::Rect<f32>| [edges.top, edges.right, edges.bottom, edges.left];
        let view = match &node.element.kind {
            ElementKind::Component(component) => Some(component.view_name()),
            _ => None,
        };
        let part = matches!(&node.element.kind, ElementKind::Component(c) if c.memo().is_some());
        let name = semantics.and_then(|semantics| semantics.label);
        // Only labels: the value of an input belongs to the user.
        let text = info.text.filter(|_| info.kind == ElementType::Label);
        Self {
            id: info.id,
            parent: info.parent,
            key: info.key.cloned(),
            kind: info.kind,
            view,
            role: semantics.map(|semantics| semantics.role),
            name: name.or(text).map(str::to_owned),
            disabled,
            bounds: info.bounds,
            visible_bounds: info.visible_bounds(),
            padding: edges(layout.padding),
            border: edges(layout.border),
            margin: edges(layout.margin),
            scroll_offset: info.scroll_offset,
            scroll_range: info.scroll_range,
            container_builds: node.container.is_some().then_some(node.builds),
            part_builds: part.then_some(node.builds),
        }
    }
}
/// Why the content of a container has no room. One whose height follows its content may
/// be empty instead.
fn collapsed(nodes: &IdMap<ElementId, Node>, id: ElementId) -> Option<LayoutProblem> {
    let node = nodes.get(&id).filter(|node| node.visible)?;
    let ElementKind::Component(component) = &node.element.kind else {
        return None;
    };
    let content = |id: &ElementId| nodes.get(id)?.children.first();
    let content = node.children.first().and_then(content);
    let content = content.and_then(|id| nodes.get(id));
    if node.content_bounds.width <= 0. {
        Some(LayoutProblem::NoWidth)
    } else if node.content_bounds.height <= 0.
        && (!component.container()?.height_follows_content()
            || content.is_some_and(|content| content.bounds.height > 0.))
    {
        Some(LayoutProblem::NoHeight)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "inspection_tests.rs"]
mod tests;
