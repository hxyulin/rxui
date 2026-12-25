//! Text input in one line. The text belongs to the application; the caret, the selection and
//! the composition of an input method belong to the element.
use crate::{
    entity::run_deferred,
    focus::{Key, KeyEvent},
    follow::{self, Follower, Track},
    history::{EditKind, History},
    refs::in_window,
    scene::{Instance, Kind as Shape, Paint},
    style::Align,
    text::{Fit, TextEngine},
    timer,
    tree::{Tree, flag},
    window::Window,
    words::Words,
};
use std::{borrow::Cow, ops::Range, rc::Rc, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

const SELECTION: Paint = Paint::rgba(64, 110, 190, 160);
const PLACEHOLDER: Paint = Paint::rgba(150, 150, 158, 255);
/// The caret is visible and hidden for this long.
const BLINK: Duration = Duration::from_millis(530);
/// Presses that follow each other within this time select a word, and then everything.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// The text of the system that copied text goes to.
pub trait Clipboard {
    /// The text that was copied last.
    fn read(&mut self) -> Option<String>;
    /// Copies a text.
    fn write(&mut self, text: &str);
}
/// A clipboard inside the application, until the window gets another one.
#[derive(Default)]
pub(crate) struct OwnClipboard(String);
impl Clipboard for OwnClipboard {
    fn read(&mut self) -> Option<String> {
        Some(self.0.clone())
    }
    fn write(&mut self, text: &str) {
        text.clone_into(&mut self.0);
    }
}

/// An edit that an input proposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextChange {
    /// The whole new text.
    pub value: String,
}
type Run<T> = Rc<dyn Fn(&T)>;
/// The functions of an input.
#[derive(Clone, Default)]
pub struct InputSpec {
    /// Writes the value that the input shows.
    pub(crate) write: Option<Run<str>>,
    /// Gets each edit instead.
    pub(crate) change: Option<Rc<dyn Fn(TextChange)>>,
    pub(crate) placeholder: String,
}

/// What one input keeps. Positions are bytes of the text.
pub(crate) struct Input {
    pub spec: InputSpec,
    caret: usize,
    /// The other end of the selection.
    anchor: usize,
    /// Text of an input method, and the caret in it. It is shown at the caret, but does not
    /// belong to the text yet.
    composition: Option<(String, usize)>,
    /// None before the first edit.
    history: Option<Box<History>>,
    /// Position and place of each caret in the shown text, which differs while composing.
    carets: Vec<(usize, f32)>,
    /// `carets` belong to an older text or style.
    stale: bool,
    pub scroll: f32,
    has_focus: bool,
    /// The blinking caret is visible now.
    lit: bool,
    /// The instance of the caret, and its number among those of the element.
    caret_box: Instance,
    caret_slot: u32,
}
#[cfg(feature = "accessibility")]
impl InputSpec {
    pub(crate) fn is_read_only(&self) -> bool {
        self.write.is_none() && self.change.is_none()
    }
}
/// The place of each caret: a byte of the text, and the distance from the start.
#[cfg(feature = "accessibility")]
type Carets<'a> = &'a [(usize, f32)];
impl Input {
    /// The shown text, both ends of the selection in it, and the places of its carets.
    #[cfg(feature = "accessibility")]
    pub fn for_access<'a>(&self, text: &'a str) -> (Cow<'a, str>, [usize; 2], Carets<'_>) {
        let (shown, caret, _) = self.shown(text);
        let anchor = match self.composition {
            Some(_) => caret,
            None => self.anchor,
        };
        (shown, [anchor, caret], &self.carets)
    }
    pub fn new(spec: InputSpec, text: &str) -> Self {
        Self {
            spec,
            caret: text.len(),
            anchor: text.len(),
            composition: None,
            history: None,
            carets: Vec::new(),
            stale: true,
            scroll: 0.,
            has_focus: false,
            lit: true,
            caret_box: Instance::default(),
            caret_slot: 0,
        }
    }
    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }
    fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    /// The shown text, the caret in it, and the part that an input method composes.
    fn shown<'a>(&self, text: &'a str) -> (Cow<'a, str>, usize, Range<usize>) {
        let Some((new, caret)) = &self.composition else {
            return (text.into(), self.caret, 0..0);
        };
        let Range { start, end } = self.selection();
        let shown = [&text[..start], new, &text[end..]].concat();
        (shown.into(), start + caret, start..start + new.len())
    }
    fn place(&self, at: usize) -> f32 {
        let next = self.carets.partition_point(|c| c.0 <= at);
        next.checked_sub(1).map_or(0., |i| self.carets[i].1)
    }
    /// The position that is closest to a place.
    fn position(&self, x: f32) -> usize {
        let far = |c: &&(usize, f32)| (c.1 - x).abs();
        let closest = self.carets.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        closest.map_or(0, |c| c.0)
    }
}

