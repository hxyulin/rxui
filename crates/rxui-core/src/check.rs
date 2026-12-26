//! Debug builds run everything again after a change, and warn if the result differs from the
//! screen. This finds plain fields that nothing follows.
#![cfg(debug_assertions)]
use crate::{
    canvas::Canvas,
    each::Each,
    follow::{self, Follower, Track, touched},
    input::On,
    record::{
        Bound, NO_PARENT, Node, NodeContent, OwnSpec, Setting, Site, Target, found_mistake, report,
    },
    refs::ElementRef,
    scene::Color,
    scroll::ScrollAxes,
    style::{Length, Look, Style},
    text::TextEngine,
    tree::{Kind, NONE, What},
    window::Window,
    words::Out,
};
use log::Level;
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
};

/// A part with fewer elements costs too little for a warning.
const LARGE: usize = 32;
/// How often a large part can change nothing before the warning. A listener in it can have changed,
/// which nobody sees.
const IDLE_RUNS: u32 = 3;

pub(crate) struct Checks {
    on: bool,
    /// The next part runs because something changed that it reads.
    expects_change: bool,
    /// How often parts ran one after the other without a change.
    idle_runs: HashMap<Site, u32>,
    /// The state of [`touched`] at the last check.
    at: u32,
    /// Listeners that ran since then, up to two, and whether they changed anything.
    listened: Cell<Listened>,
    /// The state of [`follow::loose_changes`] at the last check.
    loose: u32,
    reported: HashSet<Site>,
}
#[derive(Clone, Copy, Default)]
enum Listened {
    #[default]
    None,
    One(Site),
    Several,
}
impl Default for Checks {
    fn default() -> Self {
        Self {
            on: true,
            expects_change: false,
            idle_runs: HashMap::new(),
            at: 0,
            listened: Cell::default(),
            loose: follow::loose_changes(),
            reported: HashSet::new(),
        }
    }
}
impl Checks {
    pub fn expect_change(&mut self) {
        self.expects_change = self.on;
    }
    /// Runs a listener of the application.
    pub fn listen(&self, site: Site, f: impl FnOnce()) {
        let before = touched();
        f();
        if touched() != before {
            self.listened.set(match self.listened.get() {
                Listened::None => Listened::One(site),
                Listened::One(old) if old == site => Listened::One(site),
                _ => Listened::Several,
            });
        }
    }
    /// Whether something can have changed that nothing follows, by a listener of this window or
    /// because a build has read it. Without a frame, nobody would look.
    pub fn is_needed(&self) -> bool {
        self.on
            && (self.loose != follow::loose_changes()
                || !matches!(self.listened.get(), Listened::None))
    }
    /// Takes everything as it is now, because a mistake was reported already.
    pub fn skip(&mut self) {
        self.at = touched();
    }
    pub fn take_expected(&mut self) -> bool {
        std::mem::take(&mut self.expects_change)
    }
}
const PLAIN: &str = "a plain field or a value that `build` read changed, but nothing follows it \
                     here. Bind a `Value`, or read it in a function, such as that of `ui.text` or \
                     `ui.part`. For the first state only, use `ui.keep`";
const CAPTURED: &str = "the functions of a row captured something that is different now, and keep the \
                        old one. Read it from `this` inside of the function";
const DRAWN: &str = "a canvas would draw something else now. `Plot::sample_at` does not follow its \
                     series, but `Series::samples` does. Call `cx.notify()` after changing a plain \
                     field";
const FORGOTTEN: &str =
    "this would give another result now. Call `cx.notify()` after changing a plain field";

fn quietly<R>(f: impl FnOnce() -> R) -> Option<R> {
    quietly_as(Track::Off, f)
}
fn quietly_as<R>(track: Track, f: impl FnOnce() -> R) -> Option<R> {
    // The real run has reported a panic already.
    let run = || follow::run(Follower::NOBODY, Follower::NOBODY, track, f).0;
    let run = || catch_unwind(AssertUnwindSafe(run)).ok();
    #[cfg(target_arch = "wasm32")]
    return crate::value::without_wake(run);
    #[cfg(not(target_arch = "wasm32"))]
    run()
}

