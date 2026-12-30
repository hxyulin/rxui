//! Two panes with a bar between them, or a divider for a custom layout.
use crate::{
    Align, Binding, Content, Control, Cursor, Cx, Element, Key, KeyCode, Listener, Listens,
    PointerButton, Role, Text, Ui, Value, theme,
};
use std::{cell::Cell, rc::Rc};

/// Where the bar of a split is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitPosition {
    /// The part of the first pane, from 0 to 1.
    Fraction(f32),
    /// The width of the first pane, or its height in a [`split_column`].
    Pixels(f32),
}
const BAR: f32 = 8.;
/// How far an arrow key moves the bar.
const KEY_STEP: f32 = 16.;

/// Two panes with a bar between them, from [`split_row`] or [`split_column`].
pub struct Split {
    position: Binding<SplitPosition>,
    min: [f32; 2],
    reset: Option<SplitPosition>,
    label: Option<Text>,
    commit: Option<Listener<SplitPosition>>,
    panes: [Content; 2],
    /// 0 for panes side by side, and 1 for panes below each other.
    axis: usize,
}
/// Two panes side by side. The user moves the bar between them with the pointer or the arrow keys,
/// and Escape during a drag brings it back.
///
/// It fills its room. The panes come from [`Ui::content`]:
///
/// ```
/// # use rxui::{Ui, Value, View, controls::{SplitPosition, split_row}};
/// # struct Editor { sidebar: Value<SplitPosition> }
/// # impl View for Editor {
/// #     fn build(&self, ui: &mut Ui<'_, Self>) {
/// let files = ui.content(|_, ui| { ui.label("files"); });
/// let text = ui.content(|_, ui| { ui.label("text"); });
/// ui.add(split_row(&self.sidebar, files, text).min(120., 240.));
/// #     }
/// # }
/// ```
pub fn split_row(
    position: impl Into<Binding<SplitPosition>>,
    first: Content,
    second: Content,
) -> Split {
    Split {
        position: position.into(),
        min: [40.; 2],
        reset: None,
        label: None,
        commit: None,
        panes: [first, second],
        axis: 0,
    }
}
/// Two panes below each other, see [`split_row`].
pub fn split_column(
    position: impl Into<Binding<SplitPosition>>,
    first: Content,
    second: Content,
) -> Split {
    Split {
        axis: 1,
        ..split_row(position, first, second)
    }
}
impl Split {
    /// The least size of each pane, 40 by default. If there is no room for both, the first one wins.
    pub fn min(mut self, first: f32, second: f32) -> Self {
        self.min = [first, second];
        self
    }
    /// Propose this position on double-click or Enter. The minimum sizes still
    /// apply when laying out the panes. By default neither gesture resets them.
    pub fn reset_to(mut self, position: SplitPosition) -> Self {
        self.reset = Some(position);
        self
    }
    /// The name of the bar for assistive technology.
    pub fn label(mut self, text: impl Into<Text>) -> Self {
        self.label = Some(text.into());
        self
    }
    /// Gets each position of a drag instead of the value, and can refuse it.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, SplitPosition, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.position = self.position.on_propose(ui, f);
        self
    }
    /// Runs once at the end of a drag, and after a key.
    pub fn on_commit<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, SplitPosition, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.commit = Some(ui.listener(f));
        self
    }
    fn first(&self, room: f32) -> f32 {
        let wanted = match self.position.get() {
            SplitPosition::Fraction(f) => room * f,
            SplitPosition::Pixels(p) => p,
        };
        wanted.min(room - self.min[1]).max(self.min[0]).round()
    }
    fn move_to(&self, first: f32, room: f32) {
        let first = first.min(room - self.min[1]).max(self.min[0]);
        self.position.propose(match self.position.get() {
            SplitPosition::Fraction(_) => SplitPosition::Fraction(first / room.max(1.)),
            SplitPosition::Pixels(_) => SplitPosition::Pixels(first),
        });
    }
    fn commit(&self) {
        if let Some(commit) = &self.commit {
            self.position.commit(commit);
        }
    }
}
struct Scope {
    set: Split,
    /// The position when the bar was pressed, and the size of the first pane then.
    held: Value<Option<(SplitPosition, f32)>>,
}
impl<V: 'static> Control<V> for Split {
    fn show(self, ui: &mut Ui<'_, V>) {
        let held = ui.keep("held", Value::default);
        ui.control(Scope { set: self, held }, |_, ui| {
            ui.sized(|this, size, ui| {
                let is_row = this.set.axis == 0;
                let room = (size[this.set.axis] - BAR).max(0.);
                let container = match is_row {
                    true => ui.row(),
                    false => ui.column(),
                };
                container.fill().clip().show(|ui| {
                    let first = ui.stack().clip();
                    let first = match is_row {
                        true => first
                            .bind_width(move |this| this.set.first(room))
                            .fill_height(),
                        false => first
                            .bind_height(move |this| this.set.first(room))
                            .fill_width(),
                    };
                    first.show(|ui| ui.insert(&this.set.panes[0]));
                    bar(ui, &this.set, room);
                    ui.stack()
                        .fill()
                        .clip()
                        .show(|ui| ui.insert(&this.set.panes[1]));
                });
            });
        });
    }
}
fn bar(ui: &mut Ui<'_, Scope>, set: &Split, room: f32) {
    let axis = set.axis;
    let gesture = ui.keep("gesture", Gesture::default);
    let mut bar = ui.stack().key("bar");
    if let Some(label) = &set.label {
        bar = bar.accessibility_label(label);
    }
    gestures(
        bar,
        axis,
        gesture,
        set.reset.is_some(),
        move |this, event, _| match event {
            SplitEvent::Begin => this
                .held
                .set(Some((this.set.position.get(), this.set.first(room)))),
            SplitEvent::Drag(by) => {
                if let Some((_, first)) = this.held.get() {
                    this.set.move_to(first + by, room);
                }
            }
            SplitEvent::End => {
                if let Some((before, _)) = this.held.take()
                    && before != this.set.position.get()
                {
                    this.set.commit();
                }
            }
            SplitEvent::Cancel => {
                if let Some((before, _)) = this.held.take() {
                    this.set.position.propose(before);
                }
            }
            SplitEvent::Nudge(by) => {
                this.set.move_to(this.set.first(room) + by, room);
                this.set.commit();
            }
            SplitEvent::Reset => {
                if let Some(reset) = this.set.reset {
                    this.set.position.propose(reset);
                    this.set.commit();
                }
            }
        },
    )
    .hover_background(theme::ACCENT_SUBTLE)
    .bind_accessibility_number(
        move |this| this.set.first(room),
        [set.min[0], (room - set.min[1]).max(set.min[0])],
        KEY_STEP,
    )
    .on_accessibility_change(move |this, first, _| {
        this.set.move_to(first, room);
        this.set.commit();
    })
    .show(|ui| {
        let line = ui
            .block()
            .bind_background(|this| match this.held.get().is_some() {
                true => theme::ACCENT,
                false => theme::DIVIDER,
            });
        match axis {
            0 => line
                .width(1.)
                .fill_height()
                .align_self(Align::Center, Align::Start),
            _ => line
                .height(1.)
                .fill_width()
                .align_self(Align::Start, Align::Center),
        };
    });
}

