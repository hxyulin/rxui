//! The content of one window, and the steps of a frame.
use crate::{
    ColorScheme,
    canvas::Canvas,
    drag::{Above, EdgeScroll},
    each::{Each, Part, PartBind, Pulled, Record, Template, targets},
    edit::{Input, InputSpec, Press},
    entity::{Entity, defer, run_deferred},
    focus::{KeyCode, Modifiers},
    follow::{
        self, ACCESS, CONDITION, Follower, Reads, SCOPE, SCROLL, SELECTION, Track, new_birth,
    },
    input::{Named, Pointer},
    list::{RowId, Step},
    menu_keys::{AltKey, Borrowed},
    movable::Store,
    native::{self, Place, Shared},
    record::{
        Around, Bound, Fill, NO_PARENT, Node, NodeContent, OwnSpec, Recorder, References, Setting,
        Shows, Site, Target, is_same_variant,
    },
    refs::{ElementRef, has_requests, in_window, resolve_waiting, take_requests},
    scene::{Color, Draw, Frame},
    scroll::Area,
    select::TextSelection,
    selection::take_found,
    send::FRAME_BUDGET,
    series::Series,
    siblings::{Searches, want},
    text::TextEngine,
    theme::{self, Theme},
    tooltip::Tooltip,
    trace::{self, Phase},
    tree::{
        Condition, Kind, MOST_DEPTH, NONE, Own, Scope, Tree, ViewBind, What, check_depth,
        scope_follower,
    },
    value::{Value, is_written, receive, settle_values},
    view::{View, build},
    words::{Out, Words},
};
use rustc_hash::FxHashMap;
use std::{
    fmt,
    ops::Range,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
    time::Duration,
};

/// How often content may change a size that other content depends on, in one frame. The next frame
/// goes on with the rest.
const MOST_ROUNDS: u32 = 4;
/// How often a list may find out that it needs other rows.
const MOST_LIST_ROUNDS: u32 = 64;
/// In how many frames one element may be in that rest, before its content counts as one that changes
/// its own size without an end.
const MOST_RESTS: u8 = 4;

/// The version of the fonts before the first frame.
const NO_FONTS: u32 = u32::MAX;

/// Work of one frame in the core. It is the same on each computer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FrameCounts {
    /// Changes of values and lists since the last frame, in all windows of the thread.
    pub values: u32,
    /// Bindings that ran.
    pub bindings: u32,
    /// Builds, parts and lists that ran, without canvases.
    pub parts: u32,
    /// Canvases that ran.
    pub canvases: u32,
    /// Elements that got limits.
    pub laid_out: u32,
    /// Calls of the text engine, to measure or for glyphs.
    pub texts: u32,
    /// Instances written, with those that became empty.
    pub instances: u32,
    /// Entries of the draw list.
    pub draws: u32,
}

/// What a window has of its own, instead of the theme of the application.
#[derive(Default)]
struct WindowLook {
    theme: Option<Theme>,
    background: Option<Color>,
    /// The version of [`theme::look`] that the window shows. Zero if that has to be looked up.
    version: u32,
}

