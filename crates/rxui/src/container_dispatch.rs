//! Containers: elements whose content is built from their own laid-out size.
use super::*;
use crate::{IntoElement, WeakEntity};
use std::any::Any;

/// Times one container is built for a new size in one settling run. A size can
/// change again only when content height feeds back into width, for example through
/// an aspect ratio or a wrapping column, and may then never settle.
const MAX_BUILDS: u8 = 3;

#[derive(Clone, Copy)]
enum Containment {
    /// The width ignores the content; the height follows it.
    Width,
    /// Neither axis depends on the content.
    Size,
}

/// Retained state of a container node.
#[derive(Default)]
pub(crate) struct State {
    /// The value selected from the size that the content is built for.
    selected: Option<Box<dyn Any>>,
    /// Without a box, below a `Display::None` element: building waits until shown.
    hidden: bool,
    /// Whether the missing size of this container was reported.
    #[cfg(debug_assertions)]
    warned: bool,
}

pub(crate) trait Container {
    /// The value for a content-box `size`, or `None` when it equals the current one.
    fn select(&self, size: [f32; 2], state: &State) -> Option<Box<dyn Any>>;
    /// Whether the height follows the content, so that zero can mean no content.
    #[cfg(any(feature = "devtools", debug_assertions))]
    fn height_follows_content(&self) -> bool;
}

