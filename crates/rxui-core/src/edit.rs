//! Text input in one line or in several. The text belongs to the application; the caret, the
//! selection and the composition of an input method belong to the element.
use crate::{
    clipboard,
    edit_range::SelectedRange,
    entity::run_deferred,
    focus::{Key, KeyEvent},
    follow::{self, Follower, Track},
    history::{EditKind, History},
    lines::{
        Lines, Place, Position, Shape as Shaped, paragraph_end, paragraph_start, paragraphs_away,
    },
    paint::color_selected,
    refs::in_window,
    scene::{Instance, Kind as Shape},
    style::{Align, LayoutStyle, Length},
    text::TextEngine,
    theme, timer,
    tree::{Tree, flag},
    value::Value,
    window::Window,
    words::Words,
};
use std::{borrow::Cow, cell::Cell, ops::Range, rc::Rc, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

/// The caret is visible and hidden for this long.
const BLINK: Duration = Duration::from_millis(530);
/// Presses that follow each other within this time select a word, and then everything.
const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// The text of the system that copied text goes to.
pub trait Clipboard {
    /// The text that was copied last.
    fn read(&mut self) -> Option<String>;
    /// Copies a text. Returns whether the clipboard accepted the request.
    fn write(&mut self, text: &str) -> bool;
    /// Reports completion, including a later failure on an asynchronous clipboard.
    /// Cut waits for success before deleting the selection. Asynchronous hosts
    /// must override this method and call `done` on the UI thread.
    fn write_with_result(&mut self, text: &str, done: Box<dyn FnOnce(std::io::Result<()>)>) {
        done(if self.write(text) {
            Ok(())
        } else {
            Err(std::io::Error::other("the clipboard refused the text"))
        });
    }
    /// Read an image if the host supports it.
    fn read_image(&mut self) -> Option<crate::Image> {
        None
    }
    /// Replace the clipboard with an image.
    fn write_image(&mut self, _image: &crate::Image) -> bool {
        false
    }
    /// Read file paths copied in a file manager.
    fn read_files(&mut self) -> Option<Vec<std::path::PathBuf>> {
        None
    }
    /// Copy references to files, leaving the files in place.
    fn write_files(&mut self, _files: &[std::path::PathBuf]) -> bool {
        false
    }
}
/// A clipboard inside the process, until something sets another one.
pub(crate) enum OwnClipboard {
    Text(String),
    Image(crate::Image),
    Files(Vec<std::path::PathBuf>),
}
impl Default for OwnClipboard {
    fn default() -> Self {
        Self::Text(String::new())
    }
}
impl Clipboard for OwnClipboard {
    fn read(&mut self) -> Option<String> {
        if let Self::Text(text) = self {
            Some(text.clone())
        } else {
            None
        }
    }
    fn write(&mut self, text: &str) -> bool {
        *self = Self::Text(text.to_owned());
        true
    }
    fn read_image(&mut self) -> Option<crate::Image> {
        if let Self::Image(image) = self {
            Some(image.clone())
        } else {
            None
        }
    }
    fn write_image(&mut self, image: &crate::Image) -> bool {
        *self = Self::Image(image.clone());
        true
    }
    fn read_files(&mut self) -> Option<Vec<std::path::PathBuf>> {
        if let Self::Files(files) = self {
            Some(files.clone())
        } else {
            None
        }
    }
    fn write_files(&mut self, files: &[std::path::PathBuf]) -> bool {
        *self = Self::Files(files.to_vec());
        true
    }
}

type Run<T> = Rc<dyn Fn(&T)>;
/// The functions of an input.
#[derive(Clone, Default)]
pub struct InputSpec {
    /// Writes the value that the input shows.
    pub(crate) write: Option<Run<str>>,
    #[cfg(all(target_arch = "wasm32", feature = "dom"))]
    pub(crate) dom: Option<Rc<dyn crate::dom::Editor>>,
    /// Gets each edit instead.
    pub(crate) propose: Option<Rc<dyn Fn(String)>>,
    pub(crate) placeholder: String,
    /// The text can have several lines.
    pub(crate) area: Option<AreaSpec>,
    /// The text shows as dots, and nobody can copy it.
    pub(crate) is_password: bool,
    /// Has the selected range.
    pub(crate) range: Option<Value<Range<usize>>>,
}
/// What only a text with several lines has.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AreaSpec {
    /// Least and most lines that decide its height.
    pub lines: [u32; 2],
    pub submits_with_enter: bool,
}
/// One for each character of a password.
const DOT: char = '•';

#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Writing,
    Waiting,
    Confirmed,
}

