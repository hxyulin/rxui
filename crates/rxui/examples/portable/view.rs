//! The application. This file has no `cfg`: the same source runs in both hosts.
use rxui::{prelude::*, sleep, standard_commands::Paste};
use std::{rc::Rc, time::Duration};

pub struct Notes {
    lines: Vec<String>,
    dark: bool,
    status: String,
    saving: Option<Task>,
    reminder: Option<LocalTask>,
    pasting: Option<LocalTask>,
}
impl Notes {
    /// Creates the view, and starts work before the first frame.
    pub fn open(cx: &mut Context<'_, Self>) -> Self {
        let dark = cx
            .system_preferences()
            .is_ok_and(|p| p.color_scheme == Some(ColorScheme::Dark));
        Self {
            lines: vec!["Paste a line here".into()],
            dark,
            status: "Ready".into(),
            saving: None,
            reminder: Some(Self::remind(cx)),
            pasting: None,
        }
    }
    /// An `Rc` stays on the UI thread, so this needs `spawn_local`.
    fn remind(cx: &mut Context<'_, Self>) -> LocalTask {
        let text: Rc<str> = "Time to save".into();
        let work = async move {
            sleep(Duration::from_secs(3)).await;
            text
        };
        cx.spawn_local(work, |this, text, _| {
            this.reminder = None;
            this.status = text.map_or_else(|panic| panic.to_string(), |text| text.to_string());
        })
    }
    fn save(&mut self, cx: &mut Context<'_, Self>) {
        self.status = "Saving".into();
        let count = self.lines.len();
        let work = async move {
            sleep(Duration::from_millis(800)).await;
            count
        };
        self.saving = Some(cx.spawn(work, |this, count, _| {
            this.saving = None;
            this.status = count.map_or_else(
                |panic| panic.to_string(),
                |count| format!("Lines saved: {count}"),
            );
        }));
    }
    fn copy(&mut self, cx: &mut Context<'_, Self>) -> Result<(), ApplicationError> {
        cx.write_clipboard_text(self.lines.join("\n"))?;
        self.status = "Copied".into();
        Ok(())
    }
    fn paste(&mut self, cx: &mut Context<'_, Self>) -> Result<(), ApplicationError> {
        let text = cx.read_clipboard_text()?;
        self.add(&text);
        Ok(())
    }
    /// Outside a paste, a browser makes the view wait for the clipboard.
    fn request_paste(&mut self, cx: &mut Context<'_, Self>) {
        let text = cx.request_clipboard_text();
        self.pasting = Some(cx.spawn_local(text, |this, text, _| {
            this.pasting = None;
            match text {
                Ok(Ok(text)) => this.add(&text),
                Ok(Err(error)) => this.status = error.to_string(),
                Err(panic) => this.status = panic.to_string(),
            }
        }));
    }
    fn add(&mut self, text: &str) {
        self.lines.extend(text.lines().map(String::from));
        self.status = "Pasted".into();
    }
    fn set_dark(&mut self, dark: bool, cx: &mut Context<'_, Self>) -> Result<(), ApplicationError> {
        cx.set_theme_mode(if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        })?;
        self.dark = dark;
        Ok(())
    }
    fn show(&mut self, result: Result<(), ApplicationError>) {
        if let Err(error) = result {
            self.status = error.to_string();
        }
    }
}
impl View for Notes {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let save = button("Save")
            .key("save")
            .disabled(self.saving.is_some())
            .on_click(cx.listener(|this, _, cx| this.save(cx)));
        let copy = button("Copy all")
            .key("copy")
            .on_click(cx.listener(|this, _, cx| {
                let result = this.copy(cx);
                this.show(result);
            }));
        let paste = button("Paste")
            .key("paste")
            .disabled(self.pasting.is_some())
            .on_click(cx.listener(|this, _, cx| this.request_paste(cx)));
        let dark = checkbox(self.dark, "Dark theme")
            .key("dark")
            .on_change(cx.listener(|this, event: &ToggleEvent, cx| {
                let result = this.set_dark(event.checked, cx);
                this.show(result);
            }));
        // Click the list, then use the platform's paste shortcut.
        let lines = column()
            .key("lines")
            .focusable(true)
            .fill_width()
            .padding(12.)
            .gap(4.)
            .border(1., ThemeColor::Divider)
            .radius(6.)
            .on_command(cx.command(Paste, |this, _, cx| {
                let result = this.paste(cx);
                this.show(result);
            }))
            .children(self.lines.iter().map(|line| label(line.clone())));
        column()
            .fill_width()
            .padding(24.)
            .gap(12.)
            .child(label("Notes").text_role(TextRole::Title))
            .child(
                row()
                    .gap(8.)
                    .child(save)
                    .child(copy)
                    .child(paste)
                    .child(dark),
            )
            .child(lines)
            .child(label(self.status.clone()).color(ThemeColor::TextMuted))
    }
}
