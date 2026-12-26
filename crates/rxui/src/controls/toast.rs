//! Short messages in a corner of the window that go away by themselves.
use super::callout::Tone;
use crate::{
    Align, Control, Cx, Icon, ListValue, Listener, Listens, Live, Pose, Role, Row, RowId,
    StandardText, Task, Ui, Value, theme,
};
use std::{cell::Cell, rc::Rc, time::Duration};

/// How long a toast shows without [`Toast::timeout`].
const SHOWN: Duration = Duration::from_secs(5);

/// A short message for [`toasts`].
#[derive(Clone, Debug)]
#[must_use = "add it to the list that `toasts` shows"]
pub struct Toast {
    tone: Tone,
    title: String,
    description: String,
    action: Option<(String, Listener<()>)>,
    timeout: Option<Duration>,
}
impl Toast {
    /// A toast that goes away after 5 seconds.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            tone: Tone::Neutral,
            title: title.into(),
            description: String::new(),
            action: None,
            timeout: Some(SHOWN),
        }
    }
    /// Shows an icon in the color of this.
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }
    /// A text below the title.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = text.into();
        self
    }
    /// A button, such as "Undo", which also closes the toast.
    pub fn action<L: Listens>(
        mut self,
        title: impl Into<String>,
        ui: &L,
        f: impl Fn(&mut L::View, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.action = Some((title.into(), ui.listener(move |view, (), cx| f(view, cx))));
        self
    }
    /// How long it shows. With `None`, it stays until the user closes it, for errors that somebody
    /// has to read.
    pub fn timeout(mut self, timeout: impl Into<Option<Duration>>) -> Self {
        self.timeout = timeout.into();
        self
    }
}

/// Short messages in a corner of the window, from [`toasts`].
pub struct Toasts {
    list: ListValue<Toast>,
    propose: Option<Listener<RowId>>,
}
/// Shows a list of messages at the bottom right, the last one closest to the corner. The application
/// adds them with [`ListValue::push`], and this takes them out after their time.
///
/// It can be anywhere in a view, and takes no room there. The messages are above everything in the
/// window, also above a dialog, as those of [`Ui::overlay`]. What is behind them gets the pointer,
/// except below a message. `ui.add(toasts(..)).align_self(Align::Center, Align::Start)` puts them at
/// the top.
///
/// The time stops while the pointer is on a message or the keyboard focus is in it, and starts
/// again after that. A screen reader reads each new message. Tab reaches its buttons after the other
/// elements of the window, but not while a dialog is open.
///
/// ```
/// use rxui::{ListValue, TestUi, Ui, View, controls::*};
///
/// struct Page {
///     messages: ListValue<Toast>,
/// }
/// impl View for Page {
///     fn build(&self, ui: &mut Ui<'_, Self>) {
///         ui.button("Save").on_click(|this, _| {
///             this.messages.push(Toast::new("Saved"));
///         });
///         ui.add(toasts(&self.messages));
///     }
/// }
/// let mut t = TestUi::new(Page { messages: ListValue::new() }, [600., 300.]);
/// t.click("Save");
/// assert!(t.has("Saved"));
/// t.advance(std::time::Duration::from_secs(6));
/// assert!(!t.has("Saved"));
/// ```
pub fn toasts(list: &ListValue<Toast>) -> Toasts {
    Toasts {
        list: list.clone(),
        propose: None,
    }
}
impl Toasts {
    /// Gets a message that should go, instead of taking it out of the list.
    pub fn on_propose<L: Listens>(
        mut self,
        ui: &L,
        f: impl Fn(&mut L::View, RowId, &mut Cx<'_, L::View>) + 'static,
    ) -> Self {
        self.propose = Some(ui.listener(f));
        self
    }
    fn close(&self, row: RowId) {
        match &self.propose {
            Some(propose) => propose.call(row),
            None => drop(self.list.remove(row)),
        }
    }
}
struct Scope {
    set: Rc<Toasts>,
    known: Value<Vec<RowId>>,
    /// The new messages, for a screen reader.
    said: Value<String>,
}
impl Scope {
    fn say(&mut self, now: &[Row<Toast>]) {
        let known = self.known.get();
        let new = now.iter().filter(|row| !known.contains(&Row::id(row)));
        let new = new.map(|toast| format!("{} {}", toast.title, toast.description));
        let mut text = new.collect::<Vec<_>>().join(" ").trim_end().to_owned();
        self.known.set(now.iter().map(Row::id).collect());
        if text.is_empty() {
            return;
        }
        // The same message again is a change too.
        if self.said.with(|said| *said == text) {
            text.push(' ');
        }
        self.said.set(text);
    }
}
impl<V: 'static> Control<V> for Toasts {
    fn show(self, ui: &mut Ui<'_, V>) {
        let scope = Scope {
            set: Rc::new(self),
            known: ui.keep("known", Value::default),
            said: ui.keep("said", Value::default),
        };
        ui.control(scope, |_, ui| {
            ui.on_mount(|this, cx| {
                let list = this.set.list.clone();
                list.with(|now| this.say(now));
                cx.on_change(&list, |this, now, _| this.say(&now));
            });
            ui.overlay(|this, ui| {
                // A name and not a text, so that tests do not find each message twice.
                ui.block()
                    .width(1.)
                    .height(1.)
                    .accessibility_role(Role::Status)
                    .accessibility_label(&this.said)
                    .accessibility_live(Live::Polite);
                ui.each(&this.set.list, |ui| {
                    let away = Pose::FADED.with_offset([0., 8.]);
                    ui.column()
                        .fill_width()
                        .padding_top(8.)
                        .enter_from(away)
                        .exit_to(away)
                        .show(|ui| {
                            ui.add(|this, row| Card {
                                toasts: this.set.clone(),
                                toast: row.clone(),
                                state: CardState::default(),
                            });
                        });
                });
            })
            .align_self(Align::End, Align::End)
            .margin(16.)
            .fill_width()
            .max_width(360.);
        });
    }
}

