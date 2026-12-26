//! Many random changes. After each, the screen has to be that of a new window.
use super::{
    Test,
    layout::Random,
    lists::{Signal, signal},
};
use crate::{
    Image, Key, ListValue, Selection, Ui, Value, View,
    scene::{Color, VideoId},
};
use std::fmt::Write;

struct Everything {
    signals: ListValue<Signal>,
    selection: Selection,
    filter: Value<usize>,
    open: Value<bool>,
    popup: Value<bool>,
    width: Value<f32>,
    image: Value<Option<Image>>,
    fade: Value<f32>,
    title: Value<String>,
    plain: usize,
}
impl View for Everything {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(4.).gap(2.).show(|ui| {
            ui.row().background(Color::theme(0)).show(|ui| {
                ui.label(&self.title);
                ui.button("button");
            });
            ui.when(
                |this| this.open.get(),
                |this, ui| {
                    ui.label(&this.title).background(Color::theme(3));
                    ui.row()
                        .shadow(crate::Shadow::new(Color::theme(4)).blur(4.))
                        .show(|ui| {
                            ui.label("inside");
                            ui.label(&this.width);
                        });
                },
            );
            ui.stack().show(|ui| {
                ui.block()
                    .width(&self.width)
                    .height(12.)
                    .background(Color::theme(5));
                ui.label("over").opacity(&self.fade);
            });
            ui.part(|this, ui| {
                for i in 0..this.plain {
                    let n = i * 7 % this.plain;
                    ui.label(format!("p{n}")).key(n);
                }
            });
            let filter = self.filter.clone();
            let some = self.signals.derive_list(move |rows| {
                let n = filter.get();
                rows.retain(|r| r.name.len() != n);
                if n == 1 {
                    rows.reverse();
                }
            });
            ui.row().show(|ui| {
                ui.column().show(|ui| {
                    ui.each(&self.signals, |ui| {
                        ui.row()
                            .bind_background(|this, s| match this.selection.is_selected(s) {
                                true => Color::theme(1),
                                false => Color::NONE,
                            })
                            .show(|ui| {
                                ui.text(|_, s, out| out.push(&s.name));
                                ui.text(|_, s, out| write!(out, ":{}", s.voltage.get()));
                                ui.image(None)
                                    .bind_image(|this, s| {
                                        this.image.get().filter(|_| s.voltage.get() > 300.)
                                    })
                                    .height(8.);
                                ui.when(
                                    |_, s| s.voltage.get() > 500.,
                                    |_, _, ui| {
                                        ui.label("!");
                                    },
                                );
                            });
                    });
                });
                ui.scroll().height(150.).width(150.).show(|ui| {
                    ui.each(&some, |ui| {
                        ui.text(|_, s, out| write!(out, "{}", s.voltage.get()))
                            .width(100.);
                    });
                });
            });
            ui.row().gap(3.).show(|ui| {
                ui.text_input(&self.title).width(70.);
                ui.video(&VideoId(1)).width(&self.width).height(20.);
                ui.image(&self.image).max_width(40.);
                ui.when(
                    |this| this.open.get(),
                    |_, ui| {
                        ui.video(&VideoId(2)).width(9.).height(9.);
                    },
                );
                ui.popup(&self.popup, |this, ui| {
                    ui.each(&this.signals, |ui| {
                        ui.text(|_, s, out| out.push(&s.name));
                    });
                    ui.label(&this.width).background(Color::theme(6));
                    ui.text_input(&this.title);
                    ui.video(&VideoId(3)).height(5.);
                })
                .distance(1.)
                .match_width();
            });
            ui.label("last");
        });
    }
}

fn some_image(n: u32) -> Option<Image> {
    let image = |[w, h]: [u32; 2]| Image::from_rgba([w, h], vec![9; (w * h) as usize * 4]).unwrap();
    (n > 0).then(|| image([n * 30, 20]))
}
fn everything(r: &mut Random) -> Test<Everything> {
    #[cfg_attr(not(feature = "accessibility"), expect(unused_mut))]
    let mut t = Test::new(Everything {
        signals: ListValue::from_iter((0..r.below(12)).map(|i| signal(&format!("s{i}"), i.into()))),
        selection: Selection::new(),
        filter: Value::new(0),
        open: Value::new(false),
        popup: Value::new(false),
        width: Value::new(30.),
        image: Value::new(None),
        fade: Value::new(0.5),
        title: Value::new("title".to_owned()),
        plain: 3,
    });
    #[cfg(feature = "accessibility")]
    t.start();
    t
}

