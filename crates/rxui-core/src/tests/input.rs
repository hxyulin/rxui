use super::Test;
use crate::{Align, ListValue, PointerButton, Row, Ui, Value, View};
use std::{cell::RefCell, rc::Rc};

type Log = Rc<RefCell<Vec<String>>>;
fn take(log: &Log) -> String {
    log.take().join(" ")
}

struct Nested(Log);
impl View for Nested {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let say =
            |name: &'static str| move |this: &mut Self| this.0.borrow_mut().push(name.to_owned());
        let (outer, first, inner, leaf) = (say("outer"), say("capture"), say("inner"), say("leaf"));
        ui.column()
            .align_self(Align::Start, Align::Start)
            .padding(10.)
            .on_click(move |this, _| outer(this))
            .on_click_capture(move |this, _| first(this))
            .on_hover(|this, inside, _| this.0.borrow_mut().push(format!("hover {inside}")))
            .show(|ui| {
                ui.row().on_click(move |this, _| inner(this)).show(|ui| {
                    ui.button("leaf").on_click(move |this, _| leaf(this));
                    ui.button("stop").on_click(|this, cx| {
                        this.0.borrow_mut().push("stop".to_owned());
                        cx.stop_propagation();
                    });
                    ui.block()
                        .width(30.)
                        .height(20.)
                        .on_pointer_down(|this, e, cx| {
                            this.0.borrow_mut().push(format!("down {}", e.position[0]));
                            cx.capture_pointer();
                        })
                        .on_pointer_move(|this, e, _| {
                            this.0.borrow_mut().push(format!("move {}", e.position[0]));
                        })
                        .on_pointer_up(|this, _, _| this.0.borrow_mut().push("up".to_owned()));
                });
            });
    }
}
#[test]
fn clicks_go_down_and_up_again() {
    let log = Log::default();
    let mut t = Test::new(Nested(log.clone()));
    t.click("leaf");
    assert_eq!(take(&log), "hover true capture leaf");
    t.click("stop");
    assert_eq!(take(&log), "capture stop");
    // A click that a button used ends there. Others go on.
    // Pressed on one child and released on another: only what contains both gets the click.
    let [x, y, ..] = t.rect(t.find("leaf"));
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_moved([x + 2., y + 2.]);
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(take(&log), "capture inner outer");
    t.window.pointer_pressed(PointerButton::Secondary);
    t.window.pointer_released(PointerButton::Secondary);
    t.window.pointer_left();
    assert_eq!(take(&log), "hover false");
}
#[test]
fn a_captured_pointer_stays_with_its_element() {
    let log = Log::default();
    let mut t = Test::new(Nested(log.clone()));
    let [x, y, ..] = t.rect(t.find("stop"));
    let block = x + t.rect(t.find("stop"))[2] + 5.;
    t.window.pointer_moved([block, y + 5.]);
    t.window.pointer_pressed(PointerButton::Primary);
    t.window.pointer_moved([390., 290.]);
    t.window.pointer_released(PointerButton::Primary);
    t.window.pointer_moved([391., 290.]);
    let expected = format!("hover true move {block} down {block} hover false move 390 up");
    assert_eq!(take(&log), expected);
}

#[test]
fn hover_and_press_change_the_look_without_layout() {
    struct One;
    impl View for One {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.button("button");
        }
    }
    let mut t = Test::new(One);
    let color = |t: &Test<One>| t.screen.shown()[0].color;
    let mut colors = vec![color(&t)];
    let step = |t: &mut Test<One>| {
        let frame = t.frame();
        assert_eq!((frame.laid_out, frame.draws), (0, 1));
        t.screen.shown()[0].color
    };
    t.window.pointer_moved([5., 5.]);
    colors.push(step(&mut t));
    t.window.pointer_pressed(PointerButton::Primary);
    colors.push(step(&mut t));
    assert!(colors[0] != colors[1] && colors[1] != colors[2]);
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(step(&mut t), colors[1]);
    t.window.pointer_left();
    assert_eq!(step(&mut t), colors[0]);
}

