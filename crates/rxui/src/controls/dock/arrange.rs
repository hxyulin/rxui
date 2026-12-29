//! Which groups of tabs show, and where. This only calculates.
use super::{
    super::split::SplitPosition,
    state::{Group, Node, Split},
};
use std::rc::Rc;

/// How far from the line the pointer finds the bar.
const REACH: f32 = 3.;

/// The nodes with something to show.
#[derive(Clone, PartialEq)]
pub(super) enum Shown {
    Group(Rc<Group>),
    Split(Rc<Split>, Box<[Shown; 2]>),
}
impl Shown {
    pub fn new(node: &Node, has_tabs: &dyn Fn(&Group) -> bool) -> Option<Self> {
        match node {
            Node::Group(group) => has_tabs(group).then(|| Self::Group(group.clone())),
            Node::Split(split) => {
                let [first, second] = &split.panes;
                match (Self::new(first, has_tabs), Self::new(second, has_tabs)) {
                    (Some(first), Some(second)) => {
                        Some(Self::Split(split.clone(), Box::new([first, second])))
                    }
                    (first, second) => first.or(second),
                }
            }
        }
    }
    pub fn groups(&self) -> Vec<Rc<Group>> {
        match self {
            Self::Group(group) => vec![group.clone()],
            Self::Split(_, panes) => panes.iter().flat_map(Self::groups).collect(),
        }
    }
    pub fn splits(&self) -> Vec<Rc<Split>> {
        match self {
            Self::Group(_) => Vec::new(),
            Self::Split(split, panes) => {
                let inside = panes.iter().flat_map(Self::splits);
                std::iter::once(split.clone()).chain(inside).collect()
            }
        }
    }
    /// The first group of the first side of a split.
    pub fn first_of(&self, split: u32) -> Option<Rc<Group>> {
        match self {
            Self::Group(_) => None,
            Self::Split(this, panes) if this.id == split => panes[0].groups().first().cloned(),
            Self::Split(_, panes) => panes.iter().find_map(|pane| pane.first_of(split)),
        }
    }
    fn least(&self, group: [f32; 2], divider: f32) -> [f32; 2] {
        match self {
            Self::Group(_) => group,
            Self::Split(split, panes) => {
                let [a, b] = [0, 1].map(|at| panes[at].least(group, divider));
                let along = split.axis();
                let mut least = [0, 1].map(|axis| a[axis].max(b[axis]));
                least[along] = a[along] + divider + b[along];
                least
            }
        }
    }
}
/// The bar of a split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Bar {
    pub id: u32,
    /// Where the pointer finds it.
    pub rect: [f32; 4],
    /// The size of the first area, and what it can be.
    pub first: f32,
    pub range: [f32; 2],
    /// The size of both areas.
    pub room: f32,
}
impl Bar {
    pub fn limit(&self, first: f32) -> f32 {
        limit(first, self.range)
    }
}
/// If there is no room for both sides, the first one wins.
fn limit(first: f32, [least, most]: [f32; 2]) -> f32 {
    first.min(most).max(least).round()
}
/// Places in logical pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Arrangement {
    /// At least the size of the area.
    pub size: [f32; 2],
    /// The area is smaller than that, and scrolls.
    pub is_small: bool,
    pub groups: Vec<(u32, [f32; 4])>,
    pub bars: Vec<Bar>,
}
impl Arrangement {
    /// `group` is the least size of a group.
    pub fn new(shown: Option<&Shown>, area: [f32; 2], group: [f32; 2], divider: f32) -> Self {
        let mut new = Self {
            size: area,
            ..Self::default()
        };
        if let Some(shown) = shown {
            let least = shown.least(group, divider);
            new.size = [0, 1].map(|axis| area[axis].max(least[axis]));
            // Before the first layout, nothing is known.
            new.is_small = area != [0.; 2] && new.size != area;
            new.place(shown, [0., 0., new.size[0], new.size[1]], group, divider);
        }
        new
    }
    fn place(&mut self, shown: &Shown, rect: [f32; 4], group: [f32; 2], divider: f32) {
        let (split, panes) = match shown {
            Shown::Group(group) => return self.groups.push((group.id, rect)),
            Shown::Split(split, panes) => (split, panes),
        };
        let along = split.axis();
        let room = (rect[along + 2] - divider).max(0.);
        let [a, b] = [0, 1].map(|at| panes[at].least(group, divider)[along]);
        let wanted = match split.position.get() {
            SplitPosition::Fraction(part) => room * part,
            SplitPosition::Pixels(size) => size,
        };
        let range = [a, (room - b).max(a)];
        let first = limit(wanted, range);
        let (mut left, mut right, mut bar) = (rect, rect, rect);
        left[along + 2] = first;
        right[along] += first + divider;
        right[along + 2] = (room - first).max(0.);
        bar[along] += first - REACH;
        bar[along + 2] = divider + 2. * REACH;
        self.bars.push(Bar {
            id: split.id,
            rect: bar,
            first,
            range,
            room,
        });
        self.place(&panes[0], left, group, divider);
        self.place(&panes[1], right, group, divider);
    }
    pub fn group(&self, id: u32) -> [f32; 4] {
        let mut all = self.groups.iter();
        all.find(|group| group.0 == id)
            .map_or([0.; 4], |group| group.1)
    }
    pub fn bar(&self, id: u32) -> Option<Bar> {
        self.bars.iter().find(|bar| bar.id == id).copied()
    }
    /// The closest group in a direction: along an axis, back or forward.
    pub fn beside(&self, id: u32, axis: usize, is_back: bool) -> Option<u32> {
        let from = self.group(id);
        let across = 1 - axis;
        let center = from[across] + from[across + 2] / 2.;
        let gap = |to: &[f32; 4]| match is_back {
            true => from[axis] - (to[axis] + to[axis + 2]),
            false => to[axis] - (from[axis] + from[axis + 2]),
        };
        let aside = |to: &[f32; 4]| {
            let nearest = center.clamp(to[across], to[across] + to[across + 2]);
            (nearest - center).abs()
        };
        let all = self
            .groups
            .iter()
            .filter(|(other, to)| *other != id && gap(to) >= 0.);
        let near = all.min_by(|(_, a), (_, b)| {
            let first = aside(a).total_cmp(&aside(b));
            first.then(gap(a).total_cmp(&gap(b)))
        });
        near.map(|group| group.0)
    }
}
