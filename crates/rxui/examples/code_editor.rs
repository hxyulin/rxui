//! An editor for code that keeps its text itself and draws it on a canvas. The window gives it the
//! keyboard, input methods, the pointer, scroll bars and screen readers.
use rxui::*;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    time::Duration,
};

const LINE: f32 = 18.;
const GUTTER: f32 = 64.;
const fn font(color: Color) -> TextStyle {
    TextStyle::new(13., color).font_family(FontFamily::MONOSPACE)
}

/// The text, and where its lines start. A large editor has a tree here, called a rope.
struct Document {
    text: String,
    starts: Vec<usize>,
}
impl Document {
    fn new(text: String) -> Self {
        let breaks = text.match_indices('\n').map(|(at, _)| at + 1);
        let starts = std::iter::once(0).chain(breaks).collect();
        Self { text, starts }
    }
    fn line_at(&self, at: usize) -> usize {
        self.starts.partition_point(|start| *start <= at) - 1
    }
    /// The bytes of a line, without its line break.
    fn line(&self, number: usize) -> Range<usize> {
        let next = self.starts.get(number + 1);
        self.starts[number]..next.map_or(self.text.len(), |next| next - 1)
    }
    fn replace(&mut self, range: Range<usize>, new: &str) -> String {
        let old = self.text[range.clone()].to_owned();
        self.text.replace_range(range.clone(), new);
        let first = self.line_at(range.start) + 1;
        let last = self.starts.partition_point(|start| *start <= range.end);
        let moved = |at: usize| at - old.len() + new.len();
        for start in &mut self.starts[last..] {
            *start = moved(*start);
        }
        let breaks = new.match_indices('\n').map(|(at, _)| range.start + at + 1);
        self.starts.splice(first..last, breaks);
        old
    }
    /// The next character in a direction.
    fn beside(&self, at: usize, forward: bool) -> usize {
        let (before, after) = self.text.split_at(at);
        match forward {
            true => at + after.chars().next().map_or(0, char::len_utf8),
            false => at - before.chars().next_back().map_or(0, char::len_utf8),
        }
    }
    /// The same column some lines away.
    fn below(&self, at: usize, lines: isize) -> usize {
        let line = self.line_at(at);
        let column = self.text[self.starts[line]..at].chars().count();
        let new = line.saturating_add_signed(lines);
        let range = self.line(new.min(self.starts.len() - 1));
        let mut chars = self.text[range.clone()].char_indices();
        (chars.nth(column)).map_or(range.end, |(at, _)| range.start + at)
    }
}

/// A change that can be taken back: where the new text is, and the old one.
type Change = (Range<usize>, String);

struct Editor {
    document: Value<Document>,
    /// Where the selection started, and the caret.
    ends: Value<[usize; 2]>,
    /// What an input method composes, its caret, and what it hides.
    composed: Value<(String, usize, Range<usize>)>,
    has_focus: Value<bool>,
    place: ScrollHandle,
    changes: [Vec<Change>; 2],
    /// The visible lines and the width of a character, from the last drawing.
    drawn: RefCell<Vec<(usize, TextLine)>>,
    letter: Cell<f32>,
    /// The pointer in the view while it selects outside of it, and what scrolls then.
    outside: Option<[f32; 2]>,
    pull: Option<Task>,
}
impl Editor {
    fn new(text: String) -> Self {
        Self {
            document: Value::new(Document::new(text)),
            ends: Value::default(),
            composed: Value::default(),
            has_focus: Value::new(false),
            place: ScrollHandle::new(),
            changes: Default::default(),
            drawn: RefCell::default(),
            letter: Cell::new(8.),
            outside: None,
            pull: None,
        }
    }