#[test]
fn a_changed_window_looks_like_a_new_one() {
    for seed in 0..60 {
        let r = &mut Random(seed * 77 + 5);
        let mut t = everything(r);
        super::logged();
        let styles = t.window.tree.styles.len();
        for step in 0..60 {
            let mut done = String::new();
            for _ in 0..=r.below(4) {
                let what = r.below(14);
                write!(done, " {what}").unwrap();
                t.view.update(|v, cx| {
                    let n = v.signals.len() as u32;
                    let some = |r: &mut Random| r.below(n.max(1)) as usize;
                    match what {
                        0 => {
                            let at = r.below(n + 1) as usize;
                            let name = "n".repeat(r.below(5) as usize);
                            v.signals.insert(at, signal(&name, r.below(900).into()));
                        }
                        1 if n > 0 => {
                            v.signals.remove_at(some(r));
                        }
                        2 if n > 0 => v.signals.move_row(some(r), some(r)),
                        3 if n > 0 => v
                            .signals
                            .set_at(some(r), signal("set", r.below(900).into())),
                        4 | 5 if n > 0 => {
                            let row = v.signals.get_at(some(r)).unwrap();
                            row.voltage
                                .set(f64::from(r.below(2000)) * 10f64.powi(some(r) as i32 % 5));
                        }
                        6 => v.filter.set(r.below(4) as usize),
                        7 => v.open.toggle(),
                        8 => v.width.set(r.below(200) as f32),
                        9 => v.fade.set(r.below(5) as f32 / 4.),
                        12 => v.popup.toggle(),
                        13 => v.image.set(some_image(r.below(4))),
                        10 => v.title.set("t".repeat(r.below(40) as usize)),
                        11 => {
                            v.plain = r.below(9) as usize;
                            cx.notify();
                            if n > 0 {
                                let row = v.signals.get_at(some(r)).unwrap();
                                v.selection.select(&row);
                            }
                        }
                        _ => {}
                    }
                });
            }
            t.frame();
            t.compare_with_new(&format!("seed {seed}, step {step}, changes{done}"));
            #[cfg(feature = "accessibility")]
            t.compare_access(&format!("seed {seed}, step {step}, changes{done}"));
        }
        assert_eq!(super::logged(), [""; 0], "seed {seed}");
        let now = t.window.tree.styles.len();
        assert!(
            now < styles + 40,
            "styles are given back: {styles}, now {now}"
        );
    }
}

#[test]
fn scrolling_and_resizing_leave_the_same_as_a_full_write() {
    for seed in 0..60 {
        let r = &mut Random(seed * 31 + 9);
        let mut t = everything(r);
        for i in 0..60 {
            t.view
                .peek(|v| v.signals.push(signal("many", f64::from(i))));
        }
        for step in 0..80 {
            for _ in 0..=r.below(3) {
                match r.below(8) {
                    5 => {
                        // Keys go to buttons, inputs and the popup.
                        let keys = [Key::Tab, Key::Tab, Key::Left, Key::Backspace, Key::Escape];
                        t.window.key_pressed(keys[r.below(5) as usize]);
                        t.window.text_committed(["a", "bc "][r.below(2) as usize]);
                        if r.below(3) == 0 {
                            t.view.peek(|v| v.popup.set(true));
                        }
                    }
                    0 => {
                        let size = [100. + r.below(400) as f32, 100. + r.below(700) as f32];
                        t.window.resize(size, 1. + r.below(2) as f32);
                    }
                    1 => {
                        let at = [r.below(400) as f32, r.below(600) as f32];
                        t.window.pointer_moved(at);
                    }
                    2 => t.view.peek(|v| {
                        let at = r.below(v.signals.len() as u32) as usize;
                        v.signals.remove_at(at);
                        v.signals.insert(at / 2, signal("new", f64::from(step)));
                    }),
                    3 => t.view.peek(|v| {
                        v.width.set(r.below(300) as f32);
                        v.image.set(some_image(r.below(4)));
                    }),
                    // This moves the scroll area.
                    6 => t.view.peek(|v| v.open.toggle()),
                    _ => {
                        // The scroll area is beside the list of all rows.
                        let scroll = t.rect(t.kind(crate::tree::Kind::Scroll));
                        t.window.pointer_moved([scroll[0] + 5., scroll[1] + 5.]);
                        t.window.wheel([0., r.below(500) as f32 - 200.]);
                    }
                }
            }
            t.frame();
            if step % 4 == 3 {
                #[cfg(feature = "accessibility")]
                t.compare_access(&format!("seed {seed}, step {step}"));
                let shown = t.screen.shown();
                t.window.invalidate_scene();
                t.frame();
                assert_eq!(shown, t.screen.shown(), "seed {seed}, step {step}");
            }
        }
    }
}
