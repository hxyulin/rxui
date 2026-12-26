//! Children of a row whose texts stand on one line.
use super::sides;
use crate::{
    rich::simplify,
    style::{LayoutStyle, Length},
    text::{Fit, RichText, TextEngine},
    tree::{Kind, NONE, Tree},
};

impl Tree {
    /// How far the lowest and the highest child of a row reach from its baseline, up and down.
    /// Children with an alignment of their own and those that fill the height do not count.
    pub(super) fn around_baseline(&mut self, text: &mut dyn TextEngine, e: u32) -> [f32; 2] {
        self.has_baselines = true;
        let (mut above, mut below) = (0f32, 0f32);
        let mut child = self.first_child(e);
        while child != NONE {
            if let Some(up) = self.above_baseline(text, child) {
                let margin = sides(&self.style(child).layout.margin)[1];
                let height = self.geometry[child as usize].size[1] + margin;
                (above, below) = (above.max(up), below.max(height - up));
            }
            child = self.next_child(child, e);
        }
        [above, below]
    }
    /// How far a child of a row reaches above the baseline, with its margin. None for a child that
    /// is not placed there. One without a text stands on the baseline.
    pub(super) fn above_baseline(&mut self, text: &mut dyn TextEngine, child: u32) -> Option<f32> {
        let layout = &self.style(child).layout;
        if layout.align_self[1] != 0 || layout.size[1].kind == Length::FILL {
            return None;
        }
        let margin = layout.margin;
        let height = self.geometry[child as usize].size[1];
        Some(match self.first_baseline(text, child) {
            Some(baseline) => margin[1] + baseline,
            None => margin[1] + height + margin[3],
        })
    }
    /// Where the first line of text in an element stands, from the top of the element.
    fn first_baseline(&mut self, text: &mut dyn TextEngine, e: u32) -> Option<f32> {
        let layout = self.style(e).layout;
        let size = self.geometry[e as usize].size;
        let room = size[1] - layout.padding[1] - layout.padding[3];
        match self.heads[e as usize].kind {
            kind @ (Kind::Label | Kind::Button) => {
                let words = &self.texts[e as usize];
                // An empty text stands where its first letter will.
                if words.is_empty() && layout.icons != [0; 2] {
                    return None;
                }
                let icons = layout.icon_room(true);
                let (_, fit, _) = Self::text_fit(&layout, size[0] - icons[0] - icons[1]);
                let (spans, style, _) = simplify(words.as_str(), words.spans(), layout.text());
                let rich = RichText {
                    text: words.as_str(),
                    spans,
                    style,
                    fit,
                    share: None,
                };
                // As `write_words` places it.
                let line = style.line_height;
                let higher = match layout.icons {
                    [0, 0] => 0.,
                    _ => (layout.icon_size - line).max(0.),
                };
                let mut top = layout.padding[1] + higher / 2.;
                if kind == Kind::Button {
                    let content = match fit {
                        Fit::Line | Fit::Ellipsis(_) => line,
                        _ => text.measure_rich(&rich)[1],
                    };
                    top += (room - content - higher) / 2.;
                }
                Some(top + text.baseline(&rich))
            }
            Kind::Input => {
                let is_area = self.input(e).is_some_and(|input| input.spec.area.is_some());
                let top = match is_area {
                    true => layout.padding[1],
                    false => (size[1] - layout.line()) / 2.,
                };
                // It stays when the user writes the first letter.
                let rich = RichText {
                    text: "",
                    spans: &[],
                    style: layout.text(),
                    fit: Fit::Line,
                    share: None,
                };
                Some(top + text.baseline(&rich))
            }
            Kind::Row | Kind::Column | Kind::Wrap | Kind::Stack | Kind::Sized | Kind::Movable => {
                let mut child = self.first_child(e);
                while child != NONE {
                    if let Some(baseline) = self.first_baseline(text, child) {
                        return Some(self.geometry[child as usize].place[1] + baseline);
                    }
                    child = self.next_child(child, e);
                }
                None
            }
            _ => None,
        }
    }
    /// Lays out the row again whose baseline an element can have moved without another size.
    #[cold]
    pub fn mark_baseline(&mut self, mut e: u32) {
        loop {
            e = self.parent(e);
            if e == NONE || e == self.root || e == self.layer {
                return;
            }
            match self.heads[e as usize].kind {
                Kind::Row if self.style(e).layout.align == LayoutStyle::BASELINE => {
                    return self.mark_layout(e);
                }
                Kind::Row
                | Kind::Column
                | Kind::Wrap
                | Kind::Stack
                | Kind::Sized
                | Kind::Movable => {}
                _ => return,
            }
        }
    }
}
