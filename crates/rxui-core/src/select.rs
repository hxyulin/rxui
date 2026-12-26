//! Text of labels that the user selects with the pointer and copies.
//!
//! A window has one selection. It is two ends, each a label with a part of its text, and the order
//! of the tree says what is between them. A press only notes its place, because finding the letter
//! there needs the text engine, which the next frame has.
use crate::{
    clipboard,
    edit::unit_around,
    input::{Named, On},
    lines::bars_of_line,
    rich::simplify,
    scene::{Instance, Kind as Shape},
    style::{Align, LayoutStyle, Length, Look},
    text::{CaretLine, Fit, RichText, TextEngine},
    theme,
    tree::{Kind, NONE, Tree},
    window::Window,
    words::Words,
};
use rustc_hash::FxHashMap;
use std::ops::Range;

/// A label with the letters that a press means there: none, a word or a paragraph.
#[derive(Clone)]
struct End {
    label: Named,
    range: Range<usize>,
    /// The selection ends when the label shows another text.
    text: Words,
}
pub(crate) struct TextSelection {
    /// The element with `selectable`.
    root: Named,
    ends: Option<[End; 2]>,
    /// Where a press started it, until the next frame.
    from: Option<[f32; 2]>,
    /// Where the pointer is now, until the next frame.
    to: Option<[f32; 2]>,
    /// One for letters, two for words and more for paragraphs.
    count: u32,
    is_dragged: bool,
    /// The ends differ from those of the last frame.
    is_new: bool,
}