struct Layers {
    log: Log,
    scale: Value<f32>,
}
impl View for Layers {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let on =
            |name: &'static str| move |this: &mut Self| this.log.borrow_mut().push(name.to_owned());
        let (below, above, scaled) = (on("below"), on("above"), on("scaled"));
        ui.stack().width(400.).height(300.).show(|ui| {
            ui.button("below").on_click(move |this, _| below(this));
            // A layer without a look lets the pointer through.
            ui.stack().fill().show(|ui| {
                ui.button("above")
                    .offset([200., 0.])
                    .on_click(move |this, _| above(this));
            });
            ui.scaled([100., 100.])
                .width(200.)
                .height(100.)
                .align_self(Align::End, Align::End)
                .show(|ui| {
                    ui.button("scaled")
                        .width(self.scale.derive(|s| 50. * s))
                        .on_click(move |this, _| scaled(this));
                });
        });
    }
}
#[test]
fn the_topmost_solid_element_gets_the_pointer() {
    let log = Log::default();
    let mut t = Test::new(Layers {
        log: log.clone(),
        scale: Value::new(1.),
    });
    t.click("below");
    t.click("above");
    assert_eq!(take(&log), "below above");
    // The canvas of 100 by 100 is in the middle of 200 by 100 at the lower right.
    let mut click = |at| {
        t.window.pointer_moved(at);
        t.window.pointer_pressed(PointerButton::Primary);
        t.window.pointer_released(PointerButton::Primary);
        take(&log)
    };
    assert_eq!(click([255., 205.]), "scaled");
    assert_eq!(click([305., 205.]), "");
    assert_eq!(click([245., 205.]), "");
}

struct Areas(Log);
impl View for Areas {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll().height(100.).width(200.).show(|ui| {
            ui.scroll().height(60.).width(100.).show(|ui| {
                for i in 0..5 {
                    ui.button(format!("in{i}")).on_click(move |this, _| {
                        this.0.borrow_mut().push(format!("in{i}"));
                    });
                }
            });
            for i in 0..5 {
                ui.button(format!("out{i}")).on_click(move |this, _| {
                    this.0.borrow_mut().push(format!("out{i}"));
                });
            }
        });
        ui.block().width(50.).height(50.).on_wheel(|this, e, cx| {
            this.0.borrow_mut().push(format!("wheel {}", e.delta[1]));
            cx.prevent_default();
        });
    }
}
#[test]
fn the_wheel_scrolls_the_closest_area_that_can_move() {
    let log = Log::default();
    let mut t = Test::new(Areas(log.clone()));
    let click = |t: &mut Test<Areas>, at| {
        t.window.pointer_moved(at);
        t.window.pointer_pressed(PointerButton::Primary);
        t.window.pointer_released(PointerButton::Primary);
        take(&log)
    };
    assert_eq!(click(&mut t, [5., 5.]), "in0");
    // Buttons are 28 high, so the inner area has 140 and moves by at most 80.
    assert!(t.window.wheel([0., 56.]));
    assert_eq!(click(&mut t, [5., 5.]), "in2");
    assert!(t.window.wheel([0., 1000.]));
    assert_eq!(click(&mut t, [5., 55.]), "in4");
    assert!(!t.window.wheel([0., 0.]));
    t.frame();
    // Now the outer one moves: 60 + 140 of content in 100.
    assert!(t.window.wheel([0., 60.]));
    let frame = t.frame();
    // Only the two buttons whose hover changes are written.
    assert_eq!((frame.laid_out, frame.texts), (0, 2));
    assert_eq!(click(&mut t, [5., 5.]), "out0");
    // What is cut away gets nothing.
    assert_eq!(click(&mut t, [5., 170.]), "");
    t.window.pointer_moved([5., 110.]);
    assert!(t.window.wheel([0., 5.]), "the listener used it");
    assert_eq!(take(&log), "wheel 5");
}
#[test]
fn hover_follows_content_that_moves_under_the_pointer() {
    struct Shift(Value<f32>, Value<bool>);
    impl View for Shift {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block().height(&self.0);
            ui.button("target")
                .on_hover(|this, inside, _| this.1.set(inside));
        }
    }
    let (height, hovered) = (Value::new(100.), Value::new(false));
    let mut t = Test::new(Shift(height.clone(), hovered.clone()));
    t.window.pointer_moved([5., 5.]);
    assert!(!hovered.get());
    height.set(0.);
    t.window.frame(&mut t.engine);
    assert!(hovered.get());
}
#[test]
fn a_listener_knows_where_its_element_is() {
    struct Bar(Value<f32>);
    impl View for Bar {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().padding(20.).show(|ui| {
                ui.block()
                    .width(200.)
                    .height(10.)
                    .on_pointer_down(|this, e, cx| {
                        let [x, _, width, _] = cx.element_rect().unwrap();
                        this.0.set((e.position[0] - x) / width);
                    });
            });
            ui.each(&ListValue::from([1]), |ui| {
                ui.button("in a row").on_click(|this, row: &Row<i32>, cx| {
                    assert_eq!(**row, 1);
                    this.0.set(cx.element_rect().unwrap()[1]);
                });
            });
        }
    }
    let mut t = Test::new(Bar(Value::new(0.)));
    t.window.pointer_moved([70., 25.]);
    t.window.pointer_pressed(PointerButton::Primary);
    assert_eq!(t.view.peek(|v| v.0.get()), 0.25);
    t.click("in a row");
    assert_eq!(t.view.peek(|v| v.0.get()), 50.);
    assert!(t.view.update(|_, cx| cx.element_rect()).is_none());
}

