//! Elements in dense arrays. What layout and painting read often is in arrays of its own.
use crate::{
    access::Changes,
    animation::{Motion, Running},
    canvas::Drawing,
    each::Each,
    edit::Input,
    follow::{Follower, new_birth},
    image::Image,
    input::Named,
    key::KeyId,
    movable::{Focused, Homes, Left, Movable, Store},
    paint::Scene,
    places::Places,
    popup::{Blocked, Popup, PopupSpec},
    record::{Fill, Hook, NodeListener, References, Run, Site, State, Variant},
    refs::ElementRef,
    rich::Span,
    scroll::Area,
    spaces::space_flag,
    style::{Align, Justify, Length, Style, Styles},
    theme::{self, Theme},
    trace,
    words::Words,
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::rc::Rc;

pub(crate) const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum Kind {
    Row,
    Column,
    /// Children side by side, in as many lines as they need.
    Wrap,
    Stack,
    Label,
    Button,
    /// Text in one line that can be edited.
    Input,
    Spacer,
    /// The current picture of a stream.
    Video,
    Scroll,
    /// A canvas that is scaled.
    Fit,
    /// Its size decides the content.
    Sized,
    /// Its size decides the content, which are shapes.
    Canvas,
    /// Rows in and near the visible area.
    List,
    /// What is above everything else, a tree of its own.
    Layer,
    /// Children below each other, next to an anchor.
    Popup,
    /// Children in the middle of the window, which it covers.
    Dialog,
    /// The children count as children of its parent.
    Group,
    /// Content that can move to another place or window, with its children above each other.
    Movable,
    /// Pixels in full color.
    Image,
}
impl Kind {
    pub fn style(self) -> Style {
        let mut style = Style::DEFAULT;
        let fill = [Length::new(Length::FILL, 1.); 2];
        match self {
            Self::Button | Self::Input => {
                let (padding, look) = match self {
                    Self::Button => (theme::CONTROL_PADDING.0, [theme::CONTROL, theme::BORDER]),
                    _ => (theme::INPUT_PADDING.0, [theme::INPUT, theme::INPUT_BORDER]),
                };
                style.layout.padding = [padding, 0., padding, 0.];
                style.layout.size[1].value = theme::CONTROL_HEIGHT.0;
                style.look.radii = [theme::RADIUS.0; 4];
                style.look.borders = [1.; 4];
                [style.look.background, style.look.border_color] = look;
                if self == Self::Button {
                    style.layout.weight = 500;
                    style.look.hover_background = theme::CONTROL_HOVER;
                    style.look.pressed_background = theme::CONTROL_PRESSED;
                }
            }
            // A spacer only takes room along its row or column.
            Self::Spacer | Self::Video | Self::Fit | Self::Sized | Self::List | Self::Canvas => {
                style.layout.size = fill
            }
            Self::Dialog => {
                style.layout.size = fill;
                style.layout.padding = [16.; 4];
                style.layout.align = Align::Center.code();
                style.layout.justify = Justify::Center as u32;
            }
            _ => {}
        }
        style
    }
    /// Whether the children are in a space of their own.
    pub fn has_space(self) -> bool {
        matches!(
            self,
            Self::Scroll | Self::Fit | Self::List | Self::Input | Self::Canvas
        )
    }
    pub fn scrolls(self) -> bool {
        matches!(self, Self::Scroll | Self::List)
    }
}

/// Flags of an element.
pub(crate) mod flag {
    /// The content or a size changed since the last layout.
    pub const LAYOUT: u16 = 1;
    /// A parent asked for the natural width or height, so a change in here can matter to it.
    pub const NATURAL: [u16; 2] = [1 << 1, 1 << 15];
    /// The size does not depend on the text.
    pub const STEADY: u16 = 1 << 2;
    /// Something inside is outside of the element. See [`super::Tree::outside`].
    pub const OVERFLOW: u16 = 1 << 3;
    /// In the paint queue because the element looks different.
    pub const PAINT: u16 = 1 << 4;
    /// In the paint queue because the element and its content have another place.
    pub const MOVED: u16 = 1 << 5;
    /// Not in the scene yet.
    pub const FRESH: u16 = 1 << 6;
    /// In the scene, with a range if it draws something.
    pub const WRITTEN: u16 = 1 << 7;
    pub const HOVER: u16 = 1 << 8;
    pub const PRESSED: u16 = 1 << 9;
    /// It got the keyboard focus from a key.
    pub const FOCUS: u16 = 1 << 10;
    /// The element takes its width or height from its parent, which has decided it.
    pub const STRETCHED: [u16; 2] = [1 << 11, 1 << 12];
    /// The size, or something inside, depends on the limit of the width or height.
    pub const LIMITED: [u16; 2] = [1 << 13, 1 << 14];
}

/// Most of what is outside of its parent is the room for a border of the focus. It is not further
/// away than this, so a list can still tell which of its rows are near a place.
pub(crate) const NEAR: f32 = 8.;

#[derive(Clone, Copy)]
pub(crate) struct Link {
    pub parent: u32,
    pub first: u32,
    pub last: u32,
    pub previous: u32,
    pub next: u32,
}
const UNLINKED: Link = Link {
    parent: NONE,
    first: NONE,
    last: NONE,
    previous: NONE,
    next: NONE,
};
#[derive(Clone, Copy)]
pub(crate) struct Head {
    /// Zero for an unused place.
    pub birth: u32,
    pub style: u32,
    /// Index of the [`Extra`], or [`ROW`] and the record of a row, or [`NONE`].
    pub extra: u32,
    pub flags: u16,
    pub kind: Kind,
    /// See [`crate::spaces::space_flag`].
    pub spaces: u8,
}
/// Marks [`Head::extra`] of the first level of elements of a row.
const ROW: u32 = 1 << 31;
#[derive(Clone, Copy)]
pub(crate) struct Geometry {
    /// Left and top within the parent.
    pub place: [f32; 2],
    pub size: [f32; 2],
    /// The limit that gave this size. NaN before the first layout.
    pub limit: [f32; 2],
}
/// The size that an element has by itself, while its parent makes it larger.
pub(crate) struct Fitted {
    pub limit: [f32; 2],
    /// [`flag::STRETCHED`] of this size.
    pub stretched: [bool; 2],
    pub size: [f32; 2],
}
/// The part of the scene of an element. It counts only with [`flag::WRITTEN`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Room {
    pub at: u32,
    pub len: u32,
    pub capacity: u32,
}