/// Reports what was written but does nothing.
pub(crate) fn check_nodes(nodes: &[Node]) {
    let mut named: Vec<&ElementRef> = Vec::new();
    for node in nodes {
        for name in node.references.iter().flat_map(|r| &r.names) {
            if named.contains(&name) {
                report(
                    node.site,
                    "another element here has the same reference, so `cx.focus` and `cx.reveal` \
                     find only one of them. Give each its own `ElementRef`",
                );
            }
            named.push(name);
        }
        let (look, layout) = (&node.style.look, &node.style.layout);
        let usual = node.kind.style();
        let is_bound = |target| node.binds.iter().any(|b| b.2 == target);
        let listens = |on| node.listeners.iter().any(|l| l.on == on);
        if look.cuts_corner() {
            report(
                node.site,
                "a border on some sides does not follow round corners. It ends where they start",
            );
        }
        let parent = nodes.get(node.parent as usize).map(|n| n.kind);
        if matches!(
            parent,
            Some(Kind::Row | Kind::Column | Kind::Wrap | Kind::Scroll)
        ) && (layout.offset != [0.; 2] || is_bound(Target::Offset))
        {
            report(
                node.site,
                "`offset` only works for a child of a `stack`. Use `translate` to move the \
                 picture of an element, or a margin to move its place",
            );
        }
        let parent = nodes.get(node.parent as usize);
        if let Some(parent) = parent.filter(|p| p.kind == Kind::Scroll) {
            let axes = match parent.own.as_deref() {
                Some(OwnSpec::Area(area)) => area.axes,
                _ => ScrollAxes::default(),
            };
            let fills = |axis: usize| {
                let kind = |style: &Style| style.layout.size[axis].kind;
                axes.scrolls()[axis]
                    && !is_bound([Target::Width, Target::Height][axis])
                    && kind(&node.style) == Length::FILL
                    && kind(&usual) != Length::FILL
            };
            if fills(0) || fills(1) {
                report(
                    node.site,
                    "this cannot fill the direction in which the area around it scrolls, because \
                     there is no end. It is as large as its content. Give it a size, or leave out \
                     `fill_height()` or `fill_width()`",
                );
            }
        }
        let has_color = !matches!(look.border_color, Color::NONE)
            && look.border_color != usual.look.border_color
            || is_bound(Target::BorderColor);
        // The kinds of buttons set all colors.
        if has_color
            && !matches!(node.kind, Kind::Button | Kind::Input)
            && look.borders == [0.; 4]
            && !node.has_border
            && !is_bound(Target::Border)
        {
            report(node.site, "`border_color` shows nothing without a `border`");
        }
        let takes_focus = look.focusable & (Look::TAKES_FOCUS | Look::PRESSABLE) == 1;
        if takes_focus
            && !matches!(node.kind, Kind::Button | Kind::Input)
            && listens(On::Click)
            && !listens(On::Key)
            && !listens(On::RawKey)
        {
            report(
                node.site,
                "this can have the keyboard focus, but no key clicks it. Use `pressable()` \
                 instead of `focusable(true)`",
            );
        }
        if node.needs_show
            && layout.size == usual.layout.size
            && layout.min == usual.layout.min
            && look.background == Color::NONE
            && look.borders == [0.; 4]
            && node.binds.is_empty()
        {
            report(
                node.site,
                "this container has no content and nothing to see. Its children belong into \
                 `.show(|ui| ..)`",
            );
        }
    }
}

/// Something that a function of `on_mount` added to its entity, where it was, and whether it still
/// lives.
struct Added(Site, u32, Box<dyn Fn() -> bool>);
thread_local! {
    static IS_MOUNTING: Cell<bool> = const { Cell::new(false) };
    static ADDED: RefCell<Vec<Added>> = const { RefCell::new(Vec::new()) };
}
/// So many live ones from one line are a mistake. A view in two windows has two, and one that ends
/// soon can still be there.
const MOST_ADDED: usize = 3;

