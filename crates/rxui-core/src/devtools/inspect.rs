//! What the tools know about a window, as owned data.
use super::names;
use crate::{
    Role, Window,
    follow::Follower,
    record::{Site, Target},
    scene::Color,
    style::{LayoutStyle, Length, Look},
    theme,
    trace::{self, Info, Outcome},
    tree::{Kind, NONE, What, flag},
};

/// Left, top, width and height in the window, in logical pixels.
pub type Rect = [f32; 4];
/// Rows of a list that is not virtual, from which on it is worth a hint.
const MANY_ROWS: usize = 100;

/// The state of one window at one moment.
#[derive(Clone, Debug, Default)]
pub struct Inspection {
    /// Width and height of the window.
    pub viewport: [f32; 2],
    /// In the order of the tree, each parent before its children. A popup comes after the element that
    /// it is next to.
    pub elements: Vec<Inspected>,
    /// The element with the keyboard focus.
    pub focus: Option<u32>,
    pub problems: Vec<Problem>,
}
impl Inspection {
    pub fn element(&self, id: u32) -> Option<&Inspected> {
        self.elements.iter().find(|e| e.id == id)
    }
    /// From the closest parent to the root.
    pub fn parents(&self, id: u32) -> impl Iterator<Item = &Inspected> {
        let around = self.element(id).map(|element| self.around(element));
        around.into_iter().flatten()
    }
    /// Like [`Self::parents`], for an element of this inspection.
    fn around(&self, element: &Inspected) -> impl Iterator<Item = &Inspected> {
        let parent = |element: &Inspected| self.elements.get(element.parent_at as usize);
        std::iter::successors(parent(element), move |e| parent(e))
    }
}
/// One element.
#[derive(Clone, Debug)]
pub struct Inspected {
    /// A number that no other element of the program has.
    pub id: u32,
    pub parent: Option<u32>,
    /// Where the parent is in the inspection, or [`NONE`].
    parent_at: u32,
    /// Where it is in the tree of the window.
    pub(super) e: u32,
    /// How many elements are around it.
    pub depth: usize,
    /// The key that the application gave it.
    pub key: Option<String>,
    pub(crate) kind: Kind,
    /// The type of the view that starts here.
    pub view: Option<&'static str>,
    pub role: Role,
    /// What assistive technology calls it. The value of an input is not in it.
    pub name: Option<String>,
    pub is_disabled: bool,
    pub rect: Rect,
    /// The part of `rect` that no area around it cuts off.
    pub visible: Option<Rect>,
    /// Left, top, right, bottom.
    pub padding: [f32; 4],
    pub border: [f32; 4],
    pub margin: [f32; 4],
    pub offset: [f32; 2],
    pub range: [f32; 2],
    /// Where the application wrote it, as `src/panel.rs:88`.
    pub place: Option<String>,
    /// How often its content or a property ran again, and how often without a difference.
    pub runs: u32,
    pub idle_runs: u32,
}
impl Inspected {
    /// Its role, or its kind where the role says nothing.
    pub fn label(&self) -> String {
        match self.role {
            Role::Container => kebab(&self.kind),
            role => kebab(&role),
        }
    }
    /// Its label with its key or its name, as the `rxui` command takes it.
    pub fn title(&self) -> String {
        let label = self.label();
        match (&self.key, &self.name) {
            (Some(key), _) => format!("{label} #{key}"),
            (None, Some(name)) => {
                let short: String = name.chars().take(MOST_NAME).collect();
                let rest = if short.len() < name.len() { "…" } else { "" };
                format!("{label} \"{short}{rest}\"")
            }
            (None, None) => label,
        }
    }
    pub fn kind_name(&self) -> String {
        kebab(&self.kind)
    }
    pub fn scrolls(&self) -> bool {
        self.range.iter().any(|range| *range > 0.)
    }
}
/// Letters of a name in [`Inspected::title`].
const MOST_NAME: usize = 40;
/// A role or a kind as commands write it: `text-input` for `TextInput`.
pub fn kebab(name: &impl std::fmt::Debug) -> String {
    let mut text = String::new();
    for c in format!("{name:?}").chars() {
        if c.is_uppercase() && !text.is_empty() {
            text.push('-');
        }
        text.extend(c.to_lowercase());
    }
    text
}
/// The type of a view or a value without the paths in it.
pub fn short_type(name: &str) -> String {
    let mut short = String::new();
    let mut word = String::new();
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() || c == '_' {
            word.push(c);
        } else if c == ':' && chars.next_if_eq(&':').is_some() {
            word.clear();
        } else {
            short += &std::mem::take(&mut word);
            short.push(c);
        }
    }
    short + &word
}

