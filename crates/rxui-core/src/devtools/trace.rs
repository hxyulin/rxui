//! Records why something changed: who set a value, what ran because of it, and what that changed.
//!
//! This runs in the middle of frames, so it only copies numbers and places in the code. Names are
//! looked up when somebody asks. Nothing is recorded unless something wants to know, see [`is_on`].
#![cfg_attr(
    not(all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    )),
    allow(dead_code, reason = "only windows of the system tell when they drew")
)]
use crate::{
    follow::{CHANGES, Changes, Followed, Follower},
    key::KeyId,
    record::{Setting, Site, Target},
    tree::Tree,
    window::{FrameCounts, Window},
    windows::WindowId,
};
use rustc_hash::{FxHashMap, FxHashSet};
use std::{
    any::type_name,
    cell::{Cell, RefCell},
    collections::VecDeque,
    hash::{Hash, Hasher},
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

/// Frames that are kept for each window.
const FRAMES: usize = 600;
/// Changes of elements that are kept for each frame. The rest is only counted.
const EFFECTS: usize = 48;
/// Sources that are kept for each frame.
const CAUSES: usize = 32;
/// Followers whose cause is kept until they run.
const LINKS: usize = 4096;
/// Properties whose last changes are kept.
const PROPERTIES: usize = 20_000;
/// Changes that are kept for each of them.
pub(crate) const RECENT: usize = 4;
/// Keys whose text is kept.
const KEYS: usize = 100_000;

/// What a [`crate::follow::Follow`] knows about itself.
pub(crate) struct Info {
    /// Where it was made.
    made: Site,
    /// How often it changed.
    pub sets: Cell<u32>,
    /// In how many frames it changed.
    pub frames: Cell<u32>,
    frame: Cell<u32>,
    /// Where it was set last.
    pub set: Cell<Option<Site>>,
    /// It belongs to the inspector.
    is_hidden: bool,
}
impl Info {
    pub fn new(made: Site) -> Self {
        Self {
            made,
            sets: Cell::new(0),
            frames: Cell::new(0),
            frame: Cell::new(0),
            set: Cell::new(None),
            is_hidden: is_quiet(),
        }
    }
    pub fn made(&self) -> Site {
        self.made
    }
    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }
}

/// One change of a source, and the change that caused it.
#[derive(Debug)]
pub(crate) struct Link {
    pub made: Site,
    pub set: Site,
    /// None if it was set by code, and not computed or set because of another change.
    pub from: Option<Rc<Link>>,
}
impl Link {
    /// From the first change to this one.
    pub fn chain(&self) -> Vec<&Self> {
        let mut all: Vec<_> = std::iter::successors(Some(self), |l| l.from.as_deref()).collect();
        all.reverse();
        all
    }
}
/// The last change before a run, if one is known.
pub(crate) type Why = Option<Rc<Link>>;