/// Where a position goes when a text is replaced.
fn moved(old: &str, new: &str, at: usize) -> usize {
    let (head, tail) = old.split_at(at);
    if at > 0 && new.ends_with(tail) {
        return new.len() - tail.len();
    }
    let pairs = head.char_indices().zip(new.chars());
    let same = pairs.take_while(|((_, a), b)| a == b);
    same.last().map_or(0, |((at, c), _)| at + c.len_utf8())
}
fn before(text: &str, at: usize) -> usize {
    let mut all = text[..at].grapheme_indices(true);
    all.next_back().map_or(0, |(start, _)| start)
}
fn after(text: &str, at: usize) -> usize {
    let next = text[at..].graphemes(true).next();
    at + next.map_or(0, str::len)
}
fn word_before(text: &str, at: usize) -> usize {
    let mut words = text.unicode_word_indices().rev();
    words.find(|w| w.0 < at).map_or(0, |w| w.0)
}
fn word_after(text: &str, at: usize) -> usize {
    let mut ends = text
        .unicode_word_indices()
        .map(|(at, word)| at + word.len());
    ends.find(|end| *end > at).unwrap_or(text.len())
}
fn word_around(text: &str, at: usize) -> Range<usize> {
    let mut parts = text.split_word_bound_indices();
    let part = parts.find(|(start, part)| start + part.len() > at);
    part.map_or(text.len()..text.len(), |(start, part)| {
        start..start + part.len()
    })
}
/// Text for one line.
fn clean(text: &str) -> String {
    let spaced = text.trim_end_matches(['\r', '\n']).replace("\r\n", " ");
    let one = |c| if c == '\n' || c == '\t' { ' ' } else { c };
    spaced
        .chars()
        .map(one)
        .filter(|c| !c.is_control())
        .collect()
}