struct Query<T: 'static, S, B> {
    owner: WeakEntity<T>,
    /// Whether every change of the owner builds the content. Inside a part, that part
    /// decides instead.
    follows_owner: bool,
    containment: Containment,
    select: S,
    build: B,
}
impl<T, K, S, B> Component for Query<T, S, B>
where
    T: 'static,
    K: PartialEq + 'static,
    S: Fn([f32; 2]) -> K + 'static,
    B: Fn(&T, &K, &mut ViewContext<'_, T>) -> Element + 'static,
{
    fn entity_id(&self) -> crate::EntityId {
        self.owner.id()
    }
    #[cfg(any(feature = "devtools", debug_assertions))]
    fn view_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }
    fn mount(&self, runtime: &mut Runtime) -> Result<Box<dyn MountedView>, AccessError> {
        let owner = self.owner.upgrade().ok_or(AccessError::Disposed)?;
        Ok(Box::new(runtime.inner.mount(&owner)?))
    }
    fn evaluate(
        &self,
        mounted: &dyn MountedView,
        state: Option<&State>,
        runtime: &mut Runtime,
    ) -> Result<Element, UiError> {
        let selected = state
            .and_then(|state| state.selected.as_ref())
            .and_then(|s| s.downcast_ref::<K>())
            .expect("a container is built after selecting from its size");
        runtime.evaluate_checked(mount_of::<T>(mounted), |value, cx| {
            if !self.follows_owner {
                cx.forget_owner();
            }
            let content = (self.build)(value, selected, cx);
            let slot = slot(self.containment).child(content);
            slot.0.validate()?;
            Ok(slot)
        })
    }
    fn container(&self) -> Option<&dyn Container> {
        Some(self)
    }
}
impl<T, K, S, B> Container for Query<T, S, B>
where
    T: 'static,
    K: PartialEq + 'static,
    S: Fn([f32; 2]) -> K + 'static,
    B: Fn(&T, &K, &mut ViewContext<'_, T>) -> Element + 'static,
{
    fn select(&self, size: [f32; 2], state: &State) -> Option<Box<dyn Any>> {
        let next = (self.select)(size);
        let current = state.selected.as_ref().and_then(|s| s.downcast_ref::<K>());
        (current != Some(&next)).then(|| Box::new(next) as Box<dyn Any>)
    }
    #[cfg(any(feature = "devtools", debug_assertions))]
    fn height_follows_content(&self) -> bool {
        matches!(self.containment, Containment::Width)
    }
}
/// Holds the content so that it does not contribute to the container's size. A zero
/// size with a 100% minimum adds nothing while Taffy measures the container, and
/// fills it once its size is definite.
fn slot(containment: Containment) -> Element {
    crate::column().layout(|s| {
        s.size.width = length(0.);
        s.min_size.width = percent(1.);
        match containment {
            // Takes a definite container height, or gives an automatic one its own.
            Containment::Width => {
                s.flex_grow = 1.;
                s.flex_shrink = 1.;
                s.min_size.height = length(0.);
            }
            Containment::Size => {
                s.size.height = length(0.);
                s.min_size.height = percent(1.);
            }
        }
    })
}

impl<T: 'static> ViewContext<'_, T> {
    /// An element whose content is built from its own width.
    ///
    /// `select` reduces the width of the content box, in logical units, to the value
    /// the content depends on, such as whether a breakpoint is passed. `build`
    /// describes the content for that value and runs again only when the value
    /// changes, when this view is evaluated, or when something `build` read changes.
    /// Inside a [part](Self::memo), a change of this view runs it only if it also builds
    /// the part.
    /// It runs during preparation, after the width is laid out and before anything is
    /// painted, so every frame shows content built for its width.
    ///
    /// The width cannot depend on the content. It is the full width of the parent by
    /// default; use the sizing builders on the returned element to change that, and
    /// `flex_grow(1.).flex_basis(0.)` beside siblings in a row. The height follows
    /// the content unless it is set.
    ///
    /// The content has its own placement: `use_state` and `animate` inside `build`
    /// are separate from this view's.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// struct Signal { name: String, value: f32 }
    /// impl View for Signal {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         cx.container_width(|width| width < 320., |this, compact, _| {
    ///             let line = row().gap(8.).child(label(this.name.clone()));
    ///             if *compact { line } else { line.child(label(this.value.to_string())) }
    ///         })
    ///     }
    /// }
    /// ```
    pub fn container_width<K: PartialEq + 'static, E: IntoElement>(
        &self,
        select: impl Fn(f32) -> K + 'static,
        build: impl Fn(&T, &K, &mut ViewContext<'_, T>) -> E + 'static,
    ) -> Element {
        self.container(Containment::Width, move |[width, _]| select(width), build)
    }
    /// An element whose content is built from its own `[width, height]`.
    ///
    /// Works as [`Self::container_width`], but neither axis depends on the content.
    /// The element fills its parent by default, so the parent needs a definite
    /// height; otherwise set one on the returned element, or it is zero high.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// struct Chart;
    /// impl View for Chart {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         cx.container_size(|size| size, |_, [width, height], _| {
    ///             label(format!("{width} x {height}"))
    ///         })
    ///     }
    /// }
    /// ```
    pub fn container_size<K: PartialEq + 'static, E: IntoElement>(
        &self,
        select: impl Fn([f32; 2]) -> K + 'static,
        build: impl Fn(&T, &K, &mut ViewContext<'_, T>) -> E + 'static,
    ) -> Element {
        self.container(Containment::Size, select, build)
            .fill_height()
    }
    fn container<K: PartialEq + 'static, E: IntoElement>(
        &self,
        containment: Containment,
        select: impl Fn([f32; 2]) -> K + 'static,
        build: impl Fn(&T, &K, &mut ViewContext<'_, T>) -> E + 'static,
    ) -> Element {
        Element::new(ElementKind::Component(std::rc::Rc::new(Query {
            owner: self.owner.clone(),
            follows_owner: self.follows_owner(),
            containment,
            select,
            build: move |value: &T, selected: &K, cx: &mut ViewContext<'_, T>| {
                build(value, selected, cx).into_element()
            },
        })))
        .fill_width()
    }
}

/// Which containers a description refresh builds.
pub(super) enum Builds {
    /// None: their sizes are about to be laid out.
    None,
    /// These, whose sizes were just laid out.
    Listed(Vec<ElementId>),
    /// Every stale one that was built before, for its last size. Text events update
    /// descriptions between frames, without a layout.
    LaidOut,
}

impl Builds {
    /// The container at `index` of those to build, of `all` in the order of creation.
    pub(super) fn get(&self, index: usize, all: &[ElementId]) -> Option<ElementId> {
        match self {
            Self::None => None,
            Self::Listed(ids) => ids.get(index).copied(),
            Self::LaidOut => all.get(index).copied(),
        }
    }
}

