//! Content that keeps its elements while it moves, also to another window.
//!
//! The elements of all windows of one [`Windows`](crate::Windows) are in the same arrays, the
//! [`Store`]. A window is a root in them with a scene. So a move only gives a movable another
//! parent, and everything that names one of its elements stays right.
//!
//! A movable without a place has no parent. It has no layout, scene or events, and its changes
//! wait in a queue of its own.
use crate::{
    access::Access,
    animation::Motion,
    entity::Entity,
    follow,
    input::{Named, On},
    native::{Place, new_place},
    paint::Scene,
    places::Places,
    popup::{Blocked, Popup},
    record::{Around, Fill},
    seal::identity,
    spaces::space_flag,
    style::Styles,
    tree::{Extra, Fitted, Geometry, Head, Kind, Link, NONE, Room, Scope, Tree, What, flag},
    value::Value,
    view::{View, build},
    window::Window,
    words::Words,
};
use rustc_hash::FxHashMap;
use std::{
    cell::Cell,
    fmt,
    rc::{Rc, Weak},
};

thread_local! {
    /// Increases when the last handle of a movable goes.
    static ENDED: Cell<u32> = const { Cell::new(0) };
}

/// A view that keeps its elements, wherever it is shown.
///
/// [`Ui::movable`](crate::Ui::movable) shows it. The focus, carets, undo steps, scroll offsets,
/// [`Ui::keep`](crate::Ui::keep) and everything else of a place go with it. The view is built when
/// it is shown for the first time.
///
/// A [`WindowHandle`](crate::WindowHandle) from inside of it always means the window that shows it.
/// After a move, its listeners for [`Element::on_window`](crate::Element::on_window) hear what
/// differs in the new window: the focus, the pointer lock and fullscreen.
///
/// It is in one place at a time. While it is in no place, it stays as it is, and what it follows
/// runs nothing until it is shown again. It ends with its last handle, and `on_unmount` runs then.
///
/// A handle inside of the view that it shows keeps both forever. A movable can only move between
/// windows of the same [`Windows`](crate::Windows). In any other window, it starts anew.
///
/// ```
/// use rxui_core::*;
///
/// struct Player;
///
/// impl View for Player {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.label("Song");
///     }
/// }
///
/// struct Page {
///     player: Movable,
///     is_large: Value<bool>,
/// }
///
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.when(|this| !this.is_large.get(), |this, ui| {
///             ui.movable(&this.player);
///         });
///         ui.when(|this| this.is_large.get(), |this, ui| {
///             ui.column().padding(80.).show(|ui| {
///                 ui.movable(&this.player); // the same elements
///             });
///         });
///     }
/// }
///
/// let player = Movable::new(&Entity::new(Player));
/// let page = Entity::new(Page { player, is_large: Value::new(false) });
/// ```
#[derive(Clone)]
pub struct Movable(Rc<Inner>);
identity! {
    <> Movable: |m: &Self| Rc::as_ptr(&m.0);
}
struct Inner {
    fill: Fill,
    id: u32,
    /// The [`Homes::id`] where it was built, and the number of its queue there.
    home: Cell<(u32, u16)>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        // The value is gone while the thread ends.
        let _ = ENDED.try_with(|ended| ended.set(ended.get().wrapping_add(1)));
    }
}
impl fmt::Debug for Movable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Movable").field(&self.0.id).finish()
    }
}
impl Movable {
    /// Makes a place for a view, which is not shown yet.
    pub fn new<V: View>(view: &Entity<V>) -> Self {
        Self(Rc::new(Inner {
            fill: build(view),
            id: follow::new_id(),
            home: Cell::new((0, 0)),
        }))
    }
    pub(crate) fn id(&self) -> u32 {
        self.0.id
    }
}

