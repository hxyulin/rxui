//! One pass goes down with limits and comes back with sizes.
use crate::{
    heights::Heights,
    rich::simplify,
    scene::Color,
    spaces::space_flag,
    style::{Align, Justify, LayoutStyle, Length},
    text::{Fit, FontStyle, RichText, TextEngine},
    tree::{Fitted, Kind, Link, NEAR, NONE, Tree, flag},
    words::Words,
};
use std::cell::Cell;

mod baseline;
mod wrap;

/// The width of an input without another one. Its text does not decide it.
const INPUT_WIDTH: f32 = 160.;

/// The size of a text with styles of its own.
#[cold]
fn measure_rich(
    engine: &mut dyn TextEngine,
    words: &Words,
    style: FontStyle,
    fit: Fit,
) -> [f32; 2] {
    let text = words.as_str();
    let (spans, style, _) = simplify(text, words.spans(), style);
    if spans.is_empty() {
        return engine.measure(text, &style, fit);
    }
    engine.measure_rich(&RichText {
        text,
        spans,
        style,
        fit,
        share: None,
    })
}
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

/// In which axes a parent gives its size to containers without a size of their own.
struct Stretch {
    /// The size of the parent is known before that of the children.
    now: [bool; 2],
    /// Also where the children decide the size of the parent first.
    all: [bool; 2],
    /// A child got the size of its content first and needs [`Tree::finish`].
    waits: Cell<bool>,
}
impl Stretch {
    fn new(now: [bool; 2], all: [bool; 2]) -> Self {
        let waits = Cell::new(false);
        Self { now, all, waits }
    }
}

fn sides(sides: &[f32; 4]) -> [f32; 2] {
    [sides[0] + sides[2], sides[1] + sides[3]]
}
fn less(limit: [f32; 2], sides: [f32; 2]) -> [f32; 2] {
    [(limit[0] - sides[0]).max(0.), (limit[1] - sides[1]).max(0.)]
}