/// Something that is probably a mistake.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    /// Such as `cut-off`.
    pub kind: &'static str,
    pub message: String,
    /// None if it is not about one element of this window.
    pub element: Option<u32>,
    /// Where the code is.
    pub place: Option<String>,
}

/// A property of an element that differs from that of its kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Property {
    pub name: &'static str,
    /// None for the text of an input.
    pub value: String,
    /// Such as `voltage` or `a binding at src/panel.rs:88`. None if it stays as written.
    pub source: Option<String>,
}
/// What only one element shows.
#[derive(Clone, Debug, Default)]
pub struct Details {
    pub properties: Vec<Property>,
    /// Why it has its width and its height.
    pub sizes: [String; 2],
    /// The newest first.
    pub changes: Vec<Change>,
    /// Elements inside, with itself.
    pub elements: usize,
    /// Entries in the scene that they draw.
    pub instances: u32,
    pub description: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub ago: std::time::Duration,
    /// `voltage.set at src/link.rs:88 -> text -> painted`
    pub text: String,
}

/// A value, or several that the same code made.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceInfo {
    /// The name in the code, if it is known.
    pub name: Option<String>,
    /// Such as `Value<f32>`.
    pub kind: String,
    pub place: String,
    /// Tells values of one line apart.
    pub column: u32,
    /// How many the same code made.
    pub count: usize,
    pub followers: usize,
    pub sets: u64,
    /// In how many frames it changed.
    pub frames: u64,
    /// Where it was set last.
    pub set_at: Option<String>,
}

/// The name of a source: from the code that made it, from the code that set it, or its place.
fn source_name(made: Site, set: Option<Site>, is_derived: bool) -> String {
    names::made(made)
        .or_else(|| names::set(set?))
        .unwrap_or_else(|| match is_derived {
            true => format!("derived at {}", names::place(made)),
            false => format!("a value of {}", names::place(made)),
        })
}
/// `voltage.set at src/link.rs:88`
fn set_at(link: &trace::Link) -> String {
    let name = names::made(link.made).or_else(|| names::set(link.set));
    let name = name.map_or(String::new(), |name| name + ".");
    format!("{name}set at {}", names::place(link.set))
}
/// `voltage.set at src/link.rs:88`, with what followed from it.
pub(crate) fn chain(link: &trace::Link) -> String {
    let links = link.chain();
    let mut text = String::new();
    for (at, link) in links.iter().enumerate() {
        let name = names::made(link.made).or_else(|| names::set(link.set));
        let is_computed = link.set == link.made;
        text += &match (at, name) {
            (0, Some(name)) => format!("{name}.set at {}", names::place(link.set)),
            (0, None) => format!("set at {}", names::place(link.set)),
            (_, Some(name)) if is_computed => format!(" -> {name}"),
            (_, None) if is_computed => format!(" -> derived at {}", names::place(link.made)),
            (_, Some(name)) => format!(" -> {name}.set at {}", names::place(link.set)),
            (_, None) => format!(" -> set at {}", names::place(link.set)),
        };
    }
    text
}
pub(crate) fn effect(effect: &trace::Effect) -> String {
    let start = match &effect.link {
        Some(link) => chain(link) + " -> ",
        None => String::new(),
    };
    let (property, outcome) = (effect.property.name(), effect.outcome);
    match outcome {
        Outcome::Same => format!("{start}{property} -> no difference"),
        _ => format!("{start}{property} -> {}", outcome.name()),
    }
}

