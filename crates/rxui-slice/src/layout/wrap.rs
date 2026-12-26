//! Children side by side in as many lines as they need.
use super::{Stretch, less, sides};
use crate::{
    style::{Align, Justify, LayoutStyle, Length},
    text::TextEngine,
    tree::{NONE, Tree},
};

/// Rounding in sums of sizes must not start a line.
const SLACK: f32 = 0.01;

#[derive(Default)]
struct Line {
    children: u32,
    /// With the gaps between the children, and with their margins.
    size: [f32; 2],
}

impl Tree {
    /// A container that wraps its children. `style.gap` is between two children, and
    /// `style.row_height` between two lines.
    pub(super) fn wrap(
        &mut self,
        text: &mut dyn TextEngine,
        e: u32,
        style: &LayoutStyle,
        limit: [f32; 2],
    ) -> [f32; 2] {
        let padding = sides(&style.padding);
        let exact = Self::exact(style, limit);
        let inner = less(
            [0, 1].map(|a| exact[a].unwrap_or(limit[a].min(style.max[a]))),
            padding,
        );
        // The children decide the height of a line, and the lines that of the container.
        let stretch = &Stretch::new([false; 2], [false, style.align == 0]);
        let mut lines: Vec<Line> = Vec::new();
        let mut late = false;
        let mut child = self.first_child(e);
        while child != NONE {
            let margin = sides(&self.style(child).layout.margin);
            let mut limit = self.limit_for(child, inner, margin, 1);
            let mut probe = [limit[0].is_infinite() && self.fills(child, 0, 0), false];
            if self.fills(child, 1, 0) {
                // It is as high as its line.
                limit[1] = f32::INFINITY;
                probe[1] = true;
                late = true;
            }
            let size = self.child(text, child, limit, probe, stretch);
            let size = [size[0] + margin[0], size[1] + margin[1]];
            match lines.last_mut() {
                Some(line) if line.size[0] + style.gap + size[0] <= inner[0] + SLACK => {
                    line.children += 1;
                    line.size[0] += style.gap + size[0];
                    line.size[1] = line.size[1].max(size[1]);
                }
                _ => lines.push(Line { children: 1, size }),
            }
            child = self.next_child(child, e);
        }
        let mut content = [
            0f32,
            style.row_height * lines.len().saturating_sub(1) as f32,
        ];
        for line in &lines {
            content = [content[0].max(line.size[0]), content[1] + line.size[1]];
        }
        let size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])));
        let room = less(size, padding);

        let waits = late || stretch.waits.get();
        let mut top = style.padding[1];
        let mut child = self.first_child(e);
        for line in &lines {
            let free = (room[0] - line.size[0]).max(0.);
            let (mut at, mut gap) = (style.padding[0], style.gap);
            match style.justify {
                j if j == Justify::Center as u32 => at += free / 2.,
                j if j == Justify::End as u32 => at += free,
                j if j == Justify::SpaceBetween as u32 && line.children > 1 => {
                    gap += free / (line.children - 1) as f32;
                }
                _ => {}
            }
            for _ in 0..line.children {
                if waits {
                    self.finish_child(text, child, [false, late], Some(0), line.size, stretch);
                }
                let layout = &self.style(child).layout;
                let (margin, both) = (layout.margin, sides(&layout.margin));
                let align = match layout.align_self[1] {
                    0 => style.align,
                    own => own,
                };
                let own = self.geometry[child as usize].size;
                let free = (line.size[1] - own[1] - both[1]).max(0.);
                let place = [at + margin[0], top + margin[1] + free * Align::share(align)];
                self.set_place(child, place);
                self.note_limited(e, child, None);
                self.note_overflow(e, child, size);
                at += own[0] + both[0] + gap;
                child = self.next_child(child, e);
            }
            top += line.size[1] + style.row_height;
        }
        if style.size[0].kind == Length::FIT {
            // Another width can make other lines.
            self.heads[e as usize].flags |= crate::tree::flag::LIMITED[0];
        }
        size
    }
}
