//! Undo and redo of one input.
//!
//! A step keeps the changed part of the text, so a history costs its edits and not copies of the
//! text. Typed letters join to one step until something else happens.
use std::{collections::VecDeque, ops::Range};

/// Both lists together keep this many steps.
const MOST_STEPS: usize = 128;
/// Both lists together keep this many bytes of text.
const MOST_BYTES: usize = 1 << 20;

/// What an edit was, which decides whether it joins the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EditKind {
    /// One letter.
    Typing,
    Backspace,
    Delete,
    /// Never joins: a pasted text, a word, a space, a composed text.
    Separate,
    Undo,
    Redo,
}
/// Both ends of a selection: the one that stays, and the caret.
pub(crate) type Ends = (usize, usize);

/// Replacing `range` of the text with `text` gives the text before, with this selection.
#[derive(Clone, Debug)]
pub(crate) struct Step {
    pub range: Range<usize>,
    pub text: String,
    pub ends: Ends,
}
impl Step {
    /// Turns `new` back into `old`.
    fn back(old: &str, new: &str, ends: Ends) -> Self {
        let [head, tail] = common(old, new);
        Self {
            range: head..new.len() - tail,
            text: old[head..old.len() - tail].to_owned(),
            ends,
        }
    }
}
/// The lengths of the common start and end of two texts, which do not overlap.
fn common(old: &str, new: &str) -> [usize; 2] {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let most = a.len().min(b.len());
    // Blocks are compared at once, because a text can be large.
    let mut head = 0;
    while head + 64 <= most && a[head..head + 64] == b[head..head + 64] {
        head += 64;
    }
    while head < most && a[head] == b[head] {
        head += 1;
    }
    head = old.floor_char_boundary(head);
    let (most, mut tail) = (most - head, 0);
    let block = |s: &[u8], tail: usize| s.len() - tail - 64..s.len() - tail;
    while tail + 64 <= most && a[block(a, tail)] == b[block(b, tail)] {
        tail += 64;
    }
    while tail < most && a[a.len() - tail - 1] == b[b.len() - tail - 1] {
        tail += 1;
    }
    [head, old.len() - old.ceil_char_boundary(old.len() - tail)]
}