/// `voltage.set at src/link.rs:88`, with how often if that is more than once.
pub(crate) fn causes(frame: &trace::Record) -> Vec<String> {
    let mut counted: Vec<(String, u32)> = Vec::new();
    for cause in &frame.causes {
        let name = names::made(cause.made).or_else(|| names::set(cause.set));
        let name = name.map_or(String::new(), |name| name + ".");
        let text = format!("{name}set at {}", names::place(cause.set));
        // Several values can come from one line.
        match counted.iter_mut().find(|(other, _)| *other == text) {
            Some((_, times)) => *times += cause.times,
            None => counted.push((text, cause.times)),
        }
    }
    let causes = counted.into_iter().map(|(text, times)| match times {
        1 => text,
        times => format!("{text}, {times} times"),
    });
    let mut causes: Vec<_> = causes.collect();
    if causes.is_empty() {
        // The frame before, or one of another window, has counted the change.
        let effects = frame.effects.iter();
        for link in effects.filter_map(|effect| effect.link.as_ref()) {
            let first = link.chain().first().map(|link| set_at(link));
            causes.extend(first.filter(|first| !causes.contains(first)));
        }
    }
    if frame.more_causes > 0 {
        causes.push(format!("{} more", frame.more_causes));
    }
    causes
}

/// All values of the application that exist now. Those that are set most come first.
pub fn sources() -> Vec<SourceInfo> {
    let mut groups: std::collections::BTreeMap<_, SourceInfo> = Default::default();
    for (source, kind) in trace::sources() {
        let follow = source.follow();
        let info: &Info = &follow.info;
        // Of what comes from there, only a list that is collected belongs to the application.
        let is_collected = names::is_standard(info.made()) && !kind.contains("ListValue");
        if names::is_internal(info.made()) || is_collected {
            continue;
        }
        let place = names::place(info.made());
        let column = info.made().location().column();
        let group = groups.entry((place.clone(), column, kind));
        let group = group.or_insert_with(|| {
            let kind = short_type(kind);
            SourceInfo {
                name: names::made(info.made()).or_else(|| names::set(info.set.get()?)),
                kind: match follow.is_derived() {
                    true => kind
                        .replacen("ListValue", "DerivedList", 1)
                        .replacen("Value", "Derived", 1),
                    // The type behind the two that have a name outside.
                    false if kind == "Choice" => "Selection".to_owned(),
                    false => kind,
                },
                place,
                column,
                count: 0,
                followers: 0,
                sets: 0,
                frames: 0,
                set_at: None,
            }
        });
        group.count += 1;
        group.followers += follow.followers().len();
        group.sets += u64::from(info.sets.get());
        group.frames += u64::from(info.frames.get());
        group.set_at = info.set.get().map(names::place).or(group.set_at.take());
    }
    let mut all: Vec<_> = groups.into_values().collect();
    all.sort_by_key(|source| std::cmp::Reverse(source.sets));
    all
}

fn overlap(a: Rect, b: Rect) -> Rect {
    let [x, y] = [0, 1].map(|i| a[i].max(b[i]));
    let [w, h] = [0, 1].map(|i| ((a[i] + a[i + 2]).min(b[i] + b[i + 2]) - [x, y][i]).max(0.));
    [x, y, w, h]
}
pub(crate) fn contains(rect: Rect, at: [f32; 2]) -> bool {
    (0..2).all(|i| at[i] >= rect[i] && at[i] < rect[i] + rect[i + 2])
}
/// Two decimals are enough for a length, and keep the output short.
pub fn round(value: f32) -> f64 {
    (f64::from(value) * 100.).round() / 100.
}
fn color(color: Color) -> String {
    if let Some(at) = color.theme_index() {
        let named = theme::COLORS.iter().find(|c| c.1.theme_index() == Some(at));
        let name = named.map_or("a color of the application", |c| c.0);
        return match color.share() {
            share if share < 1. => format!("{name} at {:.0} %", share * 100.),
            _ => name.to_owned(),
        };
    }
    let [r, g, b, a] = color.straight(&[]);
    let byte = |part: f32| (part * 255.).round() as u8;
    match a {
        0. => "none".to_owned(),
        1. => format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b)),
        _ => format!(
            "#{:02x}{:02x}{:02x} at {:.0} %",
            byte(r),
            byte(g),
            byte(b),
            a * 100.
        ),
    }
}
fn numbers(values: &[f32]) -> String {
    let all = values.iter().map(|v| round(*v).to_string());
    match values.iter().all(|v| v == &values[0]) {
        true => round(values[0]).to_string(),
        false => all.collect::<Vec<_>>().join(", "),
    }
}