impl Ui {
    /// Whether a container with a box has to be built.
    pub(super) fn containers_pending(&self, runtime: &Runtime) -> bool {
        self.container_nodes.iter().any(|&id| {
            let state = self.nodes.get(&id).and_then(|node| node.container.as_ref());
            state.is_some_and(|state| !state.hidden) && self.component_stale(runtime, id)
        })
    }
    /// Whether a container around a component has to be built first. It can hold what the
    /// component is described with, such as the value of a part, and that is out of date.
    /// A hidden container is built when it is shown.
    pub(super) fn waits_for_container(&self, runtime: &Runtime, id: ElementId) -> bool {
        let parent = |id: ElementId| self.nodes.get(&id)?.parent;
        std::iter::successors(parent(id), |id| parent(*id))
            .any(|id| self.nodes[&id].container.is_some() && self.component_stale(runtime, id))
    }
    /// Builds a stale container that has a size.
    pub(super) fn build_container(
        &mut self,
        runtime: &mut Runtime,
        id: ElementId,
    ) -> Result<(), UiError> {
        let state = self.nodes.get(&id).and_then(|n| n.container.as_ref());
        if state.is_some_and(|state| state.selected.is_some()) {
            self.refresh_component(runtime, id)?;
        }
        Ok(())
    }
    /// Builds containers for their laid-out sizes and lays out again until none
    /// changes. Bounds and scroll offsets still describe the previous frame here, so
    /// no intermediate layout is published. Each pass builds the outermost containers
    /// that need it, so nesting adds a pass per level.
    pub(super) fn settle_containers(
        &mut self,
        runtime: &mut Runtime,
        root: ElementId,
        viewport: [f32; 2],
        before_focus: Option<ElementId>,
        mut laid_out: LaidOut,
        measurer: &mut impl TextMeasure,
    ) -> Result<LaidOut, UiError> {
        profiling::scope!("rxui::settle_containers");
        let mut builds = IdMap::default();
        let mut resized = laid_out.any();
        loop {
            let (due, passed_over) = self.select_containers(runtime, resized, &mut builds);
            if due.is_empty() {
                return Ok(laid_out);
            }
            self.refresh_descriptions(runtime, false, Builds::Listed(due))?;
            self.resolve_styles()?;
            self.refresh_images(true)?;
            if self.order_dirty {
                self.rebuild_order(root);
            }
            self.collect_overlays(before_focus, viewport)?;
            let pass = self.layout_roots(root, viewport, false, measurer)?;
            // The next round ends the loop if it builds nothing, whatever this says.
            resized = pass.any() || passed_over;
            laid_out.root |= pass.root;
            laid_out.overlay |= pass.overlay;
        }
    }
    /// The outermost containers to build now, with their new selections stored, and whether
    /// the size of one inside them still has to be looked at.
    fn select_containers(
        &mut self,
        runtime: &Runtime,
        resized: bool,
        builds: &mut IdMap<ElementId, u8>,
    ) -> (Vec<ElementId>, bool) {
        self.container_nodes
            .retain(|id| self.nodes.contains_key(id));
        let mut due = Vec::new();
        let mut listed = IdSet::default();
        let mut passed_over = false;
        for &id in &self.container_nodes {
            let stale = self.component_stale(runtime, id);
            if !stale && !resized {
                continue;
            }
            let (mut hidden, mut covered) = (false, false);
            let mut current = Some(id);
            while let Some(ancestor) = current {
                let node = &self.nodes[&ancestor];
                hidden |= node.element.style.display == Display::None;
                covered |= listed.contains(&ancestor);
                current = node.parent;
            }
            let node = self.nodes.get_mut(&id).unwrap();
            let state = node.container.as_mut().unwrap();
            state.hidden = hidden;
            // Building the container around it can replace this builder or remove it. If a
            // part or view between them stays as it is, this one is not built with it.
            if hidden || covered {
                passed_over |= !hidden;
                continue;
            }
            let layout = self.taffy.layout(node.layout);
            let size = [
                layout.content_box_width().max(0.),
                layout.content_box_height().max(0.),
            ];
            let ElementKind::Component(component) = &node.element.kind else {
                unreachable!()
            };
            let selected = component.container().unwrap().select(size, state);
            let count = builds.entry(id).or_default();
            if !stale && (selected.is_none() || *count >= MAX_BUILDS) {
                continue;
            }
            if selected.is_some() {
                state.selected = selected;
                // Another size is a good reason to look different.
                #[cfg(debug_assertions)]
                self.memo.due.remove(&id);
            }
            *count += 1;
            node.needs_evaluation = true;
            listed.insert(id);
            due.push(id);
        }
        (due, passed_over)
    }
    /// Warns once about each shown container that has content but no size to show it in.
    /// The inspector lists these on request, with fewer exceptions.
    #[cfg(debug_assertions)]
    pub(super) fn warn_about_missing_sizes(&mut self) {
        // A minimized window.
        if self.window_size.contains(&0.) {
            return;
        }
        for index in 0..self.container_nodes.len() {
            let id = self.container_nodes[index];
            let Some((missing, view)) = self.missing_size(id) else {
                continue;
            };
            let node = self.nodes.get_mut(&id).unwrap();
            let state = node.container.as_mut().unwrap();
            if !std::mem::replace(&mut state.warned, true) {
                let key = node.element.key.as_ref();
                let key = key.map_or(String::new(), |key| format!(" with key {key:?}"));
                log::warn!(
                    "a container in {view}{key} has no {missing}, so its content cannot be \
                     seen; set the {missing} of the container or its parent"
                );
            }
        }
    }
    /// What a container lacks to show its content, and the view that describes it.
    #[cfg(debug_assertions)]
    fn missing_size(&self, id: ElementId) -> Option<(&'static str, &'static str)> {
        let node = self.nodes.get(&id).filter(|node| node.visible)?;
        let ElementKind::Component(component) = &node.element.kind else {
            unreachable!()
        };
        let (axis, name) = if node.content_bounds.width <= 0. {
            (0, "width")
        } else if node.content_bounds.height <= 0.
            && !component.container()?.height_follows_content()
        {
            (1, "height")
        } else {
            return None;
        };
        if !node.children.iter().any(|id| self.shows_something(*id)) {
            return None;
        }
        // A closed pane, or a container around this one that is reported instead.
        let mut current = Some(id);
        while let Some(ancestor) = current {
            let node = &self.nodes[&ancestor];
            let content = [node.content_bounds.width, node.content_bounds.height];
            if closed(&node.element.style, axis)
                || ancestor != id && node.container.is_some() && content[axis] <= 0.
            {
                return None;
            }
            current = node.parent;
        }
        Some((name, component.view_name()))
    }
    /// Whether an element is more than empty boxes. Overlays have a place of their own.
    #[cfg(debug_assertions)]
    fn shows_something(&self, id: ElementId) -> bool {
        let node = &self.nodes[&id];
        if !node.visible || self.is_overlay(id) {
            return false;
        }
        match node.element.kind {
            ElementKind::Row
            | ElementKind::Column
            | ElementKind::Stack
            | ElementKind::Component(_) => node.children.iter().any(|id| self.shows_something(*id)),
            _ => true,
        }
    }
}
/// Whether a style itself asks for no size on an axis, as a closed pane or a panel that
/// starts to open does.
#[cfg(debug_assertions)]
fn closed(style: &taffy::Style, axis: usize) -> bool {
    let (size, min, max) = if axis == 0 {
        (style.size.width, style.min_size.width, style.max_size.width)
    } else {
        (
            style.size.height,
            style.min_size.height,
            style.max_size.height,
        )
    };
    let zero = |size| size == length(0.) || size == percent(0.);
    // The slot around content has no size either, but a minimum of 100%.
    zero(size) && min != percent(1.)
        || max == length(0.)
        || zero(style.flex_basis) && style.flex_grow == 0.
}
