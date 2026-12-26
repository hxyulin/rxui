//! A text area with input methods, undo and the clipboard, and labels whose text can be selected.
use super::{Check, Checks, here};
use rxui::{Entity, Ui, Value, View, theme};

pub const CITIES: [&str; 2] = ["Bergen 4.2 °C", "Lisbon 17.9 °C"];

pub struct Writing {
    text: Value<String>,
    /// All texts so far. The last one is the current one.
    texts: Vec<String>,
    accent: Check,
    method: Check,
    undo: Check,
    select: Check,
    cities: Check,
    paste: Check,
}
impl Writing {
    pub fn new(checks: &Checks) -> Entity<Self> {
        let text = String::from("The quick brown fox.\nA second line.\n");
        let page = Self {
            text: Value::new(text.clone()),
            texts: vec![text],
            accent: checks.seen(
                "accent",
                here(
                    "Click below the last line. Press Option+E and then E. An é appears.",
                    "Add the keyboard “United States-International”. Click below the last line. Press the key for ' and then E. An é appears. Then press right Alt+Q. An ä appears, and no menu opens.",
                ),
            ),
            method: checks.seen(
                "method",
                "Only with another input source, such as Japanese: write a word. Its list is next to the text.",
            ),
            undo: checks.seen(
                "undo",
                here(
                    "Write a word. Cmd+Z takes it away, and Shift+Cmd+Z brings it back.",
                    "Write a word. Ctrl+Z takes it away, and Ctrl+Shift+Z brings it back.",
                ),
            ),
            select: checks.judged(
                "select",
                "A double click selects a word, and a triple click selects the line.",
            ),
            cities: checks.seen(
                "cities",
                "Select both cities with one drag. Copy them, and paste them into the text.",
            ),
            paste: checks.seen(
                "paste",
                "Copy a few words in another application, and paste them into the text.",
            ),
        };
        let text = page.text.clone();
        let page = Entity::new(page);
        page.update(|_, cx| {
            cx.on_change(&text, |this: &mut Self, now, _| this.changed(now));
        });
        page
    }
    pub fn checks(&self) -> Vec<Check> {
        [
            &self.accent,
            &self.method,
            &self.undo,
            &self.select,
            &self.cities,
            &self.paste,
        ]
        .map(Check::clone)
        .to_vec()
    }
    fn changed(&mut self, now: String) {
        let count = |text: &str| text.chars().count();
        let before = self.texts.last().map_or(0, |text| count(text));
        let added = count(&now).saturating_sub(before);
        let removed = before.saturating_sub(count(&now));
        // Latin letters end before this one.
        let is_other = |c: char| c.is_alphabetic() && c > '\u{24f}';
        if now.contains('é') {
            self.accent.see("the text has an é");
        }
        if now.contains(is_other) {
            self.method.see("the text has letters of another script");
        }
        if self.texts.contains(&now) {
            // The backspace key takes one letter.
            if removed > 1 {
                self.undo
                    .see(format!("{removed} letters went away at once"));
            }
        } else if now.contains(&CITIES.join("\n")) {
            self.cities.see("both lines arrived");
        } else if added > 3 && !now.contains(is_other) {
            self.paste.see(format!("{added} letters arrived at once"));
        }
        self.texts.push(now);
    }
}
impl View for Writing {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().gap(20.).show(|ui| {
            ui.text_area(&self.text)
                .accessibility_label("Text")
                .min_lines(10)
                .max_lines(16)
                .fill_width();
            ui.column().selectable().gap(6.).show(|ui| {
                for city in CITIES {
                    ui.label(city).font_size(theme::SUBHEADING);
                }
            });
        });
    }
}
