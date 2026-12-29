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
    cell::RefCell,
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
    /// Inline controls have no view scope. Their state belongs to one place.
    control: Option<WindowHandle>,
    /// The window that showed it last.
    last: RefCell<Option<WindowHandle>>,
}
impl Asked {
    fn shown(&self) -> Vec<WindowHandle> {
        match &self.control {
            Some(place) => vec![place.clone()],
            None => WindowHandle::showing(self.id),
        }
    }
    /// Returns whether the entity agrees.
    fn agrees(&self, request: &CloseRequest, preferred: Option<&WindowHandle>) -> bool {
        let ask = self.ask.borrow().clone();
        let event = EventState::new(Data::Close);
        // The window of the listener is the one that shows the view.
        let place = self.shown().into_iter().find(|place| match preferred {
            Some(window) => place.is_same_window(window),
            None => place.is_open(),
        });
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
/// Owned by the scope of a successfully built view. A handler can be installed
/// after several windows already show the view.
pub(crate) struct Mount(u32, WindowHandle);
impl Mount {
    pub fn new(id: u32, home: u16) -> Option<Self> {
        let place = WindowHandle::at(home)?;
        place.mount(id);
        if let Some(asked) = find(id) {
            asked.last.replace(Some(place.pinned()));
        }
        Some(Self(id, place))
    }
}
impl Drop for Mount {
    fn drop(&mut self) {
        self.1.unmount(self.0);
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
    control: Option<WindowHandle>,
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
        control,
        ask: RefCell::new(ask),
        last: RefCell::default(),
    });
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
        let control = (self.entity().place() != crate::key::KeyId::of_id(id))
            .then(WindowHandle::current)
            .flatten();
        if let Some(ends) = listen(id, self.entity().downgrade(), control, f) {
            if let Some(place) = WindowHandle::current() {
                ends.0.last.replace(Some(place.pinned()));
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
        if let Some(ends) = listen(self.id(), self.entity().clone(), None, f) {
            self.attach(ends);
        }
    }
}

/// Asks the views in a window, and those that no window shows. Returns whether all agree.
pub(crate) fn can_close(window: &WindowHandle) -> bool {
    let request = CloseRequest {
        window: Some(window.clone()),
    };
    let mut hidden = Vec::new();
    for asked in all() {
        let shown = asked.shown();
        let mut open = shown.iter().filter(|p| p.is_open()).peekable();
        if open.peek().is_none() {
            hidden.push(asked);
        } else if open.all(|p| p.is_same_window(window)) && !asked.agrees(&request, Some(window)) {
            return false;
        }
    }
    hidden.iter().all(|asked| asked.agrees(&request, None))
}
/// Asks all views once, window by window. After a refusal, it returns the window that shows the
/// view, or that showed it last.
pub(crate) fn can_quit(windows: &[WindowHandle]) -> Result<(), Option<WindowHandle>> {
    let request = CloseRequest { window: None };
    let mut all = all();
    let place = |asked: &Rc<Asked>| {
        let shown = asked.shown();
        windows
            .iter()
            .position(|window| shown.iter().any(|p| p.is_same_window(window)))
    };
    all.sort_by_cached_key(|asked| place(asked).unwrap_or(windows.len()));
    for asked in all {
        let shown = place(&asked).map(|at| &windows[at]);
        if !asked.agrees(&request, shown) {
            return Err(shown.cloned().or_else(|| asked.last.borrow().clone()));
        }
    }
    Ok(())
}
/// Whether the page can go. A question of a view comes later, so the browser asks too.
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub(crate) fn can_leave() -> bool {
    can_quit(&[]).is_ok()
}
