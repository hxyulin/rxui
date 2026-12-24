//! Parts: content of a view that is built again only when a value changes.
use super::*;
#[cfg(debug_assertions)]
use crate::element::ElementData;
#[cfg(debug_assertions)]
use crate::runtime::moves;
use crate::{IntoElement, WeakEntity};
use std::{any::Any, panic::Location};

/// What [`Ui`] asks about a part when its view describes it again.
pub(crate) trait Memo: Any {
    /// Whether `old` is the same part, so that it keeps its elements and state.
    fn same_part(&self, old: &dyn Memo) -> bool;
    /// Whether the content built for `old`, the same part, is still right.
    fn unchanged(&self, old: &dyn Memo) -> bool;
    #[cfg(debug_assertions)]
    fn location(&self) -> &'static Location<'static>;
}

struct Part<T: 'static, K, B> {
    owner: WeakEntity<T>,
    value: K,
    /// The theme and [`RuntimeInner::generation`](crate::runtime::RuntimeInner) of the
    /// evaluation that described this. `build` may have captured something that follows
    /// from them, and after a hot reload it is other code.
    theme: Option<Theme>,
    generation: u64,
    /// A function pointer has the same type at every call.
    location: &'static Location<'static>,
    build: B,
}
impl<T, K, B> Component for Part<T, K, B>
where
    T: 'static,
    K: PartialEq + 'static,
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
        _: Option<&container_dispatch::State>,
        runtime: &mut Runtime,
    ) -> Result<Element, UiError> {
        runtime.evaluate_checked(mount_of::<T>(mounted), |state, cx| {
            // The view compares the value instead, when it is evaluated.
            cx.forget_owner();
            let content = (self.build)(state, &self.value, cx);
            content.0.validate()?;
            Ok(content)
        })
    }
    fn memo(&self) -> Option<&dyn Memo> {
        Some(self)
    }
}
impl<T, K, B> Memo for Part<T, K, B>
where
    T: 'static,
    K: PartialEq + 'static,
    B: 'static,
{
    fn same_part(&self, old: &dyn Memo) -> bool {
        // A hot reload can move a call to another line, and its part keeps its state.
        (old as &dyn Any)
            .downcast_ref::<Self>()
            .is_some_and(|old| self.location == old.location || self.generation != old.generation)
    }
    fn unchanged(&self, old: &dyn Memo) -> bool {
        (old as &dyn Any).downcast_ref::<Self>().is_some_and(|old| {
            self.generation == old.generation && self.theme == old.theme && self.value == old.value
        })
    }
    #[cfg(debug_assertions)]
    fn location(&self) -> &'static Location<'static> {
        self.location
    }
}
/// Whether both are the same part, or neither is a part.
pub(super) fn same_part(old: &dyn Component, new: &dyn Component) -> bool {
    match (old.memo(), new.memo()) {
        (Some(old), Some(new)) => new.same_part(old),
        (old, new) => old.is_none() && new.is_none(),
    }
}

impl<T: 'static> ViewContext<'_, T> {
    /// A part of this view that is built again only when `value` changes.
    ///
    /// `build` describes the part. It gets the current state of the view, `value` and a
    /// context of its own. It runs when the part is new, when `value` differs from the
    /// last one, and when something else that it read changes: another entity, its own
    /// [`Self::use_state`], the theme, the window size, a scroll or anchor handle, or a
    /// frame that it asked for. Otherwise RXUI keeps the elements without building or
    /// comparing them, also when the view itself is evaluated again.
    ///
    /// # What belongs in the value
    ///
    /// Everything that `build` reads from the view, and everything that it or a listener
    /// in it captures. RXUI also cannot see reads of globals, the locale or the contents
    /// of a `Cell`. If something is missing, the part keeps the old content. For large
    /// data, use a number that the view increases with each change. The theme is taken
    /// care of.
    ///
    /// Listeners from `cx.listener` receive the current state of the view, so the value
    /// does not need the fields that only they read.
    ///
    /// # The check in debug builds
    ///
    /// Debug builds build the part whenever the view is evaluated, show the result, and
    /// log one warning per call of `memo` if it is different although the value is equal.
    /// So only release builds are faster. To tell whether a difference comes from the
    /// state, a debug build can run `build` a second time for one change.
    ///
    /// The check compares what is painted, the layout, element keys, accessibility, the
    /// cursor, pointer events, the placement of overlays, and the label and state of
    /// commands. It does not see:
    ///
    /// - listeners and what they capture, handles, scroll settings, the order of focus,
    ///   drag and drop, docking options, and settings of text input and editing,
    /// - parts that read [`Self::frame_time`], ask for a frame or wakeup, or show a
    ///   running animation,
    /// - an element that is different in every build, such as a new image or a custom
    ///   element that is not equal to one built from the same state, and what is in it.
    ///
    /// Reading the view through its own `Entity` handle in `build` counts as reading
    /// another entity: the part is then built after every change of the view.
    ///
    /// # Size and state
    ///
    /// Layout treats the part as a child view in the same place. The returned element is
    /// a box around the content; use the sizing builders on it, for example
    /// `.fill_width()` or `.flex_grow(1.)`. [`Self::use_state`] and [`Self::animate`]
    /// inside `build` belong to the part and last as long as it does.
    ///
    /// A builder that borrows from the view, such as a table, needs
    /// [`into_element`](IntoElement::into_element) at the end of `build`.
    ///
    /// ```
    /// use rxui::prelude::*;
    /// struct Log { lines: Vec<String>, revision: u64, clock: u64 }
    /// impl View for Log {
    ///     fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
    ///         let lines = cx.memo(self.revision, |this, _, cx| {
    ///             table(cx)
    ///                 .columns([TableColumn::new("line", "Line").fill()])
    ///                 .rows(this.lines.len(), |row| [label(this.lines[row].clone())])
    ///                 .into_element()
    ///         });
    ///         // A new time does not build the table again.
    ///         column()
    ///             .child(label(self.clock.to_string()))
    ///             .child(lines.fill_width().height(300.))
    ///     }
    /// }
    /// ```
    #[track_caller]
    pub fn memo<K: PartialEq + 'static, E: IntoElement>(
        &self,
        value: K,
        build: impl Fn(&T, &K, &mut ViewContext<'_, T>) -> E + 'static,
    ) -> Element {
        let theme = self.runtime.view_theme.borrow();
        Element::new(ElementKind::Component(std::rc::Rc::new(Part {
            owner: self.owner.clone(),
            value,
            theme: theme.as_ref().map(|(theme, _)| theme.clone()),
            generation: self.runtime.generation.get(),
            location: Location::caller(),
            build: move |state: &T, value: &K, cx: &mut ViewContext<'_, T>| {
                build(state, value, cx).into_element()
            },
        })))
    }
}