    fn draw(&self, c: &mut Canvas<'_>) {
        let ([left, top], [_, height]) = (self.place.offset(), self.place.area_size());
        let (left, first) = (left as f32, (top / f64::from(LINE)) as usize);
        let count = (height / LINE) as usize + 2;
        let (new, new_caret, hidden) = self.composed.get();
        let ([_, caret], selection) = (self.ends.get(), self.selection());
        let mut drawn = self.drawn.borrow_mut();
        drawn.clear();
        let zero = c.lay_out(font(theme::TEXT), |out| out.push("0"));
        self.letter.set(zero.width());
        self.document.with(|document| {
            for number in first..(first + count).min(document.starts.len()) {
                let range = document.line(number);
                let y = number as f32 * LINE;
                let has = |at: usize| range.start <= at && at <= range.end;
                let composes = !new.is_empty() && has(hidden.start);
                let line = c.lay_out(font(theme::TEXT), |out| {
                    if !composes {
                        return highlight(&document.text[range.clone()], out);
                    }
                    highlight(&document.text[range.start..hidden.start], out)?;
                    out.underline().push(&new)?;
                    highlight(&document.text[hidden.end.min(range.end)..range.end], out)
                });
                let is_selected = selection.start <= range.end && selection.end > range.start;
                if is_selected && new.is_empty() {
                    let inside = |at: usize| at.clamp(range.start, range.end) - range.start;
                    let mut bars = line.bars(inside(selection.start)..inside(selection.end));
                    if selection.end > range.end {
                        bars.push([line.width(), line.width() + 6.]);
                    }
                    for [a, b] in bars {
                        c.fill_rect([GUTTER + a, y, b - a, LINE], 0., theme::SELECTION);
                    }
                }
                c.document_line([GUTTER, y], &line, range.start);
                if self.has_focus.get() && if new.is_empty() { has(caret) } else { composes } {
                    let shown = if composes {
                        hidden.start + new_caret
                    } else {
                        caret
                    };
                    let x = GUTTER + line.x(shown - range.start);
                    c.fill_rect([x, y, 1.5, LINE], 0., theme::CARET);
                }
                drawn.push((number, line));
            }
        });
        // The numbers stay at the left.
        let (top, height) = (first as f32 * LINE, count as f32 * LINE);
        c.fill_rect([left, top, GUTTER - 8., height], 0., theme::SURFACE);
        let style = font(theme::TEXT_MUTED).align(Align::End, Align::Start);
        for (number, _) in &*drawn {
            let at = [left + GUTTER - 14., *number as f32 * LINE];
            c.text(at, number + 1, style);
        }
    }

    /// All lines, or the whole view.
    fn height(&self) -> f32 {
        let lines = self.document.with(|document| document.starts.len());
        (lines as f32 * LINE).max(self.place.area_size()[1])
    }
    /// What the keyboard, an input method or a screen reader wants.
    fn edit(&mut self, event: &TextEvent, _: &mut Cx<'_, Self>) {
        match event.clone() {
            TextEvent::Insert { text, range } => self.replace(range, &text),
            TextEvent::Compose {
                text,
                selection,
                range,
            } => self.composed.set((text, selection.end, range)),
            TextEvent::Select { anchor, caret } => self.select([anchor, caret]),
            _ => {}
        }
    }
    /// Tells the system the line with the caret.
    fn context(&self, context: &mut TextContext) {
        let [anchor, caret] = self.ends.get();
        self.document.with(|document| {
            let line = document.line(document.line_at(caret));
            context.text(line.start, &document.text[line]);
            context.select(anchor, caret);
        });
    }

