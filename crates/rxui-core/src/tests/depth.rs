//! How deep elements can be inside of each other.
use crate::{Entity, ListValue, RowUi, Ui, Value, View, Window, test_ui::FixedText};

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};

/// One way to put elements inside of each other.
struct Deep {
    kind: u32,
    depth: Value<u32>,
    rows: ListValue<u32>,
}
fn columns(depth: u32, ui: &mut Ui<'_, Deep>) {
    match depth {
        0 => _ = ui.label("inside"),
        _ => ui.column().show(|ui| columns(depth - 1, ui)),
    }
}
fn mixed(depth: u32, ui: &mut Ui<'_, Deep>) {
    match (depth, depth % 4) {
        (0, _) => _ = ui.label("inside"),
        (_, 0) => ui.row().show(|ui| mixed(depth - 1, ui)),
        (_, 1) => ui.stack().show(|ui| mixed(depth - 1, ui)),
        (_, 2) => ui.scroll().show(|ui| mixed(depth - 1, ui)),
        _ => ui.column().padding(1.).show(|ui| mixed(depth - 1, ui)),
    }
}
fn parts(depth: u32, ui: &mut Ui<'_, Deep>) {
    match depth {
        0 => _ = ui.label("inside"),
        _ => _ = ui.part(move |_, ui| parts(depth - 1, ui)),
    }
}
fn rows(depth: u32, ui: &mut RowUi<'_, Deep, u32>) {
    match depth {
        0 => _ = ui.label("inside"),
        _ => ui.column().show(|ui| rows(depth - 1, ui)),
    }
}
fn views(depth: u32, ui: &mut Ui<'_, Deep>) {
    let inside = Deep::new(4, depth - 1);
    ui.view(&Entity::new(inside));
}
impl Deep {
    fn new(kind: u32, depth: u32) -> Self {
        Self {
            kind,
            depth: Value::new(depth),
            rows: ListValue::from([1]),
        }
    }
}
impl View for Deep {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            let depth = this.depth.get();
            match this.kind {
                0 => columns(depth, ui),
                1 => mixed(depth, ui),
                2 => parts(depth, ui),
                3 => _ = ui.each(&this.rows, |ui| rows(depth, ui)),
                4 if depth > 0 => views(depth, ui),
                _ => _ = ui.label("inside"),
            }
        });
    }
}
/// Shows, changes and forgets it.
fn use_all(kind: u32, depth: u32) {
    let view = Entity::new(Deep::new(kind, depth));
    let mut window = Window::new(&view, [300., 200.], 1.);
    let mut text = FixedText::default();
    window.frame(&mut text);
    window.scene();
    window.resize([310., 210.], 1.);
    window.frame(&mut text);
    window.pointer_moved([5., 5.]);
    view.read(|v| v.depth.set(1));
    window.frame(&mut text);
}
/// The thread of a test has less room than a main thread, and a debug build needs more of it.
#[test]
fn a_depth_over_the_limit_panics_before_the_stack_ends() {
    for kind in 0..5 {
        // A view has a part.
        let part = if kind == 4 { 2 } else { 1 };
        use_all(kind, 240 / part);
        let error = catch_unwind(|| use_all(kind, 300 / part)).unwrap_err();
        let message = error.downcast_ref::<String>().unwrap();
        assert!(message.starts_with("more than 256 elements"), "{message}");
    }
}
#[test]
fn a_view_that_shows_itself_panics_with_a_message() {
    struct Mirror(ElementCell);
    type ElementCell = Rc<RefCell<Option<Entity<Mirror>>>>;
    impl View for Mirror {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.part(|this, ui| {
                let me = this.0.borrow().clone();
                ui.view(&me.unwrap());
            });
        }
    }
    let me = ElementCell::default();
    let view = Entity::new(Mirror(me.clone()));
    *me.borrow_mut() = Some(view.clone());
    let result = catch_unwind(AssertUnwindSafe(|| {
        Window::new(&view, [300., 200.], 1.);
    }));
    me.take();
    assert!(result.unwrap_err().is::<String>());
}
/// Tells how much of the stack a level needs, for the limit. It needs `KIND`, `DEPTH` and `STACK`.
#[test]
#[ignore = "ends the process if the stack is too small"]
fn measure() {
    if std::env::var("KIND").is_err() {
        return;
    }
    let number = |name| std::env::var(name).unwrap().parse::<u32>().unwrap();
    let (kind, depth, stack) = (number("KIND"), number("DEPTH"), number("STACK"));
    let thread = std::thread::Builder::new().stack_size(stack as usize * 1024);
    let thread = thread.spawn(move || use_all(kind, depth));
    thread.unwrap().join().unwrap();
}