/// The elements of one window with their state, layout and scene.
pub struct Window {
    pub(crate) tree: Tree,
    pub(crate) id: u16,
    pub(crate) identity: crate::WindowId,
    /// The queue for what the running content follows: that of the window or of a movable.
    pub(crate) home: u16,
    /// What parts of it can follow.
    pub(crate) around: Around,
    look: WindowLook,
    /// The table of colors.
    pub(crate) colors: Vec<[f32; 4]>,
    send_colors: bool,
    draws: Vec<Draw>,
    counts: FrameCounts,
    pub(crate) out: Out,
    queue: Vec<Follower>,
    /// How often an element was left for the next frame since the layout was complete.
    rests: FxHashMap<u32, u8>,
    /// It belongs to the inspector, which does not show itself.
    #[cfg(feature = "devtools")]
    pub(crate) is_tool: bool,
    /// What the title bar shows.
    #[cfg(feature = "devtools")]
    pub(crate) title_text: String,
    #[cfg(feature = "devtools")]
    pub(crate) tools: crate::devtools::Tools,
    /// How many views and parts run inside of each other now.
    nested: usize,
    /// `build` of all views runs again.
    pub(crate) rebuilding: bool,
    /// An element that had the focus in another place, and the movable that brought it.
    pub(crate) came_with_focus: Option<(Named, u32)>,
    pub(crate) pointer: Pointer,
    /// From the element with the keyboard focus to the root.
    pub(crate) focus: Vec<Named>,
    /// See [`Self::set_tab_leaves`].
    pub(crate) tab_leaves: bool,
    /// Elements, or rows of them, that should be visible after the next layout.
    pub(crate) reveals: Vec<(Named, Option<RowId>)>,
    /// A list took rows that left it out of a selection, which others follow.
    pub(crate) has_new_choice: bool,
    pub(crate) time: Duration,
    /// When the caret started to blink.
    pub(crate) blink_from: Duration,
    pub(crate) press: Press,
    /// Keys that are held.
    pub(crate) modifiers: Modifiers,
    /// The user pressed a key after the last press of a button.
    pub(crate) used_key: bool,
    pub(crate) tooltip: Tooltip,
    pub(crate) text_selection: Option<TextSelection>,
    pub(crate) drag_above: Option<Above>,
    pub(crate) edge_scroll: Option<EdgeScroll>,
    /// Canvases that have to be drawn again, and their births.
    pub(crate) canvases: Vec<Named>,
    /// When elements moved last.
    pub(crate) moved_at: Duration,
    /// Another element can handle commands now, and something shows which are enabled.
    pub(crate) commands_differ: bool,
    /// An element of another window that gets commands after those of this window.
    pub(crate) outer: Option<ElementRef>,
    /// What the elements here last answered about commands for the window that the user uses.
    pub(crate) told_commands: Vec<Option<bool>>,
    /// The window whose listeners run: this one, unless a command goes to another one.
    pub(crate) acts_for: u16,
    /// The list and the row that assistive technology used last. The row stays.
    pub(crate) kept_row: Option<(Named, RowId)>,
    #[cfg(feature = "accessibility")]
    pub(crate) access: Option<Box<crate::access::AccessTree>>,
    /// Raw keys that are down, and the elements that got their press.
    pub(crate) raw_held: Vec<(KeyCode, Vec<Named>)>,
    pub(crate) alt: AltKey,
    /// An element has the focus only for now.
    pub(crate) borrowed: Option<Borrowed>,
    /// Shared with the handles of the application.
    pub(crate) native: Rc<Shared>,
    pub(crate) place: Rc<Place>,
    /// Follows the title, if that can change.
    pub(crate) title: Option<Entity<()>>,
    /// The keys for closing and quitting work, see [`Self::set_shortcuts`].
    pub(crate) has_shortcuts: bool,
    #[cfg(debug_assertions)]
    pub(crate) checks: crate::check::Checks,
}
impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window")
            .field("counts", &self.counts)
            .finish_non_exhaustive()
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        trace::forget(self.identity);
        self.leave_commands();
        self.drop_source();
        follow::close_queue(self.id);
        for queue in self.tree.homes.list.keys() {
            follow::close_queue(*queue);
        }
        self.tree.queue_all_leaving();
        for reference in std::mem::take(&mut self.tree.measured) {
            reference.leave_window(self.id);
        }
        take_requests(self.id);
        let hooks = std::mem::take(&mut self.tree.hooks);
        defer(hooks.into_iter().map(|h| h.1).collect());
    }
}
impl Window {
    /// Shows a view. `size` is in logical pixels, and `scale_factor` is the number of physical
    /// pixels for each.
    pub fn new<V: View>(view: &Entity<V>, size: [f32; 2], scale_factor: f32) -> Self {
        let store = &mut Store::default();
        Self::with_store(Self::parts(), build(view), size, scale_factor, store)
    }
    /// Width and height in physical pixels.
    pub(crate) fn physical_size(&self) -> [usize; 2] {
        let scene = &self.tree.scene;
        (scene.size).map(|side| (side * scene.scale_factor).round() as usize)
    }
    /// The number of a new queue, and what the window shares with its handles.
    pub(crate) fn parts() -> (u16, Rc<Shared>, Rc<Place>) {
        let id = follow::open_queue();
        let (native, place) = native::enter(id);
        (id, native, place)
    }
    /// Makes a window whose elements are in `store`, which is in the window afterwards.
    pub(crate) fn with_store(
        (id, native, place): (u16, Rc<Shared>, Rc<Place>),
        content: Fill,
        size: [f32; 2],
        scale_factor: f32,
        store: &mut Store,
    ) -> Self {
        #[cfg(test)]
        crate::theme::set_test_sizes();
        let mut tree = Tree::new(id, store);
        theme::follow_system();
        let theme = theme::look().theme;
        tree.theme = theme.clone();
        tree.versions = [tree.styles.update_sizes(), NO_FONTS];
        tree.scene.size = size;
        tree.scene.scale_factor = scale_factor;
        tree.scene.rewrite = true;
        for root in [tree.root, tree.layer] {
            tree.geometry[root as usize].limit = size;
            tree.mark_layout(root);
        }
        let mut window = Self {
            tree,
            id,
            identity: native.id,
            home: id,
            around: Around {
                #[cfg(all(target_arch = "wasm32", feature = "dom"))]
                dom: false,
                size: Value::new(size),
                scale_factor: Value::new(scale_factor),
                theme: Value::new(theme),
            },
            look: WindowLook::default(),
            colors: Vec::new(),
            send_colors: true,
            draws: Vec::new(),
            counts: FrameCounts::default(),
            out: Out::default(),
            queue: Vec::new(),
            rests: Default::default(),
            #[cfg(feature = "devtools")]
            is_tool: trace::is_quiet(),
            #[cfg(feature = "devtools")]
            title_text: String::new(),
            #[cfg(feature = "devtools")]
            tools: crate::devtools::Tools::default(),
            nested: 0,
            rebuilding: false,
            came_with_focus: None,
            pointer: Pointer::default(),
            focus: Vec::new(),
            tab_leaves: false,
            reveals: Vec::new(),
            has_new_choice: false,
            time: Duration::ZERO,
            blink_from: Duration::ZERO,
            press: Press::default(),
            modifiers: Modifiers::default(),
            used_key: false,
            tooltip: Tooltip::default(),
            text_selection: None,
            drag_above: None,
            edge_scroll: None,
            canvases: Vec::new(),
            moved_at: Duration::ZERO,
            commands_differ: false,
            outer: None,
            told_commands: Vec::new(),
            acts_for: id,
            kept_row: None,
            #[cfg(feature = "accessibility")]
            access: None,
            raw_held: Vec::new(),
            alt: AltKey::default(),
            borrowed: None,
            native,
            place,
            title: None,
            has_shortcuts: false,
            #[cfg(debug_assertions)]
            checks: Default::default(),
        };
        let mut rec = window.recorder(Vec::new());
        rec.add(Kind::Group, Words::EMPTY).content = Some(NodeContent::Build(content));
        let nodes = rec.nodes;
        window.apply(window.tree.root, nodes);
        window
    }
    /// Changes the size, which runs parts that read it and lays out again.
    pub fn resize(&mut self, size: [f32; 2], scale_factor: f32) {
        let scene = &mut self.tree.scene;
        if scene.scale_factor != scale_factor {
            scene.scale_factor = scale_factor;
            scene.rewrite = true;
            self.around.scale_factor.set(scale_factor);
            for queue in self.tree.homes.shown(self.id) {
                self.tree.homes.list[&queue]
                    .around
                    .scale_factor
                    .set(scale_factor);
            }
        }
        if scene.size != size {
            scene.size = size;
            self.tree.drop_pictures();
            let scene = &mut self.tree.scene;
            scene.table.all_changed = true;
            scene.table.is_stale = true;
            self.around.size.set(size);
            for queue in self.tree.homes.shown(self.id) {
                self.tree.homes.list[&queue].around.size.set(size);
            }
            for root in [self.tree.root, self.tree.layer] {
                self.tree.geometry[root as usize].limit = size;
                self.tree.mark_layout(root);
            }
        }
    }
    /// Sets the color behind everything, or that of the theme again.
    pub fn set_background(&mut self, color: impl Into<Option<Color>>) {
        self.look.background = color.into();
        self.look.version = 0;
    }
    /// Gives this window a theme of its own, or that of the application again. Only its colors
    /// count, because all windows share their sizes.
    pub fn set_theme(&mut self, theme: impl Into<Option<Theme>>) {
        self.look.theme = theme.into();
        self.look.version = 0;
    }
    /// The theme that this window shows after the next frame.
    pub fn theme(&self) -> Theme {
        let theirs = theme::look().theme;
        match &self.look.theme {
            Some(own) => own.clone().sized_like(&theirs),
            None => theirs,
        }
    }
    /// What fits the content for a title bar. None means as the system is set.
    pub(crate) fn title_scheme(&self) -> Option<ColorScheme> {
        match &self.look.theme {
            Some(own) => Some(own.scheme()),
            None => theme::chosen_scheme(),
        }
    }
    /// Shows the current theme, density and fonts.
    #[inline]
    fn update_look(&mut self, text: &mut dyn TextEngine) {
        let (version, fonts) = (theme::version(), text.fonts());
        if self.look.version != version || self.tree.versions[1] != fonts {
            self.change_look(version, fonts);
        }
    }
    #[cold]
    #[inline(never)]
    fn change_look(&mut self, version: u32, fonts: u32) {
        if self.look.version != version {
            self.look.version = version;
            let theme = self.theme();
            if self.colors != theme.table() {
                self.colors = theme.table().to_vec();
                self.send_colors = true;
            }
            if self.tree.theme.disabled_opacity() != theme.disabled_opacity() {
                self.tree.queue_disabled_groups();
            }
            self.tree.theme = theme.clone();
            for queue in self.tree.homes.shown(self.id) {
                self.tree.homes.list[&queue].around.theme.set(theme.clone());
            }
            self.around.theme.set(theme);
        }
        let versions = [self.tree.styles.update_sizes(), fonts];
        if versions != self.tree.versions {
            // Nothing was measured before the first frame.
            let is_first = self.tree.versions == [versions[0], NO_FONTS];
            self.tree.versions = versions;
            let id = self.id;
            let homes = self.tree.homes.list.values_mut();
            homes
                .filter(|h| h.window == id)
                .for_each(|h| h.versions = versions);
            if !is_first {
                self.tree.lay_out_all();
            }
        }
    }
    /// Runs `build` of all views again, for example after new code was loaded. Elements stay
    /// where kind and key are the same.
    pub fn rebuild(&mut self) {
        self.rebuilding = true;
        self.run_scope(self.tree.links[self.tree.root as usize].first);
        self.rebuilding = false;
    }
    /// The next frame contains the whole scene. Needed after a backend failed to draw one. A new
    /// backend also needs [`TextEngine::upload_again`].
    pub fn invalidate_scene(&mut self) {
        self.tree.scene.rewrite = true;
        self.tree.scene.table.send_all = true;
        self.send_colors = true;
    }
    /// Whether the next frame can differ from the last one.
    ///
    /// Debug builds also want one after each listener that used its view, to look for a change
    /// without `cx.notify()`, and after a change of something that `build` read. See
    /// [`Self::set_checks`].
    pub fn needs_frame(&self) -> bool {
        #[cfg(debug_assertions)]
        if self.checks.is_needed() {
            return true;
        }
        #[cfg(feature = "devtools")]
        if self.tools.is_stale {
            return true;
        }
        self.goes_on()
    }
    /// The same, without what only debug builds and the inspector want.
    pub(crate) fn goes_on(&self) -> bool {
        let scene = &self.tree.scene;
        let homes = &self.tree.homes;
        self.has_queued()
            || homes.has_ended()
            || scene.has_dead()
            || is_written()
            || !self.tree.hooks.is_empty()
            || !self.reveals.is_empty()
            || self.tooltip.is_due(self.time)
            || self.has_new_commands()
            || self.has_new_selection()
            || self.has_old_drag()
            || self.needs_edge_scroll()
            || !self.canvases.is_empty()
            || self.has_motion()
            || has_requests(self.id)
            || !scene.queue.is_empty()
            || scene.rewrite
            || scene.blinking.is_some()
            || !scene.bars.is_empty()
            || !self.tree.new_areas.is_empty()
            || self
                .tree
                .bars_end()
                .is_some_and(|at| at <= crate::timer::now())
            || !self.tree.inputs.is_empty()
            || scene.moved
            || scene.table.is_stale
            || self.send_colors
            || self.look.version != theme::version()
            || !self.tree.resized.is_empty()
            || self.tree.layout_queue.iter().any(|q| !q.is_empty())
    }

