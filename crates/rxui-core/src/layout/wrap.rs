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
        let columns = style.columns;
        let grid = columns > 0;
        let gaps = style.gap * columns.saturating_sub(1) as f32;
        let mut cell = if grid {
            ((inner[0] - gaps) / columns as f32).max(0.)
        } else {
            inner[0]
        };
        let fits = grid && cell.is_finite();
        let stretch = &Stretch::new([fits, false], [grid, style.align == 0]);
        let mut widest = 0_f32;
        let mut lines: Vec<Line> = Vec::new();
        let mut late = false;
        let mut child = self.first_child(e);
        while child != NONE {
            let margin = sides(&self.style(child).layout.margin);
            let mut limit = self.limit_for(child, [cell, inner[1]], margin, 1);
            let mut probe = [limit[0].is_infinite() && self.fills(child, 0, 0), false];
            if self.fills(child, 1, 0) {
                // It is as high as its line.
                limit[1] = f32::INFINITY;
                probe[1] = true;
                late = true;
            }
            let size = self.child(text, child, limit, probe, stretch);
            let size = [size[0] + margin[0], size[1] + margin[1]];
            widest = widest.max(size[0]);
            let fits_line = |line: &Line| {
                if grid {
                    line.children < columns
                } else {
                    line.size[0] + style.gap + size[0] <= inner[0] + SLACK
                }
            };
            if let Some(line) = lines.last_mut()
                && fits_line(line)
            {
                line.children += 1;
                line.size[0] += style.gap + size[0];
                line.size[1] = line.size[1].max(size[1]);
            } else {
                lines.push(Line { children: 1, size });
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
        if grid && !lines.is_empty() {
            if !fits {
                cell = widest;
            }
            content[0] = cell * columns as f32 + gaps;
        }
        let size =
            [0, 1].map(|a| exact[a].unwrap_or_else(|| style.clamp(a, content[a] + padding[a])));
        let room = less(size, padding);

        let waits = late || (grid && !fits) || stretch.waits.get();
        let mut top = style.padding[1];
        let mut child = self.first_child(e);
        for line in &lines {
            let free = if grid {
                0.
            } else {
                (room[0] - line.size[0]).max(0.)
            };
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
                    let room = if grid {
                        [cell, line.size[1]]
                    } else {
                        line.size
                    };
                    self.finish_child(
                        text,
                        child,
                        [grid && !fits, late],
                        if grid { None } else { Some(0) },
                        room,
                        stretch,
                    );
                }
                let layout = &self.style(child).layout;
                let (margin, both) = (layout.margin, sides(&layout.margin));
                let align = match layout.align_self[1] {
                    0 => style.align,
                    own => own,
                };
                let own = self.geometry[child as usize].size;
                let free = (line.size[1] - own[1] - both[1]).max(0.);
                let left = if grid {
                    (cell - own[0] - both[0]).max(0.) * Align::share(layout.align_self[0])
                } else {
                    0.
                };
                let place = [
                    at + margin[0] + left,
                    top + margin[1] + free * Align::share(align),
                ];
                self.set_place(child, place);
                self.note_limited(e, child, None);
                self.note_overflow(e, child, size);
                at += if grid { cell } else { own[0] + both[0] };
                at += gap;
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
