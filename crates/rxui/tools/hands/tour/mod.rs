//! One window with one step after the other.
mod check;
mod closing;
mod docking;
mod looks;
mod motion;
mod record;
mod scrolling;
#[cfg(test)]
mod tests;
mod voice;
#[cfg(windows)]
mod window;
mod writing;

pub use check::{Check, Checks};
pub use record::Record;
use rxui::{Align, Cx, Entity, Icon, TextRole, Ui, Value, View, theme};
use std::{fmt, rc::Rc, time::Instant};

/// A step of the tour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Scrolling,
    Docking,
    Writing,
    Closing,
    Looks,
    Motion,
    Voice,
    #[cfg(windows)]
    Window,
}
impl Step {
    pub const ALL: &[Self] = &[
        #[cfg(windows)]
        Self::Window,
        Self::Scrolling,
        Self::Docking,
        Self::Writing,
        Self::Closing,
        Self::Looks,
        Self::Motion,
        Self::Voice,
    ];
    /// Its name in the file and for `--steps`.
    fn name(self) -> &'static str {
        match self {
            Self::Scrolling => "scroll",
            Self::Docking => "dock",
            Self::Writing => "text",
            Self::Closing => "quit",
            Self::Looks => "look",
            Self::Motion => "motion",
            Self::Voice => "voice",
            #[cfg(windows)]
            Self::Window => "window",
        }
    }
    #[cfg_attr(test, allow(dead_code, reason = "only `main` reads options"))]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|step| step.name() == name)
    }
    fn title(self) -> &'static str {
        match self {
            Self::Scrolling => "Scrolling",
            Self::Docking => "Dragging",
            Self::Writing => "Text",
            Self::Closing => "Closing and menus",
            Self::Looks => "Colors and sizes",
            Self::Motion => "Movement",
            Self::Voice => here("VoiceOver", "Narrator"),
            #[cfg(windows)]
            Self::Window => "The window",
        }
    }
    fn page(self, checks: &Checks) -> Page {
        match self {
            Self::Scrolling => Page::Scrolling(scrolling::Scrolling::new(checks)),
            Self::Docking => Page::Docking(docking::Docking::new(checks)),
            Self::Writing => Page::Writing(writing::Writing::new(checks)),
            Self::Closing => Page::Closing(closing::Document::new(checks)),
            Self::Looks => Page::Looks(looks::Looks::new(checks)),
            Self::Motion => Page::Motion(motion::Motion::new(checks)),
            Self::Voice => Page::Voice(voice::Voice::new(checks)),
            #[cfg(windows)]
            Self::Window => Page::Window(window::Shape::new(checks)),
        }
    }
}
/// The content of a step. It ends with the step, so its state does not reach the next one.
#[derive(Clone, Debug, PartialEq)]
enum Page {
    Scrolling(Entity<scrolling::Scrolling>),
    Docking(Entity<docking::Docking>),
    Writing(Entity<writing::Writing>),
    Closing(Entity<closing::Document>),
    Looks(Entity<looks::Looks>),
    Motion(Entity<motion::Motion>),
    Voice(Entity<voice::Voice>),
    #[cfg(windows)]
    Window(Entity<window::Shape>),
}
impl Page {
    fn show<V: 'static>(&self, ui: &mut Ui<'_, V>) {
        match self {
            Self::Scrolling(page) => ui.view(page),
            Self::Docking(page) => ui.view(page),
            Self::Writing(page) => ui.view(page),
            Self::Closing(page) => ui.view(page),
            Self::Looks(page) => ui.view(page),
            Self::Motion(page) => ui.view(page),
            Self::Voice(page) => ui.view(page),
            #[cfg(windows)]
            Self::Window(page) => ui.view(page),
        };
    }
    fn checks(&self) -> Vec<Check> {
        match self {
            Self::Scrolling(page) => page.read(scrolling::Scrolling::checks),
            Self::Docking(page) => page.read(docking::Docking::checks),
            Self::Writing(page) => page.read(writing::Writing::checks),
            Self::Closing(page) => page.read(closing::Document::checks),
            Self::Looks(page) => page.read(looks::Looks::checks),
            Self::Motion(page) => page.read(motion::Motion::checks),
            Self::Voice(page) => page.read(voice::Voice::checks),
            #[cfg(windows)]
            Self::Window(page) => page.read(window::Shape::checks),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Works,
    Fails,
    Skipped,
}
impl Answer {
    const ALL: [Self; 3] = [Self::Works, Self::Fails, Self::Skipped];
    fn word(self) -> &'static str {
        match self {
            Self::Works => "works",
            Self::Fails => "fails",
            Self::Skipped => "skipped",
        }
    }
    /// Reads the answer of a step and its note from the file.
    fn of(step: Step, record: &Record) -> Option<(Self, String)> {
        let line = record.find(&format!("answer {}:", step.name()))?;
        let (word, rest) = line.split_once(' ')?;
        let answer = Self::ALL.into_iter().find(|a| a.word() == word)?;
        let note = rest.split_once("s ").map_or("", |(_, note)| note);
        Some((answer, note.to_owned()))
    }
}