impl Tree {
    pub(crate) fn input(&self, e: u32) -> Option<&Input> {
        self.extra(e)?.input.as_deref()
    }
    pub(crate) fn input_mut(&mut self, e: u32) -> Option<&mut Input> {
        self.extra_mut(e)?.input.as_deref_mut()
    }
    /// Shows an input again after its text, caret or size changed.
    pub(crate) fn touch_input(&mut self, e: u32, is_stale: bool) {
        if let Some(input) = self.input_mut(e) {
            input.stale |= is_stale;
            input.lit = true;
            self.inputs.push(e);
            self.note(e);
            self.mark_paint(e);
        }
    }
    /// Keeps the caret at its place in a text that is about to be replaced.
    pub(crate) fn move_carets(&mut self, e: u32, new: &str) {
        let text = std::mem::replace(&mut self.texts[e as usize], Words::EMPTY);
        if let Some(input) = self.input_mut(e) {
            for at in [&mut input.caret, &mut input.anchor] {
                *at = moved(text.as_str(), new, *at);
            }
            // Its steps belong to another text.
            input.history = None;
        }
        self.texts[e as usize] = text;
        self.touch_input(e, true);
    }
    /// Finds the places of the carets, and scrolls inputs to theirs.
    pub(crate) fn prepare_inputs(&mut self, text: &mut dyn TextEngine) {
        for e in std::mem::take(&mut self.inputs) {
            let i = e as usize;
            let layout = self.style(e).layout;
            let words = std::mem::replace(&mut self.texts[i], Words::EMPTY);
            let room = self.geometry[i].size[0] - layout.padding[0] - layout.padding[2];
            // An element that is gone or reused has no state, or is prepared again anyway.
            if let Some(input) = self.input_mut(e) {
                let (shown, caret, _) = input.shown(words.as_str());
                if std::mem::take(&mut input.stale) {
                    let mut carets = std::mem::take(&mut input.carets);
                    carets.clear();
                    text.carets(&shown, &layout.text(), &mut carets);
                    input.carets = carets;
                }
                let end = input.carets.iter().fold(0f32, |x, c| x.max(c.1));
                let at = input.place(caret);
                let scroll = match input.has_focus && end > room {
                    true => input.scroll.min(at).max(at - room).min(end - room).max(0.),
                    // What is not used is before the text.
                    false => (end - room).min(0.) * Align::share(layout.align),
                };
                if std::mem::replace(&mut input.scroll, scroll) != scroll {
                    self.queue_spaces(e);
                }
            }
            self.texts[i] = words;
        }
    }
    /// Appends the content of an input, which is in a space of its own.
    pub(crate) fn write_input(&mut self, text: &mut dyn TextEngine, e: u32, first: usize) {
        let extra = self.extra(e).expect("an input has a state");
        let space = extra.content_space;
        let input = extra.input.as_deref().expect("an input has a state");
        let style = self.style(e);
        let (layout, color) = (style.layout, style.look.color);
        let raster = self.scene.scale_factor * self.scene.table.spaces[space as usize].scale;
        let (shown, caret, composed) = input.shown(self.texts[e as usize].as_str());
        let bar = |from: f32, to: f32, y: f32, height: f32, color| Instance {
            rect: [from.min(to), y, (to - from).abs(), height],
            color,
            space_kind: Instance::pack(space, Shape::Box),
            ..Instance::default()
        };
        let mut all = Vec::new();
        let selection = input.selection();
        if input.has_focus && !selection.is_empty() && input.composition.is_none() {
            let [from, to] = [selection.start, selection.end].map(|at| input.place(at));
            all.push(bar(from, to, 0., layout.line(), SELECTION));
        }
        let is_empty = shown.is_empty();
        let (shown, color) = match is_empty {
            true => (Cow::Borrowed(&*input.spec.placeholder), PLACEHOLDER),
            false => (shown, color),
        };
        let mut glyphs = Vec::new();
        if !shown.is_empty() {
            let size = text.glyphs(&shown, &layout.text(), Fit::Line, raster, &mut glyphs);
            if is_empty {
                // The space starts at the caret, which is where the text would be.
                let room =
                    self.geometry[e as usize].size[0] - layout.padding[0] - layout.padding[2];
                let by = size[0].min(room.max(0.)) * Align::share(layout.align);
                let by = (by * raster).round() / raster;
                for glyph in &mut glyphs {
                    glyph.rect[0] -= if by.is_finite() { by } else { 0. };
                }
            }
        }
        all.extend(glyphs.iter().map(|g| Instance {
            rect: g.rect,
            shape: g.texels,
            color,
            space_kind: Instance::pack(space, g.kind),
            ..Instance::default()
        }));
        if !composed.is_empty() {
            let [from, to] = [composed.start, composed.end].map(|at| input.place(at));
            all.push(bar(from, to, layout.line() - 2., 1., style.look.color));
        }
        let x = input.place(caret);
        let caret_box = bar(x, x + 1.5, 1., layout.line() - 2., style.look.color);
        self.scene.data.extend(all);
        self.shaped += 1;
        let slot = self.scene.data.len() - first;
        let input = self.input_mut(e).expect("an input has a state");
        if input.has_focus {
            (input.caret_box, input.caret_slot) = (caret_box, slot as u32);
            let lit = input.lit;
            let caret = if lit { caret_box } else { Instance::default() };
            self.scene.data.push(caret);
        }
        self.scene.blinking = None;
    }
    /// The one instance to write if only the caret blinks.
    pub(crate) fn blink(&self, e: u32) -> Option<(u32, Instance)> {
        let input = self.input(e).filter(|i| i.has_focus)?;
        let caret = if input.lit {
            input.caret_box
        } else {
            Instance::default()
        };
        let written = self.has(e, flag::WRITTEN);
        written.then(|| (self.rooms[e as usize].at + input.caret_slot, caret))
    }
}