    fn replace(&mut self, range: Range<usize>, new: &str) {
        self.changes[1].clear();
        self.change(range, new, 0);
    }
    /// Changes the text, and remembers how to take that back.
    fn change(&mut self, range: Range<usize>, new: &str, list: usize) {
        let start = range.start;
        let old = (self.document).update(|document| document.replace(range, new));
        self.changes[list].push((start..start + new.len(), old));
        self.composed.set(Default::default());
        self.select([start + new.len(); 2]);
    }
    /// Takes back the last change, or the last time that this happened.
    fn undo(&mut self, list: usize) {
        if let Some((range, old)) = self.changes[list].pop() {
            self.change(range, &old, 1 - list);
        }
    }
    /// Selects something, and scrolls to the caret.
    fn select(&mut self, ends: [usize; 2]) {
        self.ends.set(ends);
        let [column, line] = self.document.with(|document| {
            let line = document.line_at(ends[1]);
            let before = &document.text[document.starts[line]..ends[1]];
            [before.chars().count(), line]
        });
        let x = f64::from(column as f32 * self.letter.get());
        let y = line as f64 * f64::from(LINE);
        let (offset, view) = (self.place.offset(), self.place.area_size().map(f64::from));
        let room = view[0] - f64::from(GUTTER) - 24.;
        let new = [
            offset[0].min(x).max(x - room),
            offset[1].min(y).max(y + f64::from(LINE) - view[1]),
        ];
        if view[1] > 0. && new != offset {
            self.place.set_offset(new.map(|v| v.max(0.)));
        }
    }
    fn selection(&self) -> Range<usize> {
        let [anchor, caret] = self.ends.get();
        anchor.min(caret)..anchor.max(caret)
    }
    fn key(&mut self, event: &KeyEvent, cx: &mut Cx<'_, Self>) {
        // Nothing else gets these keys then, such as Tab, which moves the focus.
        if self.moves(event) || self.changes(event, cx) {
            cx.prevent_default();
        }
    }
    fn changes(&mut self, event: &KeyEvent, cx: &mut Cx<'_, Self>) -> bool {
        let selection = self.selection();
        let shift = event.modifiers.shift;
        let part = || (self.document).with(|document| document.text[selection.clone()].to_owned());
        match event.key {
            Key::Char('z') if event.modifiers.command() => self.undo(usize::from(shift)),
            Key::Char('c') if event.modifiers.command() => _ = cx.write_clipboard(&part()),
            Key::Char('x') if event.modifiers.command() && cx.write_clipboard(&part()) => {
                self.replace(selection, "");
            }
            Key::Char('v') if event.modifiers.command() => cx.read_clipboard(|this, text, _| {
                let text = text.unwrap_or_default().replace("\r\n", "\n");
                this.replace(this.selection(), &text);
            }),
            Key::Enter => self.replace(selection, "\n"),
            Key::Tab if !shift => self.replace(selection, "    "),
            Key::Backspace | Key::Delete if selection.is_empty() => {
                let (at, forward) = (selection.start, event.key == Key::Delete);
                let other = self.document.with(|document| document.beside(at, forward));
                self.replace(at.min(other)..at.max(other), "");
            }
            Key::Backspace | Key::Delete => self.replace(selection, ""),
            _ => return false,
        }
        true
    }
    fn moves(&mut self, event: &KeyEvent) -> bool {
        let ([anchor, caret], selection) = (self.ends.get(), self.selection());
        let (shift, command) = (event.modifiers.shift, event.modifiers.command());
        let page = (self.place.area_size()[1] / LINE) as isize - 1;
        let ends = self.document.with(|document| {
            let end = document.text.len();
            let to = match event.key {
                Key::Char('a') if command => return Some([0, end]),
                Key::Left if !shift && !selection.is_empty() => selection.start,
                Key::Right if !shift && !selection.is_empty() => selection.end,
                Key::Left => document.beside(caret, false),
                Key::Right => document.beside(caret, true),
                Key::Up => document.below(caret, -1),
                Key::Down => document.below(caret, 1),
                Key::PageUp => document.below(caret, -page),
                Key::PageDown => document.below(caret, page),
                Key::Home if command => 0,
                Key::End if command => end,
                Key::Home => document.line(document.line_at(caret)).start,
                Key::End => document.line(document.line_at(caret)).end,
                _ => return None,
            };
            Some([if shift { anchor } else { to }, to])
        });
        ends.inspect(|ends| self.select(*ends)).is_some()
    }