/// Where a movable is.
pub(crate) struct Home {
    /// Its element, whose parent is the holder.
    pub root: u32,
    /// The window that shows it, or zero.
    pub window: u16,
    /// The size and the theme of that window.
    pub around: Around,
    /// Those of [`Tree::versions`] when it was laid out last.
    pub versions: [u32; 2],
    movable: Weak<Inner>,
    /// For the handles of the panel, see [`crate::WindowHandle`].
    place: Rc<Place>,
    /// The code that built it last, see [`crate::hot::epoch`].
    #[cfg(feature = "hot-reload")]
    epoch: u32,
}
/// All movables of a store by the number of their queue.
pub(crate) struct Homes {
    id: u32,
    /// The value of [`ENDED`] when the last ones were removed.
    seen: u32,
    pub list: FxHashMap<u16, Home>,
}
impl Store {
    pub fn has_movables(&self) -> bool {
        !self.homes.list.is_empty()
    }
}
impl Default for Homes {
    fn default() -> Self {
        Self {
            id: follow::new_id(),
            seen: 0,
            list: FxHashMap::default(),
        }
    }
}
impl Homes {
    /// Whether a movable has no handle any more.
    pub fn has_ended(&self) -> bool {
        self.seen != ENDED.get() && self.list.values().any(|h| h.movable.strong_count() == 0)
    }
    /// The queues of the movables that a window shows.
    pub fn shown(&self, window: u16) -> impl Iterator<Item = u16> {
        let here = self.list.iter().filter(move |h| h.1.window == window);
        here.map(|h| *h.0)
    }
    /// The places of the movables that a window shows.
    pub fn places(&self, window: u16) -> impl Iterator<Item = &Rc<Place>> {
        let here = self.list.values().filter(move |h| h.window == window);
        here.map(|h| &h.place)
    }
    fn of_root(&mut self, root: u32) -> Option<(u16, &mut Home)> {
        let mut all = self.list.iter_mut();
        all.find(|h| h.1.root == root).map(|(queue, h)| (*queue, h))
    }
}

/// The element with the focus of one window. Zero is for a movable that had the focus when it
/// lost its place. It gets the focus back in its next place, unless something else gets it first.
pub(crate) struct Focused {
    pub window: u16,
    pub element: Named,
}
/// What a movable left in the window that it was taken from.
pub(crate) struct Left {
    window: u16,
    holder: Named,
    rooms: Vec<Room>,
    spaces: Vec<u32>,
}

/// The part of a [`Tree`] that several windows can share.
#[derive(Default)]
pub(crate) struct Store {
    links: Vec<Link>,
    heads: Vec<Head>,
    geometry: Vec<Geometry>,
    rooms: Vec<Room>,
    texts: Vec<Words>,
    free: Places,
    extras: Vec<Extra>,
    free_extras: Vec<u32>,
    styles: Styles,
    fitted: FxHashMap<u32, Fitted>,
    link_places: FxHashMap<u32, Vec<(u32, [f32; 4])>>,
    popups: Vec<Popup>,
    blocked: Vec<Blocked>,
    homes: Homes,
    focused: Vec<Focused>,
    left: Vec<Left>,
    /// See [`crate::access::Changes`].
    written: FxHashMap<u32, Rc<Access>>,
    motions: FxHashMap<u32, Rc<Motion>>,
    signatures: FxHashMap<u32, (u32, u32)>,
}

impl Tree {
    /// Puts the shared part into a tree, or takes it out again.
    pub fn exchange(&mut self, store: &mut Store) {
        use std::mem::swap;
        swap(&mut self.links, &mut store.links);
        swap(&mut self.heads, &mut store.heads);
        swap(&mut self.geometry, &mut store.geometry);
        swap(&mut self.rooms, &mut store.rooms);
        swap(&mut self.texts, &mut store.texts);
        swap(&mut self.free, &mut store.free);
        swap(&mut self.extras, &mut store.extras);
        swap(&mut self.free_extras, &mut store.free_extras);
        swap(&mut self.styles, &mut store.styles);
        swap(&mut self.fitted, &mut store.fitted);
        swap(&mut self.link_places, &mut store.link_places);
        swap(&mut self.popups, &mut store.popups);
        swap(&mut self.blocked, &mut store.blocked);
        swap(&mut self.homes, &mut store.homes);
        swap(&mut self.focused, &mut store.focused);
        swap(&mut self.left, &mut store.left);
        swap(&mut self.access.written, &mut store.written);
        swap(&mut self.motions, &mut store.motions);
        swap(&mut self.access.signatures, &mut store.signatures);
    }