/// Which neighbours a [`splitter`] separates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAxis {
    /// A horizontal bar between rows moves up and down.
    Rows,
    /// A vertical bar between columns moves left and right.
    Columns,
}

/// One step of a resize in a custom layout. Distances are logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitEvent {
    /// Save the current sizes at the start of a pointer drag.
    Begin,
    /// Total movement since [`Self::Begin`], positive towards the right or bottom.
    Drag(f32),
    /// An arrow key moved the bar by this much. Repeats are incremental.
    Nudge(f32),
    /// Finish a drag or a sequence of arrow keys. Record one undo step here.
    End,
    /// Escape or a cancelled pointer. Restore the original sizes.
    Cancel,
    /// Double-click or Enter. Choose the default sizes for the layout.
    Reset,
}

/// A focusable bar between neighbours in a row, column or scrolling stack.
/// The application owns the sizes and decides which neighbours can move.
/// Use [`Ui::add_keyed`] for multiple bars in a loop. Give each a descriptive
/// accessibility label. The default thickness is eight logical pixels.
///
/// ```
/// # use rxui::{Ui, View, controls::{splitter, SplitAxis, SplitEvent}};
/// # struct Stack { heights: [f32; 3], before: Option<[f32; 3]> }
/// # impl View for Stack {
/// # fn build(&self, ui: &mut Ui<'_, Self>) {
/// ui.scroll().fill().show(|ui| {
///     ui.column().fill_width().show(|ui| {
///         for i in 0..3 {
///             ui.label(format!("Plot {i}")).bind_height(move |s| s.heights[i]);
///             if i == 2 { break; }
///             ui.add_keyed(i, splitter(SplitAxis::Rows, move |s: &mut Self, event, cx| {
///                 match event {
///                     SplitEvent::Begin => s.before = Some(s.heights),
///                     SplitEvent::Drag(d) => {
///                         if let Some(old) = s.before { s.heights[i] = (old[i] + d).max(40.); }
///                     }
///                     SplitEvent::Nudge(d) => {
///                         s.before.get_or_insert(s.heights);
///                         s.heights[i] = (s.heights[i] + d).max(40.);
///                     }
///                     SplitEvent::Cancel => {
///                         if let Some(old) = s.before.take() { s.heights = old; }
///                     }
///                     SplitEvent::End => s.before = None,
///                     SplitEvent::Reset => s.heights[i] = 120.,
///                 }
///                 cx.notify();
///             })).accessibility_label(format!("Height of plot {i}"));
///         }
///     });
/// });
/// # }}
/// ```
pub fn splitter<V: 'static>(
    axis: SplitAxis,
    on_resize: impl Fn(&mut V, SplitEvent, &mut Cx<'_, V>) + 'static,
) -> impl Control<V> {
    Divider(axis, on_resize)
}

