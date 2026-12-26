//! What debug builds tell about mistakes that compile.
use crate::{Binding, Color, Control, ListValue, Role, TestUi, Ui, Value, View};
use std::rc::Rc;

type Build = dyn Fn(&mut Ui<'_, Page>);
/// Shows what a function writes.
struct Page(Rc<Build>, Value<bool>);
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        (self.0)(ui);
    }
}
fn page(f: impl Fn(&mut Ui<'_, Page>) + 'static) -> TestUi<Page> {
    TestUi::new(Page(Rc::new(f), Value::new(true)), [300., 200.])
}
/// The start of each warning.
fn warned(f: impl Fn(&mut Ui<'_, Page>) + 'static) -> Vec<String> {
    let all = page(f).warnings().into_iter();
    all.map(|w| w.message.split(' ').take(3).collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn an_offset_needs_a_stack() {
    let found = warned(|ui| {
        ui.row().show(|ui| {
            ui.label("a").offset([1., 1.]);
            ui.label("b").bind_offset(|_| [0., 0.]);
            ui.stack().show(|ui| _ = ui.label("c").offset([1., 1.]));
        });
    });
    assert_eq!(found, ["`offset` only works"; 2]);
}
#[test]
fn an_input_of_a_derived_value_is_reported() {
    let is_fast = Value::new(true);
    let text = is_fast.derive(bool::to_string);
    let mut t = page(move |ui| _ = ui.text_input(&text));
    t.click(Role::TextInput);
    assert_eq!(t.warnings(), []);
    t.write("a");
    let warnings = t.warnings();
    assert!(
        warnings.len() == 1 && warnings[0].message.contains("on_propose"),
        "{warnings:?}"
    );
}
#[test]
fn a_popup_without_room_is_reported() {
    let show = |is_first: bool| {
        let mut t = page(move |ui| {
            ui.column().fill().show(|ui| {
                let popup = |ui: &mut Ui<'_, Page>| {
                    ui.popup(&Value::new(true), |_, ui| _ = ui.label("inside"));
                };
                if is_first {
                    popup(ui);
                }
                ui.button("a");
                if !is_first {
                    popup(ui);
                }
            });
        });
        t.settle();
        t.warnings().len()
    };
    assert_eq!((show(true), show(false)), (1, 0));
}
#[test]
fn nothing_fills_the_direction_of_scrolling() {
    let found = warned(|ui| {
        ui.scroll().show(|ui| {
            ui.block().fill();
            ui.column().fill_width().show(|ui| _ = ui.block().fill());
            ui.spacer();
            ui.block().fill_height().bind_height(|_| 9.);
            ui.list(&ListValue::from([1]), 20., |ui| _ = ui.block());
        });
        ui.scroll().axes(crate::ScrollAxes::Horizontal).show(|ui| {
            ui.block().fill_width().height(9.);
            ui.block().fill_height().width(9.);
        });
    });
    assert_eq!(found, ["this cannot fill"; 2]);
}
#[test]
fn a_reference_names_one_element_here() {
    let [twice, once] = [(); 2].map(|()| crate::ElementRef::new());
    let found = warned(move |ui| {
        ui.button("a").reference(&twice);
        ui.button("b").reference(&twice);
        for is_shown in [true, false] {
            let once = once.clone();
            let f = move |_: &Page, ui: &mut Ui<'_, Page>| _ = ui.button("c").reference(&once);
            ui.when(move |this| this.1.get() == is_shown, f);
        }
    });
    assert_eq!(found, ["another element here"]);
}
#[test]
fn a_border_color_needs_a_border() {
    let red = Color::rgb(255, 0, 0);
    let found = warned(move |ui| {
        ui.block().border_color(red).width(9.);
        ui.block().border_color(red).border(1.);
        ui.block().border_color(red).border_bottom(1.);
        // As in `border(if is_own { 1. } else { 0. })`.
        ui.block().border_color(red).border(0.);
        ui.block().border_color(red).bind_border(|_| 0.);
        ui.button("a").danger();
    });
    assert_eq!(found, ["`border_color` shows nothing"]);
}
#[test]
fn a_click_needs_a_key_too() {
    let found = warned(|ui| {
        ui.label("a").focusable(true).on_click(|_, _| ());
        ui.label("b").pressable().on_click(|_, _| ());
        ui.label("c").on_click(|_, _| ());
        ui.label("d")
            .focusable(true)
            .on_click(|_, _| ())
            .on_key(|_, _, _| ());
        ui.button("e").focusable(true).on_click(|_, _| ());
    });
    assert_eq!(found, ["this can have"]);
}
#[test]
fn a_container_needs_its_children() {
    let red = Color::rgb(255, 0, 0);
    let found = warned(move |ui| {
        ui.row().gap(4.);
        ui.column().show(|_| ());
        ui.row().height(1.).background(red);
        ui.block();
        ui.spacer();
    });
    assert_eq!(found, ["this container has"]);
}
#[test]
fn a_template_that_reads_a_value_is_reported() {
    let (size, rows) = (Value::new(5.), ListValue::from([1, 2]));
    let mut t = page({
        let size = size.clone();
        move |ui| {
            ui.each(&rows, |ui| _ = ui.block().width(size.get()));
        }
    });
    assert_eq!(t.warnings(), []);
    size.set(6.);
    t.settle();
    let warnings = t.warnings();
    assert!(
        warnings.len() == 1 && warnings[0].message.contains("nothing follows it"),
        "{warnings:?}"
    );
}
#[test]
fn what_each_mount_adds_again_is_reported() {
    struct Inner(Value<u32>, bool, Option<crate::Task>);
    impl View for Inner {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.on_mount(|this, cx| {
                let source = this.0.clone();
                let handler = cx.on_change(&source, |_, _, _| ());
                if this.1 {
                    this.2 = Some(handler.into_task());
                }
            });
        }
    }
    for is_kept in [false, true] {
        let inner = crate::Entity::new(Inner(Value::new(1), is_kept, None));
        let mut t = page(move |ui| {
            let inner = inner.clone();
            ui.when(|this| this.1.get(), move |_, ui| _ = ui.view(&inner));
        });
        for _ in 0..2 {
            assert_eq!(t.warnings(), []);
            for is_shown in [false, true] {
                t.update(|this, _| this.1.set(is_shown));
            }
        }
        let warnings = t.warnings();
        assert_eq!(warnings.len(), usize::from(!is_kept), "{warnings:?}");
    }
}
#[test]
fn a_control_whose_listener_sets_nothing_is_reported() {
    struct More(Binding<u32>);
    impl<V: 'static> Control<V> for More {
        fn show(self, ui: &mut Ui<'_, V>) {
            ui.control(self, |_, ui| {
                ui.button("more")
                    .on_click(|this, _| this.0.propose(this.0.get() + 1));
            });
        }
    }
    let show = |is_set: bool| {
        let value = Value::new(0);
        let mut t = page(move |ui| {
            let to = value.clone();
            ui.add(More(Binding::from(&value).on_propose(
                ui,
                move |_, new, _| {
                    if is_set {
                        to.set(new);
                    }
                },
            )));
        });
        for _ in 0..3 {
            t.click("more");
        }
        assert_eq!(t.warnings(), []);
        t.click("more");
        t.warnings().len()
    };
    assert_eq!((show(true), show(false)), (0, 1));
}
#[test]
#[should_panic(expected = "`(Role::TextInput, \"Name\")` finds one")]
fn a_test_learns_how_to_find_an_input() {
    let name = Value::new(String::new());
    page(move |ui| _ = ui.text_input(&name).accessibility_label("Name")).find("Name");
}
