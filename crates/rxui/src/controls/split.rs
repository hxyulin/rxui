//! Two panes with a bar between them.
use crate::{
    Align, Binding, Content, Control, Cursor, Cx, Key, Listener, Listens, PointerButton, Role,
    Text, Ui, Value, theme,
};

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
    let [less, more] = match axis {
        0 => [Key::Left, Key::Right],
        _ => [Key::Up, Key::Down],
    };
    let mut bar = ui.stack().key("bar");
    bar = match axis {
        0 => bar.width(BAR).fill_height().cursor(Cursor::ColumnResize),
        _ => bar.height(BAR).fill_width().cursor(Cursor::RowResize),
    };
    if let Some(label) = &set.label {
        bar = bar.accessibility_label(label);
    }
    bar.focusable(true)
        .hover_background(theme::ACCENT_SUBTLE)
        .accessibility_role(Role::Splitter)
        .bind_accessibility_number(
            move |this| this.set.first(room),
            [set.min[0], (room - set.min[1]).max(set.min[0])],
            KEY_STEP,
        )
        .on_accessibility_change(move |this, first, _| {
            this.set.move_to(first, room);
            this.set.commit();
        })
        .on_pointer_down(move |this, e, cx| {
            if e.button == Some(PointerButton::Primary) {
                let at = (this.set.position.get(), this.set.first(room));
                this.held.set(Some(at));
                cx.capture_pointer();
            }
        })
        .on_pointer_move(move |this, e, _| {
            if let (Some((_, first)), Some(drag)) = (this.held.get(), e.drag) {
                this.set.move_to(first + drag[axis], room);
            }
        })
        .on_pointer_up(|this, e, _| {
            if e.button == Some(PointerButton::Primary)
                && let Some((before, _)) = this.held.take()
            {
                if e.is_cancelled {
                    this.set.position.propose(before);
                } else {
                    this.set.commit();
                }
            }
        })
        .on_key(move |this, e, cx| {
            match (e.key, this.held.get()) {
                (Key::Escape, Some((before, _))) => {
                    this.held.set(None);
                    this.set.position.propose(before);
                }
                (key, None) if key == less || key == more => {
                    let by = if key == less { -KEY_STEP } else { KEY_STEP };
                    this.set.move_to(this.set.first(room) + by, room);
                    this.set.commit();
                }
                _ => return,
            }
            cx.prevent_default();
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
