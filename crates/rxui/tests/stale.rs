//! Regression tests for stale.
use rxui_slice::{embed::Windows, *};
struct Text(Value<String>);
impl View for Text {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.text_input(&self.0);
    }
}
#[test]
fn stale_window() {
    let value = Value::new("before".to_string());
    let e = Entity::new(Text(value.clone()));
    let size = [300., 100.];
    let mut w = Windows::new();
    for _ in 0..128 {
        let old = w.open(&e, size, 1.);
        value.set("queued".into());
        w.close(old);
        let new = w.open(&e, size, 1.);
        value.set("updated".into());
        w.close(old);
        assert!(w.get(old).is_none());
        assert!(w.get(new).is_some());
        w.close(new);
    }
}

#[test]
fn old_handle_cannot_send_wishes_to_a_reused_queue() {
    struct Capture(std::cell::Cell<Option<WindowHandle>>);
    impl View for Capture {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.on_mount(|this, cx| this.0.set(cx.window()));
            ui.label("capture");
        }
    }
    let mut t = TestUi::new(Capture(Default::default()), [300., 100.]);
    let e = Entity::new(Capture(Default::default()));
    let old = t.open(&e, [300., 100.]);
    t.settle();
    let handle = e.read(|v| v.0.take().unwrap());
    t.close(old);
    let new = t.open(&e, [300., 100.]);
    t.switch_to(new);
    handle.set_fullscreen(true);
    t.settle();
    assert!(!t.wishes().is_fullscreen);
}

#[test]
fn an_id_from_another_ui_thread_cannot_close_a_window() {
    let open = || {
        let mut w = Windows::new();
        let e = Entity::new(Text(Value::new(String::new())));
        let id = w.open(&e, [100., 100.], 1.);
        (w, id)
    };
    let old = std::thread::spawn(move || open().1).join().unwrap();
    let (mut windows, new) = open();
    windows.close(old);
    assert!(windows.get(new).is_some());
}