pub(crate) struct ViewBind {
    pub run: Run,
    pub birth: u32,
    pub signature: u32,
    pub site: Site,
    #[cfg(feature = "devtools")]
    pub target: crate::record::Target,
}
pub(crate) enum What {
    Build(Fill),
    Part(Fill),
    Sized(crate::record::SizedFill),
    Popup(Rc<PopupSpec>),
    /// The function, and what it drew.
    Canvas(crate::canvas::Draw, Box<Drawing>),
    Each(Box<Each>),
    /// The movable is the only child while it is here.
    Movable(Movable),
}
/// Decides whether the content of a part shows.
pub(crate) struct Condition {
    pub run: Rc<dyn Fn() -> bool>,
    /// The ID of the entity whose plain fields it can read.
    pub owner: u32,
    pub birth: u32,
    pub signature: u32,
    pub is_met: bool,
}
/// Content of an element that runs again.
pub(crate) struct Scope {
    pub mount: Option<crate::close::Mount>,
    pub birth: u32,
    pub what: What,
    /// Only parts can have one.
    pub condition: Option<Box<Condition>>,
    pub states: Vec<State>,
    pub hooks: Vec<Hook>,
    pub variant: Option<Variant>,
    pub site: Site,
}
impl Scope {
    /// Content that has not run yet.
    pub fn new(what: What, site: Site) -> Self {
        Self {
            mount: None,
            birth: 0,
            what,
            condition: None,
            states: Vec::new(),
            hooks: Vec::new(),
            variant: None,
            site,
        }
    }
    /// Whether this is a part with the same function, and not only an equal one.
    pub fn shows(&self, fill: &Fill) -> bool {
        self.condition.is_none()
            && matches!(&self.what, What::Part(old) if std::ptr::addr_eq(Rc::as_ptr(old), Rc::as_ptr(fill)))
    }
}
/// What elements of some kinds remember.
pub(crate) enum Own {
    Input(Input),
    /// For a scroll area or a list.
    Area(Area),
}
/// What only some elements have.
pub(crate) struct Extra {
    pub key: Option<KeyId>,
    pub binds: Vec<ViewBind>,
    pub listeners: Vec<NodeListener>,
    pub scope: Option<Box<Scope>>,
    pub references: Option<Box<References>>,
    pub own: Option<Box<Own>>,
    /// The record, for the first level of elements of a row.
    pub record: u32,
    /// Space of the element and its content, or [`NONE`].
    pub group_space: u32,
    /// Space of the content, or [`NONE`].
    pub content_space: u32,
    pub scroll: [f32; 2],
    /// Number of all rows of a virtual list.
    pub rows: u32,
}
impl Extra {
    const EMPTY: Self = Self {
        key: None,
        binds: Vec::new(),
        listeners: Vec::new(),
        scope: None,
        references: None,
        own: None,
        record: NONE,
        group_space: NONE,
        content_space: NONE,
        scroll: [0.; 2],
        rows: 0,
    };
    pub fn input(&self) -> Option<&Input> {
        match self.own.as_deref()? {
            Own::Input(input) => Some(input),
            Own::Area(_) => None,
        }
    }
    pub fn input_mut(&mut self) -> Option<&mut Input> {
        match self.own.as_deref_mut()? {
            Own::Input(input) => Some(input),
            Own::Area(_) => None,
        }
    }
    pub fn area(&self) -> Option<&Area> {
        match self.own.as_deref()? {
            Own::Area(area) => Some(area),
            Own::Input(_) => None,
        }
    }
    pub fn area_mut(&mut self) -> Option<&mut Area> {
        match self.own.as_deref_mut()? {
            Own::Area(area) => Some(area),
            Own::Input(_) => None,
        }
    }
    pub fn references(&self) -> impl Iterator<Item = &ElementRef> {
        self.references.iter().flat_map(|r| &r.names)
    }
}

