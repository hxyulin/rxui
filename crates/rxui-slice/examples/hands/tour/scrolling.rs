//! A touchpad above a long list, and above an area with both axes that contains another list.
use super::{Check, Checks};
use rxui_slice::{
    Canvas, Entity, ListValue, ScrollAxes, ScrollHandle, Ui, Value, View, derive, theme,
};
use std::{
    collections::BTreeMap,
    fmt::Write as _,
    time::{Duration, Instant},
};

/// Without a step for this long, a new gesture begins.
const PAUSE: Duration = Duration::from_millis(200);
/// So many steps in one gesture are no accident.
const ENOUGH: usize = 4;
/// Of the large area.
const SHEET: [f32; 2] = [1500., 1300.];

/// What the system tells about a step. [`rxui_slice::WheelEvent`] does not have it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    not(all(target_os = "macos", feature = "window")),
    allow(dead_code, reason = "only macOS tells the phases")
)]
pub enum Phase {
    /// The wheel of a mouse has no phases.
    None,
    Began,
    Changed,
    Ended,
    Momentum,
    MomentumEnded,
}
impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::None => "no phase",
            Self::Began => "began",
            Self::Changed => "changed",
            Self::Ended => "ended",
            Self::Momentum => "momentum",
            Self::MomentumEnded => "momentum ended",
        }
    }
}
/// The phase of the event that the listener handles now.
#[cfg(all(target_os = "macos", feature = "window"))]
fn phase() -> Phase {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEventPhase, NSEventType};
    let event = MainThreadMarker::new()
        .and_then(|thread| NSApplication::sharedApplication(thread).currentEvent())
        .filter(|event| event.r#type() == NSEventType::ScrollWheel);
    let Some(event) = event else {
        return Phase::None;
    };
    let (fingers, momentum) = (event.phase(), event.momentumPhase());
    let ends = NSEventPhase::Ended | NSEventPhase::Cancelled;
    match () {
        () if momentum.intersects(ends) => Phase::MomentumEnded,
        () if !momentum.is_empty() => Phase::Momentum,
        () if fingers.intersects(ends) => Phase::Ended,
        () if fingers.intersects(NSEventPhase::Began | NSEventPhase::MayBegin) => Phase::Began,
        () if !fingers.is_empty() => Phase::Changed,
        () => Phase::None,
    }
}
#[cfg(not(all(target_os = "macos", feature = "window")))]
fn phase() -> Phase {
    Phase::None
}