    /// The parent, and for a popup the element that holds it.
    pub(crate) fn around(&self, e: u32) -> u32 {
        match self.heads[e as usize].kind {
            Kind::Popup | Kind::Dialog => {
                let popup = self.popups.iter().find(|p| p.element == e);
                popup.map_or(NONE, |p| p.holder)
            }
            _ => self.links[e as usize].parent,
        }
    }
    /// The element directly in `list` that an element is in, also through popups.
    pub fn row_around(&self, mut e: u32, list: u32) -> Option<u32> {
        while e != NONE {
            if self.links[e as usize].parent == list {
                return Some(e);
            }
            e = self.around(e);
        }
        None
    }
    /// Whether an element is in another one, or in a popup that was opened there.
    pub fn is_inside(&self, mut e: u32, root: u32) -> bool {
        while e != NONE && e != root {
            e = self.around(e);
        }
        e == root
    }
    /// Whether an element is in this window.
    pub fn is_here(&self, mut e: u32) -> bool {
        loop {
            if e == self.root || e == self.layer {
                return true;
            }
            e = self.links[e as usize].parent;
            if e == NONE {
                return false;
            }
        }
    }
    /// The number of the queue for what an element follows.
    pub fn queue_of(&self, mut e: u32) -> u16 {
        while e != NONE && !self.homes.list.is_empty() {
            if self.heads[e as usize].kind == Kind::Movable
                && let Some((queue, _)) = self.homes.list.iter().find(|h| h.1.root == e)
            {
                return *queue;
            }
            e = self.around(e);
        }
        self.window
    }
    /// Whether the movable with this queue is in this window.
    pub fn shows(&self, queue: u16) -> bool {
        let home = self.homes.list.get(&queue);
        home.is_some_and(|home| home.window == self.window)
    }