/// The elements that a window works with.
///
/// The fields of [`Store`] can belong to several windows. They are here while one of them works.
pub(crate) struct Tree {
    pub marks: trace::Marks,
    /// Number of the window.
    pub window: u16,
    /// The element that contains everything.
    pub root: u32,
    /// The root of the popups.
    pub layer: u32,
    pub links: Vec<Link>,
    pub heads: Vec<Head>,
    pub geometry: Vec<Geometry>,
    pub rooms: Vec<Room>,
    pub texts: Vec<Words>,
    pub free: Places,
    pub extras: Vec<Extra>,
    pub free_extras: Vec<u32>,
    pub styles: Styles,
    /// The theme of this window.
    pub theme: Theme,
    /// The versions of the sizes and of the fonts of the layout.
    pub versions: [u32; 2],
    /// Elements to lay out, by depth.
    pub layout_queue: Vec<Vec<u32>>,
    /// Something was added to that queue, or to `overscrolled`, since the last layout.
    pub layout_waits: bool,
    /// How many containers in a row could not take over the layout of the one before.
    pub differing: u32,
    /// A layout that was taken over is computed again.
    #[cfg(test)]
    pub is_checking: bool,
    /// The axes in which a parent asks for the natural size now.
    pub probing: [bool; 2],
    /// Only for elements that stretch in a parent that fits its content.
    pub fitted: FxHashMap<u32, Fitted>,
    /// Where the links of texts were drawn, from the top left of the element.
    pub link_places: FxHashMap<u32, Vec<(u32, [f32; 4])>>,
    /// The link that has the focus in the element that has it. Each window has its own.
    pub focused_link: Option<u32>,
    /// The last button to have focus in each roving group.
    pub roving: FxHashMap<u32, Named>,
    /// Elements whose size decides their content and has changed.
    pub resized: Vec<u32>,
    /// Scroll areas whose offset was too large within one of the limits of a layout.
    pub overscrolled: Vec<u32>,
    /// Scroll areas whose offset, view or content changed since the last frame.
    pub changed_areas: Vec<u32>,
    /// References in this window that know where their elements are.
    pub measured: Vec<ElementRef>,
    /// A row had its children on one baseline.
    pub has_baselines: bool,
    /// Only windows that use inherited text colors need to look up a label's ancestors.
    has_inherited_colors: bool,
    /// Scroll areas that wait for their handle, and inputs whose selected range can differ.
    pub new_areas: Vec<Named>,
    /// Scroll areas whose bars show for a while.
    pub lit: Vec<Named>,
    /// Inputs whose text, caret or size changed.
    pub inputs: Vec<u32>,
    pub scene: Scene,
    /// Functions to call because something appeared or left, in this order.
    /// With the queue of the window or the movable that they are in.
    pub hooks: Vec<(u16, Rc<dyn Fn()>)>,
    /// From back to front.
    pub popups: Vec<Popup>,
    /// The preview of a drag above this window, and the pointer.
    pub preview: Option<(u32, [f32; 2])>,
    /// What elements want to move, see [`crate::animation`].
    pub motions: FxHashMap<u32, Rc<Motion>>,
    /// What moves now in this window.
    pub running: FxHashMap<u32, Running>,
    /// The labels with selected text.
    pub selected: rustc_hash::FxHashMap<u32, std::ops::Range<usize>>,
    /// What holds a popup that is open but does not show, because it is disabled.
    pub blocked: Vec<Blocked>,
    /// What had the focus before a popup that closed, and the elements around it.
    pub focus_back: Option<Vec<Named>>,
    /// The movables that exist.
    pub homes: Homes,
    /// The element with the focus of each window.
    pub focused: Vec<Focused>,
    /// What other windows took from a window that did not work since then.
    pub left: Vec<Left>,
    /// Movables that came into this window and whose changes have not run yet.
    pub arrived: Vec<u16>,
    /// A movable came or went, so the window may name elements that are not in it any more.
    pub rehomed: bool,
    /// What assistive technology has to know. A part of it belongs to all windows.
    pub access: Changes,
    /// The open tooltip, and the element that it belongs to.
    pub tooltip: Option<(u32, u32)>,
    pub laid_out: u32,
    pub shaped: u32,
}
/// How many elements, parts and views can be inside of each other. Layout and drawing recurse. A level
/// takes up to 5 KB of the stack in a debug build, and a thread of a test has 2 MB.
pub(crate) const MOST_DEPTH: usize = 256;
#[cold]
pub(crate) fn check_depth(depth: usize) {
    assert!(
        depth <= MOST_DEPTH,
        "more than {MOST_DEPTH} elements, parts and views are inside of each other. Show deep data as \
         rows with an indent, and look for a part or a view that shows itself"
    );
}
impl Tree {
    /// Makes the roots of a window in `store`.
    pub fn new(window: u16, store: &mut Store) -> Self {
        let mut tree = Self {
            marks: trace::Marks::new(),
            window,
            root: NONE,
            layer: NONE,
            links: Vec::new(),
            heads: Vec::new(),
            geometry: Vec::new(),
            rooms: Vec::new(),
            texts: Vec::new(),
            free: Places::default(),
            extras: Vec::new(),
            free_extras: Vec::new(),
            styles: Styles::default(),
            theme: Theme::default(),
            versions: [0; 2],
            layout_queue: Vec::new(),
            layout_waits: false,
            differing: 0,
            #[cfg(test)]
            is_checking: false,
            probing: [false; 2],
            fitted: FxHashMap::default(),
            link_places: FxHashMap::default(),
            focused_link: None,
            roving: FxHashMap::default(),
            resized: Vec::new(),
            overscrolled: Vec::new(),
            changed_areas: Vec::new(),
            measured: Vec::new(),
            has_baselines: false,
            has_inherited_colors: false,
            new_areas: Vec::new(),
            lit: Vec::new(),
            inputs: Vec::new(),
            scene: Scene::default(),
            hooks: Vec::new(),
            popups: Vec::new(),
            preview: None,
            motions: FxHashMap::default(),
            running: FxHashMap::default(),
            selected: Default::default(),
            blocked: Vec::new(),
            focus_back: None,
            access: Changes::default(),
            homes: Homes::default(),
            focused: Vec::new(),
            left: Vec::new(),
            arrived: Vec::new(),
            rehomed: false,
            tooltip: None,
            laid_out: 0,
            shaped: 0,
        };
        tree.exchange(store);
        let mut style = Style::DEFAULT;
        style.layout.size = [Length::new(Length::FILL, 1.); 2];
        let style = tree.styles.add(&style);
        tree.styles.retain(style, 1);
        tree.root = tree.create(Kind::Column, style, Words::EMPTY);
        tree.layer = tree.create(Kind::Layer, style, Words::EMPTY);
        tree
    }