/// What is known about an element since it appeared.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Life {
    pub place: Option<Site>,
    /// The type of the view that starts here.
    pub view: Option<&'static str>,
    /// How often something in it ran again.
    pub runs: u32,
    /// How often that made no difference.
    pub idle: u32,
}
/// What of an element a run changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Property {
    Set(Target),
    /// The elements inside of a part, or whether it shows.
    Content,
    /// The rows of a list.
    Rows,
    /// The shapes of a canvas.
    Drawing,
}
impl Property {
    pub fn name(self) -> &'static str {
        match self {
            Self::Set(target) => match target {
                Target::Nothing => "nothing",
                Target::Text => "text",
                Target::Width => "width",
                Target::Height => "height",
                Target::Background => "background",
                Target::Color => "color",
                Target::BorderColor => "border-color",
                Target::Opacity => "opacity",
                Target::Translate => "translate",
                Target::Offset => "offset",
                Target::Disabled => "disabled",
                Target::Inert => "inert",
                Target::FontSize => "font-size",
                Target::LineHeight => "line-height",
                Target::Radius => "radius",
                Target::Border => "border",
                Target::LeadingIcon => "leading-icon",
                Target::TrailingIcon => "trailing-icon",
                Target::IconSize => "icon-size",
            },
            Self::Content => "content",
            Self::Rows => "rows",
            Self::Drawing => "drawing",
        }
    }
}
/// What followed from a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Outcome {
    /// It gave the same as before.
    Same,
    Painted,
    LaidOut,
}
impl Outcome {
    pub fn name(self) -> &'static str {
        match self {
            Self::Same => "no difference",
            Self::Painted => "painted",
            Self::LaidOut => "laid out and painted",
        }
    }
}
/// A run for an element.
#[derive(Clone, Debug)]
pub(crate) struct Effect {
    /// The birth number of the element.
    pub element: u32,
    pub property: Property,
    /// None for the first run, and for a run because something around it ran.
    pub link: Why,
    pub outcome: Outcome,
    pub at: Instant,
}
/// A source that code set before a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cause {
    pub source: u32,
    pub made: Site,
    pub set: Site,
    pub times: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Times {
    /// Running what follows a change, and changing the elements.
    pub evaluation: Duration,
    pub layout: Duration,
    /// Shaping text and writing the scene.
    pub preparation: Duration,
    /// Drawing the scene.
    pub painting: Duration,
}
impl Times {
    pub fn total(&self) -> Duration {
        self.evaluation + self.layout + self.preparation + self.painting
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Record {
    /// Counts the frames of all windows.
    pub number: u64,
    pub start: Instant,
    pub times: Times,
    pub counts: FrameCounts,
    /// What asked for the frame, beside sources.
    pub reasons: Vec<&'static str>,
    pub causes: Vec<Cause>,
    /// Sources without a place in `causes`.
    pub more_causes: u32,
    pub effects: Vec<Effect>,
    pub more_effects: u32,
    /// Refreshes of the display that passed because of this frame.
    pub dropped: u32,
    /// The window wanted another frame at once.
    pub continues: bool,
}

#[derive(Default)]
struct Log {
    /// Why a follower is in a queue.
    links: FxHashMap<Follower, Rc<Link>>,
    causes: Vec<Cause>,
    more_causes: u32,
    effects: Vec<Effect>,
    more_effects: u32,
    /// Why an entity told its windows to look again.
    entities: FxHashMap<u32, Rc<Link>>,
    recent: FxHashMap<(u32, Property), Vec<Effect>>,
    frames: FxHashMap<u64, VecDeque<Record>>,
    number: u64,
    sources: Vec<(Weak<dyn Followed>, &'static str)>,
    keys: FxHashMap<KeyId, String>,
    /// By the birth numbers of elements.
    lives: FxHashMap<u32, Life>,
    /// Windows whose next frame is only for the inspector.
    unasked: FxHashSet<u64>,
}
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Wanted {
    /// Nobody has looked at the environment yet.
    Unknown,
    No,
    /// Remember names and locations while the inspector is closed.
    Ready,
    Watching,
    /// The CLI and an inspector with startup history record continuously.
    Yes,
}
impl Wanted {
    fn get() -> Self {
        CHANGES.with(|c| c.wanted.get())
    }
    fn set(mode: Self) {
        CHANGES.with(|c| c.wanted.set(mode));
    }
}
thread_local! {
    /// How many calls of [`quietly`] run.
    static QUIET: Cell<u32> = const { Cell::new(0) };
    /// Counts the frames that [`Info::frames`] can tell apart.
    static FRAME: Cell<u32> = const { Cell::new(1) };
    /// The change because of which a derived value or a handler runs now.
    static NOW: RefCell<Option<Rc<Link>>> = const { RefCell::new(None) };
    /// The place of a change that another thread asked for.
    static SENT: Cell<Option<Site>> = const { Cell::new(None) };
    static BUILT: Cell<Option<&'static str>> = const { Cell::new(None) };
    static LOG: RefCell<Log> = RefCell::default();
}
/// The variable that lets the `rxui` command connect.
pub(crate) const VARIABLE: &str = "RXUI_DEVTOOLS";

/// Whether to record changes in addition to the static inspection metadata.
#[inline]
pub(crate) fn is_on() -> bool {
    recording(Wanted::get())
}
#[inline]
fn recording(mode: Wanted) -> bool {
    match mode {
        Wanted::Yes | Wanted::Watching => QUIET.get() == 0,
        Wanted::No | Wanted::Ready => false,
        Wanted::Unknown => look(),
    }
}
#[cold]
fn look() -> bool {
    let is_wanted = std::env::var_os(VARIABLE).is_some_and(|v| v == "1");
    Wanted::set(if is_wanted { Wanted::Yes } else { Wanted::No });
    is_wanted && QUIET.get() == 0
}
/// Records from now on. A source that exists already is missing in the list of all.
pub(crate) fn turn_on() {
    Wanted::set(Wanted::Yes);
}

fn metadata() -> bool {
    is_on() || (Wanted::get() == Wanted::Ready && !is_quiet())
}

pub(crate) fn on_demand() {
    if Wanted::get() == Wanted::Unknown {
        look();
    }
    // In particular, never interrupt a recording requested by the CLI.
    if Wanted::get() == Wanted::No {
        Wanted::set(Wanted::Ready);
    }
}

pub(crate) fn watching(open: bool) {
    match (Wanted::get(), open) {
        (Wanted::Ready, true) => Wanted::set(Wanted::Watching),
        (Wanted::Watching, false) => {
            Wanted::set(Wanted::Ready);
            // Pending links must not attribute a later change to a pre-close edit.
            LOG.with_borrow_mut(|log| {
                log.links.clear();
                log.entities.clear();
                log.unasked.clear();
                log.causes.clear();
                log.effects.clear();
                log.more_causes = 0;
                log.more_effects = 0;
                for frames in log.frames.values_mut() {
                    if let Some(last) = frames.back_mut() {
                        last.continues = false;
                    }
                }
            });
        }
        _ => {}
    }
}
pub(crate) fn is_quiet() -> bool {
    QUIET.get() > 0
}
/// Runs something of the inspector, which it does not show.
pub(crate) fn quietly<R>(f: impl FnOnce() -> R) -> R {
    let _quiet = Quiet::when(true);
    f()
}
/// The result of `f`, or nothing in a frame of the inspector.
pub(crate) fn unless_quiet<R: Default>(f: impl FnOnce() -> R) -> R {
    if is_quiet() { R::default() } else { f() }
}
/// Records nothing until it is dropped.
pub(crate) struct Quiet(bool);
impl Quiet {
    pub fn when(is_quiet: bool) -> Self {
        QUIET.set(QUIET.get() + u32::from(is_quiet));
        Self(is_quiet)
    }
}
impl Drop for Quiet {
    fn drop(&mut self) {
        QUIET.set(QUIET.get() - u32::from(self.0));
    }
}

/// Notes a source for the list of all.
pub(crate) fn note_source<S>(source: &Rc<impl Followed + 'static>) {
    if !metadata() {
        return;
    }
    let source: Weak<dyn Followed> = Rc::downgrade(&(source.clone() as Rc<dyn Followed>));
    LOG.with_borrow_mut(|log| {
        // Those that are gone stay until the list has doubled.
        if log.sources.len() == log.sources.capacity() {
            log.sources.retain(|(s, _)| s.strong_count() > 0);
        }
        log.sources.push((source, type_name::<S>()));
    });
}
/// All sources of the application that still exist.
pub(crate) fn sources() -> Vec<(Rc<dyn Followed>, &'static str)> {
    let all = LOG.with_borrow(|log| {
        let all = log.sources.iter();
        let all = all.filter_map(|(source, kind)| Some((source.upgrade()?, *kind)));
        all.collect::<Vec<_>>()
    });
    all.into_iter()
        .filter(|(source, _)| !source.follow().info.is_hidden)
        .collect()
}
/// Notes the text of a key, of which an element keeps only a hash.
#[inline]
pub(crate) fn note_key(id: KeyId, key: &impl Hash) {
    if metadata() && LOG.with_borrow(|log| log.keys.len() < KEYS && !log.keys.contains_key(&id)) {
        // This runs code of the application.
        let mut text = Spell(String::new());
        key.hash(&mut text);
        LOG.with_borrow_mut(|log| log.keys.insert(id, text.0));
    }
}
/// Reads a key as the text that code would write: `row-4`, `4` or `page/4`.
struct Spell(String);
impl Spell {
    fn add(&mut self, part: &str) {
        if !self.0.is_empty() {
            self.0.push('/');
        }
        self.0.push_str(part);
    }
}
impl Hasher for Spell {
    fn write(&mut self, bytes: &[u8]) {
        match std::str::from_utf8(bytes) {
            Ok(text) => self.add(text),
            Err(_) => self.add("?"),
        }
    }
    fn write_u8(&mut self, n: u8) {
        // A string ends with it.
        if n != 0xff {
            self.add(&n.to_string());
        }
    }
    fn write_u16(&mut self, n: u16) {
        self.add(&n.to_string());
    }
    fn write_u32(&mut self, n: u32) {
        self.add(&n.to_string());
    }
    fn write_u64(&mut self, n: u64) {
        self.add(&n.to_string());
    }
    fn write_u128(&mut self, n: u128) {
        self.add(&n.to_string());
    }
    fn write_usize(&mut self, n: usize) {
        self.add(&n.to_string());
    }
    fn write_i32(&mut self, n: i32) {
        self.add(&n.to_string());
    }
    fn write_i64(&mut self, n: i64) {
        self.add(&n.to_string());
    }
    fn write_isize(&mut self, n: isize) {
        self.add(&n.to_string());
    }
    fn finish(&self) -> u64 {
        0
    }
}
pub(crate) fn key(id: KeyId) -> Option<String> {
    LOG.with_borrow(|log| log.keys.get(&id).cloned())
}

/// Until this is dropped, changes are those that another thread asked for.
pub(crate) struct Sent(Option<Site>);
impl Drop for Sent {
    fn drop(&mut self) {
        SENT.set(self.0);
    }
}
#[must_use]
pub(crate) fn sent_at(site: Option<Site>) -> Sent {
    Sent(SENT.replace(site))
}
/// Notes a change of a source. Returns what its followers get.
#[inline]
pub(crate) fn changed(changes: &Changes, source: u32, info: &Info, set: Site) -> Why {
    if !recording(changes.wanted.get()) || info.is_hidden {
        return None;
    }
    changed_now(source, info, set)
}
#[inline(never)]
fn changed_now(source: u32, info: &Info, set: Site) -> Why {
    let set = SENT.get().unwrap_or(set);
    info.sets.set(info.sets.get().saturating_add(1));
    info.set.set(Some(set));
    let frame = FRAME.get();
    if info.frame.replace(frame) != frame {
        info.frames.set(info.frames.get().saturating_add(1));
    }
    let made = info.made;
    let from = NOW.with_borrow(Clone::clone);
    if from.is_none() {
        LOG.with_borrow_mut(|log| {
            let same = |c: &&mut Cause| c.source == source && c.set == set;
            if let Some(cause) = log.causes.iter_mut().find(same) {
                cause.times = cause.times.saturating_add(1);
            } else if log.causes.len() < CAUSES {
                log.causes.push(Cause {
                    source,
                    made,
                    set,
                    times: 1,
                });
            } else {
                log.more_causes += 1;
            }
        });
    }
    Some(Rc::new(Link { made, set, from }))
}
/// Notes why followers are in a queue.
#[inline]
pub(crate) fn queued<I: Iterator<Item = Follower>>(link: &Why, followers: impl FnOnce() -> I) {
    if let Some(link) = link {
        queued_now(link, followers());
    }
}
#[inline(never)]
fn queued_now(link: &Rc<Link>, followers: impl Iterator<Item = Follower>) {
    LOG.with_borrow_mut(|log| {
        if log.links.len() >= LINKS {
            // Those of something that is gone stay otherwise.
            log.links.clear();
        }
        for f in followers.take(LINKS - log.links.len()) {
            log.links.insert(f, link.clone());
        }
    });
}
/// Notes that a follower runs because of `cx.notify()` of an entity.
pub(crate) fn notified(entity: u32, f: &Follower) {
    if is_on() {
        LOG.with_borrow_mut(|log| {
            if let Some(link) = log.entities.get(&entity).cloned() {
                log.links.entry(*f).or_insert(link);
            }
        });
    }
}
/// Keeps why an entity calls [`notified`] later.
pub(crate) fn notifies(entity: u32, why: Why) {
    if let Some(link) = why {
        LOG.with_borrow_mut(|log| log.entities.insert(entity, link));
    }
}
/// An element appeared, or a node named it again.
#[inline]
pub(crate) fn entered(tree: &Tree, e: u32, site: Site) {
    if metadata() {
        let element = tree.heads[e as usize].birth;
        LOG.with_borrow_mut(|log| log.lives.entry(element).or_default().place = Some(site));
    }
}
/// The place is free.
#[inline]
pub(crate) fn left(element: u32) {
    if matches!(
        Wanted::get(),
        Wanted::Ready | Wanted::Watching | Wanted::Yes
    ) {
        // The log is gone while the thread ends.
        let _ = LOG.try_with(|log| log.borrow_mut().lives.remove(&element));
    }
}
pub(crate) fn life(element: u32) -> Life {
    LOG.with_borrow(|log| log.lives.get(&element).copied())
        .unwrap_or_default()
}
/// The view whose `build` ran last.
pub(crate) fn builds<V>() {
    if metadata() {
        BUILT.set(Some(type_name::<V>()));
    }
}
/// The content of an element ran, which is that view if it was one.
pub(crate) fn built(tree: &Tree, e: u32) {
    if let Some(view) = BUILT.take() {
        let element = tree.heads[e as usize].birth;
        LOG.with_borrow_mut(|log| log.lives.entry(element).or_default().view = Some(view));
    }
}
/// The next frame of a window is only for the inspector, so it does not count if nothing else
/// changes.
pub(crate) fn asks_frame(window: WindowId) {
    LOG.with_borrow_mut(|log| log.unasked.insert(window.number()));
}
/// Why a follower runs now, once.
#[inline]
pub(crate) fn take(f: &Follower) -> Why {
    if !is_on() {
        return None;
    }
    LOG.with_borrow_mut(|log| log.links.remove(f))
}
/// Until this is dropped, what changes has the cause of a follower, which runs now.
pub(crate) struct Because(Option<Why>);
impl Because {
    #[inline]
    pub fn binding(tree: &Tree, f: &Follower) -> Self {
        if tree.marks.recording {
            Self::of(f)
        } else {
            Self(None)
        }
    }
    /// Ends it before its scope does.
    #[inline]
    pub fn end(self) {}
    #[inline]
    pub fn of(f: &Follower) -> Self {
        Self(is_on().then(|| NOW.replace(take(f))))
    }
}
impl Drop for Because {
    #[inline]
    fn drop(&mut self) {
        if let Some(before) = self.0.take() {
            NOW.set(before);
        }
    }
}
/// Keep the result beside the tree being marked. Otherwise each paint
/// and layout mark needs a thread-local lookup even with tracing off.
pub(crate) struct Marks {
    recording: bool,
    outcome: Outcome,
}
impl Marks {
    pub fn new() -> Self {
        Self {
            recording: is_on(),
            outcome: Outcome::Same,
        }
    }
    #[inline]
    pub fn layout(&mut self) {
        self.outcome = Outcome::LaidOut;
    }
    #[inline]
    pub fn paint(&mut self) {
        self.outcome = self.outcome.max(Outcome::Painted);
    }
}
/// One run for an element. It has to end before another one of the same element starts.
pub(crate) struct Run(Outcome);
impl Run {
    #[inline]
    pub fn start(tree: &mut Tree) -> Self {
        Self(std::mem::replace(&mut tree.marks.outcome, Outcome::Same))
    }
    /// It gave a property to an element.
    #[inline]
    pub fn set(self, tree: &mut Tree, e: u32, setting: &Setting) {
        if tree.marks.recording {
            let element = tree.heads[e as usize].birth;
            self.ran(&mut tree.marks, element, Property::Set(setting.target()));
        }
    }
    /// The part, list or canvas `f` ran.
    #[inline]
    pub fn end(self, tree: &mut Tree, f: &Follower) {
        if !tree.marks.recording {
            return;
        }
        let property = if tree.each(f.element).is_some() {
            Property::Rows
        } else if tree.drawing(f.element).is_some() {
            // It draws later in the frame.
            tree.marks.paint();
            Property::Drawing
        } else {
            Property::Content
        };
        self.ran(
            &mut tree.marks,
            tree.heads[f.element as usize].birth,
            property,
        );
    }
    fn ran(self, marks: &mut Marks, element: u32, property: Property) {
        let outcome = marks.outcome;
        // What contains this run gets it too.
        marks.outcome = outcome.max(self.0);
        let effect = Effect {
            element,
            property,
            link: NOW.with_borrow(Clone::clone),
            outcome,
            at: Instant::now(),
        };
        LOG.with_borrow_mut(|log| log.note(effect));
    }
}
impl Log {
    fn note(&mut self, effect: Effect) {
        let life = self.lives.entry(effect.element).or_default();
        life.runs = life.runs.saturating_add(1);
        life.idle += u32::from(effect.outcome == Outcome::Same);
        if effect.outcome != Outcome::Same && effect.link.is_some() {
            if self.recent.len() >= PROPERTIES {
                // Most of them are of elements that are gone.
                self.recent.clear();
            }
            let key = (effect.element, effect.property);
            let recent = self.recent.entry(key).or_default();
            if recent.len() == RECENT {
                recent.remove(0);
            }
            recent.push(effect.clone());
        }
        match self.effects.len() < EFFECTS {
            true => self.effects.push(effect),
            false => self.more_effects += 1,
        }
    }
}
/// The last changes of an element, the newest first.
pub(crate) fn recent(element: u32) -> Vec<Effect> {
    let mut all = LOG.with_borrow(|log| {
        let all = log.recent.iter().filter(|(key, _)| key.0 == element);
        all.flat_map(|(_, effects)| effects.iter().cloned())
            .collect::<Vec<_>>()
    });
    all.sort_by_key(|effect| std::cmp::Reverse(effect.at));
    all
}

#[derive(Clone, Copy)]
pub(crate) enum Phase {
    Evaluation,
    Layout,
    Preparation,
}
/// The times of the frame that runs, if somebody wants them.
pub(crate) struct Clock(Option<Running>);
struct Running {
    start: Instant,
    last: Instant,
    times: Times,
    reasons: Vec<&'static str>,
}
impl Clock {
    pub fn start(window: &mut Window) -> Self {
        window.tree.marks.recording = is_on();
        Self(window.tree.marks.recording.then(|| {
            let now = Instant::now();
            FRAME.set(FRAME.get().wrapping_add(1));
            Running {
                start: now,
                last: now,
                times: Times::default(),
                reasons: window.frame_reasons(),
            }
        }))
    }
    /// The time since the last call belongs to `phase`.
    #[inline]
    pub fn add(&mut self, phase: Phase) {
        if let Some(running) = &mut self.0 {
            let now = Instant::now();
            let time = now - std::mem::replace(&mut running.last, now);
            *match phase {
                Phase::Evaluation => &mut running.times.evaluation,
                Phase::Layout => &mut running.times.layout,
                Phase::Preparation => &mut running.times.preparation,
            } += time;
        }
    }
    /// Keeps the frame.
    pub fn end(self, window: &Window, counts: FrameCounts) {
        let Some(running) = self.0 else {
            return;
        };
        let is_waiting = window.needs_frame();
        let continues = window.goes_on();
        let (queue, window) = (window.id, window.identity);
        LOG.with_borrow_mut(|log| {
            // What waits for the next frame, or for another window, still needs its cause.
            if !is_waiting {
                log.links.retain(|f, _| f.window != queue);
            }
            if log.links.len() > MOST_LINKS {
                log.links.clear();
            }
            log.entities.clear();
            let causes = std::mem::take(&mut log.causes);
            let effects = std::mem::take(&mut log.effects);
            let more_causes = std::mem::take(&mut log.more_causes);
            let more_effects = std::mem::take(&mut log.more_effects);
            // Debug builds look for changes that nothing follows in frames of their own.
            let work = FrameCounts { draws: 0, ..counts };
            let is_idle = running.reasons.is_empty() && work == FrameCounts::default();
            let is_unasked = log.unasked.remove(&window.number()) || is_idle;
            if is_unasked && causes.is_empty() && effects.is_empty() {
                return;
            }
            log.number += 1;
            let frames = log.frames.entry(window.number()).or_default();
            if frames.len() == FRAMES {
                frames.pop_front();
            }
            frames.push_back(Record {
                number: log.number,
                start: running.start,
                times: running.times,
                counts,
                reasons: running.reasons,
                causes,
                more_causes,
                effects,
                more_effects,
                dropped: 0,
                continues,
            });
        });
    }
}
/// Adds what the host did for the last frame of a window: drawing it took until now.
pub(crate) fn drawn(window: WindowId, interval: f64) {
    let interval = match interval > 0. {
        true => Duration::from_secs_f64(interval),
        false => crate::devtools::USUAL_INTERVAL,
    };
    if !matches!(Wanted::get(), Wanted::Watching | Wanted::Yes) {
        return;
    }
    LOG.with_borrow_mut(|log| {
        let Some(frames) = log.frames.get_mut(&window.number()) else {
            return;
        };
        let before = frames.len().checked_sub(2).and_then(|at| {
            let frame = &frames[at];
            frame.continues.then_some(frame.start)
        });
        let Some(frame) = frames.back_mut().filter(|f| f.times.painting.is_zero()) else {
            return;
        };
        let busy = frame.start.elapsed();
        frame.times.painting = busy.saturating_sub(frame.times.total());
        frame.dropped = dropped(busy, before.map(|at| frame.start - at), interval);
    });
}
/// Followers whose cause is kept. More of them wait only for windows that draw nothing.
const MOST_LINKS: usize = 1 << 16;
/// A longer gap between frames is a pause, such as a hidden window, and no lost frames.
const PAUSE: Duration = Duration::from_secs(1);
/// Refreshes lost to a frame that kept the CPU busy for `busy`. `gap` is the time since the frame
/// before, if that one asked for this one at once.
fn dropped(busy: Duration, gap: Option<Duration>, interval: Duration) -> u32 {
    let intervals = |time: Duration| time.as_secs_f64() / interval.as_secs_f64();
    let late = gap
        .filter(|gap| *gap < PAUSE)
        .map_or(0., |gap| intervals(gap).round() - 1.);
    late.max(intervals(busy).floor()) as u32
}
/// The frames of a window from a number on, the oldest first, and the number of the next frame.
pub(crate) fn frames_since(window: WindowId, since: u64) -> (Vec<Record>, u64) {
    LOG.with_borrow(|log| {
        let all = log.frames.get(&window.number()).into_iter().flatten();
        let new = all.filter(|frame| frame.number >= since);
        (new.cloned().collect(), log.number + 1)
    })
}
/// The number of the last frame of any window.
pub(crate) fn last_number() -> u64 {
    LOG.with_borrow(|log| log.number)
}
/// The window is closed.
pub(crate) fn forget(window: WindowId) {
    // The log is gone while the thread ends.
    let _ = LOG.try_with(|log| log.borrow_mut().frames.remove(&window.number()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_demand_keeps_metadata_and_respects_continuous_tracing() {
        Wanted::set(Wanted::No);
        on_demand();
        assert!(metadata());
        assert!(!is_on());
        let info = Info::new(Site::here());
        assert!(
            CHANGES
                .with(|c| changed(c, 1, &info, Site::here()))
                .is_none()
        );
        watching(true);
        assert!(
            CHANGES
                .with(|c| changed(c, 1, &info, Site::here()))
                .is_some()
        );
        quietly(|| {
            assert!(!metadata());
            assert!(!is_on());
        });
        watching(false);
        assert!(metadata());
        assert!(!is_on());
        assert!(
            CHANGES
                .with(|c| changed(c, 1, &info, Site::here()))
                .is_none()
        );
        assert_eq!(info.sets.get(), 1);
        turn_on();
        on_demand();
        watching(false);
        assert!(is_on());
    }

    #[test]
    fn lost_refreshes_are_counted_but_not_pauses() {
        let ms = Duration::from_millis;
        assert_eq!(dropped(ms(5), None, ms(10)), 0);
        assert_eq!(dropped(ms(25), None, ms(10)), 2);
        assert_eq!(dropped(ms(5), Some(ms(10)), ms(10)), 0);
        assert_eq!(dropped(ms(5), Some(ms(41)), ms(10)), 3);
        assert_eq!(dropped(ms(5), Some(ms(3000)), ms(10)), 0);
    }
}