    /// A movable with the popups that are open in it.
    fn roots_in(&self, root: u32) -> Vec<u32> {
        let inside = self
            .popups
            .iter()
            .filter(|p| self.is_inside(p.holder, root));
        std::iter::once(root)
            .chain(inside.map(|p| p.element))
            .collect()
    }
    fn collect(&self, e: u32, all: &mut Vec<u32>) {
        all.push(e);
        let mut child = self.links[e as usize].first;
        while child != NONE {
            self.collect(child, all);
            child = self.links[child as usize].next;
        }
    }
    /// Takes a movable from its place. Its elements stay.
    pub fn hide(&mut self, root: u32) {
        let holder = self.links[root as usize].parent;
        let Some((_, home)) = self.homes.of_root(root) else {
            return;
        };
        let from = std::mem::take(&mut home.window);
        home.place.move_to(0);
        if from != 0 {
            let mut left = Left {
                window: from,
                holder: (NONE, 0),
                rooms: Vec::new(),
                spaces: Vec::new(),
            };
            let mut all = Vec::new();
            for part in self.roots_in(root) {
                self.collect(part, &mut all);
                self.take_out_of_parent(part);
            }
            for &e in &all {
                self.leave_window(e, &mut left);
            }
            left.holder = match holder {
                NONE => (NONE, 0),
                _ => (holder, self.heads[holder as usize].birth),
            };
            match from == self.window {
                true => self.take_back(left),
                false => self.left.push(left),
            }
            self.rehomed |= from == self.window;
        } else if holder != NONE {
            self.take_out_of_parent(root);
            // The movable around it does not show either, and is marked when it comes back.
            let around = self.parent(holder);
            self.heads[around as usize].flags |= flag::LAYOUT;
        }
    }
    fn take_out_of_parent(&mut self, e: u32) {
        self.unlink(e);
        let link = &mut self.links[e as usize];
        (link.parent, link.previous, link.next) = (NONE, NONE, NONE);
        self.heads[e as usize].flags |= flag::FRESH;
    }
    /// Ends what an element has only in its window.
    fn leave_window(&mut self, e: u32, left: &mut Left) {
        let i = e as usize;
        let head = self.heads[i];
        if head.flags & flag::WRITTEN != 0 && self.rooms[i].capacity > 0 {
            left.rooms.push(self.rooms[i]);
        }
        if head.flags & flag::WRITTEN != 0 {
            left.rooms.extend(self.bars_in_scene(e));
        }
        const SCENE: u16 = flag::WRITTEN | flag::PAINT | flag::MOVED;
        self.heads[i].flags &= !SCENE;
        self.heads[i].spaces &= space_flag::FAR_OUT;
        if left.window != self.window {
            // The other window does not see it any more.
            self.heads[i].flags &= !(flag::HOVER | flag::PRESSED);
            self.drop_bar(e);
        }
        if let Some(extra) = self.extra_mut(e) {
            for space in [&mut extra.group_space, &mut extra.content_space] {
                let space = std::mem::replace(space, NONE);
                if space != NONE {
                    left.spaces.push(space);
                }
            }
            for reference in extra.references() {
                reference.leave(left.window, (e, head.birth));
            }
        }
        if head.kind == Kind::Movable
            && let Some((_, home)) = self.homes.of_root(e)
        {
            home.window = 0;
            home.place.move_to(0);
        }
    }
    /// Uses the room of a movable that left this window for something else.
    fn take_back(&mut self, left: Left) {
        self.scene.take_back(left.rooms);
        for space in left.spaces {
            self.scene.table.free_space(space);
        }
        let (holder, birth) = left.holder;
        if holder != NONE && self.is_live(holder, birth) && self.is_here(holder) {
            self.mark_layout(holder);
            self.note_children(holder);
        }
        // Its popups left too.
        self.note_children(self.layer);
        self.rehomed = true;
    }
    /// Puts a movable that has no place into a holder of this window.
    fn show(&mut self, root: u32, holder: u32) {
        let parts = self.roots_in(root);
        self.enter(root, holder, NONE);
        let mut all = Vec::new();
        self.collect(root, &mut all);
        for &popup in &parts[1..] {
            self.enter_popup(popup);
            self.collect(popup, &mut all);
        }
        for &e in &all {
            self.enter_window(e);
            // It can have changed in another window, and what is around it is new.
            self.note_children(e);
        }
        // Others can be inside.
        let (window, versions) = (self.window, self.versions);
        let homes = self.homes.list.values_mut();
        let old = homes.filter(|h| h.window == window && h.versions != versions);
        let old: Vec<_> = old.map(|h| ((h.versions = versions), h.root).1).collect();
        for root in old {
            for part in self.roots_in(root) {
                self.mark_all(part);
            }
        }
        self.mark_layout(holder);
        self.rehomed = true;
    }
    /// Puts a popup of a movable into this window, as if it opened now.
    fn enter_popup(&mut self, element: u32) {
        let Some(at) = self.popups.iter().position(|p| p.element == element) else {
            return;
        };
        let popup = self.popups.remove(at);
        let at = self.popup_slot(popup.holder, &popup.spec);
        self.enter(element, self.layer, self.popup_from(at));
        self.popups.insert(at, popup);
    }
    /// Does for an element with a new parent in this window what depends on that.
    #[cfg(feature = "hot-reload")]
    pub(crate) fn enter_parts(&mut self, root: u32) {
        let mut all = Vec::new();
        self.collect(root, &mut all);
        for e in all {
            let head = self.heads[e as usize];
            let look = &self.style(e).look;
            if head.kind.has_space() || look.grouped != 0 || look.clip != 0 {
                self.update_spaces_of(e);
            }
            if head.flags & flag::LAYOUT != 0 {
                // It can be at another depth.
                self.heads[e as usize].flags &= !flag::LAYOUT;
                self.mark_layout(e);
            }
            self.note_children(e);
        }
    }
    fn enter_window(&mut self, e: u32) {
        let head = self.heads[e as usize];
        let window = self.window;
        let look = &self.style(e).look;
        if head.kind.has_space() || look.grouped != 0 || look.clip != 0 {
            self.update_spaces_of(e);
        }
        let references = self.extra(e).and_then(|x| x.references.clone());
        for reference in references.iter().flat_map(|r| &r.names) {
            self.enter_reference(reference, (e, head.birth));
        }
        if head.flags & flag::LAYOUT != 0 {
            // It was in the queue of another window, or at another depth.
            self.heads[e as usize].flags &= !flag::LAYOUT;
            self.mark_layout(e);
        }
        match head.kind {
            Kind::Input => self.touch_input(e, false),
            // It can have scrolled just before it left.
            Kind::List => self.resized.push(e),
            Kind::Movable => {
                let (size, theme) = (self.scene.size, self.theme.clone());
                if let Some((queue, home)) = self.homes.of_root(e) {
                    home.window = window;
                    home.place.move_to(window);
                    home.around.size.set(size);
                    home.around.scale_factor.set(self.scene.scale_factor);
                    home.around.theme.set(theme);
                    self.arrived.push(queue);
                }
            }
            _ => {}
        }
    }
    /// Removes the movables without a handle.
    pub fn end_movables(&mut self) {
        while self.homes.has_ended() {
            // One of them can keep others.
            self.homes.seen = ENDED.get();
            let list = self.homes.list.iter();
            let ended = list.filter(|h| h.1.movable.strong_count() == 0);
            for queue in ended.map(|h| *h.0).collect::<Vec<_>>() {
                self.end_movable(queue);
            }
        }
        self.homes.seen = ENDED.get();
    }
    fn end_movable(&mut self, queue: u16) {
        if let Some(root) = self.homes.list.get(&queue).map(|h| h.root) {
            self.hide(root);
            self.homes.list.remove(&queue);
            self.free_tree(root);
            follow::close_queue(queue);
        }
    }
    pub fn note_focus(&mut self, window: u16, element: Option<Named>) {
        self.focused.retain(|f| f.window != window);
        let note = element.map(|element| Focused { window, element });
        self.focused.extend(note);
    }
}
impl Scene {
    /// Forgets elements that are not in the window.
    fn forget(&mut self, is_here: impl Fn(u32) -> bool) {
        self.queue.retain(|e| is_here(*e));
        self.table.forget(&is_here);
        self.blinking = self.blinking.filter(|e| is_here(*e));
        self.grown.retain(|e| is_here(*e));
        self.bars.retain(|e| is_here(*e));
        self.forget_cuts(is_here);
    }
}