/// Time and place of the last press.
#[derive(Default)]
pub(crate) struct Press {
    time: Duration,
    position: [f32; 2],
    count: u32,
}

impl Window {
    /// Tells the window the time, from any start that stays the same. The caret blinks with it,
    /// it decides whether two presses are a double click, and [`Cx::after`](crate::Cx::after) waits
    /// for it. That needs only one window of the thread.
    pub fn set_time(&mut self, now: Duration) {
        self.time = now;
        timer::set_now(now);
        let Some(e) = self.focused() else {
            return;
        };
        let since = now.saturating_sub(self.blink_from).as_millis();
        let lit = (since / BLINK.as_millis()).is_multiple_of(2);
        if let Some(input) = self.tree.input_mut(e)
            && std::mem::replace(&mut input.lit, lit) != lit
        {
            self.tree.scene.blinking = Some(e);
        }
    }
    /// The time at which [`Self::set_time`] changes something by itself.
    pub fn wakes_at(&self) -> Option<Duration> {
        let input = self.focused().and_then(|e| self.tree.input(e));
        let caret = input.map(|_| {
            let since = self.time.saturating_sub(self.blink_from);
            let steps = since.as_millis() / BLINK.as_millis() + 1;
            self.blink_from + BLINK * steps as u32
        });
        let tooltip = self.tooltip.opens_at();
        [caret, tooltip].into_iter().flatten().min()
    }
    /// Replaces the clipboard, which is otherwise only for this window.
    pub fn set_clipboard(&mut self, clipboard: impl Clipboard + 'static) {
        self.clipboard = Box::new(clipboard);
    }
    /// Left, top, width and height of the caret in the window, as of the last frame. Input
    /// methods need it. None if no input has the focus.
    pub fn caret_rect(&self) -> Option<[f32; 4]> {
        let e = self.focused()?;
        let extra = self.tree.extra(e)?;
        let caret = extra.input.as_ref()?.caret_box.rect;
        let space = self
            .tree
            .scene
            .table
            .spaces
            .get(extra.content_space as usize)?;
        let [x, y] = [0, 1].map(|a| space.offset[a] + caret[a] * space.scale);
        Some([x, y, caret[2] * space.scale, caret[3] * space.scale])
    }
    /// A keyboard or an input method wrote a text. Returns whether an input took it.
    pub fn text_committed(&mut self, text: &str) -> bool {
        let Some(e) = self.current_input() else {
            return false;
        };
        let Some(input) = self.tree.input_mut(e) else {
            return false;
        };
        let composed = input.composition.take().is_some();
        let selection = input.selection();
        if composed {
            self.tree.touch_input(e, true);
        }
        let text = clean(text);
        let is_letter = !composed
            && text.graphemes(true).count() == 1
            && !text.starts_with(char::is_whitespace);
        let kind = match is_letter {
            true => EditKind::Typing,
            false => EditKind::Separate,
        };
        self.edit(e, selection, &text, kind);
        true
    }
    /// An input method shows a text that is not final, with the caret at a byte of it. An
    /// empty text ends that. Returns whether an input shows it.
    pub fn composition_changed(&mut self, text: &str, caret: usize) -> bool {
        let Some(e) = self.current_input() else {
            return false;
        };
        let Some(input) = self.tree.input_mut(e) else {
            return false;
        };
        let text = clean(text);
        let caret = text.floor_char_boundary(caret);
        input.composition = (!text.is_empty()).then_some((text, caret));
        self.show_caret(e, true);
        true
    }
    /// Whether the input with the focus shows unfinished text.
    #[cfg(feature = "window")]
    pub(crate) fn is_composing(&self) -> bool {
        let input = self.focused().and_then(|e| self.tree.input(e));
        input.is_some_and(Input::is_composing)
    }
    /// The input changed, so its caret starts to blink again.
    fn show_caret(&mut self, e: u32, is_stale: bool) {
        self.blink_from = self.time;
        self.tree.touch_input(e, is_stale);
    }
    /// Tells an input that it got the focus or lost it.
    pub(crate) fn focus_input(&mut self, e: u32, has_focus: bool) {
        if let Some(input) = self.tree.input_mut(e) {
            let brought = std::mem::replace(&mut input.has_focus, has_focus) && has_focus;
            // A movable can bring the focus along, and then its input method goes on.
            let composed = !brought && input.composition.take().is_some();
            if let Some(history) = &mut input.history {
                history.separate();
            }
            self.show_caret(e, composed);
        }
    }
    /// The user moves the caret or an end of the selection.
    pub(crate) fn go_to(&mut self, e: u32, anchor: usize, caret: usize) {
        if let Some(history) = self.tree.input_mut(e).and_then(|i| i.history.as_mut()) {
            history.separate();
        }
        self.select(e, anchor, caret);
    }
    pub(crate) fn select(&mut self, e: u32, anchor: usize, caret: usize) {
        if let Some(input) = self.tree.input_mut(e) {
            (input.anchor, input.caret) = (anchor, caret);
            self.show_caret(e, false);
        }
    }