    /// Makes an element that is not linked yet. It owns one use of the style.
    pub fn create(&mut self, kind: Kind, style: u32, text: Words) -> u32 {
        let e = self.create_place();
        self.fill(e, kind, style, text);
        e
    }
    /// Finds a place for [`Self::fill`].
    pub fn create_place(&mut self) -> u32 {
        match self.free.take() {
            Some(e) => e,
            None => self.append(1),
        }
    }
    /// Makes room for elements that follow each other and returns the first.
    pub fn reserve(&mut self, count: usize) -> u32 {
        match self.free.take_run(count as u32) {
            Some(first) => first,
            None => self.append(count),
        }
    }
    fn append(&mut self, count: usize) -> u32 {
        let at = self.heads.len();
        let end = at + count;
        assert!(end < ROW as usize, "there are too many elements");
        self.links.resize(end, UNLINKED);
        self.heads.resize(end, UNUSED);
        self.geometry.resize(end, NO_GEOMETRY);
        self.rooms.resize(end, Room::default());
        self.texts.resize(end, Words::EMPTY);
        at as u32
    }
    /// Prepares the arrays for exactly this many more rows, if they would grow.
    pub fn expect(&mut self, rows: usize, length: usize) {
        let count = rows.saturating_sub(self.free.rows(length)) * length;
        self.links.reserve_exact(count);
        self.heads.reserve_exact(count);
        self.geometry.reserve_exact(count);
        self.rooms.reserve_exact(count);
        self.texts.reserve_exact(count);
    }
    /// Starts the life of an element in a place that is reserved or cleared.
    pub fn fill(&mut self, e: u32, kind: Kind, style: u32, text: Words) {
        let i = e as usize;
        self.links[i] = UNLINKED;
        self.heads[i] = Head {
            birth: new_birth(),
            style,
            extra: NONE,
            flags: flag::FRESH,
            kind,
            spaces: 0,
        };
        self.geometry[i] = NO_GEOMETRY;
        Words::put(&mut self.texts[i], text);
        let look = &self.styles.get(style).look;
        if look.has_text_color() && !matches!(kind, Kind::Label | Kind::Input | Kind::Button) {
            self.has_inherited_colors = true;
        }
        if kind.has_space() || look.grouped != 0 || look.clip != 0 {
            self.update_spaces_of(e);
        }
    }
    /// Links an element before `next`, or as the last child.
    pub fn link(&mut self, e: u32, parent: u32, next: u32) {
        let previous = match next {
            NONE => std::mem::replace(&mut self.links[parent as usize].last, e),
            _ => std::mem::replace(&mut self.links[next as usize].previous, e),
        };
        match previous {
            NONE => self.links[parent as usize].first = e,
            _ => self.links[previous as usize].next = e,
        }
        let link = &mut self.links[e as usize];
        (link.parent, link.previous, link.next) = (parent, previous, next);
        self.note_children(parent);
    }
    pub fn unlink(&mut self, e: u32) {
        let Link {
            parent,
            previous,
            next,
            ..
        } = self.links[e as usize];
        if parent == NONE {
            // A movable, or a popup in one, that no window shows.
            return;
        }
        match previous {
            NONE => self.links[parent as usize].first = next,
            _ => self.links[previous as usize].next = next,
        }
        match next {
            NONE => self.links[parent as usize].last = previous,
            _ => self.links[next as usize].previous = previous,
        }
        self.note_children(parent);
    }
    /// Links a new element and queues it for the scene, unless its parent is new too.
    pub fn enter(&mut self, e: u32, parent: u32, next: u32) {
        self.link(e, parent, next);
        if self.heads[parent as usize].flags & flag::FRESH == 0 {
            self.scene.queue.push(e);
        }
    }
    /// Moves an element to another place among its siblings.
    pub fn reorder(&mut self, e: u32, parent: u32, next: u32) {
        self.unlink(e);
        self.leave_scene(e);
        self.heads[e as usize].flags |= flag::FRESH;
        self.enter(e, parent, next);
    }