impl Window {
    /// Shows a movable in a holder, wherever it was before.
    pub(crate) fn show_movable(&mut self, holder: u32, movable: &Movable) {
        let (store, queue) = movable.0.home.get();
        let root = match self.tree.homes.list.get(&queue) {
            Some(home) if store == self.tree.homes.id => home.root,
            _ => return self.build_movable(holder, movable),
        };
        if self.tree.links[root as usize].parent != holder {
            self.tree.hide(root);
            self.tree.show(root, holder);
            self.arrange_focus_of_popups(root);
            let id = self.id;
            let mut notes = self.tree.focused.iter();
            let had_focus = notes
                .position(|f| f.window != id && self.tree.is_inside(f.element.0, root))
                .map(|at| self.tree.focused.remove(at).element);
            if let Some(element) = had_focus {
                self.came_with_focus = Some((element, root));
            }
            #[cfg(feature = "hot-reload")]
            self.renew_movable(root, queue);
        } else if self.rebuilding {
            #[cfg(feature = "hot-reload")]
            if let Some(home) = self.tree.homes.list.get_mut(&queue) {
                home.epoch = crate::hot::epoch();
            }
            self.run_movable(root, queue);
        }
    }
    /// A popup gives the focus back when it closes. If what had it before did not move along, that
    /// is what has the focus in this window now.
    fn arrange_focus_of_popups(&mut self, root: u32) {
        for at in 0..self.tree.popups.len() {
            let popup = &self.tree.popups[at];
            if self.tree.has_popup(popup)
                && self.tree.is_inside(popup.holder, root)
                && self.focus_target(&popup.before).is_none()
            {
                self.tree.popups[at].before = self.focus.clone();
            }
        }
    }
    fn build_movable(&mut self, holder: u32, movable: &Movable) {
        let queue = follow::open_queue();
        movable.0.home.set((self.tree.homes.id, queue));
        let style = self.tree.styles.add(&Kind::Movable.style());
        let root = self.tree.create(Kind::Movable, style, Words::EMPTY);
        let home = Home {
            root,
            window: 0,
            around: Around {
                #[cfg(all(target_arch = "wasm32", feature = "dom"))]
                dom: false,
                size: Value::new(self.tree.scene.size),
                scale_factor: Value::new(self.tree.scene.scale_factor),
                theme: Value::new(self.tree.theme.clone()),
            },
            versions: self.tree.versions,
            movable: Rc::downgrade(&movable.0),
            place: new_place(queue),
            #[cfg(feature = "hot-reload")]
            epoch: crate::hot::epoch(),
        };
        self.tree.homes.list.insert(queue, home);
        let site = self.tree.extra(holder).and_then(|x| x.scope.as_ref());
        let site = site.expect("a holder has a content").site;
        let scope = Scope::new(What::Build(movable.0.fill.clone()), site);
        self.tree.need_extra(root).scope = Some(Box::new(scope));
        self.tree.show(root, holder);
        self.run_movable(root, queue);
    }
    /// Builds a movable again that had no place when the code was replaced.
    #[cfg(feature = "hot-reload")]
    fn renew_movable(&mut self, root: u32, queue: u16) {
        let now = crate::hot::epoch();
        let is_old = |home: &&mut Home| home.epoch != now;
        if let Some(home) = self.tree.homes.list.get_mut(&queue).filter(is_old) {
            home.epoch = now;
            let was_rebuilding = std::mem::replace(&mut self.rebuilding, true);
            self.run_movable(root, queue);
            self.rebuilding = was_rebuilding;
        }
    }
    fn run_movable(&mut self, root: u32, queue: u16) {
        let around = std::mem::replace(&mut self.home, queue);
        self.run_scope(root);
        self.home = around;
    }
    /// What parts of the running content can follow.
    pub(crate) fn around(&self) -> &Around {
        let home = self.tree.homes.list.get(&self.home);
        home.map_or(&self.around, |h| &h.around)
    }