/// Goes through the elements of a window.
struct Walk<'a> {
    window: &'a Window,
    inspection: Inspection,
}
impl Walk<'_> {
    fn visit(
        &mut self,
        e: u32,
        // The number of the element around it, and its place in the inspection.
        parent: Option<(u32, u32)>,
        depth: usize,
        clip: Rect,
        view: Option<&'static str>,
    ) {
        let tree = &self.window.tree;
        let head = &tree.heads[e as usize];
        let kind = head.kind;
        let life = trace::life(head.birth);
        if tree.has_left(e) {
            return;
        }
        if kind == Kind::Group {
            let mut view = life.view.or(view);
            let mut child = tree.links[e as usize].first;
            while child != NONE {
                self.visit(child, parent, depth, clip, view.take());
                child = self.window.tree.links[child as usize].next;
            }
            let tree = &self.window.tree;
            let popup = tree.popups.iter().find(|p| p.holder == e);
            if let Some(popup) = popup.filter(|p| tree.has_popup(p)) {
                let [w, h] = tree.scene.size;
                self.visit(popup.element, parent, depth, [0., 0., w, h], None);
            }
            return;
        }
        let style = tree.style(e);
        let rect = tree.window_rect(e);
        let seen = overlap(rect, clip);
        let is_seen = (0..2).all(|i| {
            seen[i + 2] > 0.
                || rect[i + 2] == 0. && rect[i] >= clip[i] && rect[i] <= clip[i] + clip[i + 2]
        });
        let facts = self.window.facts_now(e);
        let name = Some(self.window.name_now(e, &facts)).filter(|name| !name.is_empty());
        let most = tree.most_scroll(e).map(|v| v as f32);
        let axes = tree.scrolling(e);
        let id = head.birth;
        let place = life.place.or_else(|| {
            let (list, record, part) = tree.row_of(e)?;
            let each = tree.each(list)?;
            Some(each.nodes[each.kind_of(record)].get(part as usize)?.site)
        });
        let at = self.inspection.elements.len() as u32;
        self.inspection.elements.push(Inspected {
            id,
            parent: parent.map(|(id, _)| id),
            parent_at: parent.map_or(NONE, |(_, at)| at),
            e,
            depth,
            key: self.window.tree.extra(e).and_then(|x| trace::key(x.key?)),
            kind,
            view: view.or(life.view),
            role: self.window.role(e),
            name,
            is_disabled: tree.is_disabled(e),
            rect,
            visible: is_seen.then_some(seen),
            padding: style.layout.padding,
            border: style.look.borders,
            margin: style.layout.margin,
            offset: tree.offset(e).map(|v| v as f32),
            range: [0, 1].map(|a| if axes[a] { most[a] } else { 0. }),
            place: place.map(names::place),
            runs: life.runs,
            idle_runs: life.idle,
        });
        let cuts = style.look.clip != 0 || kind.has_space();
        let clip = if cuts { seen } else { clip };
        let mut child = tree.links[e as usize].first;
        while child != NONE {
            self.visit(child, Some((id, at)), depth + 1, clip, None);
            child = self.window.tree.links[child as usize].next;
        }
    }
}