impl Tree {
    /// Lays out and writes everything in this window again, after sizes or fonts changed.
    pub fn lay_out_all(&mut self) {
        for root in [self.root, self.layer] {
            self.mark_all(root);
            // Those inside have the flag already, and follow from here.
            self.heads[root as usize].flags &= !flag::LAYOUT;
            self.mark_layout(root);
            self.note_all(root);
        }
        self.scene.rewrite = true;
        self.scene.table.all_changed = true;
        self.scene.table.is_stale = true;
    }
    /// Marks an element and what is inside for the layout. What is around it has to be marked too.
    pub fn mark_all(&mut self, e: u32) {
        match self.heads[e as usize].kind {
            // It has no layout.
            Kind::Group => {}
            kind => {
                self.heads[e as usize].flags |= flag::LAYOUT;
                match kind {
                    Kind::Input => self.touch_input(e, true),
                    // Other rows can be visible.
                    Kind::List => {
                        self.resized.push(e);
                        self.keep_rows(e);
                    }
                    _ => {}
                }
            }
        }
        let mut child = self.links[e as usize].first;
        while child != NONE {
            self.mark_all(child);
            child = self.links[child as usize].next;
        }
    }
    /// Keeps the same rows of a list at the top after their height changed.
    fn keep_rows(&mut self, e: u32) {
        let new = self.one_height(e);
        let count = self.extra(e).map_or(0, |x| x.rows);
        let has_one = self.each(e).is_some_and(|each| each.heights.is_none());
        let size = f64::from(self.geometry[e as usize].size[1]);
        // Rows of different heights keep the first visible one themselves, when they follow.
        if let Some(each) = self.each_mut(e).filter(|each| each.heights.is_some()) {
            each.has_old_sizes = true;
        }
        let content = self.area(e).map_or(0., |area| area.content[1]);
        if has_one && content > size {
            let old = content / f64::from(count);
            self.scroll_with_rows(e, self.offset(e)[1] / old * new);
        }
    }
    /// Lays out what is marked, starting inside. A parent follows only if a size changed.
    pub fn run_layout(&mut self, text: &mut dyn TextEngine) {
        if !std::mem::take(&mut self.layout_waits) {
            return;
        }
        for depth in (0..self.layout_queue.len()).rev() {
            while let Some(e) = self.layout_queue[depth].pop() {
                let i = e as usize;
                let limit = self.geometry[i].limit;
                // An element without a limit is new, and its parent is marked too.
                if !self.has(e, flag::LAYOUT) || limit[0].is_nan() {
                    continue;
                }
                let natural = |tree: &Self, others: [u16; 2]| {
                    (0..2).any(|a| tree.has(e, flag::NATURAL[a]) && tree.has(e, others[a]))
                };
                if natural(self, flag::STRETCHED) {
                    // Its size hides whether the parent has to change. The parent lays it out.
                    self.mark_layout(self.parent(e));
                    continue;
                }
                let state = |tree: &Self| {
                    let flags = flag::OVERFLOW | flag::LIMITED[0] | flag::LIMITED[1];
                    let head = &tree.heads[i];
                    let far = head.spaces & space_flag::FAR_OUT;
                    (tree.geometry[i].size, head.flags & flags, far)
                };
                let before = state(self);
                self.layout(text, e, limit);
                let after = state(self);
                // Without a limit that matters, the size is the natural one.
                let hides = natural(self, flag::LIMITED);
                if e != self.root && e != self.layer {
                    if before != after || hides {
                        self.mark_layout(self.parent(e));
                    }
                    if self.has_baselines {
                        self.mark_baseline(e);
                    }
                }
            }
        }
        for e in std::mem::take(&mut self.overscrolled) {
            self.limit_scroll(e);
        }
    }
    /// Asks for the natural size in some axes. Changes inside then reach the parent, even if the
    /// element gets another size afterwards.
    fn probe(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        limit: [f32; 2],
        axes: [bool; 2],
    ) -> [f32; 2] {
        if axes == [false; 2] {
            return self.layout(text, e, limit);
        }
        let old = self.probing;
        self.probing = [0, 1].map(|a| old[a] || axes[a]);
        let size = self.layout(text, e, limit);
        self.probing = old;
        size
    }
    /// Lays out an element within a limit, unless nothing changed.
    #[inline]
    pub fn layout(&mut self, text: &mut dyn TextEngine, e: u32, limit: [f32; 2]) -> [f32; 2] {
        let i = e as usize;
        let flags = self.heads[i].flags;
        let old = self.geometry[i].limit;
        // A limit that nothing depends on may differ.
        let same = |a: usize| {
            old[a] == limit[a]
                || !old[a].is_nan() && flags & (flag::LIMITED[a] | flag::STRETCHED[a]) == 0
        };
        let known = flags & flag::LAYOUT == 0
            && same(0)
            && same(1)
            && (0..2).all(|a| !self.probing[a] || flags & flag::NATURAL[a] != 0);
        if known {
            self.geometry[i].limit = limit;
            return self.geometry[i].size;
        }
        self.layout_now(text, e, limit)
    }
    #[inline(never)]
    fn layout_now(&mut self, text: &mut dyn TextEngine, e: u32, limit: [f32; 2]) -> [f32; 2] {
        let i = e as usize;
        let flags = self.heads[i].flags;
        let was_far = self.heads[i].spaces & space_flag::FAR_OUT;
        if flags & flag::LAYOUT != 0 && flags & (flag::NATURAL[0] | flag::NATURAL[1]) != 0 {
            self.fitted.remove(&e);
        }
        const LIMITED: u16 = flag::LIMITED[0] | flag::LIMITED[1];
        self.heads[i].flags &= !(flag::LAYOUT | flag::OVERFLOW | flag::STEADY | LIMITED);
        self.heads[i].spaces &= !space_flag::FAR_OUT;
        for (probing, flag) in self.probing.into_iter().zip(flag::NATURAL) {
            if probing {
                self.heads[i].flags |= flag;
            }
        }
        let is_new = self.geometry[i].limit[0].is_nan();
        self.geometry[i].limit = limit;
        if is_new && self.repeats_previous(e, limit) {
            #[cfg(test)]
            self.check_repeated(text, e, limit);
            return self.geometry[i].size;
        }
        self.laid_out += (e != self.layer) as u32;
        let mut style = self.style(e).layout;
        let own = style.size.map(|s| s.kind);
        for (size, stretched) in style.size.iter_mut().zip(flag::STRETCHED) {
            if flags & stretched != 0 {
                *size = Length::new(Length::FILL, 1.);
            }
        }
        // The least height of a control, which any other height replaces.
        if style.size[1].kind == Length::FIT {
            style.min[1] = style.min[1].max(style.size[1].value);
        }
        let kind = self.heads[i].kind;
        let asks = self.asks_children(e);
        let size = match kind {
            // A window gives everything to a container that is alone in it.
            Kind::Column if e == self.root && self.has_one_child(e) => {
                self.stack(text, e, &style, limit)
            }
            Kind::Label | Kind::Button => self.text_size(text, e, &style, limit),
            Kind::Input => {
                let exact = Self::exact(&style, limit);
                match self.input(e).and_then(|input| input.spec.area) {
                    Some(area) => self.area_size(text, e, area, &style, exact, INPUT_WIDTH),
                    None => {
                        self.heads[i].flags |= flag::STEADY;
                        let padding = sides(&style.padding);
                        let mut height = style.line();
                        if style.icons != [0; 2] {
                            height = height.max(style.icon_size);
                        }
                        let natural = [INPUT_WIDTH, height + padding[1]];
                        [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, natural[a])))
                    }
                }
            }
            Kind::Image => self.image_size(e, &style, limit),
            Kind::Row => self.line::<false>(text, e, 0, &style, limit),
            Kind::Column | Kind::Popup | Kind::Dialog => {
                self.line::<false>(text, e, 1, &style, limit)
            }
            Kind::Scroll => self.line::<true>(text, e, 1, &style, limit),
            Kind::Wrap => self.wrap(text, e, &style, limit),
            Kind::Fit => self.canvas(text, e, &style, limit),
            Kind::List => self.rows(text, e, &style, limit),
            Kind::Stack
            | Kind::Sized
            | Kind::Spacer
            | Kind::Video
            | Kind::Canvas
            | Kind::Movable => self.stack(text, e, &style, limit),
            // Its popups are laid out and placed when everything else is finished.
            Kind::Layer => limit,
            Kind::Group => unreachable!("a group has no size"),
        };
        for (axis, flag) in flag::LIMITED.into_iter().enumerate() {
            // Otherwise the children have set it.
            if !asks[axis] {
                match own[axis] {
                    Length::FIXED => self.heads[i].flags &= !flag,
                    _ => self.heads[i].flags |= flag,
                }
            }
        }
        let old = std::mem::replace(&mut self.geometry[i].size, size);
        if old != size {
            self.note(e);
            match self.has(e, flag::WRITTEN) {
                true => self.mark_paint(e),
                // It can reach into the window now.
                false => self.mark_moved(e),
            }
            self.scene.moved = true;
            if self.may_have_spaces(e) && self.spaces_of(e)[1] != NONE {
                self.queue_spaces(e);
            }
            if kind.scrolls() {
                self.note_area(e);
            }
        } else if self.has(e, flag::OVERFLOW)
            && (flags & flag::OVERFLOW == 0 || self.heads[i].spaces & space_flag::FAR_OUT > was_far)
            && !self.has(e, flag::WRITTEN)
        {
            // Its content can reach into the window now.
            self.mark_moved(e);
        }
        if old != size && kind == Kind::Input {
            self.touch_input(e, false);
        }
        if matches!(kind, Kind::Sized | Kind::List | Kind::Canvas) && (is_new || old != size) {
            self.resized.push(e);
        }
        size
    }
    /// Gives a new container the sizes and places of the sibling before it, if both have the same
    /// structure, styles and limit. Most rows of a table do.
    fn repeats_previous(&mut self, e: u32, limit: [f32; 2]) -> bool {
        const STRETCHED: u16 = flag::STRETCHED[0] | flag::STRETCHED[1];
        const LIMITED: u16 = flag::LIMITED[0] | flag::LIMITED[1];
        const NATURAL: u16 = flag::NATURAL[0] | flag::NATURAL[1];
        let Link {
            previous, first, ..
        } = self.links[e as usize];
        if previous == NONE
            || first == NONE
            || self.probing != [false; 2]
            || self.geometry[previous as usize].limit != limit
            || (self.heads[e as usize].flags ^ self.heads[previous as usize].flags) & STRETCHED != 0
        {
            return false;
        }
        #[cfg(test)]
        if self.is_checking {
            return false;
        }
        // Where the text decides the width, each row differs. Looking costs little, but not nothing.
        const TRIES: u32 = 8;
        self.differing += 1;
        if self.differing > TRIES && !self.differing.is_multiple_of(4 * TRIES) {
            return false;
        }
        let mut count = 0;
        let is_same = self.walk_both(e, previous, |tree, e, like| {
            let (a, b) = (&tree.heads[e as usize], &tree.heads[like as usize]);
            let is_simple = matches!(
                a.kind,
                Kind::Row
                    | Kind::Column
                    | Kind::Wrap
                    | Kind::Stack
                    | Kind::Label
                    | Kind::Button
                    | Kind::Spacer
                    | Kind::Image
                    | Kind::Group
            );
            count += (a.kind != Kind::Group) as u32;
            is_simple
                && (a.kind, a.style) == (b.kind, b.style)
                && a.flags & (flag::FRESH | NATURAL) == flag::FRESH
                && b.flags & (flag::LAYOUT | NATURAL) == 0
                && !tree.may_have_spaces(e)
                // The letters decide where such children are.
                && (!tree.has_baselines
                    || a.kind != Kind::Row
                    || tree.style(e).layout.align != LayoutStyle::BASELINE)
                && (b.flags & flag::STEADY != 0
                    || a.kind != Kind::Image
                        && tree.texts[e as usize].as_bytes()
                            == tree.texts[like as usize].as_bytes())
        });
        if !is_same {
            return false;
        }
        self.differing = 0;
        let place = self.geometry[e as usize].place;
        self.walk_both(e, previous, |tree, e, like| {
            const COPIED: u16 = STRETCHED | LIMITED | flag::OVERFLOW | flag::STEADY;
            tree.geometry[e as usize] = tree.geometry[like as usize];
            let copied = tree.heads[like as usize].flags & COPIED;
            let flags = &mut tree.heads[e as usize].flags;
            *flags = *flags & !(COPIED | flag::LAYOUT) | copied;
            if copied & flag::OVERFLOW != 0 {
                let far = tree.heads[like as usize].spaces & space_flag::FAR_OUT;
                tree.heads[e as usize].spaces |= far;
            }
            tree.note(e);
            true
        });
        // The parent decides this one.
        self.geometry[e as usize].place = place;
        self.laid_out += count;
        self.scene.moved = true;
        true
    }
    /// Calls `f` for each pair of elements in two trees, parents first, while it returns true.
    /// Returns whether all pairs did and both trees have the same structure.
    fn walk_both(
        &mut self,
        a: u32,
        b: u32,
        mut f: impl FnMut(&mut Self, u32, u32) -> bool,
    ) -> bool {
        let (mut x, mut y) = (a, b);
        loop {
            if !f(self, x, y) {
                return false;
            }
            let mut next = (self.links[x as usize].first, self.links[y as usize].first);
            while next == (NONE, NONE) {
                if x == a {
                    return true;
                }
                let (from, like) = (&self.links[x as usize], &self.links[y as usize]);
                next = (from.next, like.next);
                (x, y) = (from.parent, like.parent);
            }
            if next.0 == NONE || next.1 == NONE {
                return false;
            }
            (x, y) = next;
        }
    }
    /// The size of an element whose content does not matter.
    fn exact(style: &LayoutStyle, limit: [f32; 2]) -> [Option<f32>; 2] {
        [0, 1].map(|a| {
            let size = style.size[a].exact(limit[a]);
            size.map(|size| style.clamp(a, size))
        })
    }
    /// An image has one unit per pixel. With one side given, or with less room, it keeps its
    /// proportions.
    fn image_size(&mut self, e: u32, style: &LayoutStyle, limit: [f32; 2]) -> [f32; 2] {
        let border = self.style(e).look.borders;
        let padding = sides(&style.padding);
        let around = [0, 1].map(|a| padding[a] + border[a] + border[a + 2]);
        let exact = Self::exact(style, limit);
        let is_fixed =
            |a: usize| style.size[a].kind == Length::FIXED || !self.has(e, flag::NATURAL[a]);
        if exact[0].is_some() && exact[1].is_some() && is_fixed(0) && is_fixed(1) {
            self.heads[e as usize].flags |= flag::STEADY;
        }
        let image = self.texts[e as usize].image();
        let natural = image.map_or([0.; 2], |image| image.size().map(|v| v as f32));
        let mut scale = f32::INFINITY;
        for a in (0..2).filter(|&a| natural[a] > 0.) {
            let most = match (exact[a], style.size[a].kind) {
                (Some(size), _) => size,
                (_, Length::SHRINK) => limit[a].min(style.max[a]),
                _ => style.max[a],
            };
            scale = scale.min((most - around[a]).max(0.) / natural[a]);
        }
        if exact == [None; 2] {
            scale = scale.min(1.);
        }
        if !scale.is_finite() {
            scale = 1.;
        }
        [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, natural[a] * scale + around[a])))
    }
    fn text_size(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let mut padding = sides(&style.padding);
        let exact = Self::exact(style, limit);
        let has_icons = style.icons != [0; 2];
        if has_icons {
            let is_empty = self.texts[e as usize].is_empty();
            padding[0] += style.icon_room(!is_empty).iter().sum::<f32>();
        }
        let most = match style.size[0].kind {
            Length::SHRINK => limit[0].min(style.max[0]),
            _ => style.max[0],
        };
        let room = (exact[0].unwrap_or(most) - padding[0]).max(0.);
        let wraps = style.wraps() && room.is_finite();
        let line = style.line();
        let mut content = [0., line];
        if wraps || exact[0].is_none() {
            let fit = match wraps {
                true => match style.cut() {
                    Some((lines, ellipsis)) => Fit::Lines {
                        width: room,
                        lines,
                        ellipsis,
                    },
                    None => Fit::Wrap(room),
                },
                false => Fit::Line,
            };
            self.shaped += 1;
            let text_style = style.text();
            let words = &self.texts[e as usize];
            content = match words.is_rich() {
                false => text.measure(words.as_str(), &text_style, fit),
                true => measure_rich(text, words, text_style, fit),
            };
            content[0] = content[0].min(room);
        }
        if has_icons {
            let text = if self.texts[e as usize].is_empty() {
                0.
            } else {
                content[1]
            };
            // An icon is in the middle of the first line.
            content[1] = text + (style.icon_size - line.min(text)).max(0.);
        }
        let fixed = style.size[0].kind == Length::FIXED || !self.has(e, flag::NATURAL[0]);
        if exact[0].is_some() && !wraps && fixed {
            self.heads[e as usize].flags |= flag::STEADY;
        }
        // Further lines have the same room around them as a single one.
        let more = content[1] - line;
        if more > 0. && exact[1].is_none() && style.size[1].kind == Length::FIT {
            content[1] = content[1].max(style.size[1].value + more - padding[1]);
        }
        [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])))
    }
    pub(crate) fn set_place(&mut self, e: u32, place: [f32; 2]) {
        let old = &mut self.geometry[e as usize].place;
        if *old != place {
            *old = place;
            self.note(e);
            self.mark_placed(e);
        }
    }
    fn has_one_child(&self, e: u32) -> bool {
        let first = self.first_child(e);
        first != NONE && self.next_child(first, e) == NONE
    }
    /// The axes in which a child takes the size of its parent, if the parent gives it in `axes`.
    fn stretches(&self, child: u32, axes: [bool; 2]) -> [bool; 2] {
        let may = match self.heads[child as usize].kind {
            Kind::Row
            | Kind::Column
            | Kind::Wrap
            | Kind::Stack
            | Kind::Scroll
            | Kind::List
            | Kind::Movable => axes,
            // One line of text needs no more height.
            Kind::Input => [axes[0], false],
            _ => return [false; 2],
        };
        let style = &self.style(child).layout;
        [0, 1].map(|a| may[a] && style.size[a].kind == Length::FIT && style.align_self[a] == 0)
    }
    /// Lets a child take its limit as its size in some axes. `limit` is the next one.
    #[inline]
    fn set_stretched(&mut self, child: u32, axes: [bool; 2], limit: [f32; 2]) {
        let flags = self.heads[child as usize].flags;
        let was = flag::STRETCHED.map(|f| flags & f != 0);
        if was != axes {
            self.change_stretched(child, was, axes, limit);
        }
    }
    #[inline(never)]
    fn change_stretched(&mut self, child: u32, was: [bool; 2], axes: [bool; 2], limit: [f32; 2]) {
        let i = child as usize;
        let flags = self.heads[i].flags;
        for (flag, on) in flag::STRETCHED.into_iter().zip(axes) {
            match on {
                true => self.heads[i].flags |= flag,
                false => self.heads[i].flags &= !flag,
            }
        }
        let g = &mut self.geometry[i];
        let free = |a: usize| flags & flag::LIMITED[a] == 0;
        let same = (0..2).all(|a| match (was[a], axes[a]) {
            (true, true) => g.limit[a] == limit[a],
            // It has this size already, so nothing inside changes.
            (false, true) => free(a) && g.size[a] == limit[a],
            (true, false) => false,
            (false, false) => g.limit[a] == limit[a] || free(a),
        });
        // Without a known limit, it is laid out in any case.
        let known = same && flags & flag::LAYOUT == 0 && !g.limit[0].is_nan();
        g.limit = if known { limit } else { [f32::NAN; 2] };
    }
    /// Lays out a child. Where the parent does not know its own size yet, a child that stretches
    /// first gets the size of its content, and [`Self::finish`] makes it larger.
    fn child(
        &mut self,
        text: &mut dyn TextEngine,
        child: u32,
        limit: [f32; 2],
        probe: [bool; 2],
        stretch: &Stretch,
    ) -> [f32; 2] {
        let now = self.stretches(child, stretch.now);
        let all = match stretch.now == stretch.all {
            true => now,
            false => self.stretches(child, stretch.all),
        };
        if now == all {
            self.set_stretched(child, now, limit);
            return self.probe(text, child, limit, probe);
        }
        stretch.waits.set(true);
        let flags = self.heads[child as usize].flags;
        if flags & flag::LAYOUT == 0
            && let Some(fitted) = self.fitted.get_mut(&child)
            && fitted.stretched == now
            && (0..2)
                .all(|a| fitted.limit[a] == limit[a] || !now[a] && flags & flag::LIMITED[a] == 0)
        {
            fitted.limit = limit;
            return fitted.size;
        }
        self.set_stretched(child, now, limit);
        let size = self.probe(
            text,
            child,
            limit,
            [0, 1].map(|a| probe[a] || all[a] && !now[a]),
        );
        let fitted = Fitted {
            limit,
            stretched: now,
            size,
        };
        self.fitted.insert(child, fitted);
        size
    }
    /// The axes in which the children decide whether an element depends on its limit.
    #[inline]
    fn asks_children(&self, e: u32) -> [bool; 2] {
        let kind = self.heads[e as usize].kind;
        let asks = self
            .style(e)
            .layout
            .size
            .map(|size| size.kind == Length::FIT);
        match kind {
            // The width of a list does not depend on its rows either.
            Kind::List => [false; 2],
            Kind::Scroll => {
                let hides = self.scrolling(e);
                [asks[0] && !hides[0], asks[1] && !hides[1]]
            }
            _ => asks,
        }
    }
    /// Notes whether a child depends on the limit of this element.
    fn note_limited(&mut self, e: u32, child: u32, main: Option<usize>) {
        let head = self.heads[child as usize];
        let size = self.style(child).layout.size;
        for (a, flag) in flag::LIMITED.into_iter().enumerate() {
            let limited = match size[a].kind {
                Length::FIXED => false,
                Length::FIT => head.flags & flag != 0,
                _ => head.kind != Kind::Spacer || main.is_none_or(|main| main == a),
            };
            if limited {
                self.heads[e as usize].flags |= flag;
            }
        }
    }
    /// Notes whether a child, or something inside it, is outside of `size`.
    fn note_overflow(&mut self, e: u32, child: u32, size: [f32; 2]) {
        // Rounding in sums of sizes must not count.
        const SLACK: f32 = 0.01;
        let g = &self.geometry[child as usize];
        let is_outside =
            |by: f32| (0..2).any(|a| g.place[a] < -by || g.place[a] + g.size[a] > size[a] + by);
        let look = &self.style(child).look;
        let cut = look.clip != 0 || self.heads[child as usize].kind.has_space();
        if !(is_outside(SLACK) || look.grouped != 0 || !cut && self.has(child, flag::OVERFLOW)) {
            return;
        }
        let more = if cut { 0. } else { self.outside(child) };
        // A shadow is around the child, and a translation can move it anywhere.
        let is_far = is_outside(NEAR - more)
            || more == f32::INFINITY
            || look.grouped != 0
            || look.shadow_color != Color::NONE;
        let head = &mut self.heads[e as usize];
        head.flags |= flag::OVERFLOW;
        if is_far {
            head.spaces |= space_flag::FAR_OUT;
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
    fn line<const SCROLLS: bool>(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        main: usize,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let cross = 1 - main;
        let mut scrolls = [false; 2];
        let mut padding = sides(&style.padding);
        if SCROLLS {
            scrolls = self.scrolling(e);
            let room = self.bar_room(e);
            padding = [padding[0] + room[0], padding[1] + room[1]];
        }
        let exact = Self::exact(style, limit);
        let mut inner = less(
            [0, 1].map(|a| exact[a].unwrap_or(limit[a].min(style.max[a]))),
            padding,
        );
        for (inner, scrolls) in inner.iter_mut().zip(scrolls) {
            if scrolls {
                *inner = f32::INFINITY;
            }
        }
        let mut all = [false; 2];
        all[cross] = style.align == 0;
        // Across a scroll area, the content can be larger than the view.
        let is_known = exact[cross].is_some() && !scrolls[cross];
        let stretch = &Stretch::new(all.map(|all| all && is_known), all);
        let least = match exact[cross] {
            Some(size) if scrolls[cross] => size,
            _ => style.min[cross],
        };
        let least = (least - padding[cross]).max(0.);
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
            let mut length = layout.size[main];
            if length.kind == Length::FIT {
                let is_open = match self.heads[child as usize].kind {
                    // It would never scroll if it could be longer than the room for it.
                    Kind::Scroll | Kind::List => self.scrolling(child)[main],
                    // It would never wrap either.
                    Kind::Wrap => main == 0,
                    _ => false,
                };
                if is_open {
                    length.kind = Length::SHRINK;
                }
            }
            let (min, max) = (layout.min[main], layout.max[main]);
            let unknown = !is_known && filling == Filling::None;
            if unknown && self.fills(child, cross, main) {
                filling = self.filling(e, cross, main);
                // If only some fill it, the others decide, and those are laid out after them.
                waits = filling == Filling::Some;
                // If all do, their natural size decides.
                if filling == Filling::All && inner[cross].is_finite() {
                    let natural = self.natural(text, e, cross, inner, stretch);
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
                let mut probe = [false; 2];
                probe[cross] = open;
                let size = self.child(text, child, limit, probe, stretch);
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
            let mut probe = [false; 2];
            probe[cross] = late || limit[cross].is_infinite();
            used += self.child(text, child, limit, probe, stretch)[main];
        }
        let mut fills = false;
        if !flexible.is_empty() {
            let left = inner[main] - used;
            // A parent that fits its content gives no more than the content needs.
            let least = exact[main]
                .is_none()
                .then(|| style.min[main] - padding[main] - used);
            let (sum, most, open) =
                self.share(text, &mut flexible, main, inner, left, least, stretch);
            used += sum;
            across = across.max(most);
            late |= open;
            fills = exact[main].is_some() && flexible.iter().any(|f| f.weight >= 0.);
        }

        let mut above = 0.;
        let on_baseline = !SCROLLS && main == 0 && style.align == LayoutStyle::BASELINE;
        if on_baseline {
            let [up, down] = self.around_baseline(text, e);
            (above, across) = (up, across.max(up + down));
        }
        let mut across_all =
            exact[cross].unwrap_or_else(|| style.clamp(cross, across + padding[cross]));
        if scrolls[cross] {
            across_all = across_all.max(across + padding[cross]);
        }
        if late || stretch.waits.get() {
            let mut room = [0.; 2];
            room[cross] = (across_all - padding[cross]).max(0.);
            used += self.finish(text, e, [late; 2], Some(main), room, stretch);
        }
        let mut content = [0.; 2];
        content[main] = match fills {
            true => inner[main].max(used),
            false => used,
        };
        content[cross] = across;
        let mut size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])));
        let mut room = less(size, padding);
        if scrolls != [false; 2] {
            for a in (0..2).filter(|a| scrolls[*a] && exact[*a].is_none()) {
                size[a] = size[a].min(limit[a]);
            }
            let bars = self.bar_room(e);
            let view = less(size, bars);
            room = less(size, padding);
            if scrolls[cross] {
                room[cross] = room[cross].max(across_all - padding[cross]);
            }
            let content = [0, 1].map(|a| (content[a] + padding[a] - bars[a]).max(view[a]));
            self.set_content_size(e, content.map(f64::from), view);
        }

        // Places never change a size.
        let free = (room[main] - used).max(0.);
        let mut at = style.padding[main];
        if !scrolls[main] {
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
        let asks = self.asks_children(e) != [false; 2];
        let mut child = self.first_child(e);
        while child != NONE {
            let layout = &self.style(child).layout;
            let (margin, both) = (layout.margin, sides(&layout.margin));
            let align = match layout.align_self[cross] {
                0 => style.align,
                own => own,
            };
            let own = self.geometry[child as usize].size;
            let free = (room[cross] - own[cross] - both[cross]).max(0.);
            let mut place = [0.; 2];
            place[main] = at + margin[main];
            place[cross] = style.padding[cross] + margin[cross] + free * Align::share(align);
            if on_baseline && let Some(up) = self.above_baseline(text, child) {
                place[cross] += above - up;
            }
            self.set_place(child, place);
            if asks {
                self.note_limited(e, child, Some(main));
            }
            if scrolls == [false; 2] {
                self.note_overflow(e, child, size);
            }
            at += own[main] + both[main] + gap;
            child = self.next_child(child, e);
        }
        size
    }
    /// The size of the content in an axis that all children fill, for an axis across the
    /// direction.
    fn natural(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        axis: usize,
        inner: [f32; 2],
        stretch: &Stretch,
    ) -> f32 {
        let mut most = 0f32;
        let mut child = self.first_child(e);
        while child != NONE {
            let margin = sides(&self.style(child).layout.margin);
            let mut limit = less(inner, margin);
            limit[axis] = f32::INFINITY;
            let mut probe = [false; 2];
            probe[axis] = true;
            most = most.max(self.child(text, child, limit, probe, stretch)[axis] + margin[axis]);
            child = self.next_child(child, e);
        }
        most
    }
    /// Lays out children that shrink, and then those that fill. Returns the sum of the sizes in
    /// the direction, the largest one across it with its margin, and whether a child that fills
    /// needs [`Self::finish`]. With `least`, the parent fits its content: children that fill share
    /// only what they need, or this much.
    #[expect(clippy::too_many_arguments, reason = "the locals of one caller")]
    fn share(
        &mut self,
        text: &mut dyn TextEngine,
        flexible: &mut [Flexible],
        main: usize,
        inner: [f32; 2],
        left: f32,
        least: Option<f32>,
        stretch: &Stretch,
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
            let mut probe = [false; 2];
            probe[1 - main] = open;
            probe[main] = f.weight < 0. && several;
            let got = tree.child(text, e, limit, probe, stretch);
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
                let mut probe = [false; 2];
                probe[main] = true;
                most =
                    most.max(self.child(text, f.element, limit, probe, stretch)[main] / f.weight);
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
    /// Gives children the size of the parent, which is known now: those that stretch, and in the
    /// axes `late` those that fill. Only the axes of `room` that need it are read. Returns how
    /// much longer the children that stretch became along `main`.
    fn finish(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        late: [bool; 2],
        main: Option<usize>,
        room: [f32; 2],
        stretch: &Stretch,
    ) -> f32 {
        let mut more = 0.;
        let mut child = self.first_child(e);
        while child != NONE {
            more += self.finish_child(text, child, late, main, room, stretch);
            child = self.next_child(child, e);
        }
        more
    }
    #[inline]
    fn finish_child(
        &mut self,
        text: &mut dyn TextEngine,
        child: u32,
        late: [bool; 2],
        main: Option<usize>,
        room: [f32; 2],
        stretch: &Stretch,
    ) -> f32 {
        let fills =
            [0, 1].map(|a| late[a] && main != Some(a) && self.fills(child, a, main.unwrap_or(a)));
        let all = self.stretches(child, stretch.all);
        let waits = all != self.stretches(child, stretch.now);
        if !waits && fills == [false; 2] {
            return 0.;
        }
        let margin = sides(&self.style(child).layout.margin);
        let g = &self.geometry[child as usize];
        let (mut limit, before) = match self.fitted.get(&child) {
            Some(fitted) if waits => (fitted.limit, fitted.size),
            _ => (g.limit, g.size),
        };
        for a in 0..2 {
            if fills[a] || all[a] && !stretch.now[a] {
                limit[a] = (room[a] - margin[a]).max(0.);
            }
        }
        self.set_stretched(child, all, limit);
        let size = self.layout(text, child, limit);
        match main {
            Some(main) if waits => size[main] - before[main],
            _ => 0.,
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
        let stretch = &Stretch::new(exact.map(|e| e.is_some()), [true; 2]);
        let mut others_decide = [false; 2];
        for axis in 0..2 {
            // There is no direction in a stack, so each axis is like one across it.
            if exact[axis].is_none() {
                match self.filling(e, axis, axis) {
                    Filling::All if inner[axis].is_finite() => {
                        let size = self.natural(text, e, axis, inner, stretch);
                        let least = style.min[axis] - padding[axis];
                        inner[axis] = inner[axis].min(size.max(least));
                    }
                    Filling::Some => others_decide[axis] = true,
                    _ => {}
                }
            }
        }
        let content = self.stack_children(text, e, inner, others_decide, stretch);
        let size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])));
        let room = less(size, padding);
        let late = [0, 1].map(|a| inner[a].is_infinite() || others_decide[a]);
        if late != [false; 2] || stretch.waits.get() {
            self.finish(text, e, late, None, room, stretch);
        }
        self.place_stack(e, style, room);
        let asks = self.asks_children(e) != [false; 2];
        let mut child = self.first_child(e);
        while child != NONE {
            if asks {
                self.note_limited(e, child, None);
            }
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
        stretch: &Stretch,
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
                    let open = [0, 1].map(|a| {
                        waits[0] != waits[1] || limit[a].is_infinite() && self.fills(child, a, a)
                    });
                    let size = self.child(text, child, limit, open, stretch);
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
                let share = Align::share(layout.align_self[a]);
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
        let stretch = &Stretch::new([true; 2], [true; 2]);
        self.stack_children(text, e, style.canvas, [false; 2], stretch);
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
    /// Rows of a list, of which only some exist.
    fn rows(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let one = f64::from(style.row_height);
        let Some(each) = self.each_mut(e) else {
            return Self::exact(style, limit).map(|size| size.unwrap_or(0.));
        };
        let places: Vec<_> = each.places().collect();
        let is_measured = each.rows.is_measured();
        let mut heights = each.heights.take();
        let count = self.extra(e).map_or(0, |x| x.rows);
        let exact = Self::exact(style, limit);
        let width = exact[0].unwrap_or_else(|| style.clamp(0, 0.).min(limit[0]));
        let width = (width - self.bar_room(e)[0]).max(0.);
        if is_measured && let Some(heights) = &mut heights {
            self.measure(text, e, &places, heights, width);
        }
        let area = self.area(e);
        let origin = area.map_or(0., |a| a.origin);
        let mut child = self.first_child(e);
        let mut next = (usize::MAX, 0.);
        for row in places {
            if child == NONE {
                break;
            }
            let (top, height) = match &heights {
                Some(heights) => {
                    let top = if next.0 == row {
                        next.1
                    } else {
                        heights.top(row)
                    };
                    (top, heights.height(row))
                }
                None => (row as f64 * one, style.row_height),
            };
            next = (row + 1, top + f64::from(height));
            let limit = [width, height];
            if !is_measured {
                self.set_stretched(child, self.stretches(child, [true; 2]), limit);
                self.layout(text, child, limit);
            }
            // The place in the whole list can be too large for an exact `f32`.
            self.set_place(child, [0., (top - origin) as f32]);
            child = self.next_child(child, e);
        }
        let total = heights
            .as_ref()
            .map_or(f64::from(count) * one, |h| h.total());
        if let Some(each) = self.each_mut(e) {
            each.heights = heights;
        }
        let size = [0, 1].map(|a| {
            let natural = [0., total as f32][a];
            exact[a].unwrap_or_else(|| style.clamp(a, natural).min(limit[a]))
        });
        let view = less(size, self.bar_room(e));
        let content = [f64::from(view[0]), total.max(view[1].into())];
        self.set_content_size(e, content, view);
        size
    }
    /// The row that keeps its place: the one that did when others came or went, or the first visible
    /// one that was on the screen before, because its height is not a guess. Without them, it is the
    /// first visible one.
    fn steady_row(&self, e: u32, places: &[usize], heights: &Heights, scroll: f64) -> usize {
        if let Some(row) = self.area(e).and_then(|a| a.anchor) {
            return row;
        }
        let first = heights.row_at(scroll);
        let end = scroll + f64::from(self.view_of(e)[1]);
        let mut child = self.first_child(e);
        for &row in places {
            if child == NONE || row >= first && heights.top(row) >= end {
                break;
            }
            if row >= first && !self.has(child, flag::FRESH) {
                return row;
            }
            child = self.next_child(child, e);
        }
        first
    }
    /// Lays out the rows whose content decides their height. The first visible one keeps its place.
    fn measure(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        places: &[usize],
        heights: &mut Heights,
        width: f32,
    ) {
        let scroll = self.offset(e)[1];
        let first = self.steady_row(e, places, heights, scroll);
        let within = scroll - heights.top(first);
        let mut child = self.first_child(e);
        let mut differs = false;
        for &row in places {
            if child == NONE {
                break;
            }
            let limit = [width, f32::INFINITY];
            self.set_stretched(child, self.stretches(child, [true, false]), limit);
            // An empty row still counts, or a list of them would have no end.
            let height = self.layout(text, child, limit)[1].max(1.);
            if heights.height(row) != height {
                heights.set(row, height);
                differs = true;
            }
            child = self.next_child(child, e);
        }
        if !differs {
            return;
        }
        // Other rows can be visible now.
        self.resized.push(e);
        if scroll > 0. && !self.area(e).is_some_and(|a| a.sticks) {
            let within = within.min(heights.height(first).into());
            self.scroll_with_rows(e, heights.top(first) + within);
        }
    }
}