    /// Reads the value of an input into `out`. Returns whether it differs from the shown one.
    fn read_input(&mut self, e: u32) -> bool {
        let bind = self.tree.extra(e).and_then(|x| x.binds.first());
        let Some((run, site)) = bind.map(|b| (b.run.clone(), b.site)) else {
            return false;
        };
        let nobody = Follower::NOBODY;
        let read = self.run_bind(site, |out| {
            follow::run(nobody, nobody, Track::Off, || run(out))
        });
        read.is_some() && self.tree.texts[e as usize].as_str() != self.out.as_str()
    }
    /// The input with the focus, unless it is disabled, with what the application or another window wrote since the
    /// last frame.
    fn current_input(&mut self) -> Option<u32> {
        self.check_focus();
        let e = self.focused().filter(|e| !self.tree.is_disabled(*e))?;
        self.tree.input(e)?;
        if self.read_input(e) {
            self.tree.set_text(e, self.out.as_str());
        }
        Some(e)
    }
    /// Assistive technology proposes another whole text, or a dictated one.
    #[cfg(feature = "accessibility")]
    pub(crate) fn replace_text(&mut self, e: u32, text: &str) -> bool {
        let is_open = |input: &Input| !input.spec.is_read_only();
        if !self.tree.input(e).is_some_and(is_open) {
            return false;
        }
        if self.read_input(e) {
            self.tree.set_text(e, self.out.as_str());
        }
        if let Some(input) = self.tree.input_mut(e) {
            input.composition = None;
        }
        self.tree.touch_input(e, true);
        let all = 0..self.tree.texts[e as usize].as_str().len();
        self.edit(e, all, &clean(text), EditKind::Separate);
        true
    }
    /// Proposes an edit, and shows what the application makes of it.
    fn edit(&mut self, e: u32, range: Range<usize>, insert: &str, kind: EditKind) {
        let text = self.tree.texts[e as usize].as_str();
        if text[range.clone()] == *insert {
            let caret = range.start + insert.len();
            return self.select(e, caret, caret);
        }
        let value = [&text[..range.start], insert, &text[range.end..]].concat();
        let caret = range.start + insert.len();
        let Some(input) = self.tree.input(e) else {
            return;
        };
        let spec = input.spec.clone();
        let change = TextChange { value };
        in_window(self.id, self.tree.queue_of(e), || {
            match (&spec.change, &spec.write) {
                (Some(change_with), _) => change_with(change.clone()),
                (None, Some(write)) => write(&change.value),
                (None, None) => {}
            }
            run_deferred();
        });
        // The input reads its value at once, so that the next key edits the accepted text.
        if self.read_input(e) {
            let new = Words::new(self.out.as_str());
            let old = std::mem::replace(&mut self.tree.texts[e as usize], new);
            let new = self.out.as_str();
            let is_accepted = new == change.value;
            let caret = match is_accepted {
                true => caret,
                false => moved(&change.value, new, caret),
            };
            if let Some(input) = self.tree.input_mut(e) {
                if !is_accepted && matches!(kind, EditKind::Undo | EditKind::Redo) {
                    // The application made another text of it, so no other step fits.
                    input.history = None;
                } else {
                    let before = (input.anchor, input.caret);
                    let history = input.history.get_or_insert_default();
                    history.add(old.as_str(), new, kind, before, (caret, caret));
                }
            }
            self.select(e, caret, caret);
            self.tree.touch_input(e, true);
        } else {
            // Nothing was accepted, so the caret stays too.
            self.show_caret(e, false);
        }
        self.run_requests();
    }
    /// Does what a key does in an input. Returns whether it does something. Up and Down only move
    /// the caret after the elements around the input did not want them, which is `late`.
    pub(crate) fn input_key(&mut self, event: KeyEvent, late: bool) -> bool {
        let KeyEvent { key, modifiers, .. } = event;
        let Some(e) = self.current_input() else {
            return false;
        };
        let Some(input) = self.tree.input(e) else {
            return false;
        };
        if input.composition.is_some() {
            // The key belongs to the input method.
            return true;
        }
        let (caret, anchor, selection) = (input.caret, input.anchor, input.selection());
        let words = self.tree.texts[e as usize].clone();
        let text = words.as_str();
        let to_end = crate::focus::has_mac_keys() && modifiers.command();
        let target = match key {
            Key::Char(c) if modifiers.command() => {
                return self.shortcut(e, c, modifiers.shift, text, selection);
            }
            Key::Left | Key::Backspace if to_end => 0,
            Key::Right | Key::Delete if to_end => text.len(),
            Key::Left | Key::Backspace if modifiers.word() => word_before(text, caret),
            Key::Right | Key::Delete if modifiers.word() => word_after(text, caret),
            Key::Left if caret != anchor && !modifiers.shift => selection.start,
            Key::Right if caret != anchor && !modifiers.shift => selection.end,
            Key::Left | Key::Backspace => before(text, caret),
            Key::Right | Key::Delete => after(text, caret),
            Key::Home => 0,
            Key::End => text.len(),
            Key::Up if late => 0,
            Key::Down if late => text.len(),
            _ => return false,
        };
        if matches!(key, Key::Backspace | Key::Delete) {
            let selection_is_empty = selection.is_empty();
            let range = match selection_is_empty {
                true => target.min(caret)..target.max(caret),
                false => selection,
            };
            let is_step = selection_is_empty
                && target
                    == if key == Key::Delete {
                        after(text, caret)
                    } else {
                        before(text, caret)
                    };
            let kind = match key {
                _ if !is_step => EditKind::Separate,
                Key::Delete => EditKind::Delete,
                _ => EditKind::Backspace,
            };
            self.edit(e, range, "", kind);
        } else {
            let anchor = if modifiers.shift { anchor } else { target };
            self.go_to(e, anchor, target);
        }
        true
    }
    fn shortcut(
        &mut self,
        e: u32,
        key: char,
        shift: bool,
        text: &str,
        selection: Range<usize>,
    ) -> bool {
        match key {
            'a' => self.go_to(e, 0, text.len()),
            'c' | 'x' => {
                if !selection.is_empty() {
                    self.clipboard.write(&text[selection.clone()]);
                    if key == 'x' {
                        self.edit(e, selection, "", EditKind::Separate);
                    }
                }
            }
            'v' => {
                if let Some(new) = self.clipboard.read() {
                    self.edit(e, selection, &clean(&new), EditKind::Separate);
                }
            }
            // Without a step, the key goes on to the application.
            'z' => return self.undo(e, shift),
            'y' if !crate::focus::has_mac_keys() => return self.undo(e, true),
            _ => return false,
        }
        true
    }
    /// Proposes the text before the last edit, or the one after it again. Returns whether there is
    /// one.
    pub(crate) fn undo(&mut self, e: u32, is_redo: bool) -> bool {
        let input = self.tree.input(e).filter(|i| i.composition.is_none());
        let Some(step) = input.and_then(|i| i.history.as_ref()?.next(is_redo).cloned()) else {
            return false;
        };
        let kind = match is_redo {
            true => EditKind::Redo,
            false => EditKind::Undo,
        };
        let text = self.tree.texts[e as usize].as_str();
        let old = [
            &text[..step.range.start],
            &step.text,
            &text[step.range.end..],
        ]
        .concat();
        self.edit(e, step.range, &step.text, kind);
        // An application can refuse it or make another text of it.
        if self.tree.texts[e as usize].as_str() == old {
            self.select(e, step.ends.0, step.ends.1);
        }
        true
    }