    /// Unlinks and frees an element with its content.
    pub fn remove(&mut self, e: u32) {
        self.unlink(e);
        self.free_tree(e);
    }
    pub fn remove_children(&mut self, e: u32) {
        while self.links[e as usize].first != NONE {
            self.remove(self.links[e as usize].first);
        }
    }
    pub fn free_tree(&mut self, e: u32) {
        if self.each(e).is_some() {
            return self.free_list(e);
        }
        let mut child = self.links[e as usize].first;
        while child != NONE {
            let next = self.links[child as usize].next;
            match self.heads[child as usize].kind {
                // It belongs to its handles.
                Kind::Movable => self.hide(child),
                _ => self.free_tree(child),
            }
            child = next;
        }
        self.clear(e);
        self.free.put(e);
    }
    fn free_list(&mut self, e: u32) {
        let scope = self.extra_mut(e).and_then(|x| x.scope.take());
        if let Some(What::Each(each)) = scope.as_ref().map(|s| &s.what) {
            self.free_rows(each);
        }
        self.clear(e);
        self.free.put(e);
    }
    /// Frees the rows of a list that ends, and gives back what it holds beside them.
    pub fn free_rows(&mut self, each: &Each) {
        for &record in &each.order {
            let base = each.records[record as usize].base;
            for (part, p) in (base..).zip(&each.template_of(record).parts) {
                if p.content.is_some() {
                    self.remove_children(part);
                }
                self.clear(part);
            }
        }
        // The places of rows that were removed before are still reserved.
        let blocks = (0..).zip(&each.records).map(|(record, r)| {
            let length = each.template_of(record).parts.len() as u32;
            r.base..r.base + length
        });
        self.free.put_runs(blocks);
        for part in each.templates.iter().flat_map(|t| &t.parts) {
            self.styles.release(part.style);
        }
    }
    /// Removes the rows of a list whose element stays.
    pub fn remove_rows(&mut self, e: u32, each: &Each) {
        self.free_rows(each);
        let link = &mut self.links[e as usize];
        (link.first, link.last) = (NONE, NONE);
        self.note_children(e);
    }
    /// Ends the life of an element, but keeps its place reserved.
    pub fn clear(&mut self, e: u32) {
        let i = e as usize;
        self.leave_room(e);
        let head = std::mem::replace(&mut self.heads[i], UNUSED);
        self.styles.release(head.style);
        trace::left(head.birth);
        Words::put(&mut self.texts[i], Words::EMPTY);
        if head.flags & (flag::NATURAL[0] | flag::NATURAL[1]) != 0 {
            self.fitted.remove(&e);
        }
        if !self.link_places.is_empty() {
            self.link_places.remove(&e);
        }
        if !self.roving.is_empty() {
            self.roving.remove(&e);
        }
        self.access.forget(e);
        if !self.motions.is_empty() {
            self.motions.remove(&e);
        }
        if !self.running.is_empty() {
            self.running.remove(&e);
        }
        if head.extra & ROW == 0 {
            let extra = std::mem::replace(&mut self.extras[head.extra as usize], Extra::EMPTY);
            self.free_extras.push(head.extra);
            self.scene.table.free_space(extra.group_space);
            self.scene.table.free_space(extra.content_space);
            for reference in extra.references() {
                reference.leave(self.window, (e, head.birth));
            }
            if let Some(area) = extra.area() {
                self.leave_handle(area, head.birth);
            }
            if let Some(scope) = &extra.scope {
                self.queue_hooks(self.window, &scope.hooks, &[], true);
                if let What::Popup(_) = &scope.what {
                    self.remove_popup(e);
                }
            }
        }
    }
    /// Queues hooks of one kind whose owner is not in `others`. `place` is the queue of the window or
    /// the movable that they are in.
    pub fn queue_hooks(&mut self, place: u16, hooks: &[Hook], others: &[Hook], leaves: bool) {
        let mut hooks = hooks.iter().filter(|h| h.leaves == leaves).peekable();
        if hooks.peek().is_none() {
            return;
        }
        // A few are faster without a set.
        let set: Option<FxHashSet<KeyId>> =
            (others.len() > 16).then(|| others.iter().map(|other| other.owner).collect());
        let some = hooks.filter(|h| match &set {
            Some(set) => !set.contains(&h.owner),
            None => !others.iter().any(|other| other.owner == h.owner),
        });
        self.hooks.extend(some.map(|h| (place, h.call.clone())));
    }
    /// Queues what has to run because the whole window goes.
    pub fn queue_all_leaving(&mut self) {
        let scopes = self.extras.iter().filter_map(|x| x.scope.as_ref());
        let hooks = scopes.flat_map(|s| &s.hooks).filter(|h| h.leaves);
        self.hooks
            .extend(hooks.map(|h| (self.window, h.call.clone())));
        for reference in self.extras.iter().flat_map(Extra::references) {
            reference.leave_window(self.window);
        }
    }
    pub fn is_live(&self, e: u32, birth: u32) -> bool {
        self.heads.get(e as usize).is_some_and(|h| h.birth == birth)
    }