impl Window {
    /// The place of an element with this birth number.
    pub(crate) fn place_of(&self, id: u32) -> Option<u32> {
        let at = self.tree.heads.iter().position(|head| head.birth == id)?;
        (id != 0).then_some(at as u32)
    }
    /// Collects what the tools show. This visits every element.
    pub fn inspect(&self) -> Inspection {
        let [w, h] = self.tree.scene.size;
        let mut walk = Walk {
            window: self,
            inspection: Inspection {
                viewport: [w, h],
                focus: self.focused().map(|e| self.tree.heads[e as usize].birth),
                ..Inspection::default()
            },
        };
        walk.visit(self.tree.root, None, 0, [0., 0., w, h], None);
        let mut inspection = walk.inspection;
        inspection.problems = self.problems(&inspection);
        inspection
    }
    fn problems(&self, inspection: &Inspection) -> Vec<Problem> {
        let mut all = Vec::new();
        for element in &inspection.elements {
            let problem = |kind, message: String| Problem {
                kind,
                message,
                element: Some(element.id),
                place: element.place.clone(),
            };
            all.extend(
                self.layout_problem(inspection, element)
                    .map(|(kind, text)| problem(kind, text)),
            );
            all.extend(
                self.list_problem(element.e)
                    .map(|text| problem("not-virtual", text)),
            );
        }
        // Problems of the layout that cause others come first.
        all.sort_by_key(|problem| match problem.kind {
            "cannot-scroll" => 0,
            "no-width" | "no-height" => 1,
            "cut-off" => 2,
            _ => 3,
        });
        all.extend(code_problems());
        all
    }
    fn layout_problem(
        &self,
        inspection: &Inspection,
        element: &Inspected,
    ) -> Option<(&'static str, String)> {
        let [w, h] = inspection.viewport;
        // What cuts it, and does not scroll there.
        let limit = |axis: usize| {
            let mut limit = [0., 0., w, h];
            for parent in inspection.around(element) {
                let is_popup = matches!(parent.kind, Kind::Popup | Kind::Dialog);
                if parent.range[axis] > 0. {
                    return None;
                }
                let cuts = self.tree.style(parent.e).look.clip != 0 || parent.kind.has_space();
                if cuts {
                    limit = overlap(limit, parent.rect);
                }
                if is_popup {
                    break;
                }
            }
            Some([limit[axis], limit[axis] + limit[axis + 2]])
        };
        let over = |axis: usize| {
            let Some([start, end]) = limit(axis) else {
                return 0.;
            };
            let (from, to) = (
                element.rect[axis],
                element.rect[axis] + element.rect[axis + 2],
            );
            let hidden = (start - from).max(0.) + (to - end).max(0.);
            // Half a pixel is a matter of rounding.
            if hidden > 0.5 {
                hidden.min(to - from)
            } else {
                0.
            }
        };
        if element.kind.scrolls() && !element.scrolls() {
            let is_past = [over(0), over(1)].iter().any(|over| *over > 0.);
            return is_past.then(|| {
                let text = "it cannot scroll and reaches past what is around it or the window";
                ("cannot-scroll", text.to_owned())
            });
        }
        if element.kind == Kind::Sized {
            for (axis, kind, name) in [(0, "no-width", "width"), (1, "no-height", "height")] {
                if element.rect[axis + 2] <= 0. {
                    return Some((
                        kind,
                        format!("it has no {name}, so its content cannot be seen"),
                    ));
                }
            }
        }
        let is_control = !matches!(
            element.role,
            Role::Container
                | Role::Group
                | Role::Label
                | Role::Image
                | Role::Video
                | Role::Canvas
                | Role::Heading
                | Role::Popup
                | Role::Dialog
                | Role::List
                | Role::ListItem
                | Role::Status
                | Role::Table
                | Role::TableRow
                | Role::TableCell
                | Role::Form
        );
        let hidden = [over(0), over(1)];
        if !is_control || hidden == [0.; 2] {
            return None;
        }
        let sides = [(hidden[0], "width"), (hidden[1], "height")];
        let sides = sides.iter().filter(|side| side.0 > 0.);
        let sides = sides.map(|(by, side)| format!("{} of its {side}", round(*by)));
        let sides = sides.collect::<Vec<_>>().join(" and ");
        Some(("cut-off", format!("{sides} is cut off and out of reach")))
    }
    fn list_problem(&self, e: u32) -> Option<String> {
        let tree = &self.tree;
        let mut child = tree.links[e as usize].first;
        while child != NONE {
            let is_group = tree.heads[child as usize].kind == Kind::Group;
            if let Some(each) = tree
                .each(child)
                .filter(|each| is_group && each.range.is_none())
                && each.order.len() >= MANY_ROWS
            {
                let heights = each.order.iter().map(|record| {
                    let base = each.records[*record as usize].base;
                    let rect = tree.window_rect(base);
                    rect[1] + rect[3] > 0. && rect[1] < self.tree.scene.size[1]
                });
                let shown = heights.filter(|is_shown| *is_shown).count();
                if shown * 2 < each.order.len() {
                    return Some(format!(
                        "it has {} rows and shows {shown}. `ui.list` makes only the rows that show",
                        each.order.len()
                    ));
                }
            }
            child = tree.links[child as usize].next;
        }
        None
    }