/// A block in a canvas that is half as large as the window has room for, inside another one.
struct Dragged {
    at: Value<[f32; 2]>,
    log: Log,
}
impl View for Dragged {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scaled([200., 150.]).show(|ui| {
            ui.block()
                .width(20.)
                .height(20.)
                .offset(&self.at)
                .on_pointer_down(|this, e, cx| {
                    cx.capture_pointer();
                    let log = format!("down {:?} {:?}", e.local, e.drag);
                    this.log.borrow_mut().push(log);
                })
                .on_pointer_move(|this, e, _| {
                    if let Some([x, y]) = e.drag {
                        this.at.set([10. + x, 20. + y]);
                    }
                })
                .on_pointer_up(|this, e, _| {
                    let log = format!("up {:?} {:?}", e.local, e.drag);
                    this.log.borrow_mut().push(log);
                });
        });
    }
}
#[test]
fn a_drag_is_in_the_units_of_the_canvas() {
    let (at, log) = (Value::new([10., 20.]), Log::default());
    let mut t = Test::new(Dragged {
        at: at.clone(),
        log: log.clone(),
    });
    // The canvas has twice its size.
    t.window.pointer_moved([30., 50.]);
    t.window.pointer_pressed(PointerButton::Primary);
    assert_eq!(take(&log), "down [5.0, 5.0] None");
    // Two movements before the next layout do not count twice.
    t.window.pointer_moved([40., 50.]);
    t.window.pointer_moved([70., 90.]);
    assert_eq!(at.get(), [30., 40.]);
    t.frame();
    t.window.pointer_moved([72., 90.]);
    assert_eq!(at.get(), [31., 40.]);
    t.frame();
    t.window.pointer_released(PointerButton::Primary);
    assert_eq!(take(&log), "up [5.0, 5.0] Some([21.0, 20.0])");
    t.window.pointer_moved([90., 90.]);
    assert_eq!(at.get(), [31., 40.], "without a button nothing moves");
}
#[test]
fn an_interrupted_drag_can_roll_back_without_committing() {
    struct Tool(Log);
    impl View for Tool {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .fill()
                .on_pointer_down(|_, _, cx| cx.capture_pointer())
                .on_pointer_up(|this, e, _| {
                    let action = if e.is_cancelled { "rollback" } else { "commit" };
                    this.0.borrow_mut().push(action.into());
                })
                .on_click(|this, _| this.0.borrow_mut().push("click".into()));
        }
    }
    let log = Log::default();
    let mut t = Test::new(Tool(log.clone()));
    let window = &mut t.window;
    window.pointer_moved([10., 10.]);
    window.pointer_pressed(PointerButton::Primary);
    window.pointer_moved([20., 10.]);
    window.pointer_cancelled(PointerButton::Primary);
    assert_eq!(take(&log), "rollback");
    window.pointer_pressed(PointerButton::Primary);
    window.pointer_released(PointerButton::Primary);
    assert_eq!(take(&log), "commit click");
}