/// What one input keeps. Positions are bytes of the text.
pub(crate) struct Input {
    pub spec: InputSpec,
    caret: usize,
    /// The caret is at the end of a line that wraps, and not at the start of the next one.
    is_end: bool,
    /// Where the caret wants to be while it goes up and down, and the position that it has there.
    goal: Option<(f32, usize)>,
    /// The other end of the selection.
    anchor: usize,
    /// Text of an input method, and the caret in it. It is shown at the caret, but does not
    /// belong to the text yet.
    composition: Option<(String, usize)>,
    /// How many proposals the application refused, until it accepted one.
    #[cfg(debug_assertions)]
    refused: u8,
    /// None before the first edit.
    history: Option<Box<History>>,
    /// Owned only while the original selection remains current.
    cut: Option<Rc<Cell<Cut>>>,
    /// The places in the shown text, which differs while composing and for a password.
    lines: Lines,
    /// `lines` belong to an older text or style.
    stale: bool,
    /// The caret moved, so it has to be visible.
    follows: bool,
    /// The user moved the caret, so the areas around the input scroll to it too.
    reveals: bool,
    /// To the left in one line, and up in several.
    pub scroll: f32,
    /// The lines that are in the scene.
    written: Range<usize>,
    has_focus: bool,
    /// The blinking caret is visible now.
    lit: bool,
    /// The instance of the caret, and its number among those of the element.
    caret_box: Instance,
    caret_slot: u32,
    pub range: Option<Box<SelectedRange>>,
}
impl InputSpec {
    pub(crate) fn is_read_only(&self) -> bool {
        self.write.is_none() && self.propose.is_none()
    }
}
impl Input {
    /// The shown text, both ends of the selection in it, and the places of its characters.
    #[cfg(feature = "accessibility")]
    pub fn for_access<'a>(&self, text: &'a str) -> (Cow<'a, str>, [usize; 2], &Lines) {
        let (shown, caret, _) = self.shown(text);
        let anchor = match self.composition {
            Some(_) => caret,
            None => self.to_shown(text, self.anchor),
        };
        (shown, [anchor, caret], &self.lines)
    }
    pub fn new(spec: InputSpec, text: &str) -> Self {
        Self {
            spec,
            caret: text.len(),
            is_end: false,
            goal: None,
            anchor: text.len(),
            composition: None,
            #[cfg(debug_assertions)]
            refused: 0,
            history: None,
            cut: None,
            lines: Lines::default(),
            stale: true,
            follows: true,
            reveals: false,
            scroll: 0.,
            written: 0..0,
            has_focus: false,
            lit: true,
            caret_box: Instance::default(),
            caret_slot: 0,
            range: None,
        }
    }
    /// An input that shows the same and does nothing.
    pub fn picture(&self) -> Self {
        let spec = InputSpec {
            placeholder: self.spec.placeholder.clone(),
            area: self.spec.area,
            is_password: self.spec.is_password,
            ..InputSpec::default()
        };
        Self {
            scroll: self.scroll,
            follows: false,
            ..Self::new(spec, "")
        }
    }
    pub fn anchor(&self) -> usize {
        self.anchor
    }
    pub fn is_composing(&self) -> bool {
        self.composition.is_some()
    }
    /// Drops the unfinished text of an input method. Returns whether there was one.
    pub fn stop_composing(&mut self) -> bool {
        self.composition.take().is_some()
    }
    pub fn selection(&self) -> Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }
    /// The shown text, the caret in it, and the part that an input method composes.
    pub fn shown<'a>(&self, text: &'a str) -> (Cow<'a, str>, usize, Range<usize>) {
        let Some((new, caret)) = &self.composition else {
            if self.spec.is_password {
                let dots = text.graphemes(true).map(|_| DOT).collect::<String>();
                return (dots.into(), self.to_shown(text, self.caret), 0..0);
            }
            return (text.into(), self.caret, 0..0);
        };
        let Range { start, end } = self.selection();
        let shown = [&text[..start], new, &text[end..]].concat();
        (shown.into(), start + caret, start..start + new.len())
    }
    /// A position of the text in the shown one, without a composition.
    pub fn to_shown(&self, text: &str, at: usize) -> usize {
        match self.spec.is_password {
            true => text[..at].graphemes(true).count() * DOT.len_utf8(),
            false => at,
        }
    }
    /// A position of the shown text in the own one, without a composition. The places can be those
    /// of a longer text until the next frame.
    pub fn to_own(&self, text: &str, at: usize) -> usize {
        match self.spec.is_password {
            true => {
                let mut all = text.grapheme_indices(true);
                all.nth(at / DOT.len_utf8()).map_or(text.len(), |c| c.0)
            }
            false => text.floor_char_boundary(at),
        }
    }
    fn position(&self, text: &str) -> Position {
        Position {
            at: self.to_shown(text, self.caret),
            is_end: self.is_end,
        }
    }
    /// How the text is laid out in this width.
    fn shape(&self, layout: &LayoutStyle, width: f32) -> Shaped {
        let is_area = self.spec.area.is_some();
        Shaped {
            style: layout.text(),
            width: is_area.then_some(width),
            share: if is_area {
                Align::share(layout.align)
            } else {
                0.
            },
        }
    }
    /// Text that this input can have.
    fn clean(&self, text: &str) -> String {
        match self.spec.area {
            Some(_) => clean_lines(text),
            None => clean(text),
        }
    }
    fn is_read_only(&self) -> bool {
        self.spec.is_read_only()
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
// Words end at line breaks, so only the paragraphs around a position are split.
fn word_before(text: &str, mut at: usize) -> usize {
    loop {
        let start = paragraph_start(text, at);
        let mut words = text[start..paragraph_end(text, at)]
            .unicode_word_indices()
            .rev();
        if let Some(word) = words.find(|w| start + w.0 < at) {
            return start + word.0;
        }
        if start == 0 {
            return 0;
        }
        at = start - 1;
    }
}
fn word_after(text: &str, mut at: usize) -> usize {
    loop {
        let (start, end) = (paragraph_start(text, at), paragraph_end(text, at));
        let words = text[start..end].unicode_word_indices();
        let mut ends = words.map(|(i, word)| start + i + word.len());
        if let Some(found) = ends.find(|end| *end > at) {
            return found;
        }
        if end == text.len() {
            return end;
        }
        at = end + 1;
    }
}
fn word_around(text: &str, at: usize) -> Range<usize> {
    let (first, end) = (paragraph_start(text, at), paragraph_end(text, at));
    let mut parts = text[first..end].split_word_bound_indices();
    let part = parts.find(|(start, part)| first + start + part.len() > at);
    part.map_or(end..end, |(start, part)| {
        first + start..first + start + part.len()
    })
}
/// Text for several lines.
fn clean_lines(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut text: String = text;
    text.retain(|c| !c.is_control() || matches!(c, '\n' | '\t'));
    text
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
        self.extra(e)?.input()
    }
    pub(crate) fn input_mut(&mut self, e: u32) -> Option<&mut Input> {
        self.extra_mut(e)?.input_mut()
    }
    /// Shows an input again after its text, caret or size changed.
    pub(crate) fn touch_input(&mut self, e: u32, is_stale: bool) {
        let Some(input) = self.input_mut(e) else {
            return;
        };
        input.stale |= is_stale;
        (input.lit, input.follows) = (true, true);
        let is_area = input.spec.area.is_some();
        self.inputs.push(e);
        self.note(e);
        self.mark_paint(e);
        // Composed text can need another line.
        let is_placed = !self.geometry[e as usize].limit[0].is_nan();
        if is_stale && is_area && is_placed && !self.has(e, flag::STEADY) {
            self.mark_layout(e);
        }
    }
    /// Keeps the caret at its place in a text that is about to be replaced.
    pub(crate) fn move_carets(&mut self, e: u32, new: &str) {
        let text = std::mem::replace(&mut self.texts[e as usize], Words::EMPTY);
        if let Some(input) = self.input_mut(e) {
            for at in [&mut input.caret, &mut input.anchor] {
                *at = moved(text.as_str(), new, *at);
            }
            input.is_end = false;
            // Its steps belong to another text.
            input.cut = None;
            input.history = None;
            if input.range.is_some() {
                let birth = self.heads[e as usize].birth;
                self.new_areas.push((e, birth));
            }
        }
        self.texts[e as usize] = text;
        self.touch_input(e, true);
    }
    /// Brings the lines of an input up to date for a width, and counts them.
    fn update_lines(&mut self, text: &mut dyn TextEngine, e: u32, width: f32) -> usize {
        let layout = self.style(e).layout;
        let words = std::mem::replace(&mut self.texts[e as usize], Words::EMPTY);
        let mut count = 1;
        if let Some(input) = self.input_mut(e) {
            let shape = input.shape(&layout, width);
            if input.stale || !input.lines.is_for(&shape) {
                input.stale = false;
                let mut lines = std::mem::take(&mut input.lines);
                let (shown, ..) = input.shown(words.as_str());
                lines.update(text, &shown, shape);
                input.lines = lines;
                // Everything has to be written again.
                input.written = 0..0;
            }
            count = input.lines.count();
        }
        self.texts[e as usize] = words;
        count
    }
    /// The size of an input with several lines.
    pub(crate) fn area_size(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        area: AreaSpec,
        layout: &LayoutStyle,
        exact: [Option<f32>; 2],
        natural_width: f32,
    ) -> [f32; 2] {
        let width = exact[0].unwrap_or_else(|| layout.clamp(0, natural_width));
        let is_steady = layout.size[1].kind == Length::FIXED || !self.has(e, flag::NATURAL[1]);
        if let Some(height) = exact[1]
            && is_steady
        {
            self.heads[e as usize].flags |= flag::STEADY;
            return [width, height];
        }
        self.shaped += 1;
        let room = width - layout.padding[0] - layout.padding[2];
        let count = self.update_lines(text, e, room) as f32;
        let [least, most] = area.lines.map(|n| n as f32);
        let height = count.min(most).max(least) * layout.line();
        let height = height + layout.padding[1] + layout.padding[3];
        [width, exact[1].unwrap_or_else(|| layout.clamp(1, height))]
    }
    /// The room for the text of an input.
    fn room_of(&self, e: u32) -> [f32; 2] {
        let (size, padding) = (
            self.geometry[e as usize].size,
            self.style(e).layout.input_padding(),
        );
        [0, 1].map(|a| size[a] - padding[a] - padding[a + 2])
    }
    /// Finds the places of the carets, and scrolls inputs to theirs.
    pub(crate) fn prepare_inputs(&mut self, text: &mut dyn TextEngine) {
        for e in std::mem::take(&mut self.inputs) {
            // An element that is gone or reused has no state, or is prepared again anyway.
            if self.input(e).is_none() {
                continue;
            }
            let i = e as usize;
            let layout = self.style(e).layout;
            let room = self.room_of(e);
            let count = self.update_lines(text, e, room[0]);
            let words = std::mem::replace(&mut self.texts[i], Words::EMPTY);
            let input = self.input_mut(e).expect("it was there");
            let mut lines = std::mem::take(&mut input.lines);
            let (shown, caret, _) = input.shown(words.as_str());
            let caret = Position {
                at: caret,
                is_end: input.is_end,
            };
            // An edit keeps the places of the other paragraphs until the view is known.
            lines.need(text, &shown, &input.written, &[caret.at], false);
            let place = lines.place(caret).unwrap_or_default();
            let mut repaint = false;
            let scroll = match input.spec.area {
                None => {
                    input.written = 0..1;
                    let end = lines.width(0);
                    let (at, room) = (place.x, room[0]);
                    match input.has_focus && end > room {
                        true => input.scroll.min(at).max(at - room).min(end - room).max(0.),
                        // What is not used is before the text.
                        false => (end - room).min(0.) * Align::share(layout.align),
                    }
                }
                Some(_) => {
                    let (line, room) = (layout.line(), room[1].max(0.));
                    let top = place.line as f32 * line;
                    let mut scroll = input.scroll;
                    if input.follows && input.has_focus {
                        // The top wins in an area that is lower than a line.
                        scroll = scroll.max(top + line - room).min(top);
                    }
                    let scroll = scroll.min(count as f32 * line - room).max(0.);
                    let of = |top: f32, bottom: f32| {
                        let bottom = (bottom / line).ceil().max(0.) as usize;
                        (top / line).max(0.) as usize..bottom.min(count)
                    };
                    let view = of(scroll, scroll + room);
                    if view.start < input.written.start || view.end > input.written.end {
                        // Most steps of the wheel then write nothing. Another edit would write
                        // all of it again, so there it is only the view.
                        let more = if input.written.is_empty() { 0. } else { room };
                        input.written = of(scroll - more, scroll + room + more);
                        repaint = true;
                    }
                    scroll
                }
            };
            lines.need(text, &shown, &input.written, &[caret.at], true);
            input.lines = lines;
            input.follows = false;
            // The one line of an input is visible already, or the focus has scrolled to it.
            let is_area = input.spec.area.is_some();
            let reveals = std::mem::take(&mut input.reveals) && is_area;
            let has_moved = std::mem::replace(&mut input.scroll, scroll) != scroll;
            self.texts[i] = words;
            if has_moved {
                self.queue_spaces(e);
            }
            if repaint {
                self.mark_paint(e);
            }
            if reveals {
                let y = layout.padding[1] + place.line as f32 * layout.line() - scroll;
                let x = layout.padding[0] + place.x;
                self.reveal_rect(e, [x, y, 1.5, layout.line()]);
            }
        }
    }
    /// How far an input with several lines is scrolled, and how far it can be.
    pub(crate) fn input_scroll(&self, e: u32) -> Option<(f32, f32)> {
        let input = self.input(e).filter(|i| i.spec.area.is_some())?;
        let room = self.room_of(e)[1].max(0.);
        let line = self.style(e).layout.line();
        let most = (input.lines.count() as f32 * line - room).max(0.);
        Some((input.scroll, most))
    }
    /// Scrolls an input with several lines. Returns whether it moved.
    pub(crate) fn scroll_input(&mut self, e: u32, by: f32) -> bool {
        let Some((now, most)) = self.input_scroll(e) else {
            return false;
        };
        let new = (now + by).clamp(0., most);
        if new == now {
            return false;
        }
        let input = self.input_mut(e).expect("it has a position");
        input.scroll = new;
        self.inputs.push(e);
        self.queue_spaces(e);
        true
    }
    /// Appends the content of an input, which is in a space of its own.
    pub(crate) fn write_input(&mut self, text: &mut dyn TextEngine, e: u32, first: usize) {
        let room = self.room_of(e)[0];
        let extra = self.extra(e).expect("an input has a state");
        let space = extra.content_space;
        let input = extra.input().expect("an input has a state");
        let style = self.style(e);
        let (layout, color) = (style.layout, style.look.color);
        let raster = self.scene.scale_factor * self.scene.table.spaces[space as usize].scale;
        let own = self.texts[e as usize].as_str();
        let (shown, caret, composed) = input.shown(own);
        // Lines start at whole pixels, as the text of a label does.
        let snap = |y: f32| match raster > 0. {
            true => (y * raster).round() / raster,
            false => y,
        };
        let top = |line: usize| snap(line as f32 * layout.line());
        let bar = |from: f32, to: f32, y: f32, height: f32, color| Instance {
            rect: [from, y, to - from, height],
            color,
            space_kind: Instance::pack(space, Shape::Box),
            ..Instance::default()
        };
        let mut all = Vec::new();
        let mut bars = Vec::new();
        let selection = input.selection();
        let written = &input.written;
        let mut selected = Vec::new();
        if input.has_focus && !selection.is_empty() && input.composition.is_none() {
            let selection =
                input.to_shown(own, selection.start)..input.to_shown(own, selection.end);
            let line_break = layout.font_size / 4.;
            (input.lines).bars(&selection, written.clone(), line_break, &mut bars);
            for (line, from, to) in bars.drain(..) {
                selected.push(bar(from, to, top(line), layout.line(), theme::SELECTION));
            }
            all.extend_from_slice(&selected);
        }
        let shape = input.shape(&layout, room);
        let mut glyphs = Vec::new();
        let mut write = |words: &str, y: f32, color, all: &mut Vec<Instance>| {
            glyphs.clear();
            let size = shape.glyphs(text, words, raster, &mut glyphs);
            all.extend(glyphs.iter().map(|g| Instance {
                rect: [g.rect[0], g.rect[1] + y, g.rect[2], g.rect[3]],
                shape: g.texels,
                color,
                space_kind: Instance::pack(space, g.kind),
                ..Instance::default()
            }));
            size
        };
        if shown.is_empty() {
            let from = all.len();
            let placeholder = &*input.spec.placeholder;
            if !placeholder.is_empty() {
                let size = write(placeholder, 0., theme::TEXT_MUTED, &mut all);
                if input.spec.area.is_none() {
                    // The space starts at the caret, which is where the text would be.
                    let by = size[0].min(room.max(0.)) * Align::share(layout.align);
                    let by = (by * raster).round() / raster;
                    for glyph in &mut all[from..] {
                        glyph.rect[0] -= if by.is_finite() { by } else { 0. };
                    }
                }
            }
        }
        for (range, line) in input.lines.paragraphs(written.clone()) {
            let from = all.len();
            if range.is_empty() {
                continue;
            }
            write(&shown[range], top(line), color, &mut all);
            if input.spec.area.is_some() {
                // A paragraph can be much longer than the view.
                let [low, high] = [
                    top(written.start) - layout.line(),
                    top(written.end) + layout.line(),
                ];
                let glyphs = all.split_off(from).into_iter();
                all.extend(glyphs.filter(|g| g.rect[1] < high && g.rect[1] + g.rect[3] > low));
            }
            color_selected(&mut all[from..], &selected);
        }
        if !composed.is_empty() {
            input.lines.bars(&composed, written.clone(), 0., &mut bars);
            for (line, from, to) in bars.drain(..) {
                let y = top(line) + layout.line() - 2.;
                all.push(bar(from, to, y, 1., theme::PREEDIT));
            }
        }
        let caret = Position {
            at: caret,
            is_end: input.is_end,
        };
        let place = input.lines.place(caret).unwrap_or_default();
        let (x, y) = (place.x, top(place.line) + 1.);
        let caret_box = bar(x, x + 1.5, y, layout.line() - 2., theme::CARET);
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
    pub count: u32,
    /// What it selected. Dragging adds whole parts of the same kind.
    range: Range<usize>,
}
impl Press {
    /// Notes another press, and tells how many followed each other.
    pub fn add(&mut self, position: [f32; 2], now: Duration) {
        let near = (0..2).all(|a| (self.position[a] - position[a]).abs() < 4.);
        let since = now.saturating_sub(self.time);
        // Without a clock, no two presses belong together.
        let again = near && !since.is_zero() && since < DOUBLE_CLICK;
        self.count = if again { self.count + 1 } else { 1 };
        (self.time, self.position) = (now, position);
    }
}
impl Press {
    /// Both ends of a selection from the press to a position.
    pub fn extend(&self, text: &str, at: usize) -> (usize, usize) {
        let first = self.range.start.min(text.len())..self.range.end.min(text.len());
        let unit = unit_around(text, at, self.count);
        match unit.start < first.start {
            true => (first.end, unit.start),
            false => (first.start, unit.end.max(first.end)),
        }
    }
}
/// What a press selects: a place, a word, or everything between two line breaks.
pub(crate) fn unit_around(text: &str, at: usize, count: u32) -> Range<usize> {
    match count {
        1 => at..at,
        2 => word_around(text, at),
        _ => {
            let end = paragraph_end(text, at);
            paragraph_start(text, at)..(end + 1).min(text.len())
        }
    }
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
        [caret, tooltip, self.scrolls_at()]
            .into_iter()
            .flatten()
            .min()
    }
    /// Left, top, width and height of the caret in the window, as of the last frame. Input
    /// methods need it. None if nothing with the focus takes text.
    pub fn caret_rect(&self) -> Option<[f32; 4]> {
        let e = self.focused()?;
        let extra = self.tree.extra(e)?;
        let Some(input) = extra.input() else {
            return self.target_caret();
        };
        let caret = input.caret_box.rect;
        let space = self
            .tree
            .scene
            .table
            .spaces
            .get(extra.content_space as usize)?;
        let [x, y] = [0, 1].map(|a| space.offset[a] + caret[a] * space.scale);
        Some([x, y, caret[2] * space.scale, caret[3] * space.scale])
    }
    /// A keyboard or an input method wrote a text. Returns whether an element took it.
    pub fn text_committed(&mut self, text: &str) -> bool {
        let Some(e) = self.current_input() else {
            return self.insert_in_target(None, text);
        };
        let Some(input) = self.tree.input_mut(e) else {
            return false;
        };
        let composed = input.composition.take().is_some();
        let selection = input.selection();
        let text = input.clean(text);
        if composed {
            self.tree.touch_input(e, true);
        }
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
    /// empty text ends that. Returns whether an element shows it.
    pub fn composition_changed(&mut self, text: &str, caret: usize) -> bool {
        let Some(e) = self.current_input() else {
            return self.compose_in_target(None, text, caret..caret);
        };
        let Some(input) = self.tree.input_mut(e) else {
            return false;
        };
        if input.spec.is_password {
            return false;
        }
        let text = input.clean(text);
        let caret = text.floor_char_boundary(caret);
        input.cut = None;
        input.composition = (!text.is_empty()).then_some((text, caret));
        self.show_caret(e, true);
        true
    }
    /// Whether an input has the focus that takes unfinished text. The one for a password does not.
    #[cfg(any(
        all(
            any(target_os = "macos", target_os = "linux", windows),
            feature = "native"
        ),
        feature = "devtools"
    ))]
    pub(crate) fn takes_composition(&self) -> bool {
        let input = self.focused_input().and_then(|(e, _)| self.tree.input(e));
        input.is_some_and(|input| !input.spec.is_password) || self.focused_target().is_some()
    }
    /// Whether the input with the focus shows unfinished text.
    #[cfg(all(
        any(target_os = "macos", target_os = "linux", windows),
        feature = "native"
    ))]
    pub(crate) fn is_composing(&self) -> bool {
        let input = self.focused().and_then(|e| self.tree.input(e));
        input.is_some_and(Input::is_composing) || self.target_composes()
    }
    /// The input changed, so its caret starts to blink again.
    fn show_caret(&mut self, e: u32, is_stale: bool) {
        self.blink_from = self.time;
        if let Some(input) = self.tree.input_mut(e) {
            input.reveals = input.has_focus;
        }
        self.tree.touch_input(e, is_stale);
    }
    /// Tells an input that it got the focus or lost it.
    pub(crate) fn focus_input(&mut self, e: u32, has_focus: bool) {
        if let Some(input) = self.tree.input_mut(e) {
            input.cut = None;
            let brought = std::mem::replace(&mut input.has_focus, has_focus) && has_focus;
            // A movable can bring the focus along, and then its input method goes on.
            let composed = !brought && input.composition.take().is_some();
            if let Some(history) = &mut input.history {
                history.separate();
            }
            self.show_caret(e, composed);
        } else if !has_focus {
            self.end_composition(e);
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
            input.cut = None;
            (input.anchor, input.caret, input.is_end) = (anchor, caret, false);
            self.show_caret(e, false);
            self.tell_range(e);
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
            follow::run(nobody, nobody, Track::Off, || run.run(out))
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
        self.sync_range(e);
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
        let Some(input) = self.tree.input_mut(e) else {
            return false;
        };
        input.composition = None;
        let text = &input.clean(text);
        self.tree.touch_input(e, true);
        let all = 0..self.tree.texts[e as usize].as_str().len();
        self.edit(e, all, text, EditKind::Separate);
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
        in_window(self.id, self.tree.queue_of(e), || {
            match (&spec.propose, &spec.write) {
                (Some(propose), _) => propose(value.clone()),
                (None, Some(write)) => write(&value),
                (None, None) => {
                    #[cfg(debug_assertions)]
                    self.report_input(
                        e,
                        "an input cannot change a derived value. Give the input an `on_propose`. \
                         For a text that the user can only select, use `ui.label(..).selectable()`",
                    );
                }
            }
            run_deferred();
        });
        // The input reads its value at once, so that the next key edits the accepted text.
        if self.read_input(e) {
            let new = Words::new(self.out.as_str());
            let old = std::mem::replace(&mut self.tree.texts[e as usize], new);
            let new = self.out.as_str();
            let is_accepted = new == value;
            let caret = match is_accepted {
                true => caret,
                false => moved(&value, new, caret),
            };
            if let Some(input) = self.tree.input_mut(e) {
                #[cfg(debug_assertions)]
                {
                    input.refused = u8::MAX;
                }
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
            #[cfg(debug_assertions)]
            self.check_refusal(e, spec.propose.is_some());
        }
        self.run_requests();
    }
    #[cfg(debug_assertions)]
    fn report_input(&self, e: u32, message: &'static str) {
        let extra = self.tree.extra(e);
        if let Some(bind) = extra.and_then(|extra| extra.binds.first()) {
            crate::record::report(bind.site, message);
        }
    }
    /// Warns about an `on_propose` that seems to wait for a change instead of making it.
    #[cfg(debug_assertions)]
    fn check_refusal(&mut self, e: u32, has_function: bool) {
        if let Some(input) = self.tree.input_mut(e).filter(|_| has_function) {
            input.refused = input.refused.saturating_add(1);
            if input.refused == 3 {
                self.report_input(
                    e,
                    "`on_propose` of this input got three texts and set none, so the input does not \
                     accept letters. It runs instead of a change: set the value there. To react \
                     after a change, use `cx.on_change`. If this is on purpose, ignore it",
                );
            }
        }
    }
    /// Does what a key does in an input. Returns whether it does something. In one line, Up and Down
    /// only move the caret after the elements around the input did not want them, which is `late`.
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
        let (is_area, is_password) = (input.spec.area.is_some(), input.spec.is_password);
        let words = self.tree.texts[e as usize].clone();
        let text = words.as_str();
        // Until the next frame, the places can be those of another text.
        let lines = (!input.stale).then_some(&input.lines);
        let own = |p: Position| Position {
            at: input.to_own(text, p.at),
            ..p
        };
        let of = |at| Position { at, is_end: false };
        let here = input.position(text);
        let mac = crate::focus::has_mac_keys();
        let to_end = mac && modifiers.command();
        let by_word = modifiers.word();
        // The ends of the line, or of everything in one line.
        let ends = match (is_area, lines.and_then(|lines| lines.line_ends(here))) {
            (true, Some(ends)) => ends.map(own),
            (true, None) => [paragraph_start(text, caret), paragraph_end(text, caret)].map(of),
            (false, _) => [0, text.len()].map(of),
        };
        let beside = |to_left: bool, to: usize| {
            let next = lines.and_then(|lines| lines.beside(here, to_left));
            next.map_or(of(to), own)
        };
        let mut goal = None;
        let (first, last) = (of(0), of(text.len()));
        let target = match key {
            Key::Char(c) if modifiers.command() => {
                return self.shortcut(e, c, modifiers.shift, text, selection);
            }
            Key::Enter if is_area && !input.is_read_only() => {
                if modifiers.command() || modifiers.control || modifiers.meta {
                    return false;
                }
                self.edit(e, selection, "\n", EditKind::Separate);
                return true;
            }
            Key::Left | Key::Backspace if to_end => ends[0],
            Key::Right | Key::Delete if to_end => ends[1],
            // The ends of words would tell something about a password.
            Key::Left | Key::Backspace if by_word && is_password => first,
            Key::Right | Key::Delete if by_word && is_password => last,
            Key::Left | Key::Backspace if by_word => of(word_before(text, caret)),
            Key::Right | Key::Delete if by_word => of(word_after(text, caret)),
            Key::Left | Key::Right if caret != anchor && !modifiers.shift => {
                // The end that is at this side of the screen.
                let x = |at| lines.and_then(|l| l.place(of(input.to_shown(text, at))));
                let is_swapped = match (x(selection.start), x(selection.end)) {
                    (Some(a), Some(b)) => a.line == b.line && a.x > b.x,
                    _ => false,
                };
                match (key == Key::Left) != is_swapped {
                    true => of(selection.start),
                    false => of(selection.end),
                }
            }
            Key::Left => beside(true, before(text, caret)),
            Key::Right => beside(false, after(text, caret)),
            Key::Backspace => of(before(text, caret)),
            Key::Delete => of(after(text, caret)),
            Key::Up | Key::Home if is_area && to_end => first,
            Key::Down | Key::End if is_area && to_end => last,
            Key::Home if is_area && !mac && !modifiers.control => ends[0],
            Key::End if is_area && !mac && !modifiers.control => ends[1],
            Key::Home => first,
            Key::End => last,
            Key::Up | Key::Down | Key::PageUp | Key::PageDown if is_area => {
                let height = self.tree.style(e).layout.line();
                let page = (self.tree.room_of(e)[1] / height) as isize - 1;
                let by = match key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -page.max(1),
                    _ => page.max(1),
                };
                let place = lines.and_then(|lines| Some((lines, lines.place(here)?)));
                let kept = input.goal.filter(|goal| goal.1 == caret);
                let moved = place.and_then(|(lines, place)| {
                    let x = kept.map_or(place.x, |goal| goal.0);
                    goal = Some(x);
                    let line = place.line as isize + by;
                    if line < 0 {
                        return Some(first);
                    }
                    if line >= lines.count() as isize {
                        return Some(last);
                    }
                    let line = line as usize;
                    lines.position(Place { line, x }).map(own)
                });
                moved.unwrap_or_else(|| of(paragraphs_away(text, caret, by)))
            }
            Key::Up if late => first,
            Key::Down if late => last,
            _ => return false,
        };
        if matches!(key, Key::Backspace | Key::Delete) {
            let has_selection = !selection.is_empty();
            let range = match has_selection {
                false => target.at.min(caret)..target.at.max(caret),
                true => selection,
            };
            let kind = match key {
                _ if has_selection || by_word || to_end => EditKind::Separate,
                Key::Delete => EditKind::Delete,
                _ => EditKind::Backspace,
            };
            self.edit(e, range, "", kind);
        } else {
            let anchor = if modifiers.shift { anchor } else { target.at };
            self.go_to(e, anchor, target.at);
            if let Some(input) = self.tree.input_mut(e) {
                input.is_end = target.is_end;
                input.goal = goal.map(|x| (x, target.at));
            }
        }
        true
    }
    fn cut(&mut self, e: u32, selected: &str) {
        let window = self.id;
        let named = (e, self.tree.heads[e as usize].birth);
        let state = Rc::new(Cell::new(Cut::Writing));
        let pending = Rc::downgrade(&state);
        clipboard::write_then(selected, move |result| {
            if result.is_ok()
                && let Some(cut) = pending.upgrade()
                && cut.replace(Cut::Confirmed) == Cut::Waiting
            {
                crate::refs::finish_cut(window, named);
            }
        });
        // Native writes and browser clipboard events finish inside the key listener.
        if state.get() == Cut::Confirmed {
            if let Some(input) = self.tree.input(e) {
                self.edit(e, input.selection(), "", EditKind::Separate);
            }
        } else if let Some(input) = self.tree.input_mut(e) {
            state.set(Cut::Waiting);
            input.cut = Some(state);
        }
    }
    pub(crate) fn finish_cut(&mut self, (e, birth): crate::input::Named) {
        // Re-read external text and selection changes before checking the token.
        if self.tree.is_live(e, birth)
            && self.current_input() == Some(e)
            && let Some(input) = self.tree.input(e)
            && input
                .cut
                .as_ref()
                .is_some_and(|cut| cut.get() == Cut::Confirmed)
            && !input.spec.is_password
            && !input.is_read_only()
        {
            self.edit(e, input.selection(), "", EditKind::Separate);
        }
    }
    fn shortcut(
        &mut self,
        e: u32,
        key: char,
        shift: bool,
        text: &str,
        selection: Range<usize>,
    ) -> bool {
        let input = self.tree.input(e);
        let is_password = input.is_some_and(|input| input.spec.is_password);
        match key {
            'a' => self.go_to(e, 0, text.len()),
            // The key does not go on, or it would copy something else.
            'c' | 'x' if is_password => {}
            // Text of a label is selected instead.
            'c' if selection.is_empty() && !self.tree.selected.is_empty() => return false,
            'c' | 'x' => {
                if !selection.is_empty() {
                    if key == 'x' && input.is_some_and(|i| !i.is_read_only()) {
                        self.cut(e, &text[selection]);
                    } else {
                        clipboard::write(&text[selection]);
                    }
                }
            }
            'v' => {
                let new = clipboard::read();
                if let (Some(new), Some(input)) = (new, self.tree.input(e)) {
                    let new = input.clean(&new);
                    self.edit(e, selection, &new, EditKind::Separate);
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
    pub(crate) fn input_position(&self, e: u32, at: [f32; 2]) -> Option<Position> {
        let extra = self.tree.extra(e)?;
        let input = extra.input().filter(|i| i.composition.is_none())?;
        let spaces = &self.tree.scene.table.spaces;
        let space = spaces.get(extra.content_space as usize)?;
        let [x, y] = [0, 1].map(|a| (at[a] - space.offset[a]) / space.scale);
        let line = match input.spec.area {
            Some(_) => (y / self.tree.style(e).layout.line()).max(0.) as usize,
            None => 0,
        };
        let line = line.min(input.lines.count().max(1) - 1);
        let position = input.lines.position(Place { line, x })?;
        let text = self.tree.texts[e as usize].as_str();
        Some(Position {
            at: input.to_own(text, position.at),
            ..position
        })
    }
    pub(crate) fn press_input(&mut self, e: u32, position: [f32; 2]) {
        let Some(at) = self.input_position(e, position) else {
            return;
        };
        let count = self.press.count;
        let text = self.tree.texts[e as usize].as_str();
        let input = self.tree.input(e).expect("it has a position");
        let range = match input.spec.is_password && count > 1 {
            true => 0..text.len(),
            false => unit_around(text, at.at, count),
        };
        self.press.range = range.clone();
        let anchor = input.anchor;
        self.pointer.selecting = Some((e, self.tree.heads[e as usize].birth));
        if count == 1 {
            let anchor = if self.modifiers.shift { anchor } else { at.at };
            self.press.range = anchor..anchor;
            self.go_to(e, anchor, at.at);
            if let Some(input) = self.tree.input_mut(e) {
                input.is_end = at.is_end;
            }
        } else {
            self.go_to(e, range.start, range.end);
        }
    }
    pub(crate) fn drag_selection(&mut self, position: [f32; 2]) {
        if let Some((e, birth)) = self.pointer.selecting
            && self.tree.is_live(e, birth)
            && let Some(at) = self.input_position(e, position)
            && let Some(input) = self.tree.input(e)
        {
            let text = self.tree.texts[e as usize].as_str();
            let (anchor, caret) = match input.spec.is_password && self.press.count > 1 {
                true => (0, text.len()),
                false => self.press.extend(text, at.at),
            };
            if (input.anchor, input.caret, input.is_end) != (anchor, caret, at.is_end) {
                self.go_to(e, anchor, caret);
                if let Some(input) = self.tree.input_mut(e) {
                    input.is_end = at.is_end && caret == at.at;
                }
            }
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
