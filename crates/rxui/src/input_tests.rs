use crate::FixedMeasure as Measure;
use crate::*;
#[derive(Default)]
struct Demo {
    trace: Vec<&'static str>,
    capture: bool,
    hide: bool,
    clicks: usize,
    moves: usize,
    cancels: Vec<PointerCancelReason>,
    prevent: bool,
}
impl View for Demo {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut root = column()
            .size(200., 100.)
            .on_pointer_down_capture(cx.listener(|s, _, _| s.trace.push("root capture")))
            .on_pointer_down(cx.listener(|s, _, _| s.trace.push("root bubble")))
            .on_key_down(cx.listener(|s, e: &KeyInput, _| {
                s.trace.push("root key");
                if s.prevent {
                    e.prevent_default();
                }
            }));
        if !self.hide {
            root = root.child(
                column()
                    .key("parent")
                    .size(100., 100.)
                    .on_pointer_down_capture(cx.listener(|s, _, _| s.trace.push("parent capture")))
                    .on_pointer_down(cx.listener(|s, _, _| s.trace.push("parent bubble")))
                    .child(
                        button("drag")
                            .key("target")
                            .size(50., 30.)
                            .cursor(Cursor::ResizeHorizontal)
                            .on_click(cx.listener(|s, _, _| s.clicks += 1))
                            .on_pointer_down(cx.listener(|s, e: &PointerInput, _| {
                                s.trace.push("target");
                                if s.capture {
                                    e.capture_pointer();
                                    e.focus();
                                }
                                if s.prevent {
                                    e.prevent_default();
                                }
                            }))
                            .on_pointer_move(cx.listener(|s, e: &PointerInput, _| {
                                s.moves += 1;
                                if e.press_position.is_some() {
                                    assert_eq!(
                                        e.local_position,
                                        [e.position[0] - e.bounds.x, e.position[1] - e.bounds.y]
                                    );
                                }
                            }))
                            .on_pointer_cancel(cx.listener(|s, e: &PointerInput, _| {
                                s.cancels.push(e.cancel_reason.unwrap())
                            })),
                    ),
            );
        }
        root
    }
}
fn setup() -> (Runtime, Entity<Demo>, Ui) {
    let mut r = Runtime::new();
    let e = r.update(|cx| cx.new(|_| Demo::default()));
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    (r, e, ui)
}
fn prepare(r: &mut Runtime, ui: &mut Ui) {
    ui.prepare(r, [200., 100.], &mut Measure).unwrap();
}
#[test]
fn input_routes_capture_target_bubble_and_preserves_button_defaults() {
    let (mut r, e, mut ui) = setup();
    ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
        .unwrap();
    r.update(|cx| {
        assert_eq!(
            e.read(cx).trace,
            vec![
                "root capture",
                "parent capture",
                "target",
                "parent bubble",
                "root bubble"
            ]
        )
    });
    prepare(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Released([10., 10.]))
        .unwrap();
    r.update(|cx| assert_eq!(e.read(cx).clicks, 1));
}
#[test]
fn explicit_capture_moves_outside_then_escape_removal_and_deactivation_cancel() {
    let (mut r, e, mut ui) = setup();
    r.update(|cx| e.update(cx, |s, _| s.capture = true));
    prepare(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
        .unwrap();
    let target = ui.captured_pointer().unwrap();
    prepare(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Moved([180., 80.]))
        .unwrap();
    assert_eq!(ui.captured_pointer(), Some(target));
    assert_eq!(ui.cursor(), Cursor::ResizeHorizontal);
    prepare(&mut r, &mut ui);
    ui.key(
        &mut r,
        KeyEvent {
            physical_key: Default::default(),
            key: KeyboardKey::Escape,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        },
    )
    .unwrap();
    assert_eq!(ui.captured_pointer(), None);
    prepare(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
        .unwrap();
    r.update(|cx| e.update(cx, |s, _| s.hide = true));
    prepare(&mut r, &mut ui);
    assert_eq!(ui.captured_pointer(), None);
    r.update(|cx| {
        let s = e.read(cx);
        assert_eq!(s.moves, 1);
        assert_eq!(
            s.cancels,
            vec![
                PointerCancelReason::Escape,
                PointerCancelReason::TargetUnavailable
            ]
        );
    });
    r.update(|cx| e.update(cx, |s, _| s.hide = false));
    prepare(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
        .unwrap();
    ui.set_active(false);
    assert!(ui.needs_prepare(&r).unwrap());
    prepare(&mut r, &mut ui);
    r.update(|cx| assert_eq!(e.read(cx).cancels.last(), Some(&PointerCancelReason::Host)));
}
#[test]
fn prevent_default_does_not_stop_route_and_capture_is_per_placement() {
    let (mut r, e, mut ui) = setup();
    let mut other = Ui::new(&mut r, e.clone()).unwrap();
    r.update(|cx| {
        e.update(cx, |s, _| {
            s.capture = true;
            s.prevent = true;
        })
    });
    prepare(&mut r, &mut ui);
    prepare(&mut r, &mut other);
    ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
        .unwrap();
    assert!(ui.captured_pointer().is_some());
    assert_eq!(other.captured_pointer(), None);
    prepare(&mut r, &mut ui);
    let result = ui
        .key(
            &mut r,
            KeyEvent {
                physical_key: Default::default(),
                key: KeyboardKey::ArrowRight,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            },
        )
        .unwrap();
    assert!(result.default_prevented);
    prepare(&mut r, &mut ui);
    ui.pointer(&mut r, PointerEvent::Released([10., 10.]))
        .unwrap();
    r.update(|cx| {
        let s = e.read(cx);
        assert_eq!(s.clicks, 0);
        assert!(s.trace.contains(&"root bubble"));
    });
}
#[test]
fn secondary_button_does_not_activate_or_change_control_focus() {
    let (mut r, e, mut ui) = setup();
    ui.pointer(
        &mut r,
        PointerEvent::Down {
            position: [10., 10.],
            button: PointerButton::Secondary,
            modifiers: Modifiers::default(),
        },
    )
    .unwrap();
    assert_eq!(ui.focused_element(), None);
    prepare(&mut r, &mut ui);
    ui.pointer(
        &mut r,
        PointerEvent::Up {
            position: [10., 10.],
            button: PointerButton::Secondary,
            modifiers: Modifiers::default(),
        },
    )
    .unwrap();
    r.update(|cx| assert_eq!(e.read(cx).clicks, 0));
}

#[test]
fn stopping_propagation_keeps_button_default_and_custom_focusable_routes_keys() {
    struct Controls {
        trace: Vec<&'static str>,
        clicks: u32,
        mode: u8,
    }
    impl View for Controls {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let mut target = if self.mode == 0 {
                button("Target").on_click(cx.listener(|s, _, _| s.clicks += 1))
            } else {
                column().focusable(true)
            };
            target = target
                .size(100., 40.)
                .on_pointer_down(cx.listener(|s, e: &PointerInput, _| {
                    s.trace.push("target");
                    e.stop_propagation();
                }))
                .on_key_down(cx.listener(|s, e: &KeyInput, _| {
                    s.trace.push("target key");
                    e.stop_propagation();
                    e.prevent_default();
                }));
            column()
                .size(200., 100.)
                .child(target)
                .on_pointer_down(cx.listener(|s, _, _| s.trace.push("root")))
                .on_key_down(cx.listener(|s, _, _| s.trace.push("root key")))
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Controls {
            trace: Vec::new(),
            clicks: 0,
            mode: 0,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    for mode in [0, 1] {
        r.update(|cx| {
            e.update(cx, |s, _| {
                s.mode = mode;
                s.trace.clear();
            })
        });
        ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
            .unwrap();
        assert!(ui.focused_element().is_some());
        ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        ui.pointer(&mut r, PointerEvent::Released([10., 10.]))
            .unwrap();
        ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        let result = ui
            .key(
                &mut r,
                KeyEvent {
                    physical_key: Default::default(),
                    key: KeyboardKey::Character("x".into()),
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::default(),
                },
            )
            .unwrap();
        assert!(result.default_prevented);
        r.update(|cx| {
            let s = e.read(cx);
            assert_eq!(s.trace, ["target", "target key"]);
            assert_eq!(s.clicks, 1);
        });
    }
}
#[test]
fn hidden_inert_and_pointer_disabled_ancestors_cancel_custom_capture() {
    struct Drag {
        unavailable: u8,
        cancels: usize,
    }
    impl View for Drag {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .size(200., 100.)
                .inert(self.unavailable == 1)
                .pointer_events(if self.unavailable == 2 {
                    PointerEvents::None
                } else {
                    PointerEvents::Auto
                })
                .layout(|s| {
                    if self.unavailable == 3 {
                        s.display = taffy::Display::None;
                    }
                })
                .child(
                    column()
                        .size(100., 40.)
                        .on_pointer_down(cx.listener(|_, e: &PointerInput, _| e.capture_pointer()))
                        .on_pointer_cancel(cx.listener(|s, e: &PointerInput, _| {
                            assert_eq!(
                                e.cancel_reason,
                                Some(PointerCancelReason::TargetUnavailable)
                            );
                            s.cancels += 1;
                        })),
                )
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| {
        cx.new(|_| Drag {
            unavailable: 0,
            cancels: 0,
        })
    });
    let mut ui = Ui::new(&mut r, e.clone()).unwrap();
    for mode in [1, 2, 3] {
        r.update(|cx| e.update(cx, |s, _| s.unavailable = 0));
        ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
            .unwrap();
        assert!(ui.captured_pointer().is_some());
        r.update(|cx| e.update(cx, |s, _| s.unavailable = mode));
        ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        assert_eq!(ui.captured_pointer(), None);
    }
    r.update(|cx| assert_eq!(e.read(cx).cancels, 3));
}
#[test]
fn capture_requested_during_secondary_motion_releases_on_secondary_up() {
    struct Drag;
    impl View for Drag {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .size(100., 100.)
                .on_pointer_move(cx.listener(|_, e: &PointerInput, _| {
                    if e.buttons.contains(PointerButton::Secondary) {
                        e.capture_pointer();
                    }
                }))
        }
    }
    let mut r = Runtime::new();
    let e = r.update(|cx| cx.new(|_| Drag));
    let mut ui = Ui::new(&mut r, e).unwrap();
    ui.prepare(&mut r, [100.; 2], &mut Measure).unwrap();
    ui.pointer(
        &mut r,
        PointerEvent::Down {
            position: [10.; 2],
            button: PointerButton::Secondary,
            modifiers: Modifiers::default(),
        },
    )
    .unwrap();
    ui.pointer(&mut r, PointerEvent::Moved([20.; 2])).unwrap();
    assert!(ui.captured_pointer().is_some());
    ui.pointer(
        &mut r,
        PointerEvent::Up {
            position: [200.; 2],
            button: PointerButton::Secondary,
            modifiers: Modifiers::default(),
        },
    )
    .unwrap();
    assert_eq!(ui.captured_pointer(), None);
}
#[derive(Default)]
struct Hovering {
    log: Vec<(&'static str, bool)>,
    wheel: Vec<(&'static str, [f32; 2])>,
    clicks: Vec<u8>,
    prevent_wheel: bool,
    show_inner: bool,
}
impl View for Hovering {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let mut outer = column()
            .key("outer")
            .size(100., 100.)
            .scroll_y()
            .on_hover(cx.listener(|s, e: &HoverEvent, _| s.log.push(("outer", e.hovered))))
            .on_wheel(cx.listener(|s, e: &WheelInput, _| {
                s.wheel.push(("outer", e.delta));
            }))
            .on_pointer_down(cx.listener(|s, e: &PointerInput, _| s.clicks.push(e.click_count)))
            .child(column().height(300.));
        if self.show_inner {
            outer = outer.child(
                column()
                    .key("inner")
                    .absolute()
                    .size(40., 40.)
                    .on_hover(cx.listener(|s, e: &HoverEvent, _| s.log.push(("inner", e.hovered))))
                    .on_wheel(cx.listener(|s, e: &WheelInput, _| {
                        s.wheel.push(("inner", e.delta));
                        if s.prevent_wheel {
                            e.prevent_default();
                            e.stop_propagation();
                        }
                    })),
            );
        }
        row().size(200., 200.).child(outer)
    }
}
#[test]
fn hover_enter_and_leave_follow_the_hit_subtree_and_removal() {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Hovering {
            show_inner: true,
            ..Default::default()
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    let take = |runtime: &mut Runtime| {
        runtime.update(|cx| root.update(cx, |s, _| std::mem::take(&mut s.log)))
    };
    ui.pointer(&mut runtime, PointerEvent::Moved([10., 10.]))
        .unwrap();
    assert_eq!(take(&mut runtime), [("outer", true), ("inner", true)]);
    ui.pointer(&mut runtime, PointerEvent::Moved([12., 12.]))
        .unwrap();
    assert_eq!(take(&mut runtime), []);
    ui.pointer(&mut runtime, PointerEvent::Moved([60., 60.]))
        .unwrap();
    assert_eq!(take(&mut runtime), [("inner", false)]);
    ui.pointer(&mut runtime, PointerEvent::Moved([150., 150.]))
        .unwrap();
    assert_eq!(take(&mut runtime), [("outer", false)]);
    ui.pointer(&mut runtime, PointerEvent::Moved([10., 10.]))
        .unwrap();
    ui.pointer(&mut runtime, PointerEvent::Left).unwrap();
    assert_eq!(
        take(&mut runtime),
        [
            ("outer", true),
            ("inner", true),
            ("inner", false),
            ("outer", false)
        ]
    );
    // Removing a hovered element delivers its leave during preparation.
    ui.pointer(&mut runtime, PointerEvent::Moved([10., 10.]))
        .unwrap();
    take(&mut runtime);
    runtime.update(|cx| root.update(cx, |s, _| s.show_inner = false));
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    assert_eq!(take(&mut runtime), [("inner", false)]);
    // Losing native activation leaves everything.
    ui.set_active(false);
    assert!(ui.needs_prepare(&runtime).unwrap());
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    assert_eq!(take(&mut runtime), [("outer", false)]);
}
#[test]
fn wheel_listeners_bubble_and_can_prevent_default_scrolling() {
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Hovering {
            show_inner: true,
            ..Default::default()
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    let offset = |ui: &Ui| {
        ui.elements()
            .find(|e| e.key == Some(&"outer".into()))
            .unwrap()
            .scroll_offset[1]
    };
    let result = ui
        .wheel(&mut runtime, [10., 10.], [0., 30.], Modifiers::default())
        .unwrap();
    assert!(result.changed && !result.default_prevented);
    assert_eq!(offset(&ui), 30.);
    assert_eq!(
        runtime.update(|cx| root.read(cx).wheel.clone()),
        [("inner", [0., 30.]), ("outer", [0., 30.])]
    );
    runtime.update(|cx| {
        root.update(cx, |s, _| {
            s.prevent_wheel = true;
            s.wheel.clear();
        })
    });
    ui.prepare(&mut runtime, [200., 200.], &mut Measure)
        .unwrap();
    // The inner box scrolled up by 30 along with the content.
    let result = ui
        .wheel(&mut runtime, [10., 5.], [0., 30.], Modifiers::default())
        .unwrap();
    assert!(result.default_prevented);
    assert_eq!(offset(&ui), 30.);
    assert_eq!(
        runtime.update(|cx| root.read(cx).wheel.clone()),
        [("inner", [0., 30.])]
    );
    assert!(matches!(
        ui.wheel(&mut runtime, [f32::NAN, 0.], [0., 1.], Modifiers::default()),
        Err(UiError::InvalidGeometry)
    ));
}
#[derive(Default)]
struct Pinching {
    log: Vec<(&'static str, EventPhase, [f32; 2], f32)>,
    stop: bool,
}
impl View for Pinching {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let listen = |name| {
            cx.listener(move |s: &mut Self, e: &PinchInput, _| {
                s.log.push((name, e.phase, e.local_position, e.delta));
                if s.stop {
                    e.stop_propagation();
                }
            })
        };
        let inner = column().absolute().left(20.).size(40., 40.);
        let content = column().height(300.).child(inner.on_pinch(listen("inner")));
        let outer = column().key("outer").size(100., 100.).scroll_y();
        let outer = outer.on_pinch(listen("outer")).child(content);
        row().size(200., 200.).child(outer)
    }
}
#[test]
fn a_pinch_bubbles_from_the_pointer_and_scrolls_nothing() {
    let mut test = TestUi::with_measure([200, 200], Pinching::default(), Measure).unwrap();
    let phase = PinchPhase::Changed;
    assert!(test.pinch([30., 10.], 0.25, phase).unwrap());
    let log = test.read(|s| s.log.clone());
    let inner = ("inner", EventPhase::Target, [10., 10.], 0.25);
    assert_eq!(
        log,
        [inner, ("outer", EventPhase::Bubble, [30., 10.], 0.25)]
    );
    let outer = test.element("outer").unwrap().unwrap();
    assert_eq!(outer.scroll_offset, [0.; 2]);

    let root = test.entity().clone();
    test.runtime()
        .update(|cx| root.update(cx, |s, _| s.stop = true));
    assert!(test.pinch([30., 10.], 0.25, phase).unwrap());
    assert_eq!(test.read(|s| s.log.len()), 3);
    // Nobody listens there.
    assert!(!test.pinch([150., 10.], 0.25, phase).unwrap());
    for (position, delta) in [([f32::NAN, 0.], 0.), ([0.; 2], f32::INFINITY)] {
        let error = test.pinch(position, delta, phase);
        assert!(matches!(error, Err(UiError::InvalidGeometry)));
    }
}
#[test]
fn pointer_payloads_carry_the_host_click_count_on_primary_presses() {
    struct Measure2;
    impl TextMeasure for Measure2 {
        fn measure(&mut self, _: ElementId, _: TextRequest<'_>) -> Result<[f32; 2], UiError> {
            Ok([0.; 2])
        }
    }
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| cx.new(|_| Hovering::default()));
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [200., 200.], &mut Measure2)
        .unwrap();
    for count in [1, 2, 3] {
        ui.pointer_with_text_clicks(
            &mut runtime,
            PointerEvent::Pressed([60., 60.]),
            &mut Measure2,
            false,
            count,
        )
        .unwrap();
        ui.pointer(&mut runtime, PointerEvent::Released([60., 60.]))
            .unwrap();
    }
    ui.pointer(&mut runtime, PointerEvent::Pressed([60., 60.]))
        .unwrap();
    assert_eq!(
        runtime.update(|cx| root.read(cx).clicks.clone()),
        [1, 2, 3, 1]
    );
}

#[test]
fn unchanged_pointer_listener_needs_no_evaluation_or_redraw() {
    struct Tracker {
        dragging: bool,
        moves: u32,
    }
    impl View for Tracker {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .size(100., 100.)
                .on_pointer_move(cx.listener(|this, _: &PointerInput, cx| {
                    if this.dragging {
                        this.moves += 1;
                    } else {
                        cx.unchanged();
                    }
                }))
        }
    }
    let mut runtime = Runtime::new();
    let root = runtime.update(|cx| {
        cx.new(|_| Tracker {
            dragging: false,
            moves: 0,
        })
    });
    let mut ui = Ui::new(&mut runtime, root.clone()).unwrap();
    ui.prepare(&mut runtime, [100., 100.], &mut Measure)
        .unwrap();
    ui.pointer(&mut runtime, PointerEvent::Moved([10., 10.]))
        .unwrap();
    ui.prepare(&mut runtime, [100., 100.], &mut Measure)
        .unwrap();
    let stats = ui.stats();
    assert!(
        !ui.pointer(&mut runtime, PointerEvent::Moved([20., 10.]))
            .unwrap()
    );
    assert!(!ui.needs_prepare(&runtime).unwrap());
    runtime.update(|cx| root.update(cx, |this, _| this.dragging = true));
    ui.prepare(&mut runtime, [100., 100.], &mut Measure)
        .unwrap();
    assert!(
        ui.pointer(&mut runtime, PointerEvent::Moved([30., 10.]))
            .unwrap()
    );
    assert!(ui.needs_prepare(&runtime).unwrap());
    ui.prepare(&mut runtime, [100., 100.], &mut Measure)
        .unwrap();
    assert_eq!(
        ui.stats().component_evaluations,
        stats.component_evaluations + 2
    );
    assert_eq!(runtime.update(|cx| root.read(cx).moves), 1);
}

#[test]
fn raw_keyboard_routes_capture_and_release_without_commands_or_escape_defaults() {
    struct Run;
    impl Command for Run {}
    struct Raw {
        raw: bool,
        keys: Vec<KeyEvent>,
        commands: usize,
        prevent: bool,
    }
    impl View for Raw {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .raw_keyboard(self.raw)
                .on_command(cx.command(Run, |s, _, _| s.commands += 1))
                .on_key_down_capture(cx.listener(|s, e: &KeyInput, _| {
                    s.keys.push(e.event.clone());
                    if s.prevent {
                        e.prevent_default();
                    }
                }))
                .on_key_up_capture(cx.listener(|s, e: &KeyInput, _| s.keys.push(e.event.clone())))
                .child(button("Target").size(80., 30.).on_pointer_down(cx.listener(
                    |_, e: &PointerInput, _| {
                        e.capture_pointer();
                        e.focus();
                    },
                )))
        }
    }
    let mut r = Runtime::new();
    let entity = r.update(|cx| {
        cx.set_keymap(Keymap::new().bind::<Run>(Shortcut::primary("q")));
        cx.new(|_| Raw {
            raw: true,
            keys: Vec::new(),
            commands: 0,
            prevent: false,
        })
    });
    let mut ui = Ui::new(&mut r, entity.clone()).unwrap();
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    ui.pointer(&mut r, PointerEvent::Pressed([10., 10.]))
        .unwrap();
    assert!(ui.captured_pointer().is_some());
    for (key, physical_key) in [
        (KeyboardKey::Tab, PhysicalKey::Tab),
        (KeyboardKey::Escape, PhysicalKey::Escape),
        (KeyboardKey::Enter, PhysicalKey::Enter),
        (KeyboardKey::Shift, PhysicalKey::ShiftLeft),
        (KeyboardKey::Control, PhysicalKey::ControlRight),
        (KeyboardKey::Character("q".into()), PhysicalKey::KeyQ),
    ] {
        ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        let event = KeyEvent {
            key,
            physical_key,
            pressed: true,
            repeat: false,
            modifiers: Shortcut::primary("q").chords()[0].modifiers,
        };
        assert!(ui.key(&mut r, event.clone()).unwrap().default_prevented);
        assert!(
            ui.key(
                &mut r,
                KeyEvent {
                    pressed: false,
                    ..event
                }
            )
            .unwrap()
            .default_prevented
        );
    }
    assert!(ui.captured_pointer().is_some());
    r.update(|cx| {
        let state = entity.read(cx);
        assert_eq!(state.commands, 0);
        assert_eq!(state.keys.len(), 12);
        assert_eq!(state.keys[10].physical_key, PhysicalKey::KeyQ);
    });
    // Capture + prevent_default covers individual keys without raw mode too.
    r.update(|cx| {
        entity.update(cx, |s, _| {
            s.raw = false;
            s.prevent = true;
        })
    });
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    let key = KeyEvent {
        key: KeyboardKey::Escape,
        physical_key: PhysicalKey::Escape,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    assert!(ui.key(&mut r, key.clone()).unwrap().default_prevented);
    assert!(ui.captured_pointer().is_some());
    // Releases remain observable even after a custom host has deactivated its UI.
    ui.set_active(false);
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    assert!(!ui.key(&mut r, key.clone()).unwrap().changed);
    assert!(
        ui.key(
            &mut r,
            KeyEvent {
                pressed: false,
                ..key
            }
        )
        .unwrap()
        .changed
    );
}

#[test]
fn cancelled_button_release_reaches_capture_without_clicking_and_clears_buttons() {
    #[derive(Default)]
    struct Buttons {
        ups: Vec<(PointerButton, PointerButtons)>,
        clicks: usize,
        cancels: usize,
    }
    impl View for Buttons {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            button("Capture")
                .size(100., 40.)
                .on_pointer_down(cx.listener(|_, e: &PointerInput, _| e.capture_pointer()))
                .on_pointer_up(
                    cx.listener(|s, e: &PointerInput, _| {
                        s.ups.push((e.button.unwrap(), e.buttons))
                    }),
                )
                .on_pointer_cancel(cx.listener(|s, _, _| s.cancels += 1))
                .on_click(cx.listener(|s, _, _| s.clicks += 1))
        }
    }
    let mut r = Runtime::new();
    let entity = r.update(|cx| cx.new(|_| Buttons::default()));
    let mut ui = Ui::new(&mut r, entity.clone()).unwrap();
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    for button in PointerButton::ALL {
        ui.pointer(
            &mut r,
            PointerEvent::Down {
                position: [10., 10.],
                button,
                modifiers: Default::default(),
            },
        )
        .unwrap();
    }
    for button in PointerButton::ALL {
        ui.pointer(
            &mut r,
            PointerEvent::CancelledUp {
                position: [180., 80.],
                button,
                modifiers: Default::default(),
            },
        )
        .unwrap();
    }
    ui.pointer(&mut r, PointerEvent::Cancelled).unwrap();
    ui.set_active(false);
    assert!(ui.captured_pointer().is_none());
    r.update(|cx| {
        let state = entity.read(cx);
        assert_eq!(state.clicks, 0);
        assert_eq!(state.ups.len(), PointerButton::ALL.len());
        assert!(!state.ups.last().unwrap().1.any());
        assert_eq!(state.cancels, 1);
    });
}

#[test]
fn back_and_forward_presses_reach_an_ancestor_without_activating_controls() {
    #[derive(Default)]
    struct History {
        steps: Vec<PointerButton>,
        clicks: usize,
    }
    impl View for History {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            column()
                .on_pointer_down(cx.listener(|s, e: &PointerInput, _| {
                    if let Some(b @ (PointerButton::Back | PointerButton::Forward)) = e.button {
                        s.steps.push(b);
                    }
                }))
                .child(
                    button("Open")
                        .size(100., 40.)
                        .on_click(cx.listener(|s, _, _| s.clicks += 1)),
                )
        }
    }
    let mut r = Runtime::new();
    let entity = r.update(|cx| cx.new(|_| History::default()));
    let mut ui = Ui::new(&mut r, entity.clone()).unwrap();
    ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
    for button in [PointerButton::Back, PointerButton::Forward] {
        let (position, modifiers) = ([10., 10.], Default::default());
        for event in [
            PointerEvent::Down {
                position,
                button,
                modifiers,
            },
            PointerEvent::Up {
                position,
                button,
                modifiers,
            },
        ] {
            ui.pointer(&mut r, event).unwrap();
            ui.prepare(&mut r, [200., 100.], &mut Measure).unwrap();
        }
    }
    assert_eq!(ui.focused_element(), None);
    r.update(|cx| {
        let state = entity.read(cx);
        assert_eq!(state.steps, [PointerButton::Back, PointerButton::Forward]);
        assert_eq!(state.clicks, 0);
    });
}
#[test]
fn repeated_listeners_run_in_order_and_share_one_event() {
    #[derive(Default)]
    struct Log(Vec<&'static str>);
    impl View for Log {
        fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
            let target = button("Target")
                .size(100., 40.)
                .on_pointer_down(cx.listener(|s, e: &PointerInput, _| {
                    s.0.push("down 1");
                    e.stop_propagation();
                    e.prevent_default();
                }))
                .on_pointer_down(cx.listener(|s, _, _| s.0.push("down 2")))
                .on_hover(cx.listener(|s, _, _| s.0.push("hover 1")))
                .on_hover(cx.listener(|s, _, _| s.0.push("hover 2")))
                .on_key_down(cx.listener(|s, _, _| s.0.push("key 1")))
                .on_key_down(cx.listener(|s, e: &KeyInput, _| {
                    s.0.push("key 2");
                    e.prevent_default();
                }))
                .on_click(cx.listener(|s, _, _| s.0.push("click 1")))
                .on_click(cx.listener(|s, _, _| s.0.push("click 2")))
                .on_click(cx.listener(|s, _, _| s.0.push("click 3")));
            let input = text_input("")
                .key("input")
                .on_change(cx.listener(|s, _, _| s.0.push("change 1")))
                .on_change(cx.listener(|s, _, _| s.0.push("change 2")))
                .on_submit(cx.listener(|s, _, _| s.0.push("submit 1")))
                .on_submit(cx.listener(|s, _, _| s.0.push("submit 2")));
            column()
                .on_pointer_down(cx.listener(|s, _, _| s.0.push("root")))
                .on_key_down(cx.listener(|s, _, _| s.0.push("root key")))
                .child(target.key("target"))
                .child(input)
        }
    }
    let mut test = TestUi::with_measure([200, 200], Log::default(), Measure).unwrap();
    let log = |test: &mut TestUi<Log, Measure>| {
        let entity = test.entity().clone();
        test.runtime()
            .update(|cx| entity.update(cx, |s, _| std::mem::take(&mut s.0)))
    };
    // The prevented default of the first listener keeps the button from clicking.
    test.click("target").unwrap();
    assert_eq!(log(&mut test), ["hover 1", "hover 2", "down 1", "down 2"]);
    let id = test.element("target").unwrap().unwrap().id;
    test.semantic_action(SemanticAction::Focus(id)).unwrap();
    test.semantic_action(SemanticAction::Activate(id)).unwrap();
    assert_eq!(log(&mut test), ["click 1", "click 2", "click 3"]);
    let result = test
        .key(KeyEvent {
            physical_key: Default::default(),
            key: KeyboardKey::Enter,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        })
        .unwrap();
    assert!(result.changed && result.default_prevented);
    assert_eq!(log(&mut test), ["key 1", "key 2", "root key"]);
    let id = test.element("input").unwrap().unwrap().id;
    test.semantic_action(SemanticAction::SetValue {
        target: id,
        value: "x".into(),
    })
    .unwrap();
    test.semantic_action(SemanticAction::Focus(id)).unwrap();
    test.text_input(TextInputEvent::Submit).unwrap();
    assert_eq!(
        log(&mut test),
        ["change 1", "change 2", "submit 1", "submit 2"]
    );
}
#[test]
fn a_combined_result_is_handled_if_any_listener_handled_the_event() {
    use Dispatch::{Handled, TargetGone, Unchanged};
    let mut runtime = Runtime::new();
    for (results, combined) in [
        ([Handled, TargetGone], Handled),
        ([TargetGone, Handled], Handled),
        ([Unchanged, Handled], Handled),
        ([TargetGone, Unchanged], Unchanged),
        ([Unchanged, TargetGone], Unchanged),
        ([TargetGone, TargetGone], TargetGone),
    ] {
        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut slot = None;
        for result in results {
            let runs = runs.clone();
            Listener::append(
                &mut slot,
                Listener::new(move |_: &(), _| {
                    runs.set(runs.get() + 1);
                    Ok(result)
                }),
            );
        }
        let result = runtime.update(|cx| slot.unwrap().dispatch(&(), cx));
        assert_eq!((result, runs.get()), (Ok(combined), 2));
    }
}