impl Tree {
    /// The element whose texts a press on a path selects.
    pub(crate) fn selectable_around(&self, path: &[Named]) -> Option<Named> {
        let mut found = None;
        for &(e, birth) in path {
            if !self.is_live(e, birth) {
                return None;
            }
            let kind = self.heads[e as usize].kind;
            if self.style(e).look.focusable & Look::SELECTABLE != 0 {
                found = Some((e, birth));
            }
            // What is around a button cannot take its press.
            let has_use =
                kind == Kind::Input || self.is_pressable(e) || self.listens(e, On::DragStart);
            if has_use || matches!(kind, Kind::Popup | Kind::Dialog) {
                break;
            }
        }
        found.filter(|f| !self.is_inert(f.0))
    }
    /// The labels in an element that can be selected, in the order of the tree.
    fn labels_in(&self, root: u32) -> Vec<u32> {
        fn collect(tree: &Tree, e: u32, all: &mut Vec<u32>) {
            let kind = tree.heads[e as usize].kind;
            if kind == Kind::Label && !tree.texts[e as usize].is_empty() {
                all.push(e);
            }
            if kind == Kind::Input || tree.is_pressable(e) {
                return;
            }
            let mut child = tree.links[e as usize].first;
            while child != NONE {
                collect(tree, child, all);
                child = tree.links[child as usize].next;
            }
        }
        let mut all = Vec::new();
        collect(self, root, &mut all);
        all
    }
    /// How a label lays out its text: the room, what happens without enough of it, and whether each
    /// line has an alignment of its own.
    pub(crate) fn text_fit(layout: &LayoutStyle, width: f32) -> (f32, Fit, bool) {
        let room = (width - layout.padding[0] - layout.padding[2]).max(0.);
        // Room for rounding in the sum of the text and its padding.
        const SLACK: f32 = 0.01;
        let limited = layout.size[0].kind != Length::FIT || layout.max[0].is_finite();
        let width = room + SLACK;
        let fit = match (layout.wraps(), limited) {
            (_, false) => Fit::Line,
            _ if let Some((lines, ellipsis)) = layout.cut() => Fit::Lines {
                width,
                lines,
                ellipsis,
            },
            (true, true) => Fit::Wrap(width),
            (false, true) => Fit::Ellipsis(width),
        };
        let aligned = matches!(fit, Fit::Wrap(_) | Fit::Lines { .. }) && layout.align > 1;
        (room, fit, aligned)
    }
    /// The lines of a label with the places of their letters, from the top left inside its padding.
    fn label_lines(&self, engine: &mut dyn TextEngine, e: u32) -> Vec<CaretLine> {
        let layout = &self.style(e).layout;
        let words = &self.texts[e as usize];
        let icons = layout.icon_room(!words.is_empty());
        let width = self.geometry[e as usize].size[0] - icons[0] - icons[1];
        let (room, fit, aligned) = Self::text_fit(layout, width);
        let share = Align::share(layout.align);
        let mut lines = Vec::new();
        let (spans, style, _) = simplify(words.as_str(), words.spans(), layout.text());
        let rich = RichText {
            text: words.as_str(),
            spans,
            style,
            fit: match fit {
                Fit::Wrap(_) if aligned => Fit::Wrap(room),
                fit => fit,
            },
            share: aligned.then_some(share),
        };
        let mut by = icons[0];
        if rich.spans.is_empty() {
            let share = rich.share.unwrap_or(0.);
            engine.caret_lines(rich.text, &rich.style, rich.fit, share, &mut lines);
        } else {
            engine.rich_caret_lines(&rich, &mut lines);
        }
        if !aligned && layout.align > 1 {
            let size = match rich.spans.is_empty() {
                true => engine.measure(rich.text, &rich.style, fit),
                false => engine.measure_rich(&rich),
            };
            by += ((room - size[0]) * share).max(0.);
        }
        if by != 0. {
            for caret in lines.iter_mut().flat_map(|l| &mut l.carets) {
                (caret.x, caret.end) = (caret.x + by, caret.end + by);
            }
        }
        lines
    }
    /// The position in a label that is closest to a place in the window.
    fn letter_at(&self, engine: &mut dyn TextEngine, e: u32, at: [f32; 2]) -> usize {
        let (place, scale) = self.window_place(e);
        let layout = &self.style(e).layout;
        let [x, y] = [0, 1].map(|a| (at[a] - place[a]) / scale - layout.padding[a]);
        let lines = self.label_lines(engine, e);
        // A larger icon moves the first line down.
        let lower = match layout.icons != [0; 2] {
            true => (layout.icon_size - layout.line()).max(0.) / 2.,
            false => 0.,
        };
        let number = ((y - lower) / layout.line()).max(0.) as usize;
        let Some(line) = lines.get(number.min(lines.len().saturating_sub(1))) else {
            return 0;
        };
        // Letters behind an ellipsis are all at its end, and a press there means all of them.
        let ends = (line.carets.first(), line.carets.last());
        if let (Some(first), Some(last)) = ends
            && first.x <= last.x
            && x >= last.x
        {
            return last.at;
        }
        let far = |x_of: f32| (x_of - x).abs();
        let closest = line
            .carets
            .iter()
            .min_by(|a, b| far(a.x).total_cmp(&far(b.x)));
        closest.map_or(0, |c| c.at)
    }
    /// What a press at a place in the window means.
    fn end_at(
        &self,
        engine: &mut dyn TextEngine,
        labels: &[u32],
        at: [f32; 2],
        count: u32,
    ) -> Option<End> {
        // Rows count first, so that a place beside a line belongs to it.
        let away = |e: u32| {
            let [x, y, w, h] = self.window_rect(e);
            let out = |v: f32, from: f32, size: f32| (from - v).max(v - from - size).max(0.);
            (out(at[1], y, h), out(at[0], x, w))
        };
        let closer = |a: &&u32, b: &&u32| {
            let (a, b) = (away(**a), away(**b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        };
        let &label = labels.iter().min_by(closer)?;
        let sides = labels.iter().map(|&e| {
            let [_, y, _, h] = self.window_rect(e);
            [y, y + h]
        });
        let [top, bottom] = sides.fold([f32::INFINITY, f32::NEG_INFINITY], |s, y| {
            [s[0].min(y[0]), s[1].max(y[1])]
        });
        let (label, letter) = match () {
            () if at[1] < top => (labels[0], 0),
            () if at[1] > bottom => {
                let last = *labels.last()?;
                (last, self.texts[last as usize].as_str().len())
            }
            () => (label, self.letter_at(engine, label, at)),
        };
        let text = &self.texts[label as usize];
        Some(End {
            label: (label, self.heads[label as usize].birth),
            range: unit_around(text.as_str(), letter, count),
            text: text.clone(),
        })
    }
    /// The boxes behind the selected letters of a label. `at` is where its text starts.
    pub(crate) fn write_selected(
        &self,
        engine: &mut dyn TextEngine,
        e: u32,
        at: [f32; 2],
        space: u32,
        out: &mut Vec<Instance>,
    ) {
        let Some(range) = self.selected.get(&e) else {
            return;
        };
        let layout = &self.style(e).layout;
        for (n, line) in self.label_lines(engine, e).iter().enumerate() {
            let y = at[1] + n as f32 * layout.line();
            // A selected line break is visible.
            let has_break = self.texts[e as usize].as_str()[line.range.end..].starts_with('\n');
            let extra = match has_break && range.contains(&line.range.end) {
                true => layout.font_size / 4.,
                false => 0.,
            };
            bars_of_line(line, range, extra, |from, to| {
                out.push(Instance {
                    rect: [at[0] + from, y, to - from, layout.line()],
                    color: theme::SELECTION,
                    space_kind: Instance::pack(space, Shape::Box),
                    ..Instance::default()
                });
            });
        }
    }
    fn set_selected(&mut self, new: FxHashMap<u32, Range<usize>>) {
        let old = std::mem::replace(&mut self.selected, new);
        let mut changed: Vec<u32> = Vec::new();
        changed.extend(old.keys().filter(|e| !self.selected.contains_key(*e)));
        let is_new = |(e, range): &(&u32, &Range<usize>)| old.get(*e) != Some(*range);
        changed.extend(self.selected.iter().filter(is_new).map(|(e, _)| *e));
        for e in changed {
            if self.heads[e as usize].birth != 0 {
                self.mark_paint(e);
            }
        }
    }
}

impl Window {
    /// A press of the primary button. It ends the selection, or starts one.
    pub(crate) fn press_text(&mut self, path: &[Named], position: [f32; 2]) {
        let root = self.tree.selectable_around(path);
        if let Some(old) = &mut self.text_selection
            && Some(old.root) == root
            && self.modifiers.shift
            && old.ends.is_some()
        {
            (old.to, old.is_dragged, old.is_new) = (Some(position), true, true);
            return;
        }
        self.end_text_selection();
        self.text_selection = root.map(|root| TextSelection {
            root,
            ends: None,
            from: Some(position),
            to: None,
            count: self.press.count,
            is_dragged: true,
            is_new: true,
        });
    }
    pub(crate) fn end_text_selection(&mut self) {
        if self.text_selection.take().is_some() {
            self.tree.set_selected(FxHashMap::default());
        }
    }
    /// The pointer moved while the button is down.
    pub(crate) fn drag_text(&mut self, position: [f32; 2]) {
        if let Some(selection) = &mut self.text_selection
            && selection.is_dragged
        {
            (selection.to, selection.is_new) = (Some(position), true);
            self.scroll_near(Some(position));
        }
    }
    /// The button is up. Returns whether it selected something, so that this was no click.
    pub(crate) fn drop_text(&mut self) -> bool {
        let Some(selection) = &mut self.text_selection else {
            return false;
        };
        self.edge_scroll = None;
        std::mem::take(&mut selection.is_dragged) && !self.tree.selected.is_empty()
            || selection.to.is_some()
    }
    pub(crate) fn is_selecting_text(&self) -> bool {
        self.text_selection.as_ref().is_some_and(|s| s.is_dragged)
    }
    /// The element where the drag that selects text began.
    pub(crate) fn selected_label(&self) -> Option<u32> {
        self.text_selection.as_ref().filter(|s| s.is_dragged)?;
        let &(e, birth) = self.pointer.pressed.first()?;
        self.tree.is_live(e, birth).then_some(e)
    }
    pub(crate) fn has_new_selection(&self) -> bool {
        (self.text_selection.as_ref()).is_some_and(|s| s.is_new)
    }
    /// Finds the letters that the user selects, after the layout.
    pub(crate) fn update_text_selection(&mut self, engine: &mut dyn TextEngine) {
        let Some(mut selection) = self.text_selection.take() else {
            return;
        };
        selection.is_new = false;
        let tree = &self.tree;
        let (root, birth) = selection.root;
        if !tree.is_live(root, birth) || !tree.is_here(root) {
            return self.tree.set_selected(FxHashMap::default());
        }
        let labels = tree.labels_in(root);
        let mut end_at = |at| tree.end_at(engine, &labels, at, selection.count);
        if let Some(end) = selection.from.take().and_then(&mut end_at) {
            selection.ends = Some([end.clone(), end]);
        }
        if let (Some(new), Some([_, end])) =
            (selection.to.take().and_then(end_at), &mut selection.ends)
        {
            *end = new;
        }
        let Some([anchor, end]) = &selection.ends else {
            self.text_selection = Some(selection);
            return;
        };
        let index = |end: &End| {
            let (e, birth) = end.label;
            let is_same =
                tree.is_live(e, birth) && tree.texts[e as usize].as_bytes() == end.text.as_bytes();
            is_same
                .then(|| labels.iter().position(|l| *l == e))
                .flatten()
        };
        let (Some(i), Some(j)) = (index(anchor), index(end)) else {
            return self.tree.set_selected(FxHashMap::default());
        };
        let [a, b] = [(i, &anchor.range), (j, &end.range)];
        let first = (a.0, a.1.start).min((b.0, b.1.start));
        let last = (a.0, a.1.end).max((b.0, b.1.end));
        let mut selected = FxHashMap::default();
        for (n, &e) in labels.iter().enumerate() {
            if !(first.0..=last.0).contains(&n) {
                continue;
            }
            let start = if n == first.0 { first.1 } else { 0 };
            let end = match n == last.0 {
                true => last.1,
                false => tree.texts[e as usize].as_str().len(),
            };
            if start < end {
                selected.insert(e, start..end);
            }
        }
        self.tree.set_selected(selected);
        self.text_selection = Some(selection);
    }
    /// The text that the user selected in labels with [`Element::selectable`](crate::Element::selectable), as of the
    /// last frame.
    ///
    /// There is a line break between labels below each other, and a tab between labels side by side.
    /// If a label is too narrow for its text, the text is complete here.
    pub fn selected_text(&self) -> Option<String> {
        let tree = &self.tree;
        let root = self.text_selection.as_ref()?.root.0;
        let mut all = String::new();
        let mut last: Option<[f32; 4]> = None;
        for e in tree.labels_in(root) {
            let Some(range) = tree.selected.get(&e) else {
                continue;
            };
            let rect = tree.window_rect(e);
            if let Some(last) = last.replace(rect) {
                let both = (last[1] + last[3]).min(rect[1] + rect[3]) - last[1].max(rect[1]);
                let is_beside = both > last[3].min(rect[3]) / 2.;
                all.push(if is_beside { '\t' } else { '\n' });
            }
            all.push_str(&tree.texts[e as usize].as_str()[range.clone()]);
        }
        (!all.is_empty()).then_some(all)
    }
    /// Copies the selected text. Returns false if there is none.
    pub(crate) fn copy_text(&mut self) -> bool {
        let Some(text) = self.selected_text() else {
            return false;
        };
        clipboard::write(&text);
        true
    }
    /// Selects everything around the last press. Returns false if that was not on selectable text.
    pub(crate) fn select_all_text(&mut self) -> bool {
        let Some(selection) = &mut self.text_selection else {
            return false;
        };
        let labels = self.tree.labels_in(selection.root.0);
        let (Some(&first), Some(&last)) = (labels.first(), labels.last()) else {
            return false;
        };
        let end = |e: u32, at: usize| End {
            label: (e, self.tree.heads[e as usize].birth),
            range: at..at,
            text: self.tree.texts[e as usize].clone(),
        };
        let len = self.tree.texts[last as usize].as_str().len();
        selection.ends = Some([end(first, 0), end(last, len)]);
        selection.is_new = true;
        true
    }
}