    /// What asks for a frame, beside the values that follow a change.
    #[cfg(feature = "devtools")]
    pub(crate) fn frame_reasons(&self) -> Vec<&'static str> {
        let (tree, scene) = (&self.tree, &self.tree.scene);
        let is_first = tree.geometry[tree.root as usize].size == [0.; 2];
        let reasons = [
            (is_first, "first frame"),
            (self.send_colors && !is_first, "theme"),
            (
                tree.has(tree.root, crate::tree::flag::LAYOUT) && !is_first,
                "size of the window",
            ),
            (self.has_motion(), "animation"),
            (scene.blinking.is_some(), "caret"),
            (
                !scene.bars.is_empty() || tree.bars_end().is_some(),
                "scroll bar",
            ),
            (self.tooltip.is_due(self.time), "tooltip"),
            (!self.reveals.is_empty(), "scroll to an element"),
            (has_requests(self.id), "request"),
            (!scene.queue.is_empty(), "pointer or keyboard"),
            (self.has_new_commands(), "commands"),
            (self.has_new_selection(), "selected text"),
            (self.has_old_drag() || self.needs_edge_scroll(), "drag"),
            (scene.moved || scene.table.is_stale, "scrolling"),
            (
                tree.layout_queue.iter().any(|queue| !queue.is_empty()) && !is_first,
                "layout",
            ),
        ];
        let reasons = reasons.into_iter().filter(|reason| reason.0);
        reasons.map(|reason| reason.1).collect()
    }
    /// Whether something follows a change and did not run yet, here or in a movable of this window.
    pub(crate) fn has_queued(&self) -> bool {
        let mut homes = self.tree.homes.shown(self.id);
        follow::is_queued(self.id) || homes.any(follow::has_changes)
    }
    /// Handles messages, runs what follows a change, lays out and writes the scene. The backend needs the new
    /// images of `text` before it draws; see [`Backend`](crate::scene::Backend).
    pub fn frame(&mut self, text: &mut dyn TextEngine) -> FrameCounts {
        // A panic can have ended the last frame.
        self.nested = 0;
        self.acts_for = self.id;
        run_deferred();
        receive(FRAME_BUDGET);
        self.tree.end_movables();
        self.update_look(text);
        #[cfg(feature = "devtools")]
        let _quiet = trace::Quiet::when(self.is_tool);
        let mut clock = trace::Clock::start(self);
        self.counts.values = trace::unless_quiet(follow::take_values_set);
        self.flush();
        self.close_disabled();
        self.run_hooks();
        self.run_requests();
        self.check_focus();
        self.update_commands();
        if self.tooltip.target.is_some() {
            self.update_tooltip();
        }
        if self.has_old_drag() {
            self.aim_again();
        }
        if self.edge_scroll.is_some() {
            self.run_edge_scroll();
        }
        self.tree.end_bars();
        // How many of the changed scroll areas have told their handles.
        let mut told = 0;
        let mut rounds = 0;
        clock.add(Phase::Evaluation);
        for all in 0.. {
            let has_new_range = self.take_handles();
            self.tree.run_layout(text);
            self.tree.place_popups(text);
            // Only marks are left.
            self.tree.run_layout(text);
            clock.add(Phase::Layout);
            let resized = std::mem::take(&mut self.tree.resized);
            let moved = resized.is_empty() && self.run_reveals();
            let changed = self.tree.changed_areas.len();
            if changed > told {
                self.tree.publish_areas(told);
            }
            let has_moved = !self.tree.measured.is_empty() && self.tree.tell_places();
            let is_followed = (changed > told || has_new_range || has_moved) && self.has_queued();
            told = changed;
            if resized.is_empty() && !moved && !is_followed {
                self.rests.clear();
                break;
            }
            // A list with measured rows needs some rounds until enough of them exist.
            let is_list = |e: &u32| self.tree.heads[*e as usize].kind == Kind::List;
            rounds += (is_followed || !resized.iter().all(is_list)) as u32;
            if rounds > MOST_ROUNDS || all == MOST_LIST_ROUNDS {
                self.leave_rest(resized);
                break;
            }
            for e in resized {
                self.home = self.tree.queue_of(e);
                self.run_sized(e);
            }
            self.home = self.id;
            if is_followed {
                // A derived value can stand between a scroll area and what follows it.
                settle_values();
            }
            if is_followed || !self.tree.arrived.is_empty() {
                self.flush();
            }
            self.close_disabled();
            self.run_hooks();
            self.run_requests();
            self.check_focus();
            clock.add(Phase::Evaluation);
        }
        if !self.canvases.is_empty() {
            self.run_canvases(text);
        }
        resolve_waiting(self.id, true);
        self.tree.settle_areas();
        self.step_motion();
        let scene = &self.tree.scene;
        if scene.moved || scene.table.is_stale || !scene.queue.is_empty() {
            self.update_hover();
        }
        if self.text_selection.is_some() {
            self.update_text_selection(text);
        }
        clock.add(Phase::Evaluation);
        self.tree.prepare_inputs(text);
        self.tree.paint(text);
        self.tree.draws(&mut self.draws);
        let (id, tree) = (self.id, &self.tree);
        let is_mine = |queue| queue == id || tree.homes.list.contains_key(&queue);
        follow::sweep(is_mine, |f| is_live(tree, f));

        let mut counts = std::mem::take(&mut self.counts);
        counts.laid_out = std::mem::take(&mut self.tree.laid_out);
        counts.texts = std::mem::take(&mut self.tree.shaped);
        counts.instances = self.tree.scene.data.len() as u32;
        counts.draws = self.draws.len() as u32;
        clock.add(Phase::Preparation);
        clock.end(self, counts);
        #[cfg(feature = "devtools")]
        self.draw_mark();
        #[cfg(debug_assertions)]
        {
            self.check(text);
            self.check_colors(self.colors.len());
        }
        counts
    }
    /// Turns the check of debug builds on or off. A release build has no check, so this does nothing
    /// there.
    #[cfg(not(debug_assertions))]
    pub fn set_checks(&mut self, on: bool) {
        let _ = on;
    }
    /// Keeps what depends on a size for the next frame.
    #[cold]
    fn leave_rest(&mut self, mut resized: Vec<u32>) {
        let mut is_endless = false;
        resized.retain(|e| {
            let count = self.rests.entry(*e).or_default();
            *count += 1;
            is_endless |= *count > MOST_RESTS;
            *count <= MOST_RESTS
        });
        if is_endless {
            log::warn!("content that depends on a size changes that size again and again");
            #[cfg(debug_assertions)]
            self.checks.skip();
        }
        // A list can wait there already.
        self.tree.resized.append(&mut resized);
    }
    /// The result of the last [`Self::frame`]. Each frame has to reach the backend once.
    pub fn scene(&mut self) -> Frame<'_> {
        let send_colors = std::mem::take(&mut self.send_colors);
        self.tree.scene.table.collect_changes();
        let scene = &self.tree.scene;
        Frame {
            size: scene
                .size
                .map(|v| (v * scene.scale_factor).round().max(0.) as u32),
            scale_factor: scene.scale_factor,
            background: self
                .look
                .background
                .unwrap_or(theme::BACKGROUND)
                .straight(&self.colors),
            instances: scene.end,
            writes: &scene.writes,
            data: &scene.data,
            spaces: &scene.table.spaces,
            changed_spaces: scene.table.ranges(),
            rounds: scene.table.rounds.as_deref(),
            colors: send_colors.then_some(&self.colors),
            draws: &self.draws,
        }
    }

    /// Draws instances of the tools above everything else.
    #[cfg(feature = "devtools")]
    pub(crate) fn show_mark(&mut self, instances: std::ops::Range<u32>) {
        self.draws.push(Draw::Instances(instances));
    }
    pub(crate) fn recorder(&self, states: Vec<crate::record::State>) -> Recorder {
        Recorder::new(states, self.around().clone(), self.home)
    }

    /// Runs parts and bindings whose values changed, each once.
    pub(crate) fn flush(&mut self) {
        let mut queue = std::mem::take(&mut self.queue);
        follow::take_queue(self.id, &mut queue);
        self.find_notified(self.id, &mut queue);
        let mut more = Vec::new();
        self.tree.arrived.clear();
        let homes: Vec<_> = self.tree.homes.shown(self.id).collect();
        for home in homes {
            follow::take_queue(home, &mut more);
            self.find_notified(home, &mut more);
            queue.append(&mut more);
        }
        self.run_queue(&mut queue);
        // A movable that came in has the changes since it was shown last.
        while let Some(home) = self.tree.arrived.pop() {
            follow::take_queue(home, &mut queue);
            self.find_notified(home, &mut queue);
            self.run_queue(&mut queue);
        }
        self.queue = queue;
        if std::mem::take(&mut self.has_new_choice) {
            // The second time, those rows are not in it any more.
            self.flush();
        }
    }
    fn run_queue(&mut self, queue: &mut Vec<Follower>) {
        // A part can remove others, so parents run first. Bindings run last.
        let mut parts: Vec<_> = queue
            .iter()
            .filter(|f| f.binding >= CONDITION && is_live(&self.tree, **f))
            .map(|f| (self.tree.depth_of(f.element), *f))
            .collect();
        parts.sort_unstable();
        for (_, f) in parts {
            if !is_live(&self.tree, f) || self.waits(f) {
                continue;
            }
            self.home = f.window;
            let run = trace::Run::start(&mut self.tree);
            let because = trace::Because::of(&f);
            match f.binding {
                SCOPE if self.tree.each(f.element).is_some() => self.sync_list(f.element, false),
                SCOPE => {
                    #[cfg(debug_assertions)]
                    self.checks.expect_change();
                    self.run_scope(f.element);
                }
                CONDITION => self.run_condition(f.element),
                // Its range counts after the bindings of this frame, which can change the text.
                SCROLL if self.tree.input(f.element).is_some() => {
                    self.tree.new_areas.push((f.element, f.birth));
                }
                SCROLL => self.jump(f.element),
                _ if self.tree.drawing(f.element).is_some() => {
                    self.tree.scene.grown.push(f.element);
                }
                _ => self.sync_selection(f.element),
            }
            run.end(&mut self.tree, &f);
            because.end();
        }
        // Only a part can take a movable away, so this is not needed for each binding.
        if !self.tree.homes.list.is_empty() {
            queue.retain(|f| f.binding >= CONDITION || !is_live(&self.tree, *f) || !self.waits(*f));
        }
        for f in queue.iter().filter(|f| f.binding < CONDITION) {
            if f.binding == ACCESS {
                self.note_facts(*f);
                continue;
            }
            // Many followers can belong to something that is gone, so this looks at rows last.
            if let Some(birth) = bind_birth(&self.tree, *f) {
                if birth == f.birth {
                    self.home = f.window;
                    let _because = trace::Because::binding(&self.tree, f);
                    self.run_view_bind(f.element, f.binding);
                }
            } else if let Some(record) = live_row(&self.tree, *f) {
                self.home = f.window;
                let list = self.tree.links[f.element as usize].parent;
                let _because = trace::Because::binding(&self.tree, f);
                self.with_each(list, |window, each| {
                    window.run_row_bind(list, each, record, f.binding, false);
                });
            }
        }
        queue.clear();
        self.home = self.id;
    }
    /// A value that functions for assistive technology read has changed.
    #[cold]
    #[inline(never)]
    fn note_facts(&mut self, f: Follower) {
        let access = &mut self.tree.access;
        if !access.follows(f) {
        } else if access.queue.is_some() {
            self.tree.note(f.element);
        } else {
            // Nobody reads them here any more, so they stop following.
            access.signatures.remove(&f.element);
        }
    }
    /// Puts a change back if its movable left the window.
    #[inline]
    fn waits(&self, f: Follower) -> bool {
        let waits = f.window != self.id && !self.tree.shows(f.window);
        if waits {
            follow::queue_again(f);
        }
        waits
    }

    /// Runs what waits for something that appeared or left, and what follows from it.
    fn run_hooks(&mut self) {
        for _ in 0..MOST_ROUNDS {
            if self.tree.hooks.is_empty() {
                return;
            }
            let hooks = std::mem::take(&mut self.tree.hooks);
            for (place, hook) in hooks {
                #[cfg(debug_assertions)]
                let hook: Rc<dyn Fn()> = Rc::new(move || crate::check::mount(&*hook));
                in_window(self.id, place, || defer(vec![hook]));
            }
            settle_values();
            self.flush();
        }
        log::warn!("`on_mount` or `on_unmount` changes again and again what is shown");
    }

    /// Runs a binding. A panic is reported, and gives no result.
    pub(crate) fn run_bind<R>(&mut self, site: Site, f: impl FnOnce(&mut Out) -> R) -> Option<R> {
        self.counts.bindings += 1;
        self.out.clear();
        let out = &mut self.out;
        let result = catch_unwind(AssertUnwindSafe(|| f(out)));
        if result.is_err() {
            log::error!("a binding panicked, so its element keeps the old state: {site}");
        }
        result.ok()
    }
    fn put(&mut self, e: u32, setting: Setting) {
        let run = trace::Run::start(&mut self.tree);
        if let Setting::Text = setting {
            match self.out.spans.is_empty() {
                true => self.tree.set_text(e, self.out.as_str()),
                false => self.tree.set_rich(e, self.out.as_str(), &self.out.spans),
            }
        } else if let Setting::Image = setting {
            self.tree.set_image(e, self.out.image.take());
        } else {
            let mut style = *self.tree.named_style(e);
            setting.apply(&mut style);
            self.tree.set_style(e, &style);
        }
        run.set(&mut self.tree, e, &setting);
    }
    fn run_view_bind(&mut self, e: u32, n: u16) {
        let Some(extra) = self.tree.extra(e) else {
            return;
        };
        let bind = &extra.binds[n as usize];
        let (run, known, site) = (bind.run.clone(), bind.signature, bind.site);
        let me = self.bind_follower(e, n, bind.birth);
        let result = self.run_bind(site, |out| {
            let first = follow::run(me, Follower::NOBODY, Track::Signature(known), || {
                run.run(out)
            });
            if known != 0 && first.1.signature == known {
                return (first, me.birth);
            }
            // It read other values. Its old followers die with the old birth number.
            out.clear();
            let me = Follower {
                birth: new_birth(),
                ..me
            };
            let again = follow::run(me, Follower::NOBODY, Track::Fresh, || run.run(out));
            (again, me.birth)
        });
        if let Some(((setting, reads), birth)) = result {
            if let Some(extra) = self.tree.extra_mut(e) {
                let bind = &mut extra.binds[n as usize];
                (bind.birth, bind.signature) = (birth, reads.signature);
            }
            self.put(e, setting);
        }
    }
    fn bind_follower(&self, element: u32, binding: u16, birth: u32) -> Follower {
        Follower {
            element,
            binding,
            window: self.home,
            birth,
        }
    }

    /// Makes the content of `parent` equal to what was recorded. Elements stay if kind and key
    /// are the same.
    fn apply(&mut self, parent: u32, mut nodes: Vec<Node>) {
        // The element of each node, and the next old child that has not been found again.
        let mut places: Vec<(u32, u32)> = Vec::with_capacity(nodes.len() + 1);
        places.push((parent, self.tree.links[parent as usize].first));
        let mut scopes = Vec::new();
        let mut searches = Searches::default();
        // Nodes are large, so they stay where they are.
        for node in &mut nodes {
            let at = match node.parent {
                NO_PARENT => 0,
                parent => parent as usize + 1,
            };
            let (parent, next) = places[at];
            let (content, node_site) = (node.content.take(), node.site);
            let want = want(node, content.as_ref());
            let old = searches.find(&self.tree, at as u32, next, want);
            let e = match old {
                Some(e) => {
                    if e == next {
                        places[at].1 = self.tree.links[e as usize].next;
                    } else {
                        self.tree.reorder(e, parent, next);
                        self.tree.mark_layout(parent);
                    }
                    self.update(e, node, content.is_some());
                    e
                }
                None => {
                    let e = self.create(node, content.is_some());
                    self.tree.enter(e, parent, next);
                    if !self.tree.motions.is_empty() {
                        self.tree.note_enter(e);
                    }
                    self.tree.mark_layout(parent);
                    e
                }
            };
            let inside = match content {
                // The children belong to the content.
                Some(_) => NONE,
                None => self.tree.links[e as usize].first,
            };
            places.push((e, inside));
            if let Some(content) = content {
                scopes.push((e, content, node_site));
            }
        }
        drop(nodes);
        for (parent, mut rest) in places {
            if rest != NONE {
                self.tree.mark_layout(parent);
            }
            while rest != NONE {
                let next = self.tree.links[rest as usize].next;
                if !self.tree.motions.is_empty() {
                    self.tree.note_exit(rest);
                }
                self.tree.remove(rest);
                rest = next;
            }
        }
        if scopes.is_empty() {
            return;
        }
        // Views and parts alone have no layout, which would notice this.
        self.nested += 1;
        if self.nested > MOST_DEPTH {
            check_depth(self.nested);
        }
        for (e, content, site) in scopes {
            self.set_content(e, content, site);
        }
        self.nested -= 1;
    }
    /// Runs the bindings of a node for the first time.
    fn first_binds(&mut self, e: u32, node: &mut Node) -> Vec<ViewBind> {
        let mut binds = Vec::with_capacity(node.binds.len());
        for (n, (bound, site, _target)) in std::mem::take(&mut node.binds).into_iter().enumerate() {
            let Bound::View(run) = bound else {
                unreachable!("rows have no bindings of this kind")
            };
            let birth = new_birth();
            let me = self.bind_follower(e, n as u16, birth);
            let result = self.run_bind(site, |out| {
                follow::run(me, Follower::NOBODY, Track::Fresh, || run.run(out))
            });
            let mut signature = 0;
            if let Some((setting, reads)) = result {
                signature = reads.signature;
                match setting {
                    Setting::Text => node.text = self.out.words(),
                    Setting::Image => node.text = Words::of_image(self.out.image.take()),
                    _ => setting.apply(&mut node.style),
                }
            }
            binds.push(ViewBind {
                run,
                birth,
                signature,
                site,
                #[cfg(feature = "devtools")]
                target: _target,
            });
        }
        binds
    }
    fn create(&mut self, node: &mut Node, has_content: bool) -> u32 {
        let e = self.tree.create_place();
        let binds = match node.binds.is_empty() {
            true => Vec::new(),
            false => self.first_binds(e, node),
        };
        let style = self.tree.styles.add(&node.style);
        self.tree.fill(
            e,
            node.kind,
            style,
            std::mem::replace(&mut node.text, Words::EMPTY),
        );
        trace::entered(&self.tree, e, node.site);
        if let Some(references) = &node.references {
            self.set_motion(e, references);
        }
        let needs_extra = has_content
            || node.key.is_some()
            || !binds.is_empty()
            || !node.listeners.is_empty()
            || node.references.is_some()
            || node.own.is_some();
        if needs_extra {
            let extra = self.tree.need_extra(e);
            extra.key = node.key;
            extra.binds = binds;
            extra.listeners = std::mem::take(&mut node.listeners);
        }
        if let Some(access) = node.access.take() {
            self.tree.access.written.insert(e, access);
        }
        self.set_references(e, node.references.take());
        match node.own.take().map(|own| *own) {
            Some(OwnSpec::Input(mut spec)) => {
                let range = spec.range.take();
                let input = Input::new(spec, self.tree.texts[e as usize].as_str());
                self.tree.need_extra(e).own = Some(Box::new(Own::Input(input)));
                self.tree.touch_input(e, true);
                self.set_range(e, range);
            }
            Some(OwnSpec::Area(spec)) => self.set_area(e, spec),
            None => {}
        }
        e
    }
    fn set_motion(&mut self, e: u32, references: &References) {
        if let Some(motion) = &references.motion {
            self.tree.motions.insert(e, motion.clone());
        }
    }
    fn set_references(&mut self, e: u32, new: Option<Box<References>>) {
        let Some(extra) = self.tree.extra_mut(e) else {
            return;
        };
        if extra.references.is_none() && new.is_none() {
            return;
        }
        let old = std::mem::replace(&mut extra.references, new.clone());
        let named = (e, self.tree.heads[e as usize].birth);
        for old in old.iter().flat_map(|r| &r.names) {
            old.leave(self.id, named);
        }
        for new in new.iter().flat_map(|r| &r.names) {
            self.tree.enter_reference(new, named);
        }
    }
    fn update(&mut self, e: u32, node: &mut Node, has_content: bool) {
        let binds = self.first_binds(e, node);
        trace::entered(&self.tree, e, node.site);
        if !self.tree.motions.is_empty() {
            self.tree.motions.remove(&e);
        }
        if let Some(references) = &node.references {
            self.set_motion(e, references);
        }
        self.tree.set_words(e, &node.text);
        self.tree.set_style(e, &node.style);
        let needs_extra = has_content
            || !binds.is_empty()
            || !node.listeners.is_empty()
            || node.references.is_some();
        if needs_extra || self.tree.extra(e).is_some() {
            let extra = self.tree.need_extra(e);
            extra.binds = binds;
            extra.listeners = std::mem::take(&mut node.listeners);
        }
        match node.access.take() {
            Some(mut access) => {
                let written = &mut self.tree.access.written;
                if access.text.is_some()
                    && let Some(old) = written.get(&e).and_then(|old| old.text.clone())
                    && let Some(new) = &mut Rc::make_mut(&mut access).text
                {
                    new.replaces(&old);
                }
                written.insert(e, access);
            }
            None => drop(self.tree.access.written.remove(&e)),
        }
        // Whether its parent shows it can depend on this and on the listeners.
        self.tree.note_children(self.tree.links[e as usize].parent);
        self.tree.note(e);
        if self.tree.access.queue.is_some()
            && let Some(popup) = self.tree.popup_of(e)
        {
            self.tree.note(popup);
        }
        self.set_references(e, node.references.take());
        match node.own.take().map(|own| *own) {
            Some(OwnSpec::Input(mut spec)) => {
                let range = spec.range.take();
                if let Some(input) = self.tree.input_mut(e) {
                    let shape =
                        |spec: &InputSpec| (spec.area.map(|area| area.lines), spec.is_password);
                    let is_same = shape(&input.spec) == shape(&spec);
                    input.spec = spec;
                    if !is_same {
                        self.tree.touch_input(e, true);
                    }
                }
                self.set_range(e, range);
            }
            Some(OwnSpec::Area(spec)) => self.set_area(e, spec),
            None => {}
        }
    }

    /// Gives an element its content, or replaces the functions of the content that it has.
    fn set_content(&mut self, e: u32, content: NodeContent, site: Site) {
        let extra = self.tree.need_extra(e);
        let mut old = extra.scope.take();
        let known = old.is_some();
        let mut condition = None;
        let what = match content {
            NodeContent::Build(fill) => What::Build(fill),
            NodeContent::When(Shows { run, owner }, fill) => {
                condition = Some(Box::new(Condition {
                    run,
                    owner,
                    birth: new_birth(),
                    signature: 0,
                    is_met: false,
                }));
                What::Part(fill)
            }
            NodeContent::Part(fill) => {
                if !self.rebuilding
                    && let Some(old) = old.take_if(|s| s.shows(&fill))
                {
                    // Content that a control got from outside runs only for what it reads itself.
                    extra.scope = Some(old);
                    return;
                }
                What::Part(fill)
            }
            NodeContent::Sized(fill) => What::Sized(fill),
            NodeContent::Popup(spec) => What::Popup(spec),
            NodeContent::Movable(movable) => What::Movable(movable),
            NodeContent::Canvas(draw) => {
                let drawing = match old.as_mut().map(|s| &mut s.what) {
                    Some(What::Canvas(_, drawing)) => std::mem::take(drawing),
                    _ => Box::default(),
                };
                What::Canvas(draw, drawing)
            }
            NodeContent::Each(nodes, rows) => {
                // The rows go through the scope, because their removal needs it.
                extra.scope = old;
                return self.set_rows(e, nodes, rows);
            }
            NodeContent::Row(_) => unreachable!("only templates have this content"),
        };
        let keep = known && matches!(what, What::Build(_)) && !self.rebuilding;
        let is_sized = matches!(what, What::Sized(_) | What::Canvas(..));
        let mut scope =
            old.unwrap_or_else(|| Box::new(Scope::new(What::Part(Rc::new(|_| ())), site)));
        (scope.what, scope.condition) = (what, condition);
        let laid_out = !self.tree.geometry[e as usize].limit[0].is_nan();
        let movable = match &scope.what {
            What::Movable(movable) => Some(movable.clone()),
            _ => None,
        };
        self.tree.need_extra(e).scope = Some(scope);
        if let Some(movable) = movable {
            return self.show_movable(e, &movable);
        }
        // A view that is shown already does not change because a part around it ran.
        if !keep && (!is_sized || laid_out) {
            self.read_condition(e);
            self.run_scope(e);
        }
    }
    /// Runs a part after its condition changed. It stays as it is if the condition does.
    fn run_condition(&mut self, e: u32) {
        if self.read_condition(e) {
            self.run_scope(e);
        }
    }
    /// Computes the condition of a part, if it has one. Returns whether it differs.
    fn read_condition(&mut self, e: u32) -> bool {
        let Some(scope) = self.tree.extra(e).and_then(|x| x.scope.as_ref()) else {
            return false;
        };
        let Some(condition) = &scope.condition else {
            return false;
        };
        let (run, site, known) = (condition.run.clone(), scope.site, condition.signature);
        let me = self.bind_follower(e, CONDITION, condition.birth);
        let result = self.run_bind(site, |_| {
            if known != 0 {
                let (is_met, reads) =
                    follow::run(me, Follower::NOBODY, Track::Signature(known), &*run);
                if reads.signature == known {
                    return (is_met, known, me.birth);
                }
            }
            // It read other values. Its old followers die with the old birth number.
            let me = Follower {
                birth: if known == 0 { me.birth } else { new_birth() },
                ..me
            };
            let (is_met, reads) = follow::run(me, Follower::NOBODY, Track::Fresh, &*run);
            (is_met, reads.signature, me.birth)
        });
        let scope = self.tree.extra_mut(e).and_then(|x| x.scope.as_mut());
        let (Some((is_met, signature, birth)), Some(condition)) =
            (result, scope.and_then(|s| s.condition.as_mut()))
        else {
            return false;
        };
        (condition.signature, condition.birth) = (signature, birth);
        std::mem::replace(&mut condition.is_met, is_met) != is_met
    }
    /// Runs content and changes the elements. After a panic, the old elements stay.
    pub(crate) fn run_scope(&mut self, e: u32) {
        #[cfg(debug_assertions)]
        let expects_change = self.checks.take_expected();
        let window = self.home;
        let scope = self.tree.extra(e).and_then(|x| x.scope.as_ref());
        if scope.is_some_and(|s| matches!(s.what, What::Popup(_))) {
            self.counts.parts += 1;
            return self.run_popup(e);
        }
        if scope.is_some_and(|s| matches!(s.what, What::Canvas(..))) {
            // It can measure text, so it waits for the engine.
            let birth = self.tree.heads[e as usize].birth;
            return self.canvases.push((e, birth));
        }
        let Some(mut scope) = self.tree.extra_mut(e).and_then(|x| x.scope.take()) else {
            return;
        };
        self.counts.parts += 1;
        let size = self.tree.geometry[e as usize].size;
        let mut rec = self.recorder(scope.states.clone());
        rec.last_variant = scope.variant.clone();
        // The followers of the last run die with the old birth number.
        let birth = new_birth();
        let me = scope_follower(window, e, birth);
        let track = match scope.what {
            What::Build(_) => Track::Build,
            _ => Track::Fresh,
        };
        let is_shown = scope.condition.as_ref().is_none_or(|c| c.is_met);
        let result = catch_unwind(AssertUnwindSafe(|| {
            follow::run(me, Follower::NOBODY, track, || match &scope.what {
                What::Part(_) if !is_shown => {}
                What::Build(fill) | What::Part(fill) => fill(&mut rec),
                What::Sized(fill) => fill(&mut rec, size),
                What::Each(_) | What::Popup(_) | What::Canvas(..) | What::Movable(_) => {
                    unreachable!("they have functions of their own")
                }
            });
        }));
        trace::built(&self.tree, e);
        if result.is_err() {
            // On the first failure only the partial run has subscriptions.
            if scope.birth == 0 {
                scope.birth = birth;
            }
            if let Some(condition) = &mut scope.condition {
                condition.is_met = false;
            }
            #[cfg(feature = "hot-reload")]
            crate::hot::note_panic();
            log::error!("a view or a part panicked, so its old elements stay");
            self.tree.need_extra(e).scope = Some(scope);
            return;
        }
        scope.birth = birth;
        if scope.mount.is_none()
            && let Some(id) = rec.view_id
        {
            scope.mount = crate::close::Mount::new(id, rec.home);
        }
        let old_states = std::mem::replace(&mut scope.states, rec.take_states());
        let other = !is_same_variant(&scope.variant, &rec.variant);
        scope.variant = rec.variant.take();
        let old_hooks = std::mem::replace(&mut scope.hooks, rec.hooks.clone());
        self.tree.need_extra(e).scope = Some(scope);
        #[cfg(debug_assertions)]
        if expects_change && !other {
            self.check_part(e, &rec.nodes);
        }
        let old_hooks = if other {
            // The old content leaves completely, also if the same view writes the new one.
            if !self.tree.motions.is_empty() {
                let mut child = self.tree.links[e as usize].first;
                while child != NONE {
                    self.tree.note_exit(child);
                    child = self.tree.links[child as usize].next;
                }
            }
            self.tree.remove_children(e);
            self.tree.mark_layout(e);
            self.tree.queue_hooks(self.home, &old_hooks, &[], true);
            Vec::new()
        } else {
            old_hooks
        };
        #[cfg(debug_assertions)]
        crate::check::check_nodes(&rec.nodes);
        self.apply(e, rec.nodes);
        // What is inside appears first.
        self.tree
            .queue_hooks(self.home, &old_hooks, &rec.hooks, true);
        self.tree
            .queue_hooks(self.home, &rec.hooks, &old_hooks, false);
        rec.undo.forget();
        drop(old_states);
    }
    /// Draws the canvases that waited for the end of the layout, each once.
    #[cold]
    #[inline(never)]
    fn run_canvases(&mut self, text: &mut dyn TextEngine) {
        let mut waiting = std::mem::take(&mut self.canvases);
        waiting.sort_unstable();
        waiting.dedup();
        for (e, birth) in waiting {
            if self.tree.is_live(e, birth) {
                self.home = self.tree.queue_of(e);
                self.counts.canvases += 1;
                self.run_canvas(text, e);
            }
        }
        self.home = self.id;
    }
    /// Draws a canvas. After a panic, the old shapes stay.
    fn run_canvas(&mut self, text: &mut dyn TextEngine, e: u32) {
        let has_reader = self.tree.access.queue.is_some();
        let size = self.tree.geometry[e as usize].size;
        let around = self.around().clone();
        let window = self.home;
        let Some(scope) = self.tree.extra_mut(e).and_then(|x| x.scope.as_mut()) else {
            return;
        };
        let birth = new_birth();
        let me = scope_follower(window, e, birth);
        let What::Canvas(draw, drawing) = &mut scope.what else {
            return;
        };
        let draw = draw.clone();
        let mut canvas = Canvas::new(text, size, around, drawing);
        let result = catch_unwind(AssertUnwindSafe(|| {
            follow::run(me, Follower::NOBODY, Track::Fresh, || draw(&mut canvas));
        }));
        if result.is_err() {
            if scope.birth == 0 {
                scope.birth = birth;
            }
            #[cfg(feature = "hot-reload")]
            crate::hot::note_panic();
            log::error!("a canvas panicked, so its old shapes stay");
            return;
        }
        scope.birth = birth;
        let is_new = !canvas.drawing.same_output(drawing);
        // A blinking caret repaints the canvas without changing any text.
        // The text context independently tracks edits and selection changes.
        let lines_changed = is_new && has_reader && canvas.drawing.lines != drawing.lines;
        if is_new {
            **drawing = canvas.drawing;
        } else {
            drawing.refresh_metadata(canvas.drawing);
        }
        // New samples do not draw the rest again.
        let me = Follower {
            binding: SELECTION,
            ..me
        };
        follow::run(me, Follower::NOBODY, Track::Fresh, || {
            drawing.series().for_each(Series::follow);
        });
        self.tree.scene.grown.push(e);
        if is_new {
            self.tree.mark_paint(e);
            if lines_changed && self.tree.text_target(e).is_some() {
                self.tree.note(e);
            }
        }
    }
    /// Runs content after the size it depends on changed.
    fn run_sized(&mut self, e: u32) {
        match self.tree.heads[e as usize].kind {
            Kind::Sized | Kind::Canvas => self.run_scope(e),
            Kind::List => self.sync_list(e, true),
            _ => {}
        }
    }

    /// Runs `f` with the list of an element.
    pub(crate) fn with_each<R>(
        &mut self,
        e: u32,
        f: impl FnOnce(&mut Self, &mut Each) -> R,
    ) -> Option<R> {
        let mut scope = self.tree.extra_mut(e)?.scope.take()?;
        let result = catch_unwind(AssertUnwindSafe(|| match &mut scope.what {
            What::Each(each) => Some(f(self, each)),
            _ => None,
        }));
        self.tree.need_extra(e).scope = Some(scope);
        match result {
            Ok(value) => value,
            Err(error) => std::panic::resume_unwind(error),
        }
    }
    fn set_rows(&mut self, e: u32, nodes: Rc<Vec<Vec<Node>>>, rows: Rc<dyn crate::each::RowSet>) {
        let birth = new_birth();
        let me = scope_follower(self.home, e, birth);
        let is_list = self.tree.heads[e as usize].kind == Kind::List;
        let is_chosen = self
            .tree
            .area(e)
            .is_some_and(|a| a.spec.selection.is_some());
        let mut first_bind = 0;
        let depth = self.tree.depth_of(e);
        let templates: Vec<_> = nodes
            .iter()
            .map(|nodes| {
                // The elements of a row are created together, so nothing else notices this.
                let mut depths: Vec<usize> = Vec::with_capacity(nodes.len());
                for node in nodes {
                    depths.push(depths.get(node.parent as usize).map_or(depth, |d| *d) + 1);
                }
                let most = depths.into_iter().max().unwrap_or(0);
                if most > MOST_DEPTH {
                    check_depth(most);
                }
                let roots = nodes.iter().filter(|n| n.parent == NO_PARENT).count();
                assert!(
                    !is_list || roots == 1,
                    "each kind of row of `ui.list` is one element, not {roots}"
                );
                let template = self.template(nodes, first_bind, is_chosen);
                first_bind += template.binds.len() as u16;
                template
            })
            .collect();
        let by_id = rows.by_id();
        let mut each = Box::new(Each {
            nodes,
            most_binds: templates.iter().map(|t| t.binds.len()).max().unwrap_or(0),
            templates,
            kinds: Vec::new(),
            rows,
            records: Vec::new(),
            order: Vec::new(),
            by_id,
            signatures: Vec::new(),
            rebound: Default::default(),
            selections: Vec::new(),
            chosen: None,
            me,
            range: is_list.then_some(0..0),
            kept: Vec::new(),
            heights: None,
            has_old_sizes: false,
            #[cfg(feature = "hot-reload")]
            carried: Default::default(),
        });

        let old = self.tree.need_extra(e).scope.take().map(|s| *s);
        let mut birth = birth;
        let mut chosen = None;
        if let Some(Scope {
            what: What::Each(mut old),
            birth: old_birth,
            ..
        }) = old
        {
            chosen = old.chosen.take();
            if each.has_structure_of(&old) {
                // The same rows go on with the new functions and styles.
                birth = old_birth;
                self.retemplate(&mut each, &mut old);
                // Without records, this gives back only the templates.
                self.tree.free_rows(&old);
            } else {
                #[cfg(feature = "hot-reload")]
                if self.rebuilding {
                    self.carry_rows(e, &mut old, &mut each);
                }
                self.tree.remove_rows(e, &old);
            }
        }
        let rows = each.rows.clone();
        follow::run(each.me, Follower::NOBODY, Track::Again, || rows.len());
        self.follow_choice(e, &mut each, chosen);
        self.tree.need_extra(e).scope = Some(Box::new(Scope {
            birth,
            ..Scope::new(What::Each(each), Site::here())
        }));
        self.sync_list(e, false);
        #[cfg(feature = "hot-reload")]
        if self.rebuilding {
            self.end_carried(e);
        }
    }
    /// With `is_chosen`, the rows get another background when the user chooses them.
    fn template(&mut self, nodes: &[Node], first_bind: u16, is_chosen: bool) -> Template {
        let mut template = Template {
            parts: Vec::with_capacity(nodes.len().max(1)),
            binds: Vec::new(),
            first_bind,
            listeners: Vec::new(),
            free: Vec::new(),
        };
        #[cfg(debug_assertions)]
        crate::check::check_nodes(nodes);
        for (part, node) in nodes.iter().enumerate() {
            let content = match node.content {
                Some(NodeContent::Row(n)) => Some((n, node.site)),
                _ => None,
            };
            let mut style = node.style;
            style.look.changes |= (is_chosen && node.parent == NO_PARENT) as u32;
            template.parts.push(Part {
                kind: node.kind,
                parent: node.parent,
                style: self.tree.styles.add(&style),
                text: node.text.clone(),
                needs_extra: content.is_some(),
                motion: node.references.as_ref().and_then(|r| r.motion.clone()),
                content,
                area: match node.own.as_deref() {
                    Some(OwnSpec::Area(spec)) => Some(Box::new(spec.clone())),
                    _ => None,
                },
            });
            for (_, site, _target) in &node.binds {
                template.binds.push(PartBind {
                    part: part as u32,
                    site: *site,
                    #[cfg(feature = "devtools")]
                    target: *_target,
                    reads_selection: false,
                });
            }
            let listeners = node.listeners.iter().cloned();
            template
                .listeners
                .extend(listeners.map(|l| (part as u32, l)));
        }
        if nodes.is_empty() {
            // A row without elements needs a place too, where the next one can go.
            template.parts.push(Part {
                kind: Kind::Group,
                parent: NO_PARENT,
                style: self.tree.styles.add(&Kind::Group.style()),
                text: Words::EMPTY,
                needs_extra: false,
                motion: None,
                content: None,
                area: None,
            });
        }
        template
    }
    /// Moves the rows of a list to templates with the same structure. All bindings run when the
    /// rows are assigned afterwards.
    fn retemplate(&mut self, new: &mut Each, old: &mut Each) {
        new.me = old.me;
        new.records = std::mem::take(&mut old.records);
        new.kinds = std::mem::take(&mut old.kinds);
        new.order = std::mem::take(&mut old.order);
        std::mem::swap(&mut new.by_id, &mut old.by_id);
        new.signatures = std::mem::take(&mut old.signatures);
        new.rebound = std::mem::take(&mut old.rebound);
        new.range = old.range.take();
        new.kept = std::mem::take(&mut old.kept);
        new.heights = old.heights.take();
        new.has_old_sizes = old.has_old_sizes;
        // They know the list already, so its rows do not find them again.
        new.selections = std::mem::take(&mut old.selections);
        let pairs = new.templates.iter_mut().zip(&mut old.templates);
        for (kind, (new_one, old_one)) in pairs.enumerate() {
            new_one.free = std::mem::take(&mut old_one.free);
            for (a, b) in new_one.binds.iter_mut().zip(&old_one.binds) {
                a.reads_selection = b.reads_selection;
            }
            for (part, (a, b)) in new_one.parts.iter().zip(&old_one.parts).enumerate() {
                if let Some(motion) = &a.motion {
                    for &record in &new.order {
                        if new.kinds.is_empty() || usize::from(new.kinds[record as usize]) == kind {
                            let e = new.records[record as usize].base + part as u32;
                            self.tree.motions.insert(e, motion.clone());
                        }
                    }
                }
                // What a binding wrote is not in the template.
                if a.style == b.style
                    && a.text.is_same(&b.text)
                    && targets(&new.nodes[kind], part).eq(targets(&old.nodes[kind], part))
                {
                    continue;
                }
                let has_bound_text = targets(&new.nodes[kind], part).any(|t| t == Target::Text);
                for &record in &new.order {
                    if !new.kinds.is_empty() && usize::from(new.kinds[record as usize]) != kind {
                        continue;
                    }
                    let e = new.records[record as usize].base + part as u32;
                    let style = *self.tree.styles.named(a.style);
                    self.tree.set_style(e, &style);
                    if !has_bound_text {
                        self.tree.set_words(e, &a.text);
                    }
                }
            }
        }
    }
    /// Brings the rows of a list up to date. With `same_rows`, only the visible part of a
    /// virtual list can have changed.
    fn sync_list(&mut self, e: u32, same_rows: bool) {
        self.counts.parts += !same_rows as u32;
        self.with_each(e, |window, each| {
            let rows = each.rows.clone();
            let Some(old) = each.range.clone() else {
                let pulled = rows.pull();
                match pulled {
                    Pulled::Steps(steps) => window.apply_steps(e, each, &steps),
                    Pulled::All(ids) => window.apply_rows(e, each, &ids),
                }
                return;
            };
            let count = rows.len();
            if !same_rows || each.has_old_sizes {
                let steps = window.sync_heights(e, each);
                window.check_choice(each, steps.as_deref());
            }
            let range = window.visible_rows(e, each, &old, count);
            let area = window.tree.area_mut(e);
            if area.is_some_and(|a| std::mem::take(&mut a.has_new_origin)) {
                window.tree.mark_layout(e);
                window.tree.note(e);
            }
            if same_rows && range == old && window.tree.need_extra(e).rows == count as u32 {
                return;
            }
            let kept = window.kept_rows(e, each, &range);
            let places: Vec<_> = Each::places_in(range.clone(), &kept).collect();
            let ids = rows.pull_rows(&places);
            let known = std::mem::replace(&mut window.tree.need_extra(e).rows, count as u32);
            if known != count as u32 || range.start != old.start {
                window.tree.mark_layout(e);
                window.tree.note(e);
            }
            if kept != each.kept {
                window.tree.mark_layout(e);
            }
            each.range = Some(range);
            each.kept = kept;
            window.apply_rows(e, each, &ids);
            window.sync_choice(each);
        });
    }
    /// The rows that stay outside of `range`, because something in them goes on: see
    /// [`Self::in_use`]. Their blocks are not used for other rows.
    fn kept_rows(&self, e: u32, each: &Each, range: &Range<usize>) -> Vec<(RowId, usize)> {
        let named = (e, self.tree.heads[e as usize].birth);
        let read = self.kept_row.filter(|k| k.0 == named).map(|k| k.1);
        let mut ids: Vec<_> = self
            .in_use()
            .filter_map(|(part, birth)| {
                let is_live = self.tree.is_live(part, birth);
                let row = is_live.then(|| self.tree.row_around(part, e)).flatten()?;
                Some(each.records[self.tree.record(row)? as usize].id)
            })
            .chain(read)
            .collect();
        ids.sort_unstable_by_key(|id| id.key());
        ids.dedup();
        let mut kept: Vec<_> = ids
            .into_iter()
            .filter_map(|id| {
                let record = each.record_of(id);
                let at = record.and_then(|r| each.order.iter().position(|o| *o == r));
                // Its place before the change, which is still right after scrolling.
                let last = at.and_then(|at| each.places().nth(at)).unwrap_or(0);
                Some((id, each.rows.position(id, last)?))
            })
            .filter(|(_, at)| !range.contains(at))
            .collect();
        kept.sort_unstable_by_key(|k| k.1);
        kept
    }
    /// Brings the heights of the rows up to date, and scrolls so that the first visible row stays
    /// where it is. Returns the changes of the rows, or none if all can differ.
    fn sync_heights(&mut self, e: u32, each: &mut Each) -> Option<Vec<Step>> {
        let (scroll, height) = (self.tree.offset(e)[1], self.tree.one_height(e));
        // At the start, new rows show. At an end that stays, and after a jump, the offset is known.
        let is_known = |a: &Area| a.sticks || a.has_jumped;
        let stays = scroll > 0. && !self.tree.area(e).is_some_and(is_known);
        // The first visible rows, and how far the offset is from the top of each. Some can go.
        let mut anchors: Vec<(usize, f64)> = Vec::new();
        if stays {
            let count = self.tree.extra(e).map_or(0, |x| x.rows as usize);
            let first = each.row_at(height, scroll);
            let known = self.tree.area(e).and_then(|a| a.anchor);
            let rows = known.into_iter().chain(first..count.min(first + 8));
            anchors.extend(rows.map(|row| (row, scroll - each.row_top(height, row))));
        }
        let rows = each.rows.clone();
        let has_old_sizes = std::mem::take(&mut each.has_old_sizes);
        if has_old_sizes {
            rows.follow_sizes(&mut each.heights);
        }
        let steps = rows.sync(&mut each.heights);
        let is_same = |s: &Vec<Step>| s.is_empty() && !has_old_sizes;
        if each.heights.is_some() && !steps.as_ref().is_some_and(is_same) {
            self.tree.mark_layout(e);
        }
        let place = match &steps {
            Some(steps) if is_same(steps) => return Some(Vec::new()),
            Some(steps) => anchors.iter().find_map(|&(row, within)| {
                let row = steps.iter().try_fold(row, |row, step| step.moved(row))?;
                Some((row, within))
            }),
            None => {
                let shown: Vec<_> = each.places().zip(&each.order).collect();
                anchors.iter().find_map(|&(row, within)| {
                    let at = shown.binary_search_by_key(&row, |s| s.0).ok()?;
                    let id = each.records[*shown[at].1 as usize].id;
                    Some((rows.position(id, row)?, within))
                })
            }
        };
        if let Some((row, within)) = place {
            // Less of the row can be there now.
            let within = match &each.heights {
                Some(heights) if has_old_sizes => within.min(heights.height(row).into()),
                _ => within,
            };
            let to = each.row_top(height, row) + within;
            self.tree.scroll_with_rows(e, to);
            if let Some(area) = self.tree.area_mut(e) {
                area.anchor = Some(row);
            }
            self.tree.note_area(e);
        }
        steps
    }
    /// The elements in which something goes on that would end with them: they have the focus of a
    /// window, a popup or dialog is open there, or the pointer pressed or captured them.
    ///
    /// This is the only rule for what a list keeps. The row that assistive technology used last has
    /// no element of its own in it.
    fn in_use(&self) -> impl Iterator<Item = Named> + '_ {
        let named = |e: u32| (e, self.tree.heads[e as usize].birth);
        let focused = self.tree.focused.iter().map(|f| f.element);
        let popups = self.tree.popups.iter().map(move |p| named(p.holder));
        let blocked = self.tree.blocked.iter().map(|b| b.holder);
        focused
            .chain(popups)
            .chain(blocked)
            .chain(self.pointer.in_use())
    }
    /// The rows that should exist. It stays the same while the visible ones are in it.
    fn visible_rows(&self, e: u32, each: &Each, old: &Range<usize>, count: usize) -> Range<usize> {
        let height = self.tree.one_height(e);
        let view = f64::from(self.tree.view_of(e)[1]);
        let last = each.row_top(height, count) - view;
        let scroll = match self.tree.area(e) {
            Some(area) if area.sticks => last.max(0.),
            _ => self.tree.offset(e)[1].min(last).max(0.),
        };
        let first = each.row_at(height, scroll).min(count);
        let end = each.end_of_view(height, scroll + view, old, first);
        let end = end.clamp(first, count);
        // Assistive technology goes on from the last visible row to the one after it.
        let edge = self.tree.access.queue.is_some() as usize;
        let needed = first.saturating_sub(edge)..(end + edge).min(count);
        if old.start <= needed.start && needed.end <= old.end && old.end <= count {
            return old.clone();
        }
        let more = ((end - first) / 2).max(4);
        first.saturating_sub(more)..(end + more).min(count)
    }
    fn first_element(each: &Each, at: usize) -> u32 {
        each.order
            .get(at)
            .map_or(NONE, |r| each.records[*r as usize].base)
    }
    fn apply_steps(&mut self, e: u32, each: &mut Each, steps: &[Step]) {
        for (pulled, step) in steps.iter().enumerate() {
            match *step {
                Step::Insert(at, id) => {
                    let next = Self::first_element(each, at);
                    let record = self.add_row(e, each, pulled, id, next);
                    each.order.insert(at, record);
                }
                Step::Remove(at, _) => {
                    let record = each.order.remove(at);
                    self.remove_row(e, each, record);
                }
                Step::Move(from, to) => {
                    let record = each.order.remove(from);
                    let next = Self::first_element(each, to);
                    each.order.insert(to, record);
                    self.move_row(e, each, record, next);
                }
                Step::Set(at) => {
                    let record = each.order[at];
                    let next = Self::first_element(each, at + 1);
                    each.order[at] = self.assign_row(e, each, pulled, record, next);
                }
            }
        }
    }
    fn apply_rows(&mut self, e: u32, each: &mut Each, ids: &[RowId]) {
        // Old positions, to see which rows keep their order.
        let mut old = vec![usize::MAX; each.records.len()];
        let mut kept = vec![false; each.records.len()];
        for (at, &record) in each.order.iter().enumerate() {
            old[record as usize] = at;
        }
        for &id in ids {
            if let Some(record) = each.record_of(id) {
                let again = std::mem::replace(&mut kept[record as usize], true);
                assert!(!again, "a list contains the same row twice");
            }
        }
        for record in std::mem::take(&mut each.order) {
            if !kept[record as usize] {
                self.remove_row(e, each, record);
            }
        }
        // A row stays in its place if all rows before it that stay were before it.
        let mut last = None;
        let mut rows: Vec<(Option<u32>, bool, u32)> = ids
            .iter()
            .map(|&id| {
                let record = each.record_of(id);
                let at = record.map(|r| old[r as usize]);
                let stays = at.is_some() && at > last;
                if stays {
                    last = at;
                }
                (record, stays, NONE)
            })
            .collect();
        let mut next = NONE;
        for (record, stays, before) in rows.iter_mut().rev() {
            *before = next;
            if let (Some(record), true) = (*record, *stays) {
                next = each.records[record as usize].base;
            }
        }
        // With several templates, the arrays grow as they need to.
        if let [template] = &each.templates[..] {
            let new = rows.iter().filter(|r| r.0.is_none()).count();
            let more = new.saturating_sub(template.free.len());
            if more > 0 {
                self.tree.expect(more, template.parts.len());
                each.records.reserve_exact(more);
                each.signatures.reserve_exact(more * each.most_binds);
            }
        }
        each.order.reserve_exact(rows.len());
        for (pulled, (record, stays, next)) in rows.into_iter().enumerate() {
            let record = match record {
                Some(record) => {
                    if !stays {
                        self.move_row(e, each, record, next);
                    }
                    self.assign_row(e, each, pulled, record, next)
                }
                None => self.add_row(e, each, pulled, ids[pulled], next),
            };
            each.order.push(record);
        }
    }
    fn add_row(&mut self, e: u32, each: &mut Each, pulled: usize, id: RowId, next: u32) -> u32 {
        assert!(
            each.record_of(id).is_none(),
            "a list contains the same row twice"
        );
        let kind = each.kind_of_pulled(pulled);
        let record = match each.templates[kind].free.pop() {
            Some(record) => record,
            None => {
                let base = self.tree.reserve(each.templates[kind].parts.len());
                each.records.push(Record { base, id });
                if each.templates.len() > 1 {
                    each.kinds.push(kind as u8);
                }
                each.signatures
                    .resize(each.records.len() * each.most_binds, 0);
                each.records.len() as u32 - 1
            }
        };
        each.records[record as usize].id = id;
        each.by_id.set(id, Some(record));
        each.rows.assign(pulled, record);

        let base = each.records[record as usize].base;
        for (part, p) in (base..).zip(&each.templates[kind].parts) {
            self.tree.styles.retain(p.style, 1);
            self.tree.fill(part, p.kind, p.style, p.text.clone());
            if p.needs_extra {
                self.tree.need_extra(part);
            }
            if let Some(motion) = &p.motion {
                self.tree.motions.insert(part, motion.clone());
            }
            if p.parent == NO_PARENT {
                self.tree.set_record(part, record);
            }
            if let Some(spec) = &p.area {
                self.set_area(part, (**spec).clone());
            }
        }
        for n in 0..each.templates[kind].binds.len() {
            each.signatures[record as usize * each.most_binds + n] = 0;
            self.run_row_bind(e, each, record, n as u16, true);
        }
        for (part, p) in (base..).zip(&each.templates[kind].parts) {
            match p.parent {
                NO_PARENT => {
                    self.tree.enter(part, e, next);
                    // Rows of a virtual list come and go while it scrolls.
                    if p.motion.is_some() && each.range.is_none() {
                        self.tree.note_enter(part);
                    }
                }
                parent => self.tree.enter(part, base + parent, NONE),
            }
        }
        self.tree.mark_layout(e);
        #[cfg(feature = "hot-reload")]
        self.return_content(each, record);
        self.set_row_parts(each, record);
        if each.chosen.is_some() {
            self.show_choice(each, record);
        }
        record
    }
    /// Gives the parts of a row functions with its current data, and runs them.
    fn set_row_parts(&mut self, each: &Each, record: u32) {
        let base = each.records[record as usize].base;
        for (part, p) in (base..).zip(&each.template_of(record).parts) {
            if let Some((n, site)) = p.content {
                let what = What::Part(each.rows.part(n, record));
                let extra = self.tree.need_extra(part);
                match &mut extra.scope {
                    Some(scope) => scope.what = what,
                    None => {
                        extra.scope = Some(Box::new(Scope::new(what, site)));
                    }
                }
                self.run_scope(part);
            }
        }
    }
    /// Gives a row its current data. If it needs another template now, it becomes a new record
    /// before `next`. Returns the record.
    fn assign_row(
        &mut self,
        e: u32,
        each: &mut Each,
        pulled: usize,
        record: u32,
        next: u32,
    ) -> u32 {
        if each.templates.len() > 1 && each.kind_of_pulled(pulled) != each.kind_of(record) {
            let id = each.records[record as usize].id;
            self.remove_row(e, each, record);
            return self.add_row(e, each, pulled, id, next);
        }
        if each.rows.assign(pulled, record) {
            for n in 0..each.template_of(record).binds.len() {
                self.run_row_bind(e, each, record, n as u16, false);
            }
            self.set_row_parts(each, record);
            self.note_row(each, record);
        }
        record
    }
    /// Notes the elements of a row whose functions for assistive technology read its data.
    fn note_row(&mut self, each: &Each, record: u32) {
        let base = each.records[record as usize].base;
        for (part, node) in (base..).zip(&each.nodes[each.kind_of(record)]) {
            if node.access.is_some() {
                self.tree.note(part);
            }
        }
    }
    fn remove_row(&mut self, e: u32, each: &mut Each, record: u32) {
        let Record { base, id } = each.records[record as usize];
        let kind = each.kind_of(record);
        let template = &mut each.templates[kind];
        for (part, p) in (base..).zip(&template.parts) {
            if p.motion.is_some() && p.parent == NO_PARENT && each.range.is_none() {
                self.tree.note_exit(part);
            }
            if p.content.is_some() {
                self.tree.remove_children(part);
            }
            if p.parent == NO_PARENT {
                self.tree.unlink(part);
            }
        }
        for part in base..base + template.parts.len() as u32 {
            self.tree.clear(part);
        }
        template.free.push(record);
        if !each.rebound.is_empty() {
            each.rebound.retain(|(r, _), _| *r != record);
        }
        each.by_id.set(id, None);
        each.rows.release(record);
        self.tree.mark_layout(e);
    }
    fn move_row(&mut self, e: u32, each: &Each, record: u32, next: u32) {
        let base = each.records[record as usize].base;
        for (part, p) in (base..).zip(&each.template_of(record).parts) {
            if p.parent == NO_PARENT {
                self.tree.reorder(part, e, next);
            }
        }
        self.tree.mark_layout(e);
    }
    fn run_row_bind(&mut self, list: u32, each: &mut Each, record: u32, n: u16, is_new: bool) {
        let at = record as usize * each.most_binds + n as usize;
        let kind = each.kind_of(record);
        let known = each.signatures[at];
        let base = each.records[record as usize].base;
        let mut birth = self.tree.heads[base as usize].birth;
        if !each.rebound.is_empty() {
            birth = *each.rebound.get(&(record, n)).unwrap_or(&birth);
        }
        let me = self.bind_follower(base, n, birth);
        let selection = Follower {
            element: list,
            binding: SELECTION,
            ..each.me
        };
        let template = &mut each.templates[kind];
        let number = template.first_bind + n;
        let bind = &mut template.binds[n as usize];
        let rows = &*each.rows;
        let mut new_birth = birth;
        let result = self.run_bind(bind.site, |out| -> (Setting, Reads) {
            let first = match is_new {
                true => Track::Fresh,
                false => Track::Signature(known),
            };
            let first = follow::run(me, selection, first, || rows.run(number, record, out));
            if is_new || (known != 0 && first.1.signature == known) {
                return first;
            }
            // It read other values. Its old followers die with the old birth number.
            out.clear();
            new_birth = follow::new_birth();
            let me = Follower {
                birth: new_birth,
                ..me
            };
            follow::run(me, selection, Track::Fresh, || {
                rows.run(number, record, out)
            })
        });
        // Also after a panic, because the selection has noted the list already.
        if result.as_ref().is_none_or(|(_, reads)| reads.selection) {
            for selection in take_found() {
                let seen = selection.seen();
                each.selections.push((selection, seen));
            }
        }
        if let Some((setting, reads)) = result {
            if new_birth != birth {
                each.rebound.insert((record, n), new_birth);
            }
            each.signatures[at] = reads.signature;
            bind.reads_selection |= reads.selection;
            let e = base + bind.part;
            // A new row is not linked yet, so nothing has to be marked.
            match setting {
                Setting::Text if is_new => {
                    self.tree.texts[e as usize] = self.out.words();
                }
                Setting::Image if is_new => {
                    self.tree.texts[e as usize] = Words::of_image(self.out.image.take());
                }
                _ if is_new => {
                    let mut style = *self.tree.named_style(e);
                    setting.apply(&mut style);
                    let new = self.tree.styles.add(&style);
                    let old = std::mem::replace(&mut self.tree.heads[e as usize].style, new);
                    self.tree.styles.release(old);
                }
                _ => self.put(e, setting),
            }
        }
    }
    /// Updates the rows that were selected and those that are.
    fn sync_selection(&mut self, e: u32) {
        self.with_each(e, |window, each| {
            let mut rows = Vec::new();
            for (selection, last) in &mut each.selections {
                let all = || each.order.iter().map(|r| each.records[*r as usize].id);
                rows.extend(selection.changes(last).unwrap_or_else(|| all().collect()));
            }
            // With several changes, a row can be in it more than once.
            if rows.len() > 2 {
                rows.sort_unstable_by_key(|id| id.key());
                rows.dedup();
            }
            for id in rows {
                let Some(record) = each.record_of(id) else {
                    continue;
                };
                let kind = each.kind_of(record);
                for n in 0..each.templates[kind].binds.len() {
                    if each.templates[kind].binds[n].reads_selection {
                        window.run_row_bind(e, each, record, n as u16, false);
                    }
                }
                window.note_row(each, record);
            }
            window.sync_choice(each);
        });
    }
}
/// Whether the binding or part of a follower still exists.
fn is_live(tree: &Tree, f: Follower) -> bool {
    if f.binding < CONDITION {
        return match bind_birth(tree, f) {
            Some(birth) => birth == f.birth,
            None if f.binding == ACCESS => tree.access.follows(f),
            None => live_row(tree, f).is_some(),
        };
    }
    let has_place = (f.element as usize) < tree.heads.len();
    if f.binding == SCROLL {
        return tree.is_live(f.element, f.birth);
    }
    let extra = has_place.then(|| tree.extra(f.element)).flatten();
    let scope = extra.and_then(|x| x.scope.as_ref());
    scope.is_some_and(|s| match f.binding {
        CONDITION => s.condition.as_ref().is_some_and(|c| c.birth == f.birth),
        _ => s.birth == f.birth,
    })
}
/// The birth number of the binding that is in the place of a follower now. Rows have none.
#[inline]
fn bind_birth(tree: &Tree, f: Follower) -> Option<u32> {
    if f.element as usize >= tree.heads.len() {
        return None;
    }
    let bind = tree.extra(f.element)?.binds.get(f.binding as usize)?;
    Some(bind.birth)
}
/// The record of a row, if a follower is one of its bindings.
#[inline]
fn live_row(tree: &Tree, f: Follower) -> Option<u32> {
    let head = tree.heads.get(f.element as usize)?;
    let record = tree.record(f.element)?;
    let each = tree.each(tree.links[f.element as usize].parent)?;
    let own = match each.rebound.is_empty() {
        true => None,
        false => each.rebound.get(&(record, f.binding)),
    };
    (*own.unwrap_or(&head.birth) == f.birth).then_some(record)
}