    pub fn extra(&self, e: u32) -> Option<&Extra> {
        // `NONE` and rows have the highest bit.
        let at = self.heads[e as usize].extra;
        (at & ROW == 0).then(|| &self.extras[at as usize])
    }
    pub fn extra_mut(&mut self, e: u32) -> Option<&mut Extra> {
        let at = self.heads[e as usize].extra;
        (at & ROW == 0).then(|| &mut self.extras[at as usize])
    }
    /// Returns the extra part, which is made if needed.
    pub fn need_extra(&mut self, e: u32) -> &mut Extra {
        let head = &mut self.heads[e as usize];
        if head.extra & ROW != 0 {
            let record = match head.extra {
                NONE => NONE,
                row => row & !ROW,
            };
            let at = self.free_extras.pop().unwrap_or_else(|| {
                self.extras.push(Extra::EMPTY);
                self.extras.len() as u32 - 1
            });
            head.extra = at;
            self.extras[at as usize].record = record;
        }
        &mut self.extras[head.extra as usize]
    }
    pub fn set_record(&mut self, e: u32, record: u32) {
        match self.extra_mut(e) {
            Some(extra) => extra.record = record,
            None => self.heads[e as usize].extra = ROW | record,
        }
    }
    /// The record of the row whose first level contains this element.
    pub fn record(&self, e: u32) -> Option<u32> {
        let at = self.heads[e as usize].extra;
        let record = match at {
            NONE => NONE,
            _ if at & ROW != 0 => at & !ROW,
            _ => self.extras[at as usize].record,
        };
        (record != NONE).then_some(record)
    }
    pub fn drawing(&self, e: u32) -> Option<&Drawing> {
        match &self.extra(e)?.scope.as_ref()?.what {
            What::Canvas(_, drawing) => Some(drawing),
            _ => None,
        }
    }
    pub fn drawing_mut(&mut self, e: u32) -> Option<&mut Drawing> {
        match &mut self.extra_mut(e)?.scope.as_mut()?.what {
            What::Canvas(_, drawing) => Some(drawing),
            _ => None,
        }
    }
    pub fn each(&self, e: u32) -> Option<&Each> {
        match &self.extra(e)?.scope.as_ref()?.what {
            What::Each(each) => Some(each),
            _ => None,
        }
    }
    pub fn each_mut(&mut self, e: u32) -> Option<&mut Each> {
        match &mut self.extra_mut(e)?.scope.as_mut()?.what {
            What::Each(each) => Some(each),
            _ => None,
        }
    }
    /// The list, the record and the number in the template of an element of a row.
    pub fn row_of(&self, mut e: u32) -> Option<(u32, u32, u32)> {
        let start = e;
        loop {
            if let Some(record) = self.record(e) {
                let list = self.links[e as usize].parent;
                let each = self.each(list)?;
                let part = start.checked_sub(each.records[record as usize].base)?;
                let parts = each.template_of(record).parts.len();
                return ((part as usize) < parts).then_some((list, record, part));
            }
            e = self.links[e as usize].parent;
            if e == NONE {
                return None;
            }
        }
    }

    /// The style of an element with the sizes of the theme.
    pub fn style(&self, e: u32) -> &Style {
        self.styles.get(self.heads[e as usize].style)
    }
    /// The style to start from for [`Self::set_style`], which has the names of sizes.
    pub fn named_style(&self, e: u32) -> &Style {
        self.styles.named(self.heads[e as usize].style)
    }
    /// How far something inside can be outside of an element. A group has no size, so nothing is
    /// known about it.
    #[inline]
    pub fn outside(&self, e: u32) -> f32 {
        let head = &self.heads[e as usize];
        if head.kind == Kind::Group {
            f32::INFINITY
        } else if head.flags & flag::OVERFLOW == 0 {
            0.
        } else if head.spaces & space_flag::FAR_OUT == 0 {
            NEAR
        } else {
            f32::INFINITY
        }
    }
    pub fn has(&self, e: u32, flags: u16) -> bool {
        self.heads[e as usize].flags & flags != 0
    }
    /// The closest parent that has a place of its own.
    pub fn parent(&self, e: u32) -> u32 {
        let mut e = self.links[e as usize].parent;
        while e != NONE && self.heads[e as usize].kind == Kind::Group {
            e = self.links[e as usize].parent;
        }
        e
    }
    /// The first child, with groups replaced by their content.
    pub fn first_child(&self, parent: u32) -> u32 {
        self.enter_groups(self.links[parent as usize].first, parent)
    }
    #[inline]
    pub fn next_child(&self, e: u32, parent: u32) -> u32 {
        let Link {
            next, parent: own, ..
        } = self.links[e as usize];
        match next {
            NONE if own == parent => NONE,
            next if next != NONE && self.heads[next as usize].kind != Kind::Group => next,
            _ => self.skip_ends(e, parent),
        }
    }
    /// The next element after the content of `e`.
    fn skip_ends(&self, mut e: u32, parent: u32) -> u32 {
        loop {
            let link = &self.links[e as usize];
            if link.next != NONE {
                return self.enter_groups(link.next, parent);
            }
            if link.parent == parent {
                return NONE;
            }
            e = link.parent;
        }
    }
    fn enter_groups(&self, mut e: u32, parent: u32) -> u32 {
        while e != NONE && self.heads[e as usize].kind == Kind::Group {
            match self.links[e as usize].first {
                NONE => return self.skip_ends(e, parent),
                first => e = first,
            }
        }
        e
    }
    fn depth(&self, mut e: u32) -> usize {
        let mut depth = 0;
        loop {
            e = self.links[e as usize].parent;
            if e == NONE {
                return depth;
            }
            depth += 1;
        }
    }
    pub fn depth_of(&self, e: u32) -> usize {
        self.depth(e)
    }

