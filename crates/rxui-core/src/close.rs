//! The question whether a window can close, or whether the application can quit.
//!
//! Entities get it and not elements, because the view of a hidden tab has no elements, but it can
//! have changes that nobody saved.
use crate::{
    app::{self, Request},
    entity::{Attached, Cx, Setup, WeakEntity, run_deferred},
    hot,
    input::{Data, EventState},
    native::WindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

/// A window should close, or the whole application should quit, see [`Cx::on_close_request`].
///
/// A view can keep it while it asks the user, for example in a [dialog](crate::Ui::dialog), and then
/// call [`Self::repeat`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CloseRequest {
    window: Option<WindowHandle>,
}
impl CloseRequest {
    /// Whether the application should quit.
    pub fn is_quit(&self) -> bool {
        self.window.is_none()
    }
    /// The window that should close. `None` if the application should quit.
    pub fn window(&self) -> Option<&WindowHandle> {
        self.window.as_ref()
    }
    /// Asks all views again, after the user decided in this one. A view that has nothing left to
    /// ask agrees then.
    pub fn repeat(&self) {
        match &self.window {
            Some(window) => window.request_close(),
            None => app::request(Request::AskToQuit),
        }
    }
}

type Ask = Box<dyn Fn(&CloseRequest, &EventState)>;
/// The answer of one entity.
struct Asked {
    /// The entity.
    id: u32,
    ask: RefCell<Rc<Ask>>,
    /// The places that show it now.
    shown: RefCell<Vec<WindowHandle>>,
    /// The window that showed it last.
    last: RefCell<Option<WindowHandle>>,
}
impl Asked {
    fn is_in(&self, window: &WindowHandle) -> bool {
        self.shown.borrow().iter().any(|p| p.is_same_window(window))
    }
    fn is_in_other(&self, window: &WindowHandle) -> bool {
        let shown = self.shown.borrow();
        let mut open = shown.iter().filter(|place| place.is_open());
        open.any(|place| !place.is_same_window(window))
    }
    fn is_shown(&self) -> bool {
        self.shown.borrow().iter().any(WindowHandle::is_open)
    }
    fn enter(&self, place: WindowHandle) {
        self.last.replace(Some(place.pinned()));
        self.shown.borrow_mut().push(place);
    }
    fn leave(&self, place: &WindowHandle) {
        let mut shown = self.shown.borrow_mut();
        if let Some(at) = shown.iter().position(|p| p == place) {
            shown.remove(at);
        }
    }
    /// Returns whether the entity agrees.
    fn agrees(&self, request: &CloseRequest) -> bool {
        let ask = self.ask.borrow().clone();
        let event = EventState::new(Data::Close);
        // The window of the listener is the one that shows the view.
        let place = self.shown.borrow().iter().find(|p| p.is_open()).cloned();
        match &place {
            Some(place) => place.inside(|| ask(request, &event)),
            None => ask(request, &event),
        }
        run_deferred();
        !event.prevented.get()
    }
}
thread_local! {
    static ALL: RefCell<Vec<Weak<Asked>>> = const { RefCell::new(Vec::new()) };
    /// Whether any entity ever wanted to be asked. Until then, a view that appears costs nothing.
    static IS_USED: Cell<bool> = const { Cell::new(false) };
}
fn all() -> Vec<Rc<Asked>> {
    ALL.with_borrow_mut(|all| {
        all.retain(|a| a.strong_count() > 0);
        all.iter().filter_map(Weak::upgrade).collect()
    })
}
fn find(id: u32) -> Option<Rc<Asked>> {
    ALL.with_borrow(|all| all.iter().filter_map(Weak::upgrade).find(|a| a.id == id))
}
/// Whether [`entered`] and [`left`] matter for this entity.
#[inline]
pub(crate) fn is_asked(id: u32) -> bool {
    IS_USED.get() && find(id).is_some()
}
/// The entity shows in the place of the running listener.
pub(crate) fn entered(id: u32) {
    if let (Some(asked), Some(place)) = (find(id), WindowHandle::current()) {
        asked.enter(place);
    }
}
pub(crate) fn left(id: u32) {
    if let (Some(asked), Some(place)) = (find(id), WindowHandle::current()) {
        asked.leave(&place);
    }
}
/// Ends with the entity.
struct Ends(Rc<Asked>);
impl Attached for Ends {
    fn is_live(&self) -> bool {
        true
    }
}
fn listen<V: 'static>(
    id: u32,
    entity: WeakEntity<V>,
    f: impl Fn(&mut V, &CloseRequest, &mut Cx<'_, V>) + 'static,
) -> Option<Ends> {
    let ask: Rc<Ask> = Rc::new(Box::new(move |request, event| {
        if let Some(entity) = entity.upgrade() {
            entity.update_for(Some(event), |view, cx| hot::call(|| f(view, request, cx)));
        }
    }));
    if let Some(asked) = find(id) {
        asked.ask.replace(ask);
        return None;
    }
    let asked = Rc::new(Asked {
        id,
        ask: RefCell::new(ask),
        shown: RefCell::default(),
        last: RefCell::default(),
    });
    IS_USED.set(true);
    ALL.with_borrow_mut(|all| all.push(Rc::downgrade(&asked)));
    Some(Ends(asked))
}
impl<V: 'static> Cx<'_, V> {
    /// Runs `f` when a window should close or the application should quit. The button in the title
    /// bar, the shortcuts, the menu, [`WindowHandle::request_close`] and [`Self::request_quit`]
    /// cause this, and on macOS also the Dock and the end of the session.
    ///
    /// [`Self::prevent_default`] refuses the request. Then nothing closes, and no other view is
    /// asked. The view shows its question, and calls [`CloseRequest::repeat`] after the answer.
    ///
    /// - A view is asked about each window that shows it, unless another window shows it too.
    /// - A view that no window shows, such as that of a hidden tab, is asked about every window,
    ///   because RXUI cannot know which window it belongs to. [`CloseRequest::window`] tells which
    ///   one closes.
    /// - For quitting, each view is asked once.
    /// - It ends with the entity. A second call for the same entity replaces `f`. The best place
    ///   for the call is [`Entity::new_with`](crate::Entity::new_with).
    ///
    /// Do not throw changes away in `f`, because a later view can still refuse. Note that the user
    /// does not want them, and let them end with the view:
    ///
    /// ```
    /// # extern crate rxui_core as rxui;
    /// use rxui::{CloseRequest, Entity, TestUi, Ui, Value, View};
    ///
    /// struct Note {
    ///     text: Value<String>,
    ///     /// The user does not want this text. A change of the text makes it another one.
    ///     given_up: String,
    ///     asks: Value<Option<CloseRequest>>,
    /// }
    /// impl Note {
    ///     fn new() -> Entity<Self> {
    ///         Entity::new_with(|cx| {
    ///             cx.on_close_request(|this: &mut Self, request, cx| {
    ///                 if this.text.get() != this.given_up {
    ///                     cx.prevent_default();
    ///                     this.asks.set(Some(request.clone()));
    ///                 }
    ///             });
    ///             Self {
    ///                 text: Value::default(),
    ///                 given_up: String::new(),
    ///                 asks: Value::new(None),
    ///             }
    ///         })
    ///     }
    /// }
    /// impl View for Note {
    ///     fn build(&self, ui: &mut Ui<'_, Self>) {
    ///         ui.text_input(&self.text).placeholder("Note");
    ///         ui.when(|this| this.asks.get().is_some(), |_, ui| {
    ///             ui.button("Discard").on_click(|this, _| {
    ///                 this.given_up = this.text.get();
    ///                 if let Some(request) = this.asks.update(Option::take) {
    ///                     request.repeat();
    ///                 }
    ///             });
    ///         });
    ///     }
    /// }
    /// let mut t = TestUi::of(&Note::new(), [300., 200.]);
    /// t.click("Note");
    /// t.write("Milk");
    /// assert!(!t.request_close());
    /// t.click("Discard");
    /// assert!(t.has_quit());
    /// ```
    pub fn on_close_request(
        &mut self,
        f: impl Fn(&mut V, &CloseRequest, &mut Cx<'_, V>) + 'static,
    ) {
        let id = self.entity().id();
        if let Some(ends) = listen(id, self.entity().downgrade(), f) {
            // The elements that show the view now do not tell when they go. Their window does.
            if let Some(place) = WindowHandle::current() {
                ends.0.enter(place);
            }
            self.entity().attach(ends);
        }
    }
}
impl<V: 'static> Setup<V> {
    /// See [`Cx::on_close_request`].
    pub fn on_close_request(
        &mut self,
        f: impl Fn(&mut V, &CloseRequest, &mut Cx<'_, V>) + 'static,
    ) {
        if let Some(ends) = listen(self.id(), self.entity().clone(), f) {
            self.attach(ends);
        }
    }
}

/// Asks the views in a window, and those that no window shows. Returns whether all agree.
pub(crate) fn can_close(window: &WindowHandle) -> bool {
    let request = CloseRequest {
        window: Some(window.clone()),
    };
    let all = all();
    let here = all
        .iter()
        .filter(|a| a.is_in(window) && !a.is_in_other(window));
    let hidden = all.iter().filter(|a| !a.is_shown());
    here.chain(hidden).all(|asked| asked.agrees(&request))
}
/// Asks all views once, window by window. After a refusal, it returns the window that shows the
/// view, or that showed it last.
pub(crate) fn can_quit(windows: &[WindowHandle]) -> Result<(), Option<WindowHandle>> {
    let request = CloseRequest { window: None };
    let mut all = all();
    let place = |asked: &Rc<Asked>| windows.iter().position(|window| asked.is_in(window));
    all.sort_by_key(|asked| place(asked).unwrap_or(windows.len()));
    for asked in all {
        if !asked.agrees(&request) {
            let shown = place(&asked).map(|at| windows[at].clone());
            return Err(shown.or_else(|| asked.last.borrow().clone()));
        }
    }
    Ok(())
}
/// Whether the page can go. A question of a view comes later, so the browser asks too.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) fn can_leave() -> bool {
    can_quit(&[]).is_ok()
}