#[test]
fn a_capture_ends_with_its_own_button() {
    struct Splitter(Log);
    impl View for Splitter {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.block()
                .width(20.)
                .height(20.)
                .on_pointer_down(|_, e, cx| {
                    if e.button == Some(PointerButton::Primary) {
                        cx.capture_pointer();
                    }
                })
                .on_pointer_move(|this, e, _| {
                    let is_dragged = e.drag.is_some();
                    this.0.borrow_mut().push(format!("move {is_dragged}"));
                })
                .on_pointer_up(|this, e, _| {
                    this.0
                        .borrow_mut()
                        .push(format!("up {:?}", e.button.unwrap()));
                });
        }
    }
    let log = Log::default();
    let mut t = Test::new(Splitter(log.clone()));
    for is_cancelled in [false, true] {
        let w = &mut t.window;
        w.pointer_moved([10., 10.]);
        take(&log);
        w.pointer_pressed(PointerButton::Primary);
        w.pointer_pressed(PointerButton::Secondary);
        match is_cancelled {
            true => w.pointer_cancelled(PointerButton::Secondary),
            false => w.pointer_released(PointerButton::Secondary),
        }
        w.pointer_moved([200., 200.]);
        w.pointer_released(PointerButton::Primary);
        w.pointer_moved([210., 200.]);
        assert_eq!(take(&log), "up Secondary move true up Primary");
    }
    let w = &mut t.window;
    w.pointer_moved([10., 10.]);
    take(&log);
    w.pointer_pressed(PointerButton::Primary);
    w.pointer_left();
    w.pointer_released(PointerButton::Primary);
    w.pointer_released(PointerButton::Primary);
    w.pointer_moved([210., 200.]);
    assert_eq!(take(&log), "up Primary");
}

#[test]
fn a_pinch_uses_the_pointer_path_without_sending_a_wheel_event() {
    use crate::{Modifiers, PinchPhase::*};
    struct Zoom(Log);
    impl View for Zoom {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column()
                .on_pinch_capture(|this, _, _| this.0.borrow_mut().push("capture".into()))
                .on_pinch(|this, _, _| this.0.borrow_mut().push("bubble".into()))
                .on_wheel(|_, _, _| panic!("unexpected wheel"))
                .show(|ui| {
                    ui.block().width(80.).height(80.).on_pinch(|this, e, cx| {
                        assert_eq!(e.position, [13., 17.]);
                        assert!(e.modifiers.shift);
                        this.0
                            .borrow_mut()
                            .push(format!("{:?} {}", e.phase, e.delta));
                        if e.phase == Changed {
                            cx.prevent_default();
                            cx.stop_propagation();
                        }
                    });
                });
        }
    }
    let log = Log::default();
    let mut t = Test::new(Zoom(log.clone()));
    let w = &mut t.window;
    assert!(!w.pinch(Began, 0.));
    w.pointer_moved([13., 17.]);
    w.set_modifiers(Modifiers {
        shift: true,
        ..Default::default()
    });
    assert!(!w.pinch(Began, 0.));
    assert!(!w.pinch(Changed, f64::NAN));
    assert!(!w.pinch(Changed, f64::INFINITY));
    assert!(w.pinch(Changed, -0.25));
    assert!(!w.pinch(Ended, 0.));
    w.pointer_left();
    assert!(!w.pinch(Changed, 0.1));
    assert_eq!(
        take(&log),
        "capture Began 0 bubble capture Changed -0.25 capture Ended 0 bubble"
    );
}

#[test]
fn a_test_can_zoom_a_named_element_and_observe_the_new_label() {
    use crate::{Find, PinchPhase, TestUi};
    struct Page(Value<f64>);
    impl View for Page {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text(|this, out| write!(out, "{}%", this.0.get()))
                .key("scale")
                .on_pinch(|this, event, cx| {
                    this.0.update(|scale| *scale *= 1. + event.delta);
                    cx.prevent_default();
                });
        }
    }
    let mut ui = TestUi::new(Page(Value::new(100.)), [200., 100.]);
    assert!(ui.pinch(Find::key("scale"), PinchPhase::Changed, 0.25));
    assert!(ui.has("125%"));
}