    /// Lays out this element in the next pass. Its parent follows if the size changes.
    pub fn mark_layout(&mut self, e: u32) {
        self.marks.layout();
        let e = match self.heads[e as usize].kind {
            Kind::Group => self.parent(e),
            _ => e,
        };
        let head = &mut self.heads[e as usize];
        if head.flags & flag::LAYOUT != 0 {
            return;
        }
        head.flags |= flag::LAYOUT;
        self.layout_waits = true;
        let depth = self.depth(e);
        if self.layout_queue.len() <= depth {
            // Everything that a parent gets comes here, before anything recurses into it.
            check_depth(depth);
            self.layout_queue.resize_with(depth + 1, Vec::new);
        }
        self.layout_queue[depth].push(e);
    }
    /// Lays out this element and its parent, which reads its style.
    fn mark_layout_with_parent(&mut self, e: u32) {
        match self.parent(e) {
            NONE => self.mark_layout(e),
            parent => {
                self.mark_layout(parent);
                self.heads[e as usize].flags |= flag::LAYOUT;
            }
        }
    }
    pub fn mark_paint(&mut self, e: u32) {
        self.marks.paint();
        let flags = &mut self.heads[e as usize].flags;
        if *flags & flag::WRITTEN != 0 {
            if *flags & (flag::PAINT | flag::MOVED) == 0 {
                self.scene.queue.push(e);
            }
            *flags |= flag::PAINT;
        }
    }
    /// Marks an element that has another place.
    #[inline]
    pub fn mark_placed(&mut self, e: u32) {
        self.mark_moved(e);
        self.scene.moved = true;
        if self.may_have_spaces(e) {
            self.queue_spaces(e);
        }
    }
    pub fn mark_moved(&mut self, e: u32) {
        self.marks.paint();
        let flags = &mut self.heads[e as usize].flags;
        if *flags & flag::FRESH == 0 {
            if *flags & (flag::PAINT | flag::MOVED) == 0 {
                self.scene.queue.push(e);
            }
            *flags |= flag::MOVED;
        }
    }

