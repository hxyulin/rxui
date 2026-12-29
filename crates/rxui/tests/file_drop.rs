//! In a Wayland session with Python, PyGObject and GTK 4, start the green source with
//! `GDK_BACKEND=wayland python3 crates/rxui/tests/file_source.py`. In another terminal run
//! `RXUI_TEST_FILE_DROP=1 cargo test -p rxui --test file_drop`. Drag from green onto blue
//! and back. Try dropping on the left half. Finally drag across the left half and drop
//! on the right. Only the last gesture should finish the test. The paths need not exist.
#[cfg(not(all(target_os = "linux", feature = "native")))]
fn main() {}

#[cfg(all(target_os = "linux", feature = "native"))]
fn main() {
    use rxui::*;
    use std::{cell::Cell, path::PathBuf, rc::Rc, time::Duration};

    if std::env::var("RXUI_TEST_FILE_DROP").as_deref() != Ok("1") {
        return;
    }
    struct Page {
        over: bool,
        left: bool,
        dropped: Rc<Cell<bool>>,
    }
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .fill()
                .background(Color::hex(0x1255ee))
                .on_drag_over(|this, e: &DragEvent<Files>, cx| {
                    this.over = true;
                    this.left = false;
                    if e.position[0] < 200. {
                        cx.prevent_default();
                    }
                })
                .on_drag_leave(|this, _| this.left = true)
                .on_drop(|this, e: &DragEvent<Files>, cx| {
                    assert!(this.over && this.left && !this.dropped.replace(true));
                    assert!(e.position[0] >= 200.);
                    assert_eq!(
                        e.payload.paths,
                        [PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/文#2")]
                    );
                    println!("files dropped at {:?}", e.position);
                    cx.quit();
                });
        }
    }

    let dropped = Rc::new(Cell::new(false));
    let page = Page {
        over: false,
        left: false,
        dropped: dropped.clone(),
    };
    let host = App::new("org.example.filedrop").host().unwrap();
    let stop = host.stopper();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(20));
        stop.stop();
    });
    host.run(move |cx| {
        cx.open_window(
            WindowOptions::new("File drop").size([400., 240.]),
            &Entity::new(page),
        );
    })
    .unwrap();
    assert!(dropped.get(), "the external drop never arrived");
}