/// Runs a function of `on_mount` or `on_unmount`.
pub(crate) fn mount(f: &dyn Fn()) {
    let known = ADDED.with_borrow(Vec::len);
    let before = IS_MOUNTING.replace(true);
    let done = catch_unwind(AssertUnwindSafe(f));
    IS_MOUNTING.set(before);
    if let Err(panic) = done {
        resume_unwind(panic);
    }
    ADDED.with_borrow_mut(|all| {
        if all.len() == known {
            return;
        }
        all.retain(|a| (a.2)());
        for a in &*all {
            if all.iter().filter(|b| (a.0, a.1) == (b.0, b.1)).count() == MOST_ADDED {
                report(
                    a.0,
                    "each `on_mount` adds this again, and the earlier ones still run. Keep the \
                     task of `Reaction::into_task` or the sender in a field, or add it once in \
                     `Entity::new_with`",
                );
            }
        }
    });
}
/// Notes a handler or a sender that an entity got.
pub(crate) fn note_added(site: Site, entity: u32, is_live: impl Fn() -> bool + 'static) {
    if IS_MOUNTING.get() {
        ADDED.with_borrow_mut(|all| all.push(Added(site, entity, Box::new(is_live))));
    }
}

thread_local! {
    /// Numbers of colors without a value that were reported already.
    static MISSING: RefCell<HashSet<u32>> = RefCell::default();
}
impl Window {
    /// Reports colors of the theme that have no value, once for each number.
    pub(crate) fn check_colors(&self, count: usize) {
        use crate::{scene::Kind, theme};
        // The entries after a shape are numbers, and have the kind of an empty one.
        let shown = self.tree.scene.data.iter();
        let shown = shown.filter(|i| i.space_kind >> 24 != Kind::Empty as u32);
        let used = shown.flat_map(|i| [i.color, i.border_color]);
        for at in used.filter_map(Color::theme_index) {
            if at as usize >= count && MISSING.with_borrow_mut(|m| m.insert(at)) {
                let name = match theme::COLORS.len() <= at as usize && at >= theme::RESERVED {
                    true => format!("`theme::own_color({})`", at - theme::RESERVED),
                    false => format!("the color {at}"),
                };
                log::warn!("the theme has no value for {name}, so it is magenta");
            }
        }
    }
    /// Turns the check of debug builds on or off. It costs as much as building everything.
    /// A release build has no check, and this does nothing there.
    pub fn set_checks(&mut self, on: bool) {
        self.checks.on = on;
    }
    /// Warns if a large part ran again and again, but nothing differs.
    pub(crate) fn check_part(&mut self, e: u32, nodes: &[Node]) {
        let scope = self.tree.extra(e).and_then(|x| x.scope.as_ref());
        let Some(site) = scope.map(|s| s.site).filter(|_| nodes.len() >= LARGE) else {
            return;
        };
        if self.difference(e, nodes, site).is_some() {
            self.checks.idle_runs.remove(&site);
            return;
        }
        let runs = self.checks.idle_runs.entry(site).or_default();
        *runs += 1;
        if *runs == IDLE_RUNS {
            let message = format!(
                "a part with {} elements ran {IDLE_RUNS} times and changed nothing. It reads \
                 something that changes often. Read it in a binding, or derive what the part needs",
                nodes.len()
            );
            found_mistake(site, Level::Warn, &message);
        }
    }
    pub(crate) fn check(&mut self, text: &mut dyn TextEngine) {
        let now = touched();
        // What waits for the next frame differs for a good reason.
        if self.checks.at == now {
            self.checks.listened.take();
            self.checks.loose = follow::loose_changes();
        }
        let waits = self.has_queued() || !self.tree.resized.is_empty() || !self.canvases.is_empty();
        if !self.checks.on || self.checks.at == now || waits {
            return;
        }
        self.checks.at = now;
        self.checks.loose = follow::loose_changes();
        let listened = self.checks.listened.take();
        let mut found = Vec::new();
        // What a whole build or template finds is often a function that is in `found` already.
        let mut wider = Vec::new();
        for e in 0..self.tree.heads.len() as u32 {
            if self.tree.heads[e as usize].birth == 0 || !self.tree.is_here(e) {
                continue;
            }
            self.home = self.tree.queue_of(e);
            let Some(extra) = self.tree.extra(e) else {
                continue;
            };
            for bind in &extra.binds {
                let mut out = Out::default();
                let setting = quietly(|| bind.run.run(&mut out));
                if setting.is_some_and(|s| !self.shows(e, s, &out)) {
                    found.push((bind.site, FORGOTTEN));
                }
            }
            let Some(scope) = &extra.scope else {
                continue;
            };
            if let What::Popup(_) = scope.what {
                // Its content is checked where it is.
                continue;
            }
            if let What::Canvas(draw, drawing) = &scope.what {
                let size = self.tree.geometry[e as usize].size;
                let mut canvas = Canvas::new(text, size, self.around().theme.clone(), drawing);
                let done = quietly_as(Track::Signature(0), || draw(&mut canvas));
                if done.is_some() && !canvas.drawing.is_same(drawing) {
                    found.push((scope.site, DRAWN));
                }
                continue;
            }
            if let What::Movable(_) = scope.what {
                continue;
            }
            let mut rec = self.recorder(scope.states.clone());
            rec.last_variant = scope.variant.clone();
            let message = match &scope.what {
                What::Build(_) => PLAIN,
                _ => FORGOTTEN,
            };
            let size = self.tree.geometry[e as usize].size;
            let track = match scope.what {
                What::Build(_) => Track::Build,
                _ => Track::Off,
            };
            let done = quietly_as(track, || match &scope.what {
                What::Part(_) if scope.condition.as_ref().is_some_and(|c| !(c.run)()) => {}
                What::Build(fill) | What::Part(fill) => fill(&mut rec),
                What::Sized(fill) => fill(&mut rec, size),
                What::Each(_) | What::Popup(_) | What::Canvas(..) | What::Movable(_) => {}
            });
            if let What::Each(each) = &scope.what {
                self.check_rows(each, &mut found);
            } else if done.is_some() {
                if let Some(site) = self.difference(e, &rec.nodes, scope.site) {
                    match scope.what {
                        What::Build(_) => wider.push((site, message)),
                        _ => found.push((site, message)),
                    }
                }
                self.check_captured(e, &rec.nodes, &mut wider);
            }
        }
        self.home = self.id;
        for (site, message) in found.into_iter().chain(wider) {
            if self.checks.reported.insert(site) {
                let listener = match listened {
                    Listened::One(at) => {
                        format!(". Only the listener at {at} ran before this")
                    }
                    _ => String::new(),
                };
                found_mistake(site, Level::Warn, &format!("{message}{listener}"));
            }
        }
    }
    /// Whether an element has a property already.
    fn shows(&self, e: u32, setting: Setting, out: &Out) -> bool {
        if let Setting::Text = setting {
            let words = &self.tree.texts[e as usize];
            return words.as_str() == out.as_str() && words.spans() == out.spans;
        }
        if let Setting::Image = setting {
            return self.tree.texts[e as usize].image() == out.image.as_ref();
        }
        let now = self.tree.named_style(e);
        let mut style = *now;
        setting.apply(&mut style);
        style == *now
    }
    fn check_rows(&self, each: &Each, found: &mut Vec<(Site, &'static str)>) {
        for &record in &each.order {
            let base = each.records[record as usize].base;
            let template = each.template_of(record);
            for (n, bind) in template.binds.iter().enumerate() {
                let mut out = Out::default();
                let n = template.first_bind + n as u16;
                let setting = quietly(|| each.rows.run(n, record, &mut out));
                if setting.is_some_and(|s| !self.shows(base + bind.part, s, &out)) {
                    found.push((bind.site, FORGOTTEN));
                }
            }
        }
    }
    /// Compares the functions of new templates with the rows, which still have the old ones.
    fn check_captured(&self, parent: u32, nodes: &[Node], found: &mut Vec<(Site, &'static str)>) {
        for (e, node) in self.pairs(parent, nodes) {
            let (Some(NodeContent::Each(new, rows)), Some(each)) =
                (&node.content, self.tree.each(e))
            else {
                continue;
            };
            let same = |(a, b): (&Vec<Node>, &Vec<Node>)| same_template(a, b);
            if new.len() != each.nodes.len()
                || !new.iter().zip(&*each.nodes).all(same)
                || !rows.copy_rows(&*each.rows)
            {
                continue;
            }
            for &record in &each.order {
                let base = each.records[record as usize].base;
                let template = each.template_of(record);
                for (n, bind) in (template.first_bind..).zip(&template.binds) {
                    let mut out = Out::default();
                    let setting = quietly(|| rows.run(n, record, &mut out));
                    if setting.is_some_and(|s| !self.shows(base + bind.part, s, &out)) {
                        found.push((bind.site, CAPTURED));
                    }
                }
                for (e, part) in (base..).zip(&template.parts) {
                    let Some((n, site)) = part.content else {
                        continue;
                    };
                    let scope = self.tree.extra(e).and_then(|x| x.scope.as_ref());
                    let states = scope.map_or_else(Vec::new, |s| s.states.clone());
                    let mut rec = self.recorder(states);
                    let done = quietly(|| rows.part(n, record)(&mut rec));
                    if done.is_some()
                        && let Some(site) = self.difference(e, &rec.nodes, site)
                    {
                        found.push((site, CAPTURED));
                    }
                }
            }
        }
    }
    /// The element of each node that has the same place and kind.
    fn pairs<'a>(&self, parent: u32, nodes: &'a [Node]) -> Vec<(u32, &'a Node)> {
        let mut places = vec![(parent, self.tree.links[parent as usize].first)];
        let mut pairs = Vec::new();
        for node in nodes {
            let at = match node.parent {
                NO_PARENT => 0,
                parent => parent as usize + 1,
            };
            let e = places[at].1;
            if e == NONE || self.tree.heads[e as usize].kind != node.kind {
                break;
            }
            places[at].1 = self.tree.links[e as usize].next;
            let inside = match node.content {
                Some(_) => NONE,
                None => self.tree.links[e as usize].first,
            };
            places.push((e, inside));
            pairs.push((e, node));
        }
        pairs
    }
    /// Finds the first place where recorded content and the elements differ.
    fn difference(&self, parent: u32, nodes: &[Node], site: Site) -> Option<Site> {
        // The element of each node, and its next child.
        let mut places = vec![(parent, self.tree.links[parent as usize].first)];
        for node in nodes {
            let at = match node.parent {
                NO_PARENT => 0,
                parent => parent as usize + 1,
            };
            let e = places[at].1;
            if e == NONE || self.tree.heads[e as usize].kind != node.kind {
                return Some(node.site);
            }
            let (mut style, mut text) = (node.style, node.text.clone());
            for (bound, ..) in &node.binds {
                let mut out = Out::default();
                if let Bound::View(run) = bound {
                    match quietly(|| run.run(&mut out))? {
                        Setting::Text => text = out.words(),
                        Setting::Image => text = crate::words::Words::of_image(out.image.take()),
                        setting => setting.apply(&mut style),
                    }
                }
            }
            let extra = self.tree.extra(e);
            let same_rows = match (&node.content, self.tree.each(e)) {
                (Some(NodeContent::Each(new, _)), Some(each)) => {
                    new.len() == each.nodes.len()
                        && new
                            .iter()
                            .zip(&*each.nodes)
                            .all(|(a, b)| same_template(a, b))
                }
                _ => true,
            };
            if style != *self.tree.named_style(e)
                || !text.is_same(&self.tree.texts[e as usize])
                || extra.and_then(|x| x.key) != node.key
                || !same_rows
            {
                return Some(node.site);
            }
            places[at].1 = self.tree.links[e as usize].next;
            let inside = match node.content {
                Some(_) => NONE,
                None => self.tree.links[e as usize].first,
            };
            places.push((e, inside));
        }
        places.iter().any(|p| p.1 != NONE).then_some(site)
    }
}
fn same_template(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.kind == b.kind
                && a.parent == b.parent
                && a.style == b.style
                && a.text.is_same(&b.text)
        })
}