    fn press(&mut self, event: &PointerEvent, cx: &mut Cx<'_, Self>) {
        let is_primary = event.button == Some(PointerButton::Primary);
        let Some(at) = event.text.filter(|_| is_primary) else {
            return;
        };
        cx.capture_pointer();
        let keeps = event.modifiers.shift;
        (self.ends).update(|ends| *ends = [if keeps { ends[0] } else { at }, at]);
    }
    /// A drag selects. Outside of the view, it also scrolls.
    fn drag(&mut self, event: &PointerEvent, cx: &mut Cx<'_, Self>) {
        let Some(at) = event.text.filter(|_| event.drag.is_some()) else {
            return;
        };
        self.ends.update(|ends| ends[1] = at);
        let (offset, size) = (self.place.offset(), self.place.area_size());
        let at = [0, 1].map(|a| event.local[a] - offset[a] as f32);
        let is_outside = (0..2).any(|a| at[a] < 0. || at[a] > size[a]);
        self.outside = is_outside.then_some(at);
        if is_outside && self.pull.is_none() {
            self.pull(cx);
        }
    }
    /// Scrolls towards the pointer again and again, faster if it is farther away.
    fn pull(&mut self, cx: &mut Cx<'_, Self>) {
        self.pull = Some(cx.after(Duration::from_millis(16), |this, cx| {
            let Some(at) = this.outside else {
                this.pull = None;
                return;
            };
            let (offset, size) = (this.place.offset(), this.place.area_size());
            let new = [0, 1].map(|a| {
                let away = at[a].min(0.) + (at[a] - size[a]).max(0.);
                (offset[a] + f64::from(away * 0.3)).max(0.)
            });
            this.place.set_offset(new);
            // The lines are those of the last drawing.
            let y = offset[1] + f64::from(at[1].clamp(0., size[1] - 1.));
            let line = (y / f64::from(LINE)) as usize;
            if let Some((_, text)) = this.drawn.borrow().iter().find(|l| l.0 == line) {
                let start = this.document.with(|document| document.starts[line]);
                let position = text.position(at[0] + offset[0] as f32 - GUTTER);
                this.ends.update(|ends| ends[1] = start + position);
            }
            this.pull(cx);
        }));
    }
}
/// Writes a line with colors. This looks only at one line, so it knows no comment of several.
fn highlight(mut rest: &str, out: &mut Out) -> std::fmt::Result {
    const WORDS: [&str; 9] = [
        "fn", "let", "mut", "pub", "struct", "impl", "use", "match", "for",
    ];
    while let Some(first) = rest.chars().next() {
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let word = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
        let string = || rest[1..].find('"').map_or(rest.len(), |at| at + 2);
        let (length, color) = match first {
            '/' if rest.starts_with("//") => (rest.len(), theme::TEXT_MUTED),
            '"' => (string(), theme::SUCCESS),
            '0'..='9' => (word, theme::WARNING),
            _ if WORDS.contains(&&rest[..word]) => (word, theme::FOCUS),
            _ => (word.max(first.len_utf8()), theme::TEXT),
        };
        out.color(color).push(&rest[..length])?;
        rest = &rest[length..];
    }
    Ok(())
}

impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll()
            .axes(ScrollAxes::Both)
            .bars(ScrollBars::Always)
            .scroll_handle(&self.place)
            .fill_width()
            .fill_height()
            .background(theme::INPUT)
            .show(|ui| {
                ui.canvas(Self::draw)
                    .width(4000.)
                    .bind_height(Self::height)
                    .cursor(Cursor::Text)
                    .accessibility_label("Code")
                    .on_text(Self::edit)
                    .text_context(Self::context)
                    .on_key(Self::key)
                    .on_focus(|this, has_focus, _| this.has_focus.set(has_focus))
                    .on_pointer_down(Self::press)
                    .on_pointer_move(Self::drag)
                    .on_pointer_up(|this, _, _| this.outside = None);
            });
    }
}

fn sample(lines: usize) -> String {
    let line = |n| format!("    let value_{n} = compute(\"line\", {n}); // the comment of {n}");
    let lines: Vec<_> = (1..=lines).map(line).collect();
    lines.join("\n")
}
fn main() -> Result<(), AppError> {
    App::new("org.example.code-editor").run(|cx| {
        let editor = Entity::new(Editor::new(sample(100_000)));
        cx.open_window(WindowOptions::new("Code").size([900., 600.]), &editor);
    })
}

#[cfg(test)]
#[path = "code_editor/tests.rs"]
mod tests;
