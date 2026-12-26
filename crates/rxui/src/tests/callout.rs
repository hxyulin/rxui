use super::testing::{Log, page};
use crate::controls::{Tone, callout};
use crate::{Find, Role};

#[test]
fn a_message_has_buttons() {
    let log = Log::default();
    let mut t = page({
        let log = log.clone();
        move |ui| {
            let [retry, close] = ["retry", "close"].map(|what| {
                let log = log.clone();
                ui.listener(move |_, (), _| log.add(what))
            });
            let message = callout(Tone::Danger, "The disk is full");
            let message = message.title("Not saved").action("Retry", retry);
            ui.add(message.on_dismiss(close));
            ui.add(callout(Tone::Accent, "A new version is there"));
        }
    });
    assert!(t.has(Role::Alert) && t.has(Role::Status) && t.has("Not saved"));
    t.click("Retry");
    t.click((Role::Button, "Dismiss"));
    assert_eq!(log.take(), "retry close");
}
#[test]
fn a_long_text_wraps() {
    let long = "The disk is full, so the file is only in memory. Remove something and try again.";
    let t = page(move |ui| {
        ui.add(callout(Tone::Danger, long).title(long));
    });
    for at in 0..2 {
        let [x, _, width, height] = t.find(Find::text(long).nth(at)).rect;
        assert!(x + width <= 400. && height > 30., "{x} {width} {height}");
    }
}
