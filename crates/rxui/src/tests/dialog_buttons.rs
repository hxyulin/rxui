use super::testing::{Log, page};
use crate::Key;
use crate::controls::{DialogButtonOrder, DialogButtonRole, dialog_buttons};

#[test]
fn buttons_of_a_dialog_have_the_order_of_the_system() {
    let left_to_right = |order: Option<DialogButtonOrder>| {
        let log = Log::default();
        let clicked = log.clone();
        let mut t = page(move |ui| {
            let buttons = match order {
                Some(order) => dialog_buttons().order(order),
                None => dialog_buttons(),
            };
            let clicked = clicked.clone();
            buttons.show(ui, |ui, role| match role {
                DialogButtonRole::Affirmative => {
                    let clicked = clicked.clone();
                    ui.button("Save").on_click(move |_, _| clicked.add("save"));
                }
                DialogButtonRole::Alternative => {
                    ui.button("Don't save");
                    ui.button("Compare");
                }
                DialogButtonRole::Cancel => {
                    ui.button("Cancel");
                }
            });
        });
        t.click("Save");
        assert_eq!(log.take(), "save");
        let mut all =
            ["Save", "Don't save", "Compare", "Cancel"].map(|name| (t.find(name).rect, name));
        all.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
        // They are at the right end.
        assert_eq!(all[3].0[0] + all[3].0[2], 400.);
        let shown = all.map(|b| b.1);
        // Tab goes the same way.
        t.click(shown[0]);
        t.key(Key::Tab);
        assert_eq!(t.focused().unwrap().text, shown[1]);
        shown
    };
    let mac = ["Don't save", "Compare", "Cancel", "Save"];
    let windows = ["Save", "Don't save", "Compare", "Cancel"];
    assert_eq!(left_to_right(Some(DialogButtonOrder::AffirmativeLast)), mac);
    assert_eq!(
        left_to_right(Some(DialogButtonOrder::AffirmativeFirst)),
        windows
    );
    let own = left_to_right(None);
    assert_eq!(
        own,
        match DialogButtonOrder::of_system() {
            DialogButtonOrder::AffirmativeLast => mac,
            DialogButtonOrder::AffirmativeFirst => windows,
        }
    );
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(own == windows, cfg!(windows));
    }
}
#[test]
fn a_desktop_says_its_order() {
    for (names, order) in [
        ("KDE", DialogButtonOrder::AffirmativeFirst),
        ("own:KDE", DialogButtonOrder::AffirmativeFirst),
        ("ubuntu:GNOME", DialogButtonOrder::AffirmativeLast),
        ("", DialogButtonOrder::AffirmativeLast),
    ] {
        assert_eq!(DialogButtonOrder::of_desktop(names), order, "{names}");
    }
}