struct Gesture {
    /// Offsets at its start.
    sheet: [f64; 2],
    small: f64,
    /// The small list was not below the pointer at the start.
    began_beside: bool,
    /// Steps while the small list was below the pointer.
    above_small: usize,
    /// Steps while the small list stood at its end.
    at_end: usize,
}
pub struct Scrolling {
    rows: ListValue<usize>,
    few: ListValue<usize>,
    list: ScrollHandle,
    sheet: ScrollHandle,
    small: ScrollHandle,
    phases: Value<BTreeMap<Phase, usize>>,
    gesture: Option<Gesture>,
    last: Option<Instant>,
    momentum: Check,
    both: Check,
    stays: Check,
    crosses: Check,
    thumb: Check,
    bars: Check,
}
impl Scrolling {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let page = Self {
            rows: ListValue::from_iter(1..=100_000),
            few: ListValue::from_iter(1..=30),
            list: ScrollHandle::new(),
            sheet: ScrollHandle::new(),
            small: ScrollHandle::new(),
            phases: Value::default(),
            gesture: None,
            last: None,
            momentum: checks.seen(
                "momentum",
                "Flick the long list with the touchpad. It goes on by itself, smoothly.",
            ),
            both: checks.seen(
                "both",
                "Scroll the large area sideways, down and diagonally.",
            ),
            stays: checks.seen(
                "stays",
                "Scroll the small list to its end and go on without lifting your fingers. The large area does not move.",
            ),
            crosses: checks.seen(
                "crosses",
                "Put the pointer above the small list and scroll down. The small list passes below the pointer, and does not scroll by itself.",
            ),
            thumb: checks.seen("thumb", "Drag the thumb of a scroll bar."),
            bars: checks.judged(
                "bars",
                "The bars appear while you scroll and go away a second later.",
            ),
        };
        let at = derive({
            let (list, sheet) = (page.list.clone(), page.sheet.clone());
            move || (list.offset(), sheet.offset())
        });
        let page = Entity::new(page);
        page.update(|_, cx| {
            cx.on_change(&at, |this: &mut Self, _, _| {
                // The wheel did not do it.
                if this.last.is_none_or(|last| last.elapsed() > PAUSE * 2) {
                    this.thumb.see("moved without the touchpad");
                }
            });
        });
        page
    }
    pub fn checks(&self) -> Vec<Check> {
        [
            &self.momentum,
            &self.both,
            &self.stays,
            &self.crosses,
            &self.thumb,
            &self.bars,
        ]
        .map(Check::clone)
        .to_vec()
    }
    /// How often each phase came.
    pub fn phases(&self) -> String {
        let mut text = String::new();
        for (phase, count) in self.phases.get() {
            let comma = if text.is_empty() { "" } else { ", " };
            write!(text, "{comma}{} {count}", phase.name()).expect("a String takes everything");
        }
        text
    }
    /// A step of the wheel, before anything moves.
    pub fn step(&mut self, phase: Phase, is_above_small: bool) {
        self.phases
            .update(|all| *all.entry(phase).or_default() += 1);
        if phase == Phase::Momentum {
            self.momentum.see("the system sent momentum");
        }
        let is_new = phase == Phase::Began || self.last.is_none_or(|last| last.elapsed() > PAUSE);
        self.last = Some(Instant::now());
        let (sheet, small) = (self.sheet.offset(), self.small.offset()[1]);
        if sheet.iter().all(|by| *by > 40.) {
            self.both.see("moved along both axes");
        }
        let gesture = match &mut self.gesture {
            Some(gesture) if !is_new => gesture,
            gesture => gesture.insert(Gesture {
                sheet,
                small,
                began_beside: !is_above_small,
                above_small: 0,
                at_end: 0,
            }),
        };
        let has_moved = [gesture.sheet != sheet, gesture.small != small];
        gesture.above_small += usize::from(is_above_small);
        match has_moved {
            // Both moved in one gesture.
            [true, true] if gesture.at_end > 0 => {
                self.stays.see_wrong("the large area moved too");
            }
            [true, true] if gesture.began_beside => {
                self.crosses.see_wrong("the small list scrolled too")
            }
            [true, false] if gesture.began_beside && gesture.above_small > ENOUGH => {
                self.crosses.see("the small list stayed where it was");
            }
            [false, true] if self.small.is_at_end() => {
                gesture.at_end += 1;
                if gesture.at_end > ENOUGH {
                    self.stays.see("the large area stayed where it was");
                }
            }
            _ => {}
        }
    }
}
fn grid(c: &mut Canvas) {
    let size = [150., 65.];
    for column in 0..(SHEET[0] / size[0]) as u32 {
        for row in 0..(SHEET[1] / size[1]) as u32 {
            let at = [column as f32 * size[0], row as f32 * size[1]];
            if (column + row) % 2 == 0 {
                c.fill_rect([at[0], at[1], size[0], size[1]], 0., theme::ROW_HOVER);
            }
        }
    }
}
impl View for Scrolling {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().gap(10.).show(|ui| {
            ui.row().fill_width().fill_height().gap(16.).show(|ui| {
                ui.list(&self.rows, theme::ROW_HEIGHT, |ui| {
                    ui.row()
                        .fill_width()
                        .padding_x(8.)
                        .padding_y(3.)
                        .show(|ui| {
                            ui.text(|_, row, out| write!(out, "Row {}", **row));
                        });
                })
                .scroll_handle(&self.list)
                .key("list")
                .accessibility_label("Long list")
                .width(170.)
                .fill_height()
                .on_wheel(|this, _, _| this.step(phase(), false));
                ui.scroll()
                    .axes(ScrollAxes::Both)
                    .scroll_handle(&self.sheet)
                    .key("sheet")
                    .fill_width()
                    .fill_height()
                    .border(1.)
                    .border_color(theme::DIVIDER)
                    .on_wheel(|this, _, _| this.step(phase(), false))
                    .show(|ui| {
                        ui.stack().width(SHEET[0]).height(SHEET[1]).show(|ui| {
                            ui.canvas(|_, c| grid(c)).fill_width().fill_height();
                            ui.list(&self.few, theme::ROW_HEIGHT, |ui| {
                                ui.row()
                                    .fill_width()
                                    .padding_x(8.)
                                    .padding_y(3.)
                                    .show(|ui| {
                                        ui.text(|_, row, out| write!(out, "Small {}", **row));
                                    });
                            })
                            .scroll_handle(&self.small)
                            .key("small")
                            .accessibility_label("Small list")
                            .offset([110., 130.])
                            .width(190.)
                            .height(200.)
                            .background(theme::RAISED)
                            .border(1.)
                            .border_color(theme::BORDER)
                            .on_wheel(|this, _, cx| {
                                this.step(phase(), true);
                                // The large area around it counts each step once.
                                cx.stop_propagation();
                            });
                        });
                    });
            });
            ui.text(|this, out| out.push(&this.phases()))
                .font_size(theme::CAPTION)
                .color(theme::TEXT_MUTED);
        });
    }
}