struct Divider<F>(SplitAxis, F);

impl<V: 'static, F: Fn(&mut V, SplitEvent, &mut Cx<'_, V>) + 'static> Control<V> for Divider<F> {
    fn show(self, ui: &mut Ui<'_, V>) {
        let gesture = ui.keep("gesture", Gesture::default);
        let resize = Rc::new(self.1);
        let axis = usize::from(self.0 == SplitAxis::Rows);
        gestures(ui.block(), axis, gesture, true, move |v, event, cx| {
            resize(v, event, cx)
        })
        .hover_background(theme::ACCENT_SUBTLE);
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Idle,
    Pointer,
    Key(KeyCode),
}
type Gesture = Rc<Cell<Phase>>;

fn gestures<'a, 'u, V: 'static, K: crate::kinds::Placed>(
    bar: Element<'a, Ui<'u, V>, K>,
    axis: usize,
    phase: Gesture,
    can_reset: bool,
    send: impl Fn(&mut V, SplitEvent, &mut Cx<'_, V>) + Clone + 'static,
) -> Element<'a, Ui<'u, V>, K> {
    let (bar, less, more) = match axis {
        0 => (
            bar.width(BAR).fill_height().cursor(Cursor::ColumnResize),
            (Key::Left, KeyCode::Left),
            (Key::Right, KeyCode::Right),
        ),
        _ => (
            bar.height(BAR).fill_width().cursor(Cursor::RowResize),
            (Key::Up, KeyCode::Up),
            (Key::Down, KeyCode::Down),
        ),
    };
    let handler = || (phase.clone(), send.clone());
    let (down, start) = handler();
    let (moving, drag) = handler();
    let (up, finish) = handler();
    let (keys, key) = handler();
    let (raw, release) = handler();
    let reset = send.clone();
    let bar = bar
        .focusable(true)
        .accessibility_role(Role::Splitter)
        .on_pointer_down(move |v, e, cx| {
            if e.button == Some(PointerButton::Primary) {
                cx.capture_pointer();
                if matches!(down.replace(Phase::Pointer), Phase::Key(_)) {
                    start(v, SplitEvent::End, cx);
                }
                start(v, SplitEvent::Begin, cx);
            }
        })
        .on_pointer_move(move |v, e, cx| {
            if moving.get() == Phase::Pointer
                && let Some(d) = e.drag
            {
                drag(v, SplitEvent::Drag(d[axis]), cx);
            }
        })
        .on_pointer_up(move |v, e, cx| {
            if e.button == Some(PointerButton::Primary) && up.get() == Phase::Pointer {
                up.set(Phase::Idle);
                finish(
                    v,
                    if e.is_cancelled {
                        SplitEvent::Cancel
                    } else {
                        SplitEvent::End
                    },
                    cx,
                );
            }
        })
        .on_key(move |v, e, cx| {
            let event = match e.key {
                Key::Escape if keys.get() != Phase::Idle => {
                    keys.set(Phase::Idle);
                    SplitEvent::Cancel
                }
                _ if keys.get() == Phase::Pointer => return,
                Key::Enter if can_reset => {
                    if keys.take() != Phase::Idle {
                        key(v, SplitEvent::End, cx);
                    }
                    SplitEvent::Reset
                }
                k if k == less.0 || k == more.0 => {
                    let (code, by) = if k == less.0 {
                        (less.1, -KEY_STEP)
                    } else {
                        (more.1, KEY_STEP)
                    };
                    keys.set(Phase::Key(code));
                    SplitEvent::Nudge(by)
                }
                _ => return,
            };
            cx.prevent_default();
            key(v, event, cx);
        })
        .on_raw_key(move |v, e, cx| {
            if !e.is_pressed && raw.get() == Phase::Key(e.code) {
                raw.set(Phase::Idle);
                release(v, SplitEvent::End, cx);
            }
        })
        .on_focus(move |v, focused, cx| {
            if !focused && phase.take() != Phase::Idle {
                send(v, SplitEvent::End, cx);
            }
        });
    if can_reset {
        bar.on_double_click(move |v, cx| reset(v, SplitEvent::Reset, cx))
    } else {
        bar
    }
}