    /// Does what waits from the time in which other windows worked.
    pub(crate) fn come_back(&mut self) {
        let id = self.id;
        if self.tree.left.iter().any(|l| l.window == id) {
            let mine: Vec<_> = self.tree.left.extract_if(.., |l| l.window == id).collect();
            for left in mine {
                self.tree.take_back(left);
            }
            self.settle_moves();
        }
        self.tree.end_movables();
    }
    /// Forgets elements that left the window, and brings the focus along with a movable.
    pub(crate) fn settle_moves(&mut self) {
        if !std::mem::take(&mut self.tree.rehomed) {
            return;
        }
        let mut queues = std::mem::take(&mut self.tree.layout_queue);
        queues
            .iter_mut()
            .for_each(|q| q.retain(|e| self.tree.is_here(*e)));
        self.tree.layout_queue = queues;
        let mut queue = std::mem::take(&mut self.tree.inputs);
        queue.retain(|e| self.tree.is_here(*e));
        self.tree.inputs = queue;
        let mut queue = std::mem::take(&mut self.tree.resized);
        queue.retain(|e| self.tree.is_here(*e));
        self.tree.resized = queue;
        let mut lit = std::mem::take(&mut self.tree.lit);
        lit.retain(|&(e, birth)| self.tree.is_live(e, birth) && self.tree.is_here(e));
        self.tree.lit = lit;
        let mut scene = std::mem::take(&mut self.tree.scene);
        scene.forget(|e| self.tree.is_here(e));
        self.tree.scene = scene;

        let tree = &self.tree;
        let is_here = |&(e, birth): &Named| tree.is_live(e, birth) && tree.is_here(e);
        self.pointer.captured = self.pointer.captured.filter(is_here);
        // What got a press and left gets the release now. For the others, the press goes on.
        let mut lost = Vec::new();
        for (button, path) in &mut self.pointer.held {
            let left: Vec<_> = path
                .extract_if(.., |e| tree.is_live(e.0, e.1) && !tree.is_here(e.0))
                .collect();
            if !left.is_empty() {
                lost.push((*button, left));
            }
        }
        self.pointer.selecting = self.pointer.selecting.filter(is_here);
        self.reveals.retain(|r| is_here(&r.0));
        let (stay, gone) = std::mem::take(&mut self.pointer.pressed)
            .into_iter()
            .partition(is_here);
        self.pointer.pressed = stay;
        let gone: Vec<_> = gone;
        for e in gone {
            self.tree.set_flag(e, flag::PRESSED, false);
        }
        self.settle_focus();
        if let Some((element, root)) = self.came_with_focus.take() {
            self.take_focus_along(element, root);
        }
        for (button, path) in lost {
            self.release(&path, button);
        }
        self.unlock_for_others();
        self.tell_newcomers();
    }
    fn settle_focus(&mut self) {
        let Some(&(e, birth)) = self.focus.first() else {
            return;
        };
        if !self.tree.is_live(e, birth) {
            return;
        }
        if self.tree.is_here(e) {
            // The elements around it can be others now.
            let new = self.tree.path(e);
            let old = std::mem::replace(&mut self.focus, new.clone());
            return self.tell_difference(&old, &new, On::Focus);
        }
        // It keeps its focus until something else gets it. Only what is around it has lost it.
        let mine = |f: &Focused| f.window == self.id && f.element == (e, birth);
        if self.tree.focused.iter().any(mine) {
            self.drop_waiting_focus();
            self.tree.note_focus(self.id, None);
            self.tree.note_focus(0, Some((e, birth)));
        }
        let mut old = std::mem::take(&mut self.focus);
        old.retain(|o| self.tree.is_live(o.0, o.1) && self.tree.is_here(o.0));
        self.tell_difference(&old, &[], On::Focus);
    }
    /// Ends the focus of a movable that has no place.
    pub(crate) fn drop_waiting_focus(&mut self) {
        let waiting = self.tree.focused.iter().find(|f| f.window == 0);
        let Some((e, birth)) = waiting.map(|f| f.element) else {
            return;
        };
        self.tree.note_focus(0, None);
        if self.tree.is_live(e, birth) {
            self.tree.set_flag((e, birth), flag::FOCUS, false);
            self.focus_input(e, false);
            let old = self.tree.path(e);
            self.tell_difference(&old, &[], On::Focus);
            self.tree.inputs.retain(|input| *input != e);
        }
    }
    /// Gives the focus of this window to an element that had it in another place.
    fn take_focus_along(&mut self, (e, birth): Named, root: u32) {
        if !self.tree.is_live(e, birth) || !self.tree.is_here(e) {
            // It was in a popup that closed while nobody saw it.
            let back = self.tree.focus_back.take();
            if let Some(back) = back.and_then(|path| self.focus_target(&path)) {
                self.set_focus(Some(back), false);
            }
            return;
        }
        self.drop_waiting_focus();
        // If it is behind a dialog now, that takes the focus and gives it back here.
        self.focus_later(e);
        let new = self.tree.path(e);
        let mut old = std::mem::replace(&mut self.focus, new.clone());
        if let Some(&old) = old.first() {
            self.tree.set_flag(old, flag::FOCUS, false);
            if self.tree.is_live(old.0, old.1) {
                self.focus_input(old.0, false);
            }
        }
        self.focus_input(e, true);
        self.tree.note_focus(self.id, Some((e, birth)));
        // The elements in the movable know it already.
        let end = new.iter().position(|e| e.0 == root);
        // Events of a dialog end in it, so then all of them are in the movable.
        let known = end.map_or(new.len(), |at| at + 1);
        old.extend(&new[..known]);
        self.tell_difference(&old, &new, On::Focus);
    }
    /// Removes the elements of a window whose store stays.
    pub(crate) fn close(&mut self) {
        for root in [self.tree.root, self.tree.layer] {
            self.tree.remove_children(root);
        }
        self.settle_moves();
        for root in [self.tree.root, self.tree.layer] {
            self.tree.free_tree(root);
        }
        self.tree.note_focus(self.id, None);
        self.tree.end_movables();
    }
    /// Removes all movables, whether they have a handle or not.
    pub(crate) fn end_all_movables(&mut self) {
        for queue in self.tree.homes.list.keys().copied().collect::<Vec<_>>() {
            self.tree.end_movable(queue);
        }
    }
}
