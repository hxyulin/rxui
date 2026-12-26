//! Messages of different heights, with links, and an input with several lines.
use rxui::*;
use std::time::Duration;

struct Message {
    text: String,
    is_mine: bool,
}

impl Message {
    /// The addresses in the text, each with its place.
    fn links(&self) -> impl Iterator<Item = (usize, &str)> {
        let words = self.text.split_whitespace();
        words
            .filter(|word| word.starts_with("https://"))
            .map(|word| (word.as_ptr() as usize - self.text.as_ptr() as usize, word))
    }
}

/// The content of the window.
pub(crate) struct Chat {
    messages: ListValue<Message>,
    draft: Value<String>,
    is_answering: Value<bool>,
}

impl Chat {
    /// Starts with a few messages.
    pub fn new() -> Self {
        let texts = [
            (false, "Hello! What do you want to know?"),
            (true, "How do I show rows of different heights?"),
            (
                false,
                "Give the list RowHeight::measured. It asks each visible row for its height, so a \
                 long text can take as many lines as it needs, also after the window gets narrower.",
            ),
            (true, "Where can I read more?"),
            (
                false,
                "The source is at https://github.com/hxyulin/rxui with more examples.",
            ),
        ];
        Self {
            messages: ListValue::from_iter(texts.map(|(is_mine, text)| Message {
                text: text.into(),
                is_mine,
            })),
            draft: Value::default(),
            is_answering: Value::new(false),
        }
    }
    fn send(&mut self, cx: &mut Cx<'_, Self>) {
        let text = self.draft.get().trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.draft.set(String::new());
        let count = text.split_whitespace().count();
        self.messages.push(Message {
            text,
            is_mine: true,
        });
        self.is_answering.set(true);
        cx.after(Duration::from_millis(800), move |this, _| {
            this.is_answering.set(false);
            this.messages.push(Message {
                text: format!("I read {count} words."),
                is_mine: false,
            });
        })
        .detach();
    }
}

/// The text of a message in a box. An address is a link.
fn bubble(ui: &mut RowUi<'_, Chat, Message>, color: Color, border: Color) {
    ui.text(|_, message, out| {
        let mut at = 0;
        for (number, (start, link)) in message.links().enumerate() {
            out.push(&message.text[at..start])?;
            out.link(number as u32).push(link)?;
            at = start + link.len();
        }
        out.push(&message.text[at..])
    })
    .on_link(|_, message, number, cx| {
        if let Some((_, link)) = message.links().nth(number as usize) {
            cx.open_url(link);
        }
    })
    .wrap()
    .selectable()
    .max_width(420.)
    .padding_x(12.)
    .padding_y(8.)
    .radius(12.)
    .background(color)
    .border(1.)
    .border_color(border);
}

impl View for Chat {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill_width().fill_height().show(|ui| {
            ui.list(&self.messages, RowHeight::measured(44.), |ui| {
                ui.variant(
                    |message| message.is_mine,
                    |ui| {
                        let row = ui.row().padding_x(16.).padding_y(4.);
                        row.justify(Justify::End).show(|ui| {
                            bubble(ui, theme::ACCENT_SUBTLE, theme::ACCENT_SUBTLE);
                        });
                    },
                );
                ui.row().padding_x(16.).padding_y(4.).show(|ui| {
                    bubble(ui, theme::SURFACE, theme::DIVIDER);
                });
            })
            .stay_at_end(true)
            .fill_height()
            .padding_y(12.)
            .accessibility_label("Messages");
            ui.when(
                |this| this.is_answering.get(),
                |_, ui| {
                    ui.label("An answer comes…")
                        .margin_left(28.)
                        .color(theme::TEXT_MUTED);
                },
            );
            ui.row().padding(16.).gap(8.).align(Align::End).show(|ui| {
                ui.text_area(&self.draft)
                    .placeholder("Message")
                    .min_lines(1)
                    .max_lines(6)
                    .submit_with_enter()
                    .on_submit(Self::send)
                    .fill_width();
                ui.button("Send")
                    .primary()
                    .bind_disabled(|this| this.draft.with(|text| text.trim().is_empty()))
                    .on_click(Self::send);
            });
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.chat").run(|cx| {
        let options = WindowOptions::new("Chat").size([520., 560.]);
        cx.open_window(options, &Entity::new(Chat::new()));
    })
}

#[test]
fn an_answer_follows_a_message() {
    let mut t = TestUi::new(Chat::new(), [520., 560.]);
    t.click((Role::TextArea, "Message"));
    t.write("one two");
    t.key(Key::Enter.with_shift());
    t.write("three");
    t.key(Key::Enter);
    t.find("one two\nthree");
    t.find("An answer comes…");
    t.advance(Duration::from_secs(1));
    t.find("I read 3 words.");
    assert_eq!(t.warnings(), []);
}

#[test]
fn a_link_opens() {
    let mut t = TestUi::new(Chat::new(), [520., 560.]);
    t.click_link(Find::containing("The source is at"), 0);
    assert_eq!(t.opened().len(), 1);
}
