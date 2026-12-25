//! One pass goes down with limits and comes back with sizes.
use crate::{
    style::{Align, Justify, LayoutStyle, Length},
    text::{Fit, TextEngine},
    tree::{Kind, LAYER, NONE, Tree, flag},
};

/// The width of an input without another one. Its text does not decide it.
const INPUT_WIDTH: f32 = 160.;

/// Which children of a container fill an axis.
#[derive(Clone, Copy, PartialEq)]
enum Filling {
    None,
    Some,
    All,
}
/// A child that shares the room that is left.
struct Flexible {
    element: u32,
    weight: f32,
    min: f32,
    max: f32,
    size: f32,
    /// The size is decided.
    done: bool,
    /// It fills the other axis, whose size its siblings decide.
    waits: bool,
}

fn sides(sides: &[f32; 4]) -> [f32; 2] {
    [sides[0] + sides[2], sides[1] + sides[3]]
}
fn less(limit: [f32; 2], sides: [f32; 2]) -> [f32; 2] {
    [(limit[0] - sides[0]).max(0.), (limit[1] - sides[1]).max(0.)]
}

impl Tree {
    /// Lays out what is marked, starting inside. A parent follows only if a size changed.
    pub fn run_layout(&mut self, text: &mut dyn TextEngine) {
        for depth in (0..self.layout_queue.len()).rev() {
            while let Some(e) = self.layout_queue[depth].pop() {
                let i = e as usize;
                let limit = self.geometry[i].limit;
                // An element without a limit is new, and its parent is marked too.
                if !self.has(e, flag::LAYOUT) || limit[0].is_nan() {
                    continue;
                }
                let before = (self.geometry[i].size, self.has(e, flag::OVERFLOW));
                self.layout(text, e, limit);
                let after = (self.geometry[i].size, self.has(e, flag::OVERFLOW));
                if e > LAYER && (before != after || self.has(e, flag::NATURAL)) {
                    self.mark_layout(self.parent(e));
                }
            }
        }
    }
    /// Asks for the size without a limit in an axis. Changes inside then reach the parent, even
    /// if the element gets a fixed size afterwards.
    fn probe(&mut self, text: &mut dyn TextEngine, e: u32, limit: [f32; 2]) -> [f32; 2] {
        let probing = std::mem::replace(&mut self.probing, true);
        let size = self.layout(text, e, limit);
        self.probing = probing;
        size
    }
    /// Lays out an element within a limit, unless nothing changed.
    pub fn layout(&mut self, text: &mut dyn TextEngine, e: u32, limit: [f32; 2]) -> [f32; 2] {
        let i = e as usize;
        let flags = self.heads[i].flags;
        let known = flags & flag::LAYOUT == 0
            && self.geometry[i].limit == limit
            && (!self.probing || flags & flag::NATURAL != 0);
        if known {
            return self.geometry[i].size;
        }
        self.heads[i].flags &= !(flag::LAYOUT | flag::OVERFLOW | flag::STEADY);
        if self.probing {
            self.heads[i].flags |= flag::NATURAL;
        }
        let is_new = self.geometry[i].limit[0].is_nan();
        self.geometry[i].limit = limit;
        self.laid_out += (e != LAYER) as u32;
        let style = self.style(e).layout;
        let kind = self.heads[i].kind;
        let size = match kind {
            Kind::Label | Kind::Button => self.text_size(text, e, &style, limit),
            Kind::Input => {
                self.heads[i].flags |= flag::STEADY;
                let padding = style.padding[1] + style.padding[3];
                let natural = [INPUT_WIDTH, style.line_height + padding];
                let exact = Self::exact(&style, limit);
                [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, natural[a])))
            }
            Kind::Row => self.line(text, e, 0, &style, limit),
            Kind::Column | Kind::Scroll | Kind::Popup => self.line(text, e, 1, &style, limit),
            Kind::Fit => self.canvas(text, e, &style, limit),
            Kind::List => self.rows(text, e, &style, limit),
            Kind::Stack | Kind::Sized | Kind::Spacer | Kind::Video => {
                self.stack(text, e, &style, limit)
            }
            // Its popups are laid out and placed when everything else is finished.
            Kind::Layer => limit,
            Kind::Group => unreachable!("a group has no size"),
        };
        let old = std::mem::replace(&mut self.geometry[i].size, size);
        if old != size {
            match self.has(e, flag::WRITTEN) {
                true => self.mark_paint(e),
                // It can reach into the window now.
                false => self.mark_moved(e),
            }
            self.scene.spaces_changed = true;
        } else if self.has(e, flag::OVERFLOW)
            && flags & flag::OVERFLOW == 0
            && !self.has(e, flag::WRITTEN)
        {
            // Its content can reach into the window now.
            self.mark_moved(e);
        }
        if old != size && kind == Kind::Input {
            self.touch_input(e, false);
        }
        if matches!(kind, Kind::Sized | Kind::List) && (is_new || old != size) {
            self.resized.push(e);
        }
        size
    }
    /// The size of an element whose content does not matter.
    fn exact(style: &LayoutStyle, limit: [f32; 2]) -> [Option<f32>; 2] {
        [0, 1].map(|a| {
            let size = style.size[a].exact(limit[a]);
            size.map(|size| style.clamp(a, size))
        })
    }
    fn text_size(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let padding = sides(&style.padding);
        let exact = Self::exact(style, limit);
        let most = match style.size[0].kind {
            Length::SHRINK => limit[0].min(style.max[0]),
            _ => style.max[0],
        };
        let room = (exact[0].unwrap_or(most) - padding[0]).max(0.);
        let wraps = style.wrap != 0 && room.is_finite();
        let mut content = [0., style.line_height];
        if wraps || exact[0].is_none() {
            let fit = match wraps {
                true => Fit::Wrap(room),
                false => Fit::Line,
            };
            self.shaped += 1;
            content = text.measure(self.texts[e as usize].as_str(), &style.text(), fit);
            content[0] = content[0].min(room);
        }
        let fixed = style.size[0].kind == Length::FIXED || !self.has(e, flag::NATURAL);
        if exact[0].is_some() && !wraps && fixed {
            self.heads[e as usize].flags |= flag::STEADY;
        }
        [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])))
    }
    pub(crate) fn set_place(&mut self, e: u32, place: [f32; 2]) {
        let old = &mut self.geometry[e as usize].place;
        if *old != place {
            *old = place;
            self.scene.spaces_changed = true;
            self.mark_moved(e);
        }
    }
    /// Notes whether a child, or something inside it, is outside of `size`.
    fn note_overflow(&mut self, e: u32, child: u32, size: [f32; 2]) {
        // Rounding in sums of sizes must not count.
        const SLACK: f32 = 0.01;
        let g = &self.geometry[child as usize];
        let outside =
            (0..2).any(|a| g.place[a] < -SLACK || g.place[a] + g.size[a] > size[a] + SLACK);
        let look = &self.style(child).look;
        let cut = look.clip != 0 || self.heads[child as usize].kind.has_space();
        if outside || look.grouped != 0 || !cut && self.has(child, flag::OVERFLOW) {
            self.heads[e as usize].flags |= flag::OVERFLOW;
        }
    }
    /// Whether a child takes the size that its parent offers. A spacer does so only along the
    /// direction `main`.
    fn fills(&self, e: u32, axis: usize, main: usize) -> bool {
        self.style(e).layout.size[axis].kind == Length::FILL
            && (axis == main || self.heads[e as usize].kind != Kind::Spacer)
    }
    /// Which children fill an axis. Spacers do not count across the direction.
    fn filling(&self, e: u32, axis: usize, main: usize) -> Filling {
        let (mut some, mut others) = (false, false);
        let mut child = self.first_child(e);
        while child != NONE && !(some && others) {
            if self.fills(child, axis, main) {
                some = true;
            } else if self.heads[child as usize].kind != Kind::Spacer {
                others = true;
            }
            child = self.next_child(child, e);
        }
        match (some, others) {
            (false, _) => Filling::None,
            (true, true) => Filling::Some,
            (true, false) => Filling::All,
        }
    }
    /// The limit for a child with this margin.
    fn limit_for(&self, child: u32, inner: [f32; 2], margin: [f32; 2], cross: usize) -> [f32; 2] {
        let mut limit = less(inner, margin);
        if self.heads[child as usize].kind == Kind::Spacer {
            limit[cross] = 0.;
        }
        limit
    }

    /// A row (`main` is 0), or a column or scroll area (`main` is 1).
    fn line(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        main: usize,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let cross = 1 - main;
        let scrolls = self.heads[e as usize].kind == Kind::Scroll;
        let padding = sides(&style.padding);
        let exact = Self::exact(style, limit);
        let mut inner = less(
            [0, 1].map(|a| exact[a].unwrap_or(limit[a].min(style.max[a]))),
            padding,
        );
        if scrolls {
            inner[main] = f32::INFINITY;
        }
        let least = (style.min[cross] - padding[cross]).max(0.);
        // Known when the first child that fills the parent across the direction is found. Those
        // before it do not depend on it.
        let mut filling = Filling::None;
        let mut waits = false;
        let mut waiting = Vec::new();

        // Children with a size of their own.
        let mut flexible = Vec::new();
        let (mut used, mut across, mut count) = (0f32, 0f32, 0u32);
        // Children that fill a direction without a limit get their size at the end.
        let mut late = false;
        let mut child = self.first_child(e);
        while child != NONE {
            let layout = &self.style(child).layout;
            let margin = sides(&layout.margin);
            let length = layout.size[main];
            let (min, max) = (layout.min[main], layout.max[main]);
            let unknown = exact[cross].is_none() && filling == Filling::None;
            if unknown && self.fills(child, cross, main) {
                filling = self.filling(e, cross, main);
                // If only some fill it, the others decide, and those are laid out after them.
                waits = filling == Filling::Some;
                // If all do, their natural size decides.
                if filling == Filling::All && inner[cross].is_finite() {
                    let natural = self.natural(text, e, cross, inner);
                    inner[cross] = inner[cross].min(natural.max(least));
                }
            }
            count += 1;
            used += margin[main];
            let waits = waits && self.fills(child, cross, main);
            if matches!(length.kind, Length::FILL | Length::SHRINK) && inner[main].is_finite() {
                flexible.push(Flexible {
                    element: child,
                    weight: match length.kind {
                        Length::FILL => length.value.max(0.),
                        _ => -1.,
                    },
                    min,
                    max: max.max(min),
                    size: 0.,
                    done: false,
                    waits,
                });
            } else if waits {
                waiting.push(child);
            } else {
                let open = inner[cross].is_infinite() && self.fills(child, cross, main);
                late |= open;
                let limit = self.limit_for(child, inner, margin, cross);
                let size = match open {
                    true => self.probe(text, child, limit),
                    false => self.layout(text, child, limit),
                };
                used += size[main];
                across = across.max(size[cross] + margin[cross]);
            }
            child = self.next_child(child, e);
        }
        let mut gap = style.gap;
        used += gap * count.saturating_sub(1) as f32;
        if waits {
            // Children that share the direction can still make the parent larger across it. Then
            // those that wait get their size at the end.
            late = flexible.iter().any(|f| !f.waits);
            if !late {
                inner[cross] = inner[cross].min(across.max(least));
            }
        }
        for child in waiting {
            let margin = sides(&self.style(child).layout.margin);
            let limit = self.limit_for(child, inner, margin, cross);
            // The size within this limit counts, so a change of it matters after the last layout.
            used += match late || limit[cross].is_infinite() {
                true => self.probe(text, child, limit),
                false => self.layout(text, child, limit),
            }[main];
        }
        let mut fills = false;
        if !flexible.is_empty() {
            let left = inner[main] - used;
            // A parent that fits its content gives no more than the content needs.
            let least = exact[main]
                .is_none()
                .then(|| style.min[main] - padding[main] - used);
            let (sum, most, open) = self.share(text, &mut flexible, main, inner, left, least);
            used += sum;
            across = across.max(most);
            late |= open;
            fills = exact[main].is_some() && flexible.iter().any(|f| f.weight >= 0.);
        }

        let mut content = [0.; 2];
        content[main] = match fills {
            true => inner[main].max(used),
            false => used,
        };
        content[cross] = across;
        let mut size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])));
        if scrolls {
            size[main] = exact[main].unwrap_or(size[main].min(limit[main]));
            let content = [0, 1].map(|a| (content[a] + padding[a]).max(size[a]));
            self.set_content_size(e, content, size);
        }
        let room = less(size, padding);
        if late {
            self.fill_late(text, e, cross, main, room);
        }

        // Places never change a size.
        let free = (room[main] - used).max(0.);
        let mut at = style.padding[main];
        if !scrolls {
            const CENTER: u32 = Justify::Center as u32;
            const END: u32 = Justify::End as u32;
            const BETWEEN: u32 = Justify::SpaceBetween as u32;
            match style.justify {
                CENTER => at += free / 2.,
                END => at += free,
                BETWEEN if count > 1 => gap += free / (count - 1) as f32,
                _ => {}
            }
        }
        let mut child = self.first_child(e);
        while child != NONE {
            let layout = &self.style(child).layout;
            let (margin, both) = (layout.margin, sides(&layout.margin));
            let align = match layout.align_self[cross] {
                0 => style.align,
                own => own - 1,
            };
            let own = self.geometry[child as usize].size;
            let free = (room[cross] - own[cross] - both[cross]).max(0.);
            let mut place = [0.; 2];
            place[main] = at + margin[main];
            place[cross] = style.padding[cross] + margin[cross] + free * Align::share(align);
            self.set_place(child, place);
            if !scrolls {
                self.note_overflow(e, child, size);
            }
            at += own[main] + both[main] + gap;
            child = self.next_child(child, e);
        }
        size
    }
    /// The size of the content in an axis that all children fill, for an axis across the
    /// direction.
    fn natural(&mut self, text: &mut dyn TextEngine, e: u32, axis: usize, inner: [f32; 2]) -> f32 {
        let mut most = 0f32;
        let mut child = self.first_child(e);
        while child != NONE {
            let margin = sides(&self.style(child).layout.margin);
            let mut limit = less(inner, margin);
            limit[axis] = f32::INFINITY;
            most = most.max(self.probe(text, child, limit)[axis] + margin[axis]);
            child = self.next_child(child, e);
        }
        most
    }
    /// Lays out children that shrink, and then those that fill. Returns the sum of the sizes in
    /// the direction, the largest one across it with its margin, and whether a child needs
    /// [`Self::fill_late`]. With `least`, the parent fits its content: children that fill share
    /// only what they need, or this much.
    fn share(
        &mut self,
        text: &mut dyn TextEngine,
        flexible: &mut [Flexible],
        main: usize,
        inner: [f32; 2],
        left: f32,
        least: Option<f32>,
    ) -> (f32, f32, bool) {
        let mut left = left.max(0.);
        let (mut sum, mut across, mut late) = (0., 0f32, false);
        let several = flexible.iter().filter(|f| f.weight < 0.).count() > 1;
        let all_wait = flexible.iter().all(|f| f.waits);
        let mut place = |tree: &mut Self, text: &mut dyn TextEngine, f: &Flexible, size: f32| {
            let e = f.element;
            let margin = sides(&tree.style(e).layout.margin);
            let mut limit = tree.limit_for(e, inner, margin, 1 - main);
            limit[main] = size;
            let open = inner[1 - main].is_infinite() && tree.fills(e, 1 - main, main);
            let open = open || f.waits && !all_wait;
            late |= open;
            // Several children that shrink can be laid out twice, and the first size counts.
            let probe = open || f.weight < 0. && several;
            let got = match probe {
                true => tree.probe(text, e, limit),
                false => tree.layout(text, e, limit),
            };
            if !f.waits {
                across = across.max(got[1 - main] + margin[1 - main]);
            }
            got[main]
        };

        let (mut wanted, mut open) = (0., 0u32);
        for f in flexible.iter_mut().filter(|f| f.weight < 0.) {
            f.size = place(self, text, f, left);
            wanted += f.size;
            open += 1;
        }
        if wanted > left && open > 1 {
            // Children that need less than an equal share keep their size.
            let mut rest = left;
            loop {
                let share = rest / open.max(1) as f32;
                let mut settled = false;
                for f in flexible.iter_mut().filter(|f| f.weight < 0. && !f.done) {
                    if f.size <= share {
                        f.done = true;
                        settled = true;
                        rest -= f.size;
                        open -= 1;
                    }
                }
                if !settled || open == 0 {
                    for f in flexible.iter_mut().filter(|f| f.weight < 0. && !f.done) {
                        f.size = place(self, text, f, share);
                    }
                    break;
                }
            }
        }
        let shrunk = flexible.iter().filter(|f| f.weight < 0.);
        let shrunk: f32 = shrunk.map(|f| f.size).sum();
        sum += shrunk;
        left = (left - shrunk).max(0.);
        if let Some(least) = least {
            // For each part of the weight, a child needs this much.
            let (mut most, mut weights) = (0f32, 0.);
            for f in flexible.iter().filter(|f| f.weight > 0.) {
                let margin = sides(&self.style(f.element).layout.margin);
                let mut limit = self.limit_for(f.element, inner, margin, 1 - main);
                limit[main] = f32::INFINITY;
                most = most.max(self.probe(text, f.element, limit)[main] / f.weight);
                weights += f.weight;
            }
            left = left.min((most * weights).max(least - shrunk));
        }

        // Children that reach a minimum or maximum leave the sharing, and the rest share again.
        let mut rest = left;
        loop {
            let open = flexible.iter().filter(|f| f.weight >= 0. && !f.done);
            let weights: f32 = open.map(|f| f.weight).sum();
            let mut excess = 0.;
            for f in flexible.iter_mut().filter(|f| f.weight >= 0. && !f.done) {
                let share = match weights > 0. {
                    true => rest * f.weight / weights,
                    false => 0.,
                };
                f.size = share.min(f.max).max(f.min).max(0.);
                excess += f.size - share;
            }
            let mut settled = false;
            for f in flexible.iter_mut().filter(|f| f.weight >= 0. && !f.done) {
                let share = match weights > 0. {
                    true => rest * f.weight / weights,
                    false => 0.,
                };
                if excess > 0. && f.size > share || excess < 0. && f.size < share {
                    f.done = true;
                    settled = true;
                }
            }
            if !settled {
                break;
            }
            let done = flexible.iter().filter(|f| f.weight >= 0. && f.done);
            rest = (left - done.map(|f| f.size).sum::<f32>()).max(0.);
        }
        for f in flexible.iter().filter(|f| f.weight >= 0.) {
            sum += place(self, text, f, f.size);
        }
        (sum, across, late)
    }
    /// Children that fill an axis without a limit get the size that the others gave the parent.
    fn fill_late(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        axis: usize,
        main: usize,
        room: [f32; 2],
    ) {
        let mut child = self.first_child(e);
        while child != NONE {
            if self.fills(child, axis, main) {
                let margin = sides(&self.style(child).layout.margin);
                let mut limit = self.geometry[child as usize].limit;
                limit[axis] = (room[axis] - margin[axis]).max(0.);
                self.layout(text, child, limit);
            }
            child = self.next_child(child, e);
        }
    }

    /// Children above each other.
    fn stack(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let padding = sides(&style.padding);
        let exact = Self::exact(style, limit);
        let mut inner = less(
            [0, 1].map(|a| exact[a].unwrap_or(limit[a].min(style.max[a]))),
            padding,
        );
        let mut others_decide = [false; 2];
        for axis in 0..2 {
            // There is no direction in a stack, so each axis is like one across it.
            if exact[axis].is_none() {
                match self.filling(e, axis, axis) {
                    Filling::All if inner[axis].is_finite() => {
                        let size = self.natural(text, e, axis, inner);
                        let least = style.min[axis] - padding[axis];
                        inner[axis] = inner[axis].min(size.max(least));
                    }
                    Filling::Some => others_decide[axis] = true,
                    _ => {}
                }
            }
        }
        let content = self.stack_children(text, e, inner, others_decide);
        let size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])));
        let room = less(size, padding);
        for (axis, inner) in inner.iter().enumerate() {
            if inner.is_infinite() || others_decide[axis] {
                self.fill_late(text, e, axis, axis, room);
            }
        }
        self.place_stack(e, style, room);
        let mut child = self.first_child(e);
        while child != NONE {
            self.note_overflow(e, child, size);
            child = self.next_child(child, e);
        }
        size
    }
    /// Returns the size of the content. In an axis where the others decide, a child that fills
    /// does not count.
    fn stack_children(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        inner: [f32; 2],
        others_decide: [bool; 2],
    ) -> [f32; 2] {
        let mut content = [0f32; 2];
        let mixed = others_decide != [false; 2];
        for later in [false, true] {
            let mut child = self.first_child(e);
            while child != NONE {
                let waits = [0, 1].map(|a| others_decide[a] && self.fills(child, a, a));
                if (waits != [false; 2]) == later {
                    let margin = sides(&self.style(child).layout.margin);
                    let around = [0, 1].map(|a| if waits[a] { content[a] } else { inner[a] });
                    let limit = less(around, margin);
                    let open = (0..2).any(|a| limit[a].is_infinite() && self.fills(child, a, a));
                    let open = open || waits[0] != waits[1];
                    let size = match open {
                        true => self.probe(text, child, limit),
                        false => self.layout(text, child, limit),
                    };
                    for a in (0..2).filter(|a| !waits[*a]) {
                        content[a] = content[a].max(size[a] + margin[a]);
                    }
                }
                child = self.next_child(child, e);
            }
            if !mixed {
                break;
            }
        }
        content
    }
    fn place_stack(&mut self, e: u32, style: &LayoutStyle, room: [f32; 2]) {
        let mut child = self.first_child(e);
        while child != NONE {
            let layout = &self.style(child).layout;
            let own = self.geometry[child as usize].size;
            let place = [0, 1].map(|a| {
                let margins = layout.margin[a] + layout.margin[a + 2];
                let free = room[a] - own[a] - margins;
                let share = Align::share(layout.align_self[a].saturating_sub(1));
                style.padding[a] + layout.margin[a] + free * share + layout.offset[a]
            });
            self.set_place(child, place);
            child = self.next_child(child, e);
        }
    }
    /// A canvas of a fixed size. The scale is a matter of its space.
    fn canvas(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        self.stack_children(text, e, style.canvas, [false; 2]);
        self.place_stack(
            e,
            &LayoutStyle {
                padding: [0.; 4],
                ..*style
            },
            style.canvas,
        );
        let exact = Self::exact(style, limit);
        [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, style.canvas[a])))
    }
    /// Rows of a fixed height, of which only some exist.
    fn rows(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let [mut row, all] = self.extra(e).map_or([0; 2], |x| x.rows);
        let height = all as f32 * style.row_height;
        let exact = Self::exact(style, limit);
        let natural = [0., height];
        let size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, natural[a]).min(limit[a])));
        let mut child = self.first_child(e);
        while child != NONE {
            self.layout(text, child, [size[0], style.row_height]);
            // The number of a row can be too large for an exact `f32`, its place can be too.
            self.set_place(child, [0., (row as f64 * style.row_height as f64) as f32]);
            row += 1;
            child = self.next_child(child, e);
        }
        self.set_content_size(e, [size[0], height.max(size[1])], size);
        size
    }
    /// Keeps the offset of a scroll area within its content.
    fn set_content_size(&mut self, e: u32, content: [f32; 2], size: [f32; 2]) {
        let extra = self.need_extra(e);
        extra.content_size = content;
        let scroll = [0, 1].map(|a| extra.scroll[a].min(content[a] - size[a]).max(0.));
        if scroll != extra.scroll {
            extra.scroll = scroll;
            self.scene.spaces_changed = true;
        }
    }
}