/// What keeps a message, and the end of its time.
#[derive(Clone, Default)]
struct CardState {
    has_pointer: Rc<Cell<bool>>,
    has_focus: Rc<Cell<bool>>,
    wait: Rc<Cell<Option<Task>>>,
}
/// One message on the screen.
struct Card {
    toasts: Rc<Toasts>,
    toast: Row<Toast>,
    state: CardState,
}
impl Card {
    fn close(&self) {
        self.toasts.close(Row::id(&self.toast));
    }
    /// Starts the time, or stops it while something keeps the message.
    fn wait(&self, cx: &mut Cx<'_, Self>) {
        let is_kept = self.state.has_pointer.get() || self.state.has_focus.get();
        let time = self.toast.timeout.filter(|_| !is_kept);
        let wait = time.map(|time| cx.after(time, |this, _| this.close()));
        self.state.wait.set(wait);
    }
}
impl<V: 'static> Control<V> for Card {
    fn show(mut self, ui: &mut Ui<'_, V>) {
        self.state = ui.keep("state", CardState::default);
        ui.control(self, |this, ui| {
            ui.on_mount(|this, cx| this.wait(cx));
            let toast = &this.toast;
            ui.row()
                .fill_width()
                .padding(12.)
                .gap(8.)
                .raised()
                .accessibility_role(Role::Group)
                .accessibility_label(&toast.title)
                .on_hover(|this, inside, cx| {
                    this.state.has_pointer.set(inside);
                    this.wait(cx);
                })
                .on_focus(|this, inside, cx| {
                    this.state.has_focus.set(inside);
                    this.wait(cx);
                })
                .show(|ui| {
                    if toast.tone != Tone::Neutral {
                        ui.icon(toast.tone.icon()).color(toast.tone.color());
                    }
                    ui.column().fill_width().gap(4.).show(|ui| {
                        ui.label(&toast.title).font_weight(600).fill_width().wrap();
                        if !toast.description.is_empty() {
                            ui.label(&toast.description)
                                .color(theme::TEXT_MUTED)
                                .fill_width()
                                .wrap();
                        }
                        if let Some((title, _)) = &toast.action {
                            ui.button(title)
                                .margin_top(4.)
                                .align_self(Align::Start, Align::Start)
                                .on_click(|this, _| {
                                    if let Some((_, run)) = &this.toast.action {
                                        run.call(());
                                    }
                                    this.close();
                                });
                        }
                    });
                    ui.icon_button(Icon::X, StandardText::Dismiss)
                        .min_width(16.)
                        .height(16.)
                        .icon_size(12.)
                        .align_self(Align::Start, Align::Start)
                        .on_click(|this, _| this.close());
                });
        });
    }
}