impl Ui {
    /// Decides whether a retained component has to be built for its new description.
    pub(super) fn compare_memo(
        &mut self,
        #[cfg_attr(not(debug_assertions), expect(unused_variables))] runtime: &Runtime,
        id: ElementId,
        new: &dyn Component,
    ) {
        let node = self.nodes.get_mut(&id).unwrap();
        let ElementKind::Component(old) = &node.element.kind else {
            unreachable!()
        };
        let memo = new.memo().zip(old.memo());
        let changed = memo.is_some_and(|(new, old)| !new.unchanged(old));
        #[cfg(debug_assertions)]
        {
            let clean = !node.needs_evaluation
                && !(node.mounted.as_ref())
                    .is_some_and(|mounted| runtime.inner.mount_dirty(mounted.mount_id()));
            let check = match memo {
                Some((new, _)) if !changed => checks_enabled().then(|| new.location()),
                // Its value or builder comes from the part around it.
                _ if memo.is_some() || new.container().is_some() => self.memo.check,
                _ => None,
            };
            if let Some(location) = check.filter(|_| clean) {
                node.needs_evaluation = true;
                self.memo.due.insert(id, location);
            }
        }
        node.needs_evaluation |= changed;
    }
}

/// Debug builds build a part also when a release build would skip it, and compare.
#[cfg(debug_assertions)]
#[derive(Default)]
pub(super) struct Checks {
    /// Retained parts and containers that a release build would not build, with the part
    /// to blame if they look different.
    pub(super) due: IdMap<ElementId, &'static Location<'static>>,
    /// That part, while the content of such an element is compared.
    check: Option<&'static Location<'static>>,
}
#[cfg(debug_assertions)]
thread_local! {
    static WARNED: RefCell<HashSet<&'static Location<'static>>> = RefCell::default();
}
#[cfg(all(test, debug_assertions))]
thread_local! {
    static UNCHECKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
#[cfg(debug_assertions)]
fn checks_enabled() -> bool {
    #[cfg(test)]
    return !UNCHECKED.get();
    #[cfg(not(test))]
    true
}

#[cfg(debug_assertions)]
impl Ui {
    /// Called before a component is evaluated. Returns what [`Self::end_check`] restores.
    pub(super) fn begin_check(
        &mut self,
        runtime: &Runtime,
        id: ElementId,
    ) -> Option<&'static Location<'static>> {
        let mount = self.nodes[&id].mounted.as_ref().unwrap().mount_id();
        // It may have changed since, for example while the container was hidden.
        let check = (self.memo.due.remove(&id)).filter(|_| !runtime.inner.mount_dirty(mount));
        std::mem::replace(&mut self.memo.check, check)
    }
    pub(super) fn end_check(&mut self, outer: Option<&'static Location<'static>>) {
        self.memo.check = outer;
    }
    /// Warns if a part that a release build would skip is now different.
    pub(super) fn check_memo(
        &self,
        runtime: &mut Runtime,
        id: ElementId,
        component: &dyn Component,
        new: &mut Element,
        reads: &PlacementReads,
    ) {
        let Some(location) = self.memo.check else {
            return;
        };
        let node = &self.nodes[&id];
        if node.reads.moves != 0
            || reads.moves & moves::TIME != 0
            || WARNED.with_borrow(|warned| warned.contains(location))
        {
            return;
        }
        let Some(&old) = node.children.first() else {
            return;
        };
        settle_stacks(new);
        if reads.moves & moves::TARGET == 0 {
            if !self.is_different(old, new, new) {
                return;
            }
            // What differs between two builds of the same state says nothing, such as an
            // image that each build creates.
            let theme = self.evaluation_theme(id);
            let (again, _) = placed(runtime, theme, self.window_size, |runtime| {
                let mounted = node.mounted.as_deref().unwrap();
                component.evaluate(mounted, node.container.as_deref(), runtime)
            });
            let Ok(mut again) = again else {
                return;
            };
            settle_stacks(&mut again);
            if !self.is_different(old, new, &again) {
                return;
            }
        }
        WARNED.with_borrow_mut(|warned| warned.insert(location));
        log::warn!(
            "the part of {} at {location} is different although its value is equal, so a \
             release build would keep the old content; the value given to `memo` must contain \
             everything that its content depends on",
            component.view_name(),
        );
    }
    /// Whether `new` surely differs from the retained element `id`. `again`
    /// describes the same state as `new`; where they differ, nothing is sure.
    fn is_different(&self, id: ElementId, new: &Element, again: &Element) -> bool {
        let alike = |a: &ElementData, b: &ElementData| {
            compatible(a, b) && b.paints_like(a, a.style == b.style) && same_data(a, b)
        };
        let Some(node) = self.nodes.get(&id) else {
            return false;
        };
        if !alike(&again.0, &new.0) {
            return false;
        }
        if !alike(&node.element, &new.0) {
            return true;
        }
        // The content of a component is compared when it is built.
        if node.mounted.is_some() || again.0.children.len() != new.0.children.len() {
            return false;
        }
        node.children.len() != new.0.children.len()
            || (node.children.iter())
                .zip(new.0.children.iter().zip(&again.0.children))
                .any(|(id, (new, again))| self.is_different(*id, new, again))
    }
}
/// Whether two elements have the same plain data that does not paint. Handles and
/// listeners say nothing: every build can create new ones.
#[cfg(debug_assertions)]
fn same_data(a: &ElementData, b: &ElementData) -> bool {
    use crate::{OverlayAnchor, input::InputProperties, overlay, semantics};
    fn or_default<T: Default + Clone>(value: &Option<Box<T>>) -> T {
        value.as_deref().cloned().unwrap_or_default()
    }
    fn overlay(p: &overlay::Properties) -> impl PartialEq + use<> {
        let anchor = p.anchor.as_ref().map(|anchor| match anchor {
            OverlayAnchor::Element(_) => (0, None, None),
            OverlayAnchor::Area(_, area) => (1, Some(*area), None),
            OverlayAnchor::Point(point) => (2, None, Some(*point)),
        });
        let place = (p.placement, p.gap, p.margin, p.corner, p.follow_drag);
        (anchor, place, p.modal, p.autofocus, p.passive)
    }
    fn input(p: &InputProperties) -> impl PartialEq + use<> {
        let commands = p.commands.iter().map(|c| {
            let marks = (c.mark, c.repeat, c.allow_in_modal);
            (c.kind, c.label.clone(), c.enabled, marks)
        });
        (
            p.overlay.as_deref().map(overlay),
            commands.collect::<Vec<_>>(),
            (p.cursor, p.focusable, p.window_drag_region),
            (p.key_context.clone(), p.raw_keyboard),
        )
    }
    // Everything but handles, listeners and the text of a document is compared.
    fn semantics(p: semantics::Properties) -> impl PartialEq {
        let semantics::Properties {
            text: _,
            handle: _,
            labelled_by: _,
            active_descendant: _,
            controls: _,
            action: _,
            live,
            label,
            description,
            shortcut,
            value,
            role,
            hidden,
            disabled,
            invalid,
            selected,
            multiselectable,
            checked,
            expanded,
            level,
            numeric,
            set_size,
            position_in_set,
            orientation,
            row_index,
            column_index,
            row_count,
            column_count,
            sort_direction,
        } = p;
        (
            [label, description, shortcut, value],
            (role, live, orientation, sort_direction, numeric),
            (selected, checked, expanded),
            [hidden, disabled, invalid, multiselectable],
            [level, set_size, position_in_set],
            [row_index, column_index, row_count, column_count],
        )
    }
    a.key == b.key
        && a.pointer_events == b.pointer_events
        && input(&or_default(&a.input)) == input(&or_default(&b.input))
        && semantics(or_default(&a.semantics)) == semantics(or_default(&b.semantics))
}
/// Applies to a new description what [`Ui::reconcile`] does to the children of stacks.
#[cfg(debug_assertions)]
fn settle_stacks(element: &mut Element) {
    let stack = matches!(element.0.kind, ElementKind::Stack);
    for child in &mut element.0.children {
        if stack && child.0.style.position != taffy::style::Position::Absolute {
            child.0.style.grid_row = taffy::prelude::line(1);
            child.0.style.grid_column = taffy::prelude::line(1);
        }
        settle_stacks(child);
    }
}

#[cfg(test)]
#[path = "memo_tests.rs"]
mod tests;