#[cfg(test)]
use crate::tree::Geometry;
#[cfg(test)]
impl Tree {
    /// Lays out an element that took over the layout of its sibling, and compares.
    fn check_repeated(&mut self, text: &mut dyn TextEngine, e: u32, limit: [f32; 2]) {
        let counts = (self.laid_out, self.shaped, self.geometry[e as usize].place);
        let mut copied = Vec::new();
        self.walk_both(e, e, |tree, x, _| {
            copied.push((x, tree.geometry[x as usize], tree.heads[x as usize].flags));
            if tree.heads[x as usize].kind != Kind::Group {
                tree.geometry[x as usize] = Geometry {
                    place: [0.; 2],
                    size: [0.; 2],
                    limit: [f32::NAN; 2],
                };
                tree.heads[x as usize].flags |= flag::LAYOUT;
            }
            true
        });
        self.is_checking = true;
        self.layout(text, e, limit);
        self.is_checking = false;
        (self.laid_out, self.shaped, self.geometry[e as usize].place) = counts;
        const COMPARED: u16 = !(flag::FRESH | flag::MOVED | flag::PAINT);
        for (x, geometry, flags) in copied {
            let (kind, new) = (self.heads[x as usize].kind, &self.geometry[x as usize]);
            assert_eq!(new.size, geometry.size, "{kind:?}");
            assert_eq!(new.place, geometry.place, "{kind:?}");
            let flags = (self.heads[x as usize].flags & COMPARED, flags & COMPARED);
            assert_eq!(
                flags.0, flags.1,
                "{kind:?}: {:016b} {:016b}",
                flags.0, flags.1
            );
        }
        REPEATED.set(REPEATED.get() + 1);
    }
}
#[cfg(test)]
thread_local! {
    /// How often an element took over a layout.
    static REPEATED: Cell<u32> = const { Cell::new(0) };
}
#[cfg(test)]
mod tests {
    use super::REPEATED;
    use crate::{Entity, ListValue, Ui, Value, View, Window, engine::Engine};

    struct Table {
        rows: ListValue<Value<String>>,
        labels: [Value<String>; 2],
    }
    impl View for Table {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                for label in &self.labels {
                    ui.row().show(|ui| {
                        ui.label(label);
                        ui.button("Same");
                    });
                }
                ui.each(&self.rows, |ui| {
                    ui.row().gap(4.).show(|ui| {
                        ui.text(|_, row, out| out.push(&row.get())).width(80.);
                        ui.button("Select");
                    });
                });
            });
        }
    }
    #[test]
    fn rows_take_over_the_layout_of_the_one_before() {
        let texts = |n: usize| (0..n).map(|i| Value::new("x".repeat(i)));
        let view = Entity::new(Table {
            rows: ListValue::from_iter(texts(20)),
            labels: ["short", "much longer"].map(|t| Value::new(t.to_owned())),
        });
        let mut text = Engine::new();
        let before = REPEATED.get();
        let mut window = Window::new(&view, [400., 800.], 1.);
        window.frame(&mut text);
        // The text decides the width in the first two rows, so they differ.
        assert_eq!(REPEATED.get() - before, 19);
    }
}