    pub fn set_rich(&mut self, e: u32, text: &str, spans: &[Span]) {
        if spans.is_empty() {
            self.set_text(e, text);
        } else {
            self.set_spans(e, text, spans);
        }
    }
    #[cold]
    #[inline(never)]
    fn set_spans(&mut self, e: u32, text: &str, spans: &[Span]) {
        let old = &self.texts[e as usize];
        if old.as_bytes() != text.as_bytes() || old.spans() != spans {
            self.replace_text(e, text, Words::with_spans(text, spans));
        }
    }
    /// Sets a text without spans.
    pub fn set_text(&mut self, e: u32, text: &str) {
        let old = &self.texts[e as usize];
        if old.as_bytes() != text.as_bytes() || old.is_rich() {
            self.replace_text(e, text, Words::new(text));
        }
    }
    /// Sets what an element shows: a text, or an image.
    pub fn set_words(&mut self, e: u32, words: &Words) {
        if self.heads[e as usize].kind == Kind::Image {
            self.set_image(e, words.image().cloned());
        } else {
            self.set_rich(e, words.as_str(), words.spans());
        }
    }
    #[cold]
    #[inline(never)]
    pub fn set_image(&mut self, e: u32, image: Option<Image>) {
        let old = self.texts[e as usize].image();
        if old == image.as_ref() {
            return;
        }
        let resizes = old.map(Image::size) != image.as_ref().map(Image::size);
        self.texts[e as usize] = Words::of_image(image);
        self.note(e);
        self.mark_paint(e);
        if resizes {
            self.content_changed(e);
        }
    }
    #[inline(always)]
    fn replace_text(&mut self, e: u32, text: &str, words: Words) {
        if self.heads[e as usize].kind == Kind::Input {
            self.move_carets(e, text);
        }
        Words::put(&mut self.texts[e as usize], words);
        self.note(e);
        self.mark_paint(e);
        self.content_changed(e);
    }
    /// Marks the layout if the size depends on the content.
    #[inline(always)]
    fn content_changed(&mut self, e: u32) {
        if self.has(e, flag::STEADY) {
            if self.has_baselines {
                // The size stays, but the letters can stand elsewhere.
                self.mark_baseline(e);
            }
            return;
        }
        if self.geometry[e as usize].limit[0].is_nan() {
            // A new element has no limit yet. Its parent will give it one.
            self.mark_layout_with_parent(e);
        } else {
            self.mark_layout(e);
        }
    }
    /// A label follows the closest container with a color, across parts and views.
    pub(crate) fn text_color(&self, e: u32, look: &crate::style::Look) -> crate::Color {
        let mut source = e;
        let mut color = look.color;
        if self.has_inherited_colors
            && !look.has_text_color()
            && self.heads[e as usize].kind == Kind::Label
        {
            let mut parent = self.links[e as usize].parent;
            while parent != NONE {
                let inherited = &self.style(parent).look;
                if inherited.has_text_color() {
                    source = parent;
                    color = inherited.color;
                    break;
                }
                parent = self.links[parent as usize].parent;
            }
        }
        self.shown_color(source, crate::animation::TEXT, color)
    }
    /// An explicit color ends the effect of its parent's color.
    pub(crate) fn paint_inherited(&mut self, e: u32) {
        let mut child = self.links[e as usize].first;
        while child != NONE {
            if !self.style(child).look.has_text_color() {
                if self.heads[child as usize].kind == Kind::Label {
                    self.mark_paint(child);
                } else {
                    self.paint_inherited(child);
                }
            }
            child = self.links[child as usize].next;
        }
    }
    /// Paints what shows other colors while it is disabled. All else only fades.
    fn paint_accents(&mut self, e: u32) {
        let look = &self.style(e).look;
        let accents = [theme::ACCENT, theme::ACCENT_TEXT];
        if accents.contains(&look.background) || self.text_color(e, look) == theme::ACCENT_TEXT {
            self.mark_paint(e);
        }
        let mut child = self.links[e as usize].first;
        while child != NONE {
            self.paint_accents(child);
            child = self.links[child as usize].next;
        }
    }
    /// Gives an element another style, and marks what depends on the difference.
    pub fn set_style(&mut self, e: u32, style: &Style) {
        let new = self.styles.add(style);
        let style = &{ *self.styles.get(new) };
        let old = std::mem::replace(&mut self.heads[e as usize].style, new);
        if new == old {
            self.styles.release(new);
            return;
        }
        let before = *self.styles.get(old);
        self.styles.release(old);
        match before.look.blocks_input() == style.look.blocks_input() {
            true => self.note(e),
            // What is inside is disabled too.
            false => self.note_all(e),
        }
        if (before.look.disabled == 0) != (style.look.disabled == 0) {
            self.paint_accents(e);
        }
        if before.layout != style.layout {
            self.mark_layout_with_parent(e);
            self.mark_paint(e);
            self.touch_input(e, true);
            if self.heads[e as usize].kind.has_space() {
                // The padding of an input and the size of a canvas count there.
                self.queue_spaces(e);
            }
        }
        if before.look != style.look {
            if !self.motions.is_empty() {
                self.note_look(e, &before.look, &style.look);
            }
            let (a, b) = (&before.look, &style.look);
            if (a.color != b.color || a.has_text_color() != b.has_text_color())
                && !matches!(
                    self.heads[e as usize].kind,
                    Kind::Label | Kind::Input | Kind::Button
                )
            {
                self.has_inherited_colors |= b.has_text_color();
                self.paint_inherited(e);
            }
            if a.radii != b.radii || a.radii != [0.; 4] && a.borders != b.borders {
                // Content can end at the corners.
                if self.spaces_of(e)[1] != NONE {
                    self.queue_spaces(e);
                }
            }
            if a.grouped != b.grouped || a.clip != b.clip {
                self.loosen_spaces(e);
                self.update_spaces_of(e);
            } else if (a.shown_opacity(&self.theme), a.translate)
                != (b.shown_opacity(&self.theme), b.translate)
            {
                self.queue_spaces(e);
                let same = crate::style::Look {
                    opacity: a.opacity,
                    disabled: a.disabled,
                    translate: a.translate,
                    ..*b
                };
                if same == *a {
                    return;
                }
            }
            self.mark_paint(e);
        }
    }
}
const UNUSED: Head = Head {
    birth: 0,
    style: 0,
    extra: NONE,
    flags: 0,
    kind: Kind::Group,
    spaces: 0,
};
const NO_GEOMETRY: Geometry = Geometry {
    place: [0.; 2],
    size: [0.; 2],
    limit: [f32::NAN; 2],
};
/// The follower of the content of an element.
pub(crate) fn scope_follower(window: u16, element: u32, birth: u32) -> Follower {
    Follower {
        element,
        binding: crate::follow::SCOPE,
        window,
        birth,
    }
}