pub struct Tour {
    steps: Vec<Step>,
    /// The number of the current step. After the last one, the tour is over.
    at: Value<usize>,
    page: Value<Option<Page>>,
    note: Value<String>,
    since: Instant,
    /// Only what depends on the way to draw.
    is_short: bool,
    record: Rc<Record>,
}
impl fmt::Debug for Tour {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tour").field("at", &self.at).finish()
    }
}
impl Tour {
    /// Starts at the first step without an answer.
    pub fn start(steps: Vec<Step>, is_short: bool, record: Rc<Record>) -> Entity<Self> {
        let is_open = |step: &Step| Answer::of(*step, &record).is_none();
        let at = steps.iter().position(is_open).unwrap_or(steps.len());
        let tour = Self {
            steps,
            at: Value::new(at),
            page: Value::new(None),
            note: Value::default(),
            since: Instant::now(),
            is_short,
            record,
        };
        tour.open();
        Entity::new(tour)
    }
    fn open(&self) {
        let page = self.steps.get(self.at.get()).map(|step| {
            step.page(&Checks {
                step: step.name(),
                record: self.record.clone(),
            })
        });
        self.page.set(page);
    }
    fn checks(&self, page: &Page) -> Vec<Check> {
        let mut checks = page.checks();
        checks.retain(|check| !self.is_short || check.is_in_short_tour());
        checks
    }
    fn answer(&mut self, answer: Answer, cx: &mut Cx<'_, Self>) {
        let (Some(step), Some(page)) = (self.steps.get(self.at.get()), self.page.get()) else {
            return;
        };
        let name = step.name();
        if let Page::Scrolling(page) = &page {
            let phases = page.read(scrolling::Scrolling::phases);
            self.record.line(format!("phases {name}: {phases}"));
        }
        if let Some(frames) = self.record.take_frames() {
            self.record.line(format!("frames {name}: {frames}"));
        }
        for check in self.checks(&page) {
            if let Some(check) = check.missing() {
                self.record.line(format!("not seen {check}"));
            }
        }
        let (word, seconds) = (answer.word(), self.since.elapsed().as_secs());
        let note = self.note.get();
        self.record
            .line(format!("answer {name}: {word} {seconds}s {note}"));
        self.note.set(String::new());
        self.since = Instant::now();
        self.at.update(|at| *at += 1);
        self.open();
        // The next Tab goes to the first control of the page.
        cx.blur();
        if self.page.get().is_none() {
            self.record.line("finished");
        }
    }
    fn show_step(&self, page: &Page, ui: &mut Ui<'_, Self>) {
        ui.row().fill_width().fill_height().gap(20.).show(|ui| {
            ui.scroll().width(280.).fill_height().gap(14.).show(|ui| {
                for check in self.checks(page) {
                    check::show(ui, &check);
                }
                if self.at.get() == 0 {
                    ui.label("A circle gets a mark when the program sees it. An eye means that only you can tell.")
                        .font_size(theme::CAPTION)
                        .color(theme::TEXT_MUTED)
                        .wrap()
                        .fill_width();
                }
            });
            ui.column()
                .fill_width()
                .fill_height()
                .padding(16.)
                .radius(theme::RADIUS_LARGE)
                .border(1.)
                .border_color(theme::DIVIDER)
                .background(theme::SURFACE)
                .clip()
                .show(|ui| page.show(ui));
        });
        ui.row()
            .fill_width()
            .gap(8.)
            .align(Align::Center)
            .show(|ui| {
                ui.text_input(&self.note)
                    .placeholder("What does not work?")
                    .fill_width();
                ui.button("Does not work")
                    .danger()
                    .on_click(|this, cx| this.answer(Answer::Fails, cx));
                ui.button("Skip")
                    .on_click(|this, cx| this.answer(Answer::Skipped, cx));
                ui.button("Works")
                    .primary()
                    .on_click(|this, cx| this.answer(Answer::Works, cx));
            });
    }
    fn show_end(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().gap(12.).show(|ui| {
            for step in &self.steps {
                let Some((answer, note)) = Answer::of(*step, &self.record) else {
                    continue;
                };
                let (icon, color) = match answer {
                    Answer::Works => (Icon::CIRCLE_CHECK, theme::SUCCESS),
                    Answer::Fails => (Icon::CIRCLE_X, theme::DANGER),
                    Answer::Skipped => (Icon::MINUS, theme::TEXT_MUTED),
                };
                ui.row().fill_width().gap(10.).show(|ui| {
                    ui.icon(icon)
                        .color(color)
                        .accessibility_label(answer.word());
                    ui.label(step.title()).width(160.);
                    ui.label(note).color(theme::TEXT_MUTED).wrap().fill_width();
                });
            }
        });
        ui.button("Finish")
            .primary()
            .on_click(|_, cx| cx.request_quit());
    }
}
impl View for Tour {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column()
            .fill_width()
            .fill_height()
            .padding(20.)
            .gap(16.)
            .show(|ui| {
                ui.row().fill_width().align(Align::Center).show(|ui| {
                    ui.text(|this, out| {
                        let step = this.steps.get(this.at.get());
                        out.push(step.map_or("Thank you", |step| step.title()))
                    })
                    .text_role(TextRole::Title)
                    .fill_width();
                    ui.text(|this, out| {
                        let (at, count) = (this.at.get(), this.steps.len());
                        match at < count {
                            true => out.push(&format!("{} of {count}", at + 1)),
                            false => Ok(()),
                        }
                    })
                    .color(theme::TEXT_MUTED);
                });
                ui.switch(&self.page, |this, page, ui| match page {
                    Some(page) => this.show_step(page, ui),
                    None => this.show_end(ui),
                });
            });
    }
}
/// The words for a Mac, or those for Windows.
fn here(mac: &'static str, windows: &'static str) -> &'static str {
    if cfg!(windows) { windows } else { mac }
}
/// Opens a page of the system settings. Without the page, they open at their start.
fn open_settings(page: &str) {
    let (program, address) = match cfg!(windows) {
        true => ("explorer", format!("ms-settings:{page}")),
        false => (
            "open",
            format!("x-apple.systempreferences:com.apple.{page}-Settings.extension"),
        ),
    };
    if let Err(error) = std::process::Command::new(program).arg(address).spawn() {
        log::warn!("the settings did not open: {error}");
    }
}