    /// What only the tools for one element show.
    pub fn details(&self, id: u32) -> Option<Details> {
        let e = self.place_of(id)?;
        let mut details = Details {
            sizes: [self.size_reason(e, 0), self.size_reason(e, 1)],
            properties: self.properties(e),
            description: self.facts_now(e).description,
            ..Details::default()
        };
        let now = std::time::Instant::now();
        let changes = trace::recent(id).into_iter().map(|change| Change {
            ago: now - change.at,
            text: effect(&change),
        });
        details.changes = changes.collect();
        let mut stack = vec![e];
        while let Some(e) = stack.pop() {
            details.elements += usize::from(self.tree.heads[e as usize].kind != Kind::Group);
            details.instances += self.tree.rooms[e as usize].len;
            let mut child = self.tree.links[e as usize].first;
            while child != NONE {
                stack.push(child);
                child = self.tree.links[child as usize].next;
            }
        }
        Some(details)
    }
    /// The names of what a binding or a part follows.
    fn followed(&self, e: u32, is_mine: impl Fn(&Follower) -> bool) -> Vec<String> {
        let mut found = Vec::new();
        for (source, _) in trace::sources() {
            let follow = source.follow();
            let is_followed = |f: &Follower| f.element == e && f.window >= 2 && is_mine(f);
            if follow.followers().iter().any(is_followed) {
                let (made, set) = (follow.info.made(), follow.info.set.get());
                found.push(source_name(made, set, follow.is_derived()));
            }
        }
        found.sort();
        found.dedup();
        found
    }
    /// What gives a property its value: `voltage`, or the place of the function.
    fn source_of(&self, e: u32, target: Target) -> Option<String> {
        let describe = |site: Site, element: u32, n: u16, birth: u32| {
            let names = self.followed(element, |f| f.binding == n && f.birth == birth);
            let place = names::place(site);
            match names.is_empty() {
                true => format!("a function at {place}"),
                false if names.iter().all(|name| name.ends_with(&place)) => names.join(", "),
                false => format!("{} at {place}", names.join(", ")),
            }
        };
        if let Some(extra) = self.tree.extra(e) {
            let mut binds = extra.binds.iter().enumerate();
            // The last one counts.
            if let Some((n, bind)) = binds.rfind(|(_, bind)| bind.target == target) {
                return Some(describe(bind.site, e, n as u16, bind.birth));
            }
        }
        let (list, record, part) = self.tree.row_of(e)?;
        let each = self.tree.each(list)?;
        let template = each.template_of(record);
        let mut binds = template.binds.iter().enumerate();
        let (n, bind) = binds.rfind(|(_, b)| b.part == part && b.target == target)?;
        let base = each.records[record as usize].base;
        let birth = self.tree.heads[base as usize].birth;
        let birth = *each.rebound.get(&(record, n as u16)).unwrap_or(&birth);
        Some(describe(bind.site, base, n as u16, birth))
    }
    fn properties(&self, e: u32) -> Vec<Property> {
        let tree = &self.tree;
        let kind = tree.heads[e as usize].kind;
        let (style, usual) = (tree.style(e), kind.style());
        let named = tree.named_style(e);
        let mut all = Vec::new();
        let mut add = |name, target: Option<Target>, is_usual: bool, value: String| {
            let source = target.and_then(|target| self.source_of(e, target));
            if source.is_some() || !is_usual {
                all.push(Property {
                    name,
                    value,
                    source,
                });
            }
        };
        let words = &tree.texts[e as usize];
        if matches!(kind, Kind::Label | Kind::Button) {
            let text: String = words.as_str().chars().take(80).collect();
            add(
                "text",
                Some(Target::Text),
                text.is_empty(),
                format!("{text:?}"),
            );
        }
        let (layout, look) = (&style.layout, &style.look);
        let (plain, bare) = (&named.layout, &named.look);
        let (old, old_look) = (&usual.layout, &usual.look);
        for (axis, name, target) in [(0, "width", Target::Width), (1, "height", Target::Height)] {
            let length = layout.size[axis];
            let is_usual = plain.size[axis].kind == old.size[axis].kind;
            add(name, Some(target), is_usual, length_name(length));
        }
        let limits = |layout: &LayoutStyle| (layout.min, layout.max);
        let least = numbers(&layout.min);
        add("min-size", None, limits(plain).0 == limits(old).0, least);
        add(
            "max-size",
            None,
            limits(plain).1 == limits(old).1,
            numbers(&layout.max),
        );
        let bytes = |a: &[f32; 4], b: &[f32; 4]| bytemuck::bytes_of(a) == bytemuck::bytes_of(b);
        let is_usual = bytes(&plain.padding, &old.padding);
        add("padding", None, is_usual, numbers(&layout.padding));
        let is_usual = bytes(&plain.margin, &old.margin);
        add("margin", None, is_usual, numbers(&layout.margin));
        let same = |a: f32, b: f32| a.to_bits() == b.to_bits();
        add(
            "gap",
            None,
            same(plain.gap, old.gap),
            numbers(&[layout.gap]),
        );
        let is_usual = layout.offset == [0.; 2];
        add(
            "offset",
            Some(Target::Offset),
            is_usual,
            numbers(&layout.offset),
        );
        let is_usual = same(plain.font_size, old.font_size);
        add(
            "font-size",
            Some(Target::FontSize),
            is_usual,
            numbers(&[layout.font_size]),
        );
        add(
            "font-weight",
            None,
            plain.weight == old.weight,
            layout.weight.to_string(),
        );
        for (name, target, own, old) in [
            (
                "background",
                Target::Background,
                bare.background,
                old_look.background,
            ),
            ("color", Target::Color, bare.color, old_look.color),
            (
                "border-color",
                Target::BorderColor,
                bare.border_color,
                old_look.border_color,
            ),
        ] {
            add(name, Some(target), own == old, color(own));
        }
        let is_usual = bytes(&bare.borders, &old_look.borders);
        add(
            "border",
            Some(Target::Border),
            is_usual,
            numbers(&look.borders),
        );
        let is_usual = bytes(&bare.radii, &old_look.radii);
        add(
            "radius",
            Some(Target::Radius),
            is_usual,
            numbers(&look.radii),
        );
        let is_usual = look.opacity == 1.;
        add(
            "opacity",
            Some(Target::Opacity),
            is_usual,
            numbers(&[look.opacity]),
        );
        let is_usual = look.translate == [0.; 2];
        add(
            "translate",
            Some(Target::Translate),
            is_usual,
            numbers(&look.translate),
        );
        let is_disabled = look.disabled != 0;
        add(
            "disabled",
            Some(Target::Disabled),
            !is_disabled,
            is_disabled.to_string(),
        );
        let is_inert = look.focusable & Look::INERT != 0;
        add(
            "inert",
            Some(Target::Inert),
            !is_inert,
            is_inert.to_string(),
        );
        self.content_property(e, &mut all);
        all
    }
    /// What makes the content of an element run again.
    fn content_property(&self, e: u32, all: &mut Vec<Property>) {
        let tree = &self.tree;
        // The parts directly inside belong to it, because they are no elements.
        let mut inside = vec![e];
        let mut child = tree.links[e as usize].first;
        while child != NONE {
            if tree.heads[child as usize].kind == Kind::Group {
                inside.push(child);
            }
            child = tree.links[child as usize].next;
        }
        for e in inside {
            let Some(scope) = tree.extra(e).and_then(|x| x.scope.as_ref()) else {
                continue;
            };
            let (name, value) = match &scope.what {
                What::Build(_) | What::Popup(_) | What::Movable(_) => continue,
                What::Part(_) => ("part", names::place(scope.site)),
                What::Sized(_) => (
                    "part",
                    format!("for its size, {}", names::place(scope.site)),
                ),
                What::Canvas(..) => ("drawing", names::place(scope.site)),
                What::Each(each) => ("rows", each.order.len().to_string()),
            };
            let names = self.followed(e, |f| f.binding >= crate::follow::CONDITION);
            all.push(Property {
                name,
                value,
                source: (!names.is_empty()).then(|| names.join(", ")),
            });
        }
    }
    /// Why an element is as wide or as high as it is.
    fn size_reason(&self, e: u32, axis: usize) -> String {
        let tree = &self.tree;
        let name = ["width", "height"][axis];
        let head = &tree.heads[e as usize];
        let layout = &tree.style(e).layout;
        let size = tree.geometry[e as usize].size[axis];
        let limit = tree.geometry[e as usize].limit[axis];
        let limit = match limit.is_finite() {
            true => format!(" of {}", round(limit)),
            false => String::new(),
        };
        let parent = tree.parent(e);
        let mut reason = if parent == NONE || matches!(head.kind, Kind::Dialog) {
            "the size of the window".to_owned()
        } else {
            match layout.size[axis].kind {
                Length::FIXED => "fixed".to_owned(),
                Length::FILL => format!("fills its share{limit}"),
                Length::FRACTION => {
                    let share = f64::from(layout.size[axis].value) * 100.;
                    format!("{share:.0} % of the {name} around it")
                }
                _ if head.flags & flag::STRETCHED[axis] != 0 => {
                    "stretched to the element around it".to_owned()
                }
                Length::SHRINK => format!("fits its content, but at most the room{limit}"),
                _ => "fits its content".to_owned(),
            }
        };
        let is = |bound: f32| (size - bound).abs() < 0.01;
        if layout.min[axis] > 0. && is(layout.min[axis]) {
            reason += ", raised to the least size";
        } else if layout.max[axis].is_finite() && is(layout.max[axis]) {
            reason += ", limited by the largest size";
        }
        format!("{}: {reason}", round(size))
    }
}
fn length_name(length: Length) -> String {
    match length.kind {
        Length::FIXED => round(length.value).to_string(),
        Length::FILL if length.value == 1. => "fill".to_owned(),
        Length::FILL => format!("fill with weight {}", round(length.value)),
        Length::FRACTION => format!("{:.0} %", f64::from(length.value) * 100.),
        Length::SHRINK => "shrink".to_owned(),
        _ => "fit".to_owned(),
    }
}
/// Mistakes that belong to a place in the code, and to no element.
fn code_problems() -> Vec<Problem> {
    let mut all = Vec::new();
    #[cfg(debug_assertions)]
    crate::record::WARNINGS.with_borrow(|warnings| {
        all.extend(warnings.iter().map(|warning| Problem {
            kind: "warning",
            message: warning.message.clone(),
            element: None,
            place: Some(warning.place.clone()),
        }));
    });
    for source in sources() {
        let per_frame = source.sets / source.frames.max(1);
        if source.sets >= 1000 && source.frames >= 10 && per_frame >= 10 && source.followers > 0 {
            let name = source.name.unwrap_or_else(|| source.kind.clone());
            all.push(Problem {
                kind: "set-too-often",
                message: format!(
                    "{name} is set {per_frame} times for each frame that shows it. Set it once per \
                     frame, for example with a `Writer`"
                ),
                element: None,
                place: source.set_at.or(Some(source.place)),
            });
        }
    }
    all
}