#[derive(Debug, Default)]
pub(crate) struct History {
    undo: VecDeque<Step>,
    redo: VecDeque<Step>,
    bytes: usize,
    /// The kind of the last edit, and the selection after it. The next one joins if both fit.
    last: Option<(EditKind, Ends)>,
}
impl History {
    pub fn next(&self, is_redo: bool) -> Option<&Step> {
        if is_redo { &self.redo } else { &self.undo }.back()
    }
    /// The next edit starts another step, because the user moved the caret or the focus.
    pub fn separate(&mut self) {
        self.last = None;
    }
    /// Notes an edit that the application accepted unchanged, or changed.
    pub fn add(&mut self, old: &str, new: &str, kind: EditKind, before: Ends, after: Ends) {
        let step = Step::back(old, new, before);
        match kind {
            EditKind::Undo | EditKind::Redo => {
                let is_redo = kind == EditKind::Redo;
                let (from, to) = match is_redo {
                    true => (&mut self.redo, &mut self.undo),
                    false => (&mut self.undo, &mut self.redo),
                };
                self.bytes -= from.pop_back().map_or(0, |step| step.text.len());
                self.bytes += step.text.len();
                to.push_back(step);
                self.last = None;
            }
            _ => {
                self.bytes -= self.redo.drain(..).map(|s| s.text.len()).sum::<usize>();
                let joins = kind != EditKind::Separate && self.last == Some((kind, before));
                match self.undo.back_mut().filter(|_| joins) {
                    Some(last) => {
                        let bytes = last.text.len();
                        join(last, old, new, &step);
                        self.bytes = self.bytes - bytes + last.text.len();
                    }
                    None => {
                        self.bytes += step.text.len();
                        self.undo.push_back(step);
                    }
                }
                self.last = (kind != EditKind::Separate).then_some((kind, after));
            }
        }
        while self.bytes > MOST_BYTES || self.undo.len() + self.redo.len() > MOST_STEPS {
            let oldest = self.undo.pop_front().or_else(|| self.redo.pop_front());
            self.bytes -= oldest.expect("there is a step").text.len();
        }
        if self.undo.is_empty() {
            self.last = None;
        }
    }
    #[cfg(test)]
    pub fn size(&self) -> (usize, usize) {
        (self.undo.len() + self.redo.len(), self.bytes)
    }
}
/// Makes one step of two: `last` led to `old`, and `step` leads from there to `new`.
fn join(last: &mut Step, old: &str, new: &str, step: &Step) {
    // The part of `old` that either of them changed. Around it, both texts are the same.
    let changed = step.range.start..old.len() - (new.len() - step.range.end);
    let low = last.range.start.min(changed.start);
    let high = last.range.end.max(changed.end);
    last.text = [
        &old[low..last.range.start],
        &last.text,
        &old[last.range.end..high],
    ]
    .concat();
    last.range = low..high + new.len() - old.len();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Applies the next step as an input does.
    fn go(history: &mut History, text: &mut String, ends: &mut Ends, is_redo: bool) -> bool {
        let Some(step) = history.next(is_redo).cloned() else {
            return false;
        };
        let old = text.clone();
        text.replace_range(step.range, &step.text);
        let kind = if is_redo {
            EditKind::Redo
        } else {
            EditKind::Undo
        };
        history.add(&old, text, kind, *ends, step.ends);
        *ends = step.ends;
        true
    }
    #[test]
    fn the_changed_part_is_between_characters() {
        for (old, new, expected) in [
            ("", "", [0, 0]),
            ("aaa", "aa", [2, 0]),
            ("é", "è", [0, 0]),
            ("aéb", "aèb", [1, 1]),
            // Both end with the same byte.
            ("я", "¯", [0, 0]),
            ("xя", "x¯", [1, 0]),
        ] {
            assert_eq!(common(old, new), expected, "{old:?} {new:?}");
        }
        let long = "ä".repeat(500);
        let other = format!("{}x{}", &long[..300], &long[302..]);
        assert_eq!(common(&long, &other), [300, 698]);
    }
    #[test]
    fn letters_join_and_other_edits_do_not() {
        let mut history = History::default();
        let (mut text, mut ends) = (String::from("ab"), (1, 1));
        let mut write = |history: &mut History, new: &str, kind| {
            let old = text.clone();
            text.insert_str(ends.0, new);
            let after = (ends.0 + new.len(), ends.0 + new.len());
            history.add(&old, &text, kind, ends, after);
            ends = after;
        };
        for c in ["x", "é", "z"] {
            write(&mut history, c, EditKind::Typing);
        }
        write(&mut history, " ", EditKind::Separate);
        write(&mut history, "q", EditKind::Typing);
        assert_eq!(history.size(), (3, 0));
        for expected in ["axéz b", "axézb", "ab"] {
            assert!(go(&mut history, &mut text, &mut ends, false));
            assert_eq!(text, expected);
        }
        assert_eq!(ends, (1, 1));
        assert!(!go(&mut history, &mut text, &mut ends, false));
        for expected in ["axézb", "axéz b", "axéz qb"] {
            assert!(go(&mut history, &mut text, &mut ends, true));
            assert_eq!(text, expected);
        }
        assert_eq!(ends, (7, 7));
    }
    #[test]
    fn a_history_has_limits() {
        let mut history = History::default();
        for n in 0..500 {
            let text = "a".repeat(n);
            let ends = (n, n);
            history.add(&text, &(text.clone() + "a"), EditKind::Separate, ends, ends);
        }
        assert_eq!(history.size(), (MOST_STEPS, 0));
        // A step that is too large for the limit is forgotten, and so are those before it.
        let large = "b".repeat(MOST_BYTES + 1);
        history.add(&large, "", EditKind::Separate, (0, 0), (0, 0));
        assert_eq!(history.size(), (0, 0));
        assert!(history.next(false).is_none());
    }
}
