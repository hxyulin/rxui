//! What an element means to its user: its role, name and state.
//!
//! This needs no tree for assistive technology, so tests can use it too.
use super::{Access, AccessibilityItems, Checked, Fact, FactRun, Role};
use crate::rich::links;
use crate::{
    each::RowSet,
    input::On,
    refs::ElementRef,
    tree::{Kind, NONE, What},
    window::Window,
    words::Out,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

/// What the functions of an element said.
#[derive(Default)]
pub(crate) struct Facts {
    pub label: Option<String>,
    pub description: Option<String>,
    pub value: Option<String>,
    pub checked: Option<Checked>,
    pub selected: Option<bool>,
    pub active: bool,
    pub expanded: Option<bool>,
    pub number: Option<f64>,
    pub level: Option<u32>,
    pub is_invalid: bool,
    pub is_hidden: bool,
    pub tooltip: Option<String>,
    pub items: AccessibilityItems,
}
/// The functions of an element, ready to run.
pub(crate) struct Asker {
    access: Rc<Access>,
    /// The rows of its list, and its record there.
    row: Option<(Rc<dyn RowSet>, u32)>,
    size: [f32; 2],
}
impl Asker {
    pub fn has_functions(&self) -> bool {
        !self.access.facts.is_empty() || self.access.items.is_some() || self.access.text.is_some()
    }
    /// Runs the functions. One that panics is reported, and says nothing.
    pub fn ask(&self) -> Facts {
        let mut all = Facts::default();
        for (run, site) in &self.access.facts {
            let mut out = Out::default();
            let fact = catch_unwind(AssertUnwindSafe(|| match (run, &self.row) {
                (FactRun::Shared(f), _) => f(&mut out),
                (FactRun::Row(n), Some((rows, record))) => rows.fact(*n, *record, &mut out),
                (FactRun::Row(_), None) => unreachable!("only elements of rows have these"),
            }));
            let Ok(fact) = fact else {
                log::error!("a function for assistive technology panicked: {site}");
                continue;
            };
            let text = || Some(out.as_str().to_owned());
            match fact {
                Fact::Label => all.label = text(),
                Fact::Description => all.description = text(),
                Fact::Tooltip => all.tooltip = text().filter(|t| !t.is_empty()),
                Fact::Value => all.value = text(),
                Fact::Checked(checked) => all.checked = Some(checked),
                Fact::Selected(selected) => all.selected = Some(selected),
                Fact::Active(active) => all.active = active,
                Fact::Expanded(is_open) => all.expanded = is_open,
                Fact::Number(number) => all.number = Some(number),
                Fact::Level(level) => all.level = Some(level),
                Fact::Invalid(is_invalid) => all.is_invalid = is_invalid,
                Fact::Hidden(is_hidden) => all.is_hidden = is_hidden,
            }
        }
        if let Some(target) = &self.access.text {
            // Only to follow what it reads.
            target.follow();
        }
        if all.description.is_none() {
            all.description.clone_from(&all.tooltip);
        }
        if let Some(run) = &self.access.items {
            let mut items = AccessibilityItems {
                size: self.size,
                ..AccessibilityItems::default()
            };
            match catch_unwind(AssertUnwindSafe(|| run(&mut items))) {
                Ok(()) => all.items = items,
                Err(_) => log::error!("the items of an element panicked, so it has none"),
            }
        }
        all
    }
}

impl Window {
    /// What the application wrote for an element.
    pub(crate) fn access_of(&self, e: u32) -> Option<&Rc<Access>> {
        let place = match self.tree.heads[e as usize].kind {
            Kind::Popup | Kind::Dialog => {
                let popup = self.tree.popups.iter().find(|p| p.element == e);
                popup?.holder
            }
            _ => e,
        };
        if let Some(access) = self.tree.access.written.get(&place) {
            return Some(access);
        }
        let (list, record, part) = self.tree.row_of(e)?;
        let each = self.tree.each(list)?;
        // A row without elements has a place, but nothing was written for it.
        let node = each.nodes[each.kind_of(record)].get(part as usize)?;
        node.access.as_ref()
    }
    pub(crate) fn asker(&self, e: u32) -> Option<Asker> {
        let access = self.access_of(e)?.clone();
        let row = self.tree.row_of(e).and_then(|(list, record, _)| {
            let each = self.tree.each(list)?;
            Some((each.rows.clone(), record))
        });
        Some(Asker {
            access,
            row,
            size: self.tree.geometry[e as usize].size,
        })
    }
    /// Adds the links of a text to what the application wrote.
    pub(super) fn add_links(&self, e: u32, items: &mut AccessibilityItems) {
        if !self.tree.has_links(e) {
            return;
        }
        let words = &self.tree.texts[e as usize];
        let size = self.tree.geometry[e as usize].size;
        for link in links(words.spans()) {
            // What is not drawn is somewhere in the element.
            let rect = self.tree.link_rect(e, link);
            let item = items.add(link, Role::Link, rect.unwrap_or([0., 0., size[0], size[1]]));
            item.can_press = true;
            let mut start = 0;
            for span in words.spans() {
                if span.link() == Some(link) {
                    item.label.push_str(&words.as_str()[start..span.end()]);
                }
                start = span.end();
            }
        }
        if self.focused() == Some(e) {
            items.active = self.tree.link_in(e);
        }
    }
    /// The state of an element now, for tests. Nothing follows it.
    pub(crate) fn facts_now(&self, e: u32) -> Facts {
        let mut facts = self.asker(e).map_or_else(Facts::default, |a| a.ask());
        self.add_choice(e, &mut facts);
        if facts.expanded.is_none() && (self.can_click(e) || self.tree.takes_focus(e)) {
            facts.expanded = self.has_open_popup(e);
        }
        facts
    }
    /// The name of an element now, for tests.
    pub(crate) fn name_now(&self, e: u32, facts: &Facts) -> String {
        let own = |e: u32| match self.tree.heads[e as usize].kind {
            Kind::Label | Kind::Button => Some(self.tree.texts[e as usize].as_str()),
            _ => None,
        };
        if let Some(name) = facts.label.as_deref().or(own(e)) {
            return name.to_owned();
        }
        let labels = self.labels_of(e, false);
        let names = labels.into_iter().map(|e| {
            let label = self.asker(e).and_then(|a| a.ask().label);
            label.unwrap_or_else(|| own(e).unwrap_or_default().to_owned())
        });
        // An icon without a name is a decoration.
        let names = names.filter(|name| !name.is_empty());
        let name = names.collect::<Vec<_>>().join(" ");
        match self.tree.input(e) {
            Some(input) if name.is_empty() => input.spec.placeholder.to_string(),
            _ => name,
        }
    }

    /// The list of a row of `ui.list`.
    pub(super) fn list_around(&self, e: u32) -> Option<u32> {
        let list = self.tree.links[e as usize].parent;
        let is_list = list != NONE && self.tree.heads[list as usize].kind == Kind::List;
        is_list.then_some(list)
    }
    pub(super) fn hears_click(&self, e: u32) -> bool {
        self.hears(e, On::Click)
    }
    #[inline]
    pub(super) fn hears(&self, e: u32, on: On) -> bool {
        let extra = self.tree.extra(e);
        extra.is_some_and(|x| x.listeners.iter().any(|l| l.on == on))
            || self.tree.row_of(e).is_some_and(|(list, record, part)| {
                let each = self.tree.each(list);
                let mut listeners =
                    (each.into_iter()).flat_map(|each| &each.template_of(record).listeners);
                listeners.any(|l| l.0 == part && l.1.on == on)
            })
    }
    pub(crate) fn can_click(&self, e: u32) -> bool {
        let is_row = || self.list_around(e).is_some() && self.can_choose(e);
        self.hears_click(e) || self.tree.heads[e as usize].kind == Kind::Button || is_row()
    }
    /// Whether an element is more than decoration.
    pub(crate) fn is_shown(&self, e: u32) -> bool {
        match self.tree.heads[e as usize].kind {
            // Its text is the description of its element.
            Kind::Popup if self.tree.tooltip.is_some_and(|t| t.0 == e) => false,
            Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Stack
            | Kind::Spacer
            | Kind::Video
            | Kind::Sized
            | Kind::Canvas => {
                self.tree.first_child(e) != NONE
                    || self.access_of(e).is_some()
                    || self.hears_click(e)
                    || self.tree.takes_focus(e)
            }
            Kind::Label if self.is_icon(e) => self.access_of(e).is_some() || self.hears_click(e),
            Kind::Image => self.access_of(e).is_some() || self.hears_click(e),
            _ => true,
        }
    }
    /// Whether an element is only an icon.
    fn is_icon(&self, e: u32) -> bool {
        self.tree.style(e).layout.icons != [0; 2] && self.tree.texts[e as usize].is_empty()
    }
    /// The group that holds the popup next to an element, open or not. This is the other
    /// direction of [`crate::tree::Tree::anchor`].
    fn holder_at(&self, e: u32) -> Option<u32> {
        let inside = self.tree.links[e as usize].first;
        self.holder_from(inside).or_else(|| {
            let next = self.after_group(e);
            self.holder_from(next)
        })
    }
    /// What follows, also after the end of the groups around it.
    fn after_group(&self, mut e: u32) -> u32 {
        loop {
            let link = &self.tree.links[e as usize];
            let parent = link.parent;
            if link.next != NONE || parent == NONE {
                return link.next;
            }
            if self.tree.heads[parent as usize].kind != Kind::Group {
                return NONE;
            }
            e = parent;
        }
    }
    fn holder_from(&self, mut at: u32) -> Option<u32> {
        while at != NONE && self.tree.heads[at as usize].kind == Kind::Group {
            let scope = self.tree.extra(at).and_then(|x| x.scope.as_ref());
            // A dialog and an overlay belong to no element.
            let is_popup = |what: &What| matches!(what, What::Popup(spec) if spec.place.is_some());
            if scope.is_some_and(|scope| is_popup(&scope.what)) {
                return Some(at);
            }
            at = match self.tree.links[at as usize].first {
                NONE => self.after_group(at),
                first => first,
            };
        }
        None
    }
    /// Whether the popup next to an element is open. None if there is no popup.
    pub(super) fn has_open_popup(&self, e: u32) -> Option<bool> {
        self.holder_at(e).map(|h| self.tree.popup_of(h).is_some())
    }
    pub(crate) fn role(&self, e: u32) -> Role {
        let access = self.access_of(e);
        if let Some(role) = access.and_then(|a| a.role) {
            return role;
        }
        let list = self.list_around(e);
        let is_selectable = |list: u32| {
            let kinds = self.tree.each(list).map(|each| each.nodes.iter());
            let mut rows = kinds
                .into_iter()
                .flatten()
                .filter_map(|nodes| nodes.first());
            self.choice_of(list).is_some()
                || rows.any(|row| row.access.as_ref().is_some_and(|a| a.is_selectable))
        };
        match self.tree.heads[e as usize].kind {
            _ if list.is_some_and(is_selectable) => Role::Option,
            _ if list.is_some() => Role::ListItem,
            Kind::Image => Role::Image,
            Kind::Label if self.is_icon(e) => Role::Image,
            Kind::Label => Role::Label,
            Kind::Button => Role::Button,
            Kind::Input if self.has_open_popup(e).is_some() => Role::ComboBox,
            Kind::Input => match self.tree.input(e).map(|input| &input.spec) {
                Some(spec) if spec.is_password => Role::PasswordInput,
                Some(spec) if spec.area.is_some() => Role::TextArea,
                _ => Role::TextInput,
            },
            Kind::Scroll => Role::ScrollArea,
            Kind::List if is_selectable(e) => Role::ListBox,
            Kind::List => Role::List,
            Kind::Popup if self.tree.overlay_around(e).is_some() => match access {
                Some(_) => Role::Group,
                None => Role::Container,
            },
            Kind::Popup => Role::Popup,
            Kind::Dialog => Role::Dialog,
            Kind::Video if access.is_some() => Role::Video,
            Kind::Canvas if access.is_some_and(|a| a.text.is_some()) => Role::TextArea,
            Kind::Canvas if access.is_some_and(|a| a.items.is_some()) => Role::Canvas,
            Kind::Canvas if access.is_some() => Role::Image,
            _ if self.hears_click(e) => match self.tree.takes_focus(e) {
                true => Role::Button,
                // It can contain other controls, which a button would hide.
                false => Role::Group,
            },
            // A name or a state needs something that has it.
            _ if access.is_some() => Role::Group,
            _ => Role::Container,
        }
    }

    fn referred(&self, reference: &ElementRef) -> Option<u32> {
        let (e, birth) = reference.place_in(self.id)?;
        self.tree.is_live(e, birth).then_some(e)
    }
    pub(super) fn is_pressed_area(&self, e: u32) -> bool {
        !matches!(
            self.tree.heads[e as usize].kind,
            Kind::Label | Kind::Button | Kind::Input
        ) && self.list_around(e).is_none()
            && self.hears_click(e)
    }
    /// The elements whose text names another one. `has_name` is whether it has a name already.
    pub(super) fn labels_of(&self, e: u32, has_name: bool) -> Vec<u32> {
        let access = self.access_of(e);
        if let Some(label) = access.and_then(|a| a.labelled_by.as_ref()) {
            return self.referred(label).into_iter().collect();
        }
        if has_name {
            return Vec::new();
        }
        if let Some(popup) = self.popup_with(e) {
            // The adapters do not look for the name of a name.
            let holder = self.tree.popups.iter().find(|p| p.element == popup);
            let anchor = holder.map_or(NONE, |p| self.tree.anchor(p.holder));
            return match anchor {
                NONE => Vec::new(),
                _ if self.has_own_name(anchor) => vec![anchor],
                _ => self.labels_of(anchor, false),
            };
        }
        let mut labels = Vec::new();
        match self.tree.heads[e as usize].kind {
            Kind::Input => labels.extend(self.label_before(e)),
            // Its title is usually the first text.
            Kind::Dialog => {
                self.collect_labels(e, &mut labels);
                labels.truncate(1);
            }
            _ if self.list_around(e).is_some() || self.is_pressed_area(e) => {
                self.collect_labels(e, &mut labels);
            }
            _ => {}
        }
        labels
    }
    /// The popup that has its name from what is before it. Its list has the same name.
    pub(super) fn popup_with(&self, e: u32) -> Option<u32> {
        let kind = |e: u32| self.tree.heads[e as usize].kind;
        let around = self.tree.parent(e);
        match kind(e) {
            Kind::Popup => Some(e),
            Kind::List if around != NONE && kind(around) == Kind::Popup => Some(around),
            _ => None,
        }
    }
    /// Whether its text or the application names an element.
    pub(super) fn has_own_name(&self, e: u32) -> bool {
        matches!(self.tree.heads[e as usize].kind, Kind::Label | Kind::Button)
            || self.access_of(e).is_some_and(|a| a.is_named)
    }
    /// The label before a field, or before the container that the field is the first in.
    fn label_before(&self, e: u32) -> Option<u32> {
        let before = |mut e: u32| loop {
            let parent = self.tree.parent(e);
            e = self.tree.anchor(e);
            if e == NONE || e == parent {
                return None;
            }
            if self.is_shown(e) {
                return Some(e);
            }
        };
        let found = before(e).or_else(|| before(self.tree.parent(e)));
        found.filter(|e| self.tree.heads[*e as usize].kind == Kind::Label)
    }
    fn collect_labels(&self, e: u32, labels: &mut Vec<u32>) {
        let mut child = self.tree.first_child(e);
        while child != NONE {
            match self.tree.heads[child as usize].kind {
                Kind::Label => labels.push(child),
                Kind::Row | Kind::Column | Kind::Wrap | Kind::Stack if !self.hears_click(child) => {
                    self.collect_labels(child, labels);
                }
                _ => {}
            }
            child = self.tree.next_child(child, e);
        }
    }
    /// What an element controls: what the application says, or its open popup.
    pub(super) fn controlled(&self, e: u32) -> Option<u32> {
        let controls = self.access_of(e).and_then(|a| a.controls.as_ref());
        if let Some(e) = controls.and_then(|other| self.referred(other)) {
            return Some(e);
        }
        self.tree.popup_of(self.holder_at(e)?)
    }
}
