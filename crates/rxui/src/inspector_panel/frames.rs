//! Frame times: a graph of the last frames and the phases of one of them.
use super::*;
use crate::{
    CustomElement, FrameTimes, HoverEvent, KeyInput, rgb8, ui::inspection::INSPECTED_FRAMES,
};
use std::time::Duration;

const HEIGHT: f32 = 96.;
/// Width of a frame in the graph, with the space after it.
const FRAME: f32 = 3.;

/// A frame that the user looks at, in a graph that stands still meanwhile.
pub(super) struct Held {
    frames: Vec<FrameTimes>,
    index: usize,
    /// Stays when the pointer leaves.
    pinned: bool,
}
fn phases(frame: &FrameTimes) -> [(&'static str, Duration, Color); 4] {
    [
        ("Evaluation", frame.evaluation, rgb8(0x33, 0x8c, 0xed)),
        ("Layout", frame.layout, rgb8(0xe7, 0x66, 0x24)),
        ("Preparation", frame.preparation, rgb8(0x00, 0xa8, 0x88)),
        ("Painting", frame.painting, rgb8(0xd2, 0x8e, 0x05)),
    ]
}
fn milliseconds(time: Duration) -> String {
    format!("{:.1} ms", time.as_secs_f64() * 1000.)
}
/// Width of a frame when the graph is this wide.
fn pitch(width: f32) -> f32 {
    (width / INSPECTED_FRAMES as f32).floor().max(FRAME)
}
/// The time at the top of the graph. A frame that takes the whole interval fills a
/// quarter to half of it. A slower one, such as the first, only fills the graph, to keep
/// the others visible.
fn top(frames: &[FrameTimes], interval: Duration) -> Duration {
    let slowest = frames.iter().map(FrameTimes::total).max();
    let top = slowest.unwrap_or_default();
    top.clamp(interval * 2, interval * 4)
}
/// Heights of the phases of a frame in a graph that is `height` high for the time `top`.
/// A longer frame fills the graph with its phases in proportion.
#[cfg_attr(not(feature = "rendering"), allow(dead_code))]
fn bar(frame: &FrameTimes, height: f32, top: Duration) -> [f32; 4] {
    let scale = height / top.max(frame.total()).as_secs_f32();
    phases(frame).map(|(_, time, _)| time.as_secs_f32() * scale)
}
impl Panel {
    fn frames(&self) -> &[FrameTimes] {
        match &self.held {
            Some(held) => &held.frames,
            None => &self.inspection.frames,
        }
    }
    /// The frames that the graph has space for.
    fn visible(&self) -> std::ops::Range<usize> {
        let area = self.shown.panel_area(self.inspection.viewport);
        let side = if area.width >= WIDE { SIDE } else { 0. };
        let width = (area.width - side - 2. * SPACE - 1.).max(0.);
        let frames = self.frames().len();
        frames.saturating_sub((width / pitch(width)) as usize)..frames
    }
    fn hold(&mut self, index: usize, pin: bool) {
        let frames = match self.held.take() {
            Some(held) if held.pinned && !pin => {
                self.held = Some(held);
                return;
            }
            Some(held) => held.frames,
            None => self.inspection.frames.clone(),
        };
        let index = index.min(frames.len().saturating_sub(1));
        self.held = (!frames.is_empty()).then_some(Held {
            frames,
            index,
            pinned: pin,
        });
    }
    /// The frame at a position in the graph. The newest is at the right edge.
    fn frame_at(&self, x: f32, width: f32) -> Option<usize> {
        let back = ((width - x) / pitch(width)).max(0.) as usize;
        self.frames().len().checked_sub(back + 1)
    }
    fn graph(&self, cx: &ViewContext<'_, Self>) -> Element {
        let interval = self.inspection.display_interval;
        let budget = interval.as_secs_f32() / top(self.frames(), interval).as_secs_f32();
        let line = HEIGHT * (1. - budget);
        let point = |this: &mut Self, event: &PointerInput, pin| {
            if let Some(index) = this.frame_at(event.local_position[0], event.bounds.width) {
                this.hold(index, pin);
            }
        };
        let graph = custom(Graph {
            frames: self.frames().to_vec(),
            interval,
            described: self.described(),
        })
        .key("graph")
        .fill_width()
        .height(HEIGHT)
        .background(ThemeColor::Input)
        .focusable(true)
        .theme(ring_inside(cx))
        .accessibility_label("Frame times")
        .on_pointer_move(cx.listener(move |this, event: &PointerInput, _| {
            point(this, event, false);
        }))
        .on_pointer_down(cx.listener(move |this, event: &PointerInput, _| {
            event.focus();
            let pinned = this.held.as_ref().is_some_and(|held| held.pinned);
            if pinned {
                this.held = None;
            }
            point(this, event, !pinned);
        }))
        .on_hover(cx.listener(|this, event: &HoverEvent, _| {
            if !event.hovered && this.held.as_ref().is_some_and(|held| !held.pinned) {
                this.held = None;
            }
        }))
        .on_key_down(cx.listener(|this, input: &KeyInput, _| {
            let visible = this.visible();
            let last = visible.end.saturating_sub(1);
            let from = this.held.as_ref().map_or(last + 1, |held| held.index);
            let to = match input.event.key {
                _ if input.event.modifiers != Modifiers::default() => return,
                KeyboardKey::ArrowLeft => from.saturating_sub(1).max(visible.start),
                KeyboardKey::ArrowRight => from + 1,
                KeyboardKey::Home => visible.start,
                KeyboardKey::End => last,
                _ => return,
            };
            input.prevent_default();
            this.hold(to, true);
        }));
        stack().fill_width().child(graph).child(
            // The budget line of the graph.
            muted(milliseconds(interval))
                .key("budget")
                .text_role(TextRole::Caption)
                .absolute()
                .left(4.)
                .top(line - 16.),
        )
    }
    /// The held frame, or the slowest.
    fn described(&self) -> Option<usize> {
        let frames = self.frames();
        let slowest = || self.visible().max_by_key(|index| frames[*index].total());
        self.held.as_ref().map(|held| held.index).or_else(slowest)
    }
    fn frame(&self) -> Element {
        let frames = self.frames();
        let Some(index) = self.described() else {
            return empty("No frames yet");
        };
        let frame = &frames[index];
        let position = match (&self.held, frames.len() - 1 - index) {
            (None, _) => "slowest frame".into(),
            (_, 0) => "last frame".into(),
            (_, 1) => "1 frame before the last".into(),
            (_, back) => format!("{back} frames before the last"),
        };
        let head = row()
            .gap(SPACE)
            .align_items(AlignItems::CENTER)
            .child(heading(milliseconds(frame.total())))
            .child(muted(position));
        let head = match frame.dropped {
            0 => head,
            dropped => head
                .child(column().flex_grow(1.))
                .child(label(format!("{dropped} dropped")).color(ThemeColor::Danger)),
        };
        let longest = phases(frame).into_iter().map(|(_, time, _)| time).max();
        let longest = longest.unwrap_or_default().max(Duration::from_micros(1));
        let phase = |(name, time, color): (&'static str, Duration, Color)| {
            let part = time.as_secs_f32() / longest.as_secs_f32();
            let value = label(milliseconds(time));
            // The phase to look at.
            let value = match time == longest {
                true => value.font_weight(crate::FontWeight::SEMIBOLD),
                false => value.color(ThemeColor::TextMuted),
            };
            row()
                .key(name)
                .gap(6.)
                .align_items(AlignItems::CENTER)
                .child(dot(color))
                .child(label(name).width(76.))
                .child(
                    column().flex_grow(1.).child(
                        column()
                            .height(8.)
                            .width_percent(part)
                            .radius(2.)
                            .background(color),
                    ),
                )
                .child(
                    row()
                        .width(56.)
                        .justify_content(taffy::JustifyContent::END)
                        .child(value),
                )
        };
        column()
            .key("frame")
            .gap(3.)
            .child(head)
            .children(phases(frame).map(phase))
            .child(muted(match frame.evaluations {
                1 => "1 view evaluated".into(),
                views => format!("{views} views evaluated"),
            }))
    }
    pub(super) fn frame_times(&self, cx: &ViewContext<'_, Self>, wide: bool) -> Element {
        let frames = &self.frames()[self.visible()];
        let dropped: u32 = frames.iter().map(|frame| frame.dropped).sum();
        let count = format!("{} frames, {dropped} dropped", frames.len());
        let graph = column()
            .flex_shrink(0.)
            .padding(SPACE)
            .gap(4.)
            .child(self.graph(cx))
            .child(muted(count));
        let frame = self.frame().flex_shrink(0.).padding(SPACE);
        let containers = (!self.containers.is_empty()).then(|| {
            column()
                .key("containers")
                .flex_grow(1.)
                .flex_basis(0.)
                .min_height(0.)
                .border_top(1.)
                .border_color(ThemeColor::Divider)
                .child(
                    heading("Containers and parts")
                        .padding(SPACE)
                        .flex_shrink(0.),
                )
                .child(
                    column()
                        .flex_grow(1.)
                        .flex_basis(0.)
                        .min_height(0.)
                        .child(self.container_list(cx)),
                )
        });
        if wide {
            let main = column().child(graph).children(containers);
            return Self::split(main, Some(frame), wide);
        }
        column()
            .fill_width()
            .fill_height()
            .child(graph)
            .child(frame)
            .children(containers)
    }
}
/// Stacked phase times of the last frames, the newest at the right, with a line at the
/// display interval.
#[derive(PartialEq)]
#[cfg_attr(not(feature = "rendering"), allow(dead_code))]
struct Graph {
    frames: Vec<FrameTimes>,
    interval: Duration,
    /// The frame whose phases are listed.
    described: Option<usize>,
}
impl CustomElement for Graph {
    type State = ();
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        (): &(),
        element: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError> {
        use rxui_draw::{Rect, ShapeDraw};
        let b = element.content_bounds;
        let top = top(&self.frames, self.interval);
        let pitch = pitch(b.width);
        let (right, bottom) = (b.x + b.width, b.y + b.height);
        let mut shapes = Vec::new();
        for (back, frame) in self.frames.iter().rev().enumerate() {
            let x = right - (back + 1) as f32 * pitch;
            if x < b.x {
                break;
            }
            let described = self.described == Some(self.frames.len() - 1 - back);
            if described {
                shapes.push(ShapeDraw::rect(
                    Rect::new(x, b.y, pitch, b.height),
                    [1., 1., 1., 0.2],
                ));
            }
            let mut y = bottom;
            let heights = bar(frame, b.height, top);
            for ((_, _, color), height) in phases(frame).into_iter().zip(heights) {
                y -= height;
                // Below a fraction of a pixel nothing would show.
                if height > 0.1 {
                    shapes.push(ShapeDraw::rect(Rect::new(x, y, pitch - 1., height), color));
                }
            }
            if frame.dropped > 0 {
                let mark = Rect::new(x - 1., b.y, pitch + 1., 4.);
                shapes.push(ShapeDraw::rect(
                    mark,
                    marks::color(&LayoutProblem::CutOff([0.; 2])),
                ));
            }
        }
        let y = bottom - self.interval.as_secs_f32() / top.as_secs_f32() * b.height;
        shapes.push(ShapeDraw::rect(
            Rect::new(b.x, y, b.width, 1.),
            [1., 1., 1., 0.4],
        ));
        paint.draw_shapes(&shapes)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_taller_than_the_graph_keeps_the_proportions_of_its_phases() {
        let ms = Duration::from_millis;
        let mut frame = FrameTimes {
            evaluation: ms(10),
            layout: ms(20),
            preparation: ms(97),
            painting: ms(3),
            ..FrameTimes::default()
        };
        let bar = |frame: &FrameTimes, height, top| bar(frame, height, top).map(f32::round);
        assert_eq!(bar(&frame, 130., ms(65)), [10., 20., 97., 3.]);
        frame.preparation = ms(7);
        assert_eq!(bar(&frame, 100., ms(50)), [20., 40., 14., 6.]);
    }
}
