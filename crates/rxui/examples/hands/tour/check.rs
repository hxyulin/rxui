//! The things to try in a step.
use super::Record;
use rxui_slice::{Icon, Live, Ui, Value, theme};
use std::{fmt::Display, rc::Rc, sync::LazyLock};

static OPEN: LazyLock<Icon> = LazyLock::new(|| {
    let circle = "M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0 -20";
    Icon::from_svg_path([24., 24.], circle).expect("the path is valid")
});

const SHORT: [&str; 5] = [
    "scroll momentum",
    "scroll both",
    "scroll bars",
    "dock outside",
    "motion smooth",
];

/// What the program saw.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    is_good: bool,
    text: String,
}
#[derive(Debug)]
struct Inner {
    /// The names of the step and of this check, in the file.
    name: String,
    text: &'static str,
    /// The program cannot see it, so the person has to.
    is_judged: bool,
    seen: Value<Option<Seen>>,
    record: Rc<Record>,
}
/// One thing to try.
#[derive(Clone, Debug)]
pub struct Check(Rc<Inner>);
impl Check {
    /// The program saw that it works. Only the first time counts.
    pub fn see(&self, text: impl Display) {
        self.note(true, text);
    }
    /// The program saw that it does not work, which counts more than [`Self::see`].
    pub fn see_wrong(&self, text: impl Display) {
        self.note(false, text);
    }
    fn note(&self, is_good: bool, text: impl Display) {
        let known = self.0.seen.get().map(|seen| seen.is_good);
        if known == Some(false) || known == Some(is_good) {
            return;
        }
        let text = text.to_string();
        let word = if is_good { "seen" } else { "wrong" };
        self.0
            .record
            .line(format!("{word} {}: {text}", self.0.name));
        self.0.seen.set(Some(Seen { is_good, text }));
    }
    pub fn is_seen(&self) -> bool {
        self.0.seen.get().is_some()
    }
    /// Whether the short tour has it: what depends on the way to draw.
    pub fn is_in_short_tour(&self) -> bool {
        SHORT.contains(&&*self.0.name)
    }
    /// The name, if the program should have seen it and did not.
    pub fn missing(&self) -> Option<&str> {
        (!self.0.is_judged && !self.is_seen()).then_some(&self.0.name)
    }
}
/// Makes the checks of one step.
#[derive(Clone, Debug)]
pub struct Checks {
    pub step: &'static str,
    pub record: Rc<Record>,
}
impl Checks {
    /// The program marks it. After a new start, it knows what it saw before.
    pub fn seen(&self, name: &str, text: &'static str) -> Check {
        let name = format!("{} {name}", self.step);
        let before = |word: &str, is_good| {
            let text = self.record.find(&format!("{word} {name}:"))?;
            Some(Seen { is_good, text })
        };
        let seen = before("wrong", false).or_else(|| before("seen", true));
        self.check(name, text, false, seen)
    }
    /// The person looks or listens.
    pub fn judged(&self, name: &str, text: &'static str) -> Check {
        self.check(format!("{} {name}", self.step), text, true, None)
    }
    fn check(
        &self,
        name: String,
        text: &'static str,
        is_judged: bool,
        seen: Option<Seen>,
    ) -> Check {
        Check(Rc::new(Inner {
            name,
            text,
            is_judged,
            seen: Value::new(seen),
            record: self.record.clone(),
        }))
    }
}

pub fn show<V: 'static>(ui: &mut Ui<'_, V>, check: &Check) {
    let Inner {
        text,
        is_judged,
        seen,
        ..
    } = &*check.0;
    let icon = match is_judged {
        true => Icon::EYE,
        false => *OPEN,
    };
    let good = move |seen: &Option<Seen>| seen.as_ref().map(|s| s.is_good);
    let icon = seen.derive(move |seen| {
        Some(match good(seen) {
            None => icon,
            Some(true) => Icon::CIRCLE_CHECK,
            Some(false) => Icon::TRIANGLE_ALERT,
        })
    });
    let color = seen.derive(move |seen| match good(seen) {
        None => theme::TEXT_MUTED,
        Some(true) => theme::SUCCESS,
        Some(false) => theme::DANGER,
    });
    let wrong = seen.derive(|seen| {
        let seen = seen.as_ref().filter(|seen| !seen.is_good);
        seen.map(|seen| seen.text.clone())
    });
    ui.row().fill_width().gap(10.).show(|ui| {
        ui.icon(icon).color(color);
        ui.column().fill_width().gap(2.).show(|ui| {
            ui.label(*text).wrap().fill_width();
            ui.switch(&wrong, |_, wrong, ui| {
                if let Some(wrong) = wrong {
                    ui.label(wrong)
                        .font_size(theme::CAPTION)
                        .color(theme::DANGER)
                        .wrap()
                        .fill_width();
                }
            });
        });
    });
}
/// A line of small text that VoiceOver reads when it changes.
pub fn live_text<V: 'static>(ui: &mut Ui<'_, V>, text: &Value<String>) {
    ui.label(text).accessibility_live(Live::Polite);
}