    /// The position in the text of an input below a place in the window.
    fn input_position(&self, e: u32, at: [f32; 2]) -> Option<usize> {
        let extra = self.tree.extra(e)?;
        let input = extra.input.as_deref().filter(|i| i.composition.is_none())?;
        let space = self
            .tree
            .scene
            .table
            .spaces
            .get(extra.content_space as usize)?;
        let position = input.position((at[0] - space.offset[0]) / space.scale);
        let text = self.tree.texts[e as usize].as_str();
        // The places can be those of a longer text until the next frame.
        Some(text.floor_char_boundary(position))
    }
    pub(crate) fn press_input(&mut self, e: u32, position: [f32; 2]) {
        let Some(at) = self.input_position(e, position) else {
            return;
        };
        let last = &self.press;
        let near = (0..2).all(|a| (last.position[a] - position[a]).abs() < 4.);
        let since = self.time.saturating_sub(last.time);
        // Without a clock, no two presses belong together.
        let again = near && !since.is_zero() && since < DOUBLE_CLICK;
        let count = if again { last.count + 1 } else { 1 };
        self.press = Press {
            time: self.time,
            position,
            count,
        };
        let text = self.tree.texts[e as usize].as_str();
        let range = match count {
            1 => at..at,
            2 => word_around(text, at),
            _ => 0..text.len(),
        };
        if count == 1 {
            self.pointer.selecting = Some((e, self.tree.heads[e as usize].birth));
        }
        self.go_to(e, range.start, range.end);
    }
    pub(crate) fn drag_selection(&mut self, position: [f32; 2]) {
        if let Some((e, birth)) = self.pointer.selecting
            && self.tree.is_live(e, birth)
            && let Some(at) = self.input_position(e, position)
            && let Some(input) = self.tree.input(e)
            && input.caret != at
        {
            self.go_to(e, input.anchor, at);
        }
    }
    #[cfg(test)]
    pub(crate) fn selection(&self) -> Option<(usize, usize)> {
        let input = self.tree.input(self.focused()?)?;
        Some((input.anchor, input.caret))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_move_with_the_text_around_them() {
        for (old, new, at, expected) in [
            ("12a34", "1234", 3, 2),
            ("abc", "ab", 3, 2),
            ("", "new", 0, 0),
            ("end", "end more", 3, 8),
            ("start", "restart", 0, 0),
            ("üx", "ü", 3, 2),
            ("abcd", "xy", 2, 0),
            ("abcd", "abX", 3, 2),
        ] {
            assert_eq!(moved(old, new, at), expected, "{old:?} to {new:?}");
        }
    }
    #[test]
    fn steps_follow_characters_and_words() {
        let text = "ab, e\u{301}é  c";
        assert_eq!((before(text, 9), before(text, 7)), (7, 4));
        assert_eq!(after(text, 4), 7);
        assert_eq!(word_after(text, 0), 2);
        assert_eq!(word_after(text, 2), 9);
        assert_eq!(word_before(text, 9), 4);
        assert_eq!(word_before(text, 2), 0);
        assert_eq!(word_around(text, 1), 0..2);
        assert_eq!(clean("a\r\nb\tc\u{7}\n"), "a b c");
    }
}
