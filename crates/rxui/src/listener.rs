use crate::{AccessError, AppContext, Context, WeakEntity, runtime::MountLife};
use std::{
    fmt,
    rc::{Rc, Weak},
};

/// Result of dispatching a component listener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispatch {
    /// The callback updated its current owner successfully.
    Handled,
    /// The callback ran and called [`crate::Context::unchanged`]: its owner was
    /// not invalidated, and the event needs no redraw on its account.
    Unchanged,
    /// The mounted target or owner no longer exists; no callback ran.
    TargetGone,
}
#[cfg(feature = "layout")]
impl Dispatch {
    /// The result of two listeners that ran for one event.
    pub(crate) fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Handled, _) | (_, Self::Handled) => Self::Handled,
            (Self::Unchanged, _) | (_, Self::Unchanged) => Self::Unchanged,
            (Self::TargetGone, Self::TargetGone) => Self::TargetGone,
        }
    }
}
type Callback<E> = dyn Fn(&E, &mut AppContext<'_>) -> Result<Dispatch, AccessError>;

/// A handler for one type of event, from [`ViewContext::listener`](crate::ViewContext::listener).
///
/// It does not keep the view alive, and does nothing once the view is gone. Clones share the
/// handler.
///
/// The `on_*` builders of elements and controls add a listener. Calling one again keeps
/// the earlier listeners, and they run in the order they were added, in one application
/// update:
///
/// - The result is [`Dispatch::Handled`] if any listener handled the event, and
///   [`Dispatch::TargetGone`] only if every target is gone.
/// - They share one event. `stop_propagation` ends the route after the last of them,
///   and `prevent_default` from any of them counts.
/// - An [`AccessError`] ends the event, so later listeners do not run.
/// - A control's change, selection or dismissal is a proposal. A listener returns no
///   decision about it: every listener gets the same proposal, whatever an earlier one
///   did with it. The state that the application stores after the last one counts.
pub struct Listener<E: 'static> {
    callback: Rc<Callback<E>>,
}
impl<E> Clone for Listener<E> {
    fn clone(&self) -> Self {
        Self {
            callback: self.callback.clone(),
        }
    }
}
impl<E> fmt::Debug for Listener<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener").finish_non_exhaustive()
    }
}
impl<E> Listener<E> {
    /// Whether both listeners share one callback, as clones of one binding do.
    #[cfg(feature = "layout")]
    pub(crate) fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.callback, &other.callback)
    }
    /// Creates a listener that belongs to no component, for a control built from
    /// functions or builders. `cx.listener` is the usual choice inside a view.
    ///
    /// The callback runs without a component borrow, and usually without a source
    /// window: `cx.window()` is `None` and [`crate::FocusHandle::focus`] fails.
    /// Return [`Dispatch::Handled`] when something visible may have changed, and
    /// [`Dispatch::Unchanged`] when nothing did. To report to the application, call
    /// [`Self::dispatch`] on its listener and return the result.
    ///
    /// ```
    /// use rxui::{Dispatch, Listener};
    /// struct Press { primary: bool }
    /// /// Tells the application's listener about primary presses only.
    /// fn primary(change: Listener<()>) -> Listener<Press> {
    ///     Listener::new(move |press: &Press, cx| {
    ///         if press.primary { change.dispatch(&(), cx) } else { Ok(Dispatch::Unchanged) }
    ///     })
    /// }
    /// ```
    pub fn new(
        callback: impl Fn(&E, &mut AppContext<'_>) -> Result<Dispatch, AccessError> + 'static,
    ) -> Self {
        Self {
            callback: Rc::new(callback),
        }
    }
    /// Adds a listener to a slot of an element or control, after the ones already there.
    #[cfg(feature = "layout")]
    pub(crate) fn append(slot: &mut Option<Self>, next: Self) {
        *slot = Some(match slot.take() {
            None => next,
            Some(first) => Self::new(move |event, cx| {
                let result = first.dispatch(event, cx)?;
                Ok(result.merge(next.dispatch(event, cx)?))
            }),
        });
    }
    pub(crate) fn bound<T: 'static>(
        owner: WeakEntity<T>,
        mount: Weak<MountLife>,
        callback: impl Fn(&mut T, &E, &mut Context<'_, T>) + 'static,
    ) -> Self {
        Self {
            callback: Rc::new(move |event, cx| {
                if owner.id().runtime != cx.runtime.id {
                    return Err(AccessError::WrongRuntime);
                }
                let Some(mount) = mount.upgrade() else {
                    return Ok(Dispatch::TargetGone);
                };
                if !cx.runtime.mount_live(mount.id) {
                    return Ok(Dispatch::TargetGone);
                }
                let Some(entity) = owner.upgrade() else {
                    return Ok(Dispatch::TargetGone);
                };
                let changed = entity.try_update(cx, |state, cx| {
                    cx.bind_dispatch_mount(Some(mount.id));
                    callback(state, event, cx);
                    cx.changed
                })?;
                Ok(if changed {
                    Dispatch::Handled
                } else {
                    Dispatch::Unchanged
                })
            }),
        }
    }
    /// A listener for another event type that converts each event and passes it on,
    /// for example to turn a control's click into the application's change event.
    ///
    /// ```
    /// use rxui::Listener;
    /// struct Click;
    /// struct Rated(u8);
    /// fn star(rate: &Listener<Rated>, stars: u8) -> Listener<Click> {
    ///     rate.map(move |_: &Click| Rated(stars))
    /// }
    /// ```
    pub fn map<F: 'static>(&self, map: impl Fn(&F) -> E + 'static) -> Listener<F> {
        let listener = self.clone();
        Listener::new(move |event, cx| listener.dispatch(&map(event), cx))
    }
    /// Executes in an application mutation scope. Deferred effects are not flushed
    /// here. Wrong-runtime/reentrant accesses are errors, not silent no-ops.
    pub fn dispatch(&self, event: &E, cx: &mut AppContext<'_>) -> Result<Dispatch, AccessError> {
        (self.callback)(event, cx)
    }
}
