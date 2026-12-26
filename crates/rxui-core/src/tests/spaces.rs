//! The table of spaces gets only changes. `Tree::check_scene` compares it with a complete new one
//! after each frame of each test. The tests here change what it depends on.
use super::{Test, docking::Desk, layout::Random};
use crate::{
    Entity, Key, ListValue, Movable, TestUi, Ui, Value, View,
    scene::{Color, RoundClip, VideoId},
};
use std::{fmt::Write, rc::Rc};

struct Line {
    fade: Value<f32>,
    text: Value<String>,
}
/// A panel with a space of each kind, one in the other, and maybe with another panel inside.
struct Panel {
    gap: Value<f32>,
    width: Value<f32>,
    fade: Value<f32>,
    by: Value<[f32; 2]>,
    text: Value<String>,
    lines: ListValue<Line>,
    /// An element around everything gets or loses a clip and an opacity of its own.
    cuts: Value<bool>,
    fades: Value<bool>,
    popup: Value<bool>,
    more: Value<bool>,
    inner: Option<Movable>,
    /// Where the inner panel is: nowhere, or at one of three places.
    place: Value<u32>,
}
impl Panel {
    fn new(r: &mut Random, inner: Option<Movable>) -> Self {
        Self {
            gap: Value::new(1.),
            width: Value::new(60.),
            fade: Value::new(0.5),
            by: Value::new([0.; 2]),
            text: Value::new("text".into()),
            lines: ListValue::from_iter((0..r.below(9)).map(line)),
            cuts: Value::new(false),
            fades: Value::new(false),
            popup: Value::new(false),
            more: Value::new(false),
            inner,
            place: Value::new(1),
        }
    }
    fn show_inner(&self, ui: &mut Ui<'_, Self>, at: u32) {
        if self.inner.is_some() {
            ui.when(
                move |this| this.place.get() == at,
                |this, ui| {
                    ui.movable(this.inner.as_ref().unwrap());
                },
            );
        }
    }
    fn change(&self, r: &mut Random) {
        // Not all places are at whole pixels.
        let some = |r: &mut Random, most: u32| r.below(most * 10) as f32 / 10.;
        let count = self.lines.len() as u32;
        match r.below(16) {
            0 => self.gap.set(some(r, 12)),
            1 => self.width.set(some(r, 120)),
            2 => self.fade.set(some(r, 2) / 2.),
            3 => self.by.set([some(r, 30), some(r, 9)]),
            4 => self.by.set([0.; 2]),
            5 => self.text.set("t".repeat(r.below(25) as usize)),
            6 => {
                self.lines.insert(r.below(count + 1) as usize, line(count));
            }
            7 | 8 if count > 0 => {
                self.lines.remove(r.below(count) as usize);
            }
            9 if count > 0 => {
                let (from, to) = (r.below(count) as usize, r.below(count) as usize);
                self.lines.move_row(from, to);
            }
            10 if count > 0 => {
                let line = self.lines.get(r.below(count) as usize).unwrap();
                line.fade.set(some(r, 1));
                line.text.set("l".repeat(r.below(9) as usize));
            }
            11 => self.cuts.update(|on| *on = !*on),
            12 => self.fades.update(|on| *on = !*on),
            13 => self.popup.update(|on| *on = !*on),
            14 => self.more.update(|on| *on = !*on),
            _ => self.place.set(r.below(4)),
        }
    }
}
fn line(i: u32) -> Line {
    Line {
        fade: Value::new(1. - (i % 3) as f32 / 4.),
        text: Value::new(format!("line{i}")),
    }
}
impl View for Panel {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.part(|this, ui| {
            let mut around = ui.column().padding(1.5).background(Color::theme(1));
            if this.cuts.get() {
                around = around.clip();
            }
            if this.fades.get() {
                around = around.opacity(0.5);
            }
            around.show(|ui| {
                ui.block().height(&this.gap);
                ui.label("fades").opacity(&this.fade);
                ui.row().show(|ui| {
                    ui.label(&this.text);
                    ui.column().show(|ui| {
                        ui.text_input(&this.text).width(&this.width);
                        ui.label("one").opacity(0.7);
                    });
                });
                ui.stack().translate(&this.by).clip().show(|ui| {
                    ui.label("moves");
                    this.show_inner(ui, 1);
                });
                ui.scroll().height(70.).show(|ui| {
                    ui.block().height(&this.gap);
                    this.show_inner(ui, 2);
                    ui.each(&this.lines, |ui| {
                        ui.row().show(|ui| {
                            ui.text(|_, line, out| out.write_str(&line.text.get()))
                                .bind_opacity(|_, line| line.fade.get());
                            ui.when(
                                |this, _| this.more.get(),
                                |_, line, ui| {
                                    ui.text_input(&line.text).width(30.);
                                    ui.scroll().height(15.).show(|ui| {
                                        ui.label("deep").opacity(&line.fade);
                                        ui.block().height(20.);
                                    });
                                },
                            );
                        });
                    });
                });
                ui.list(&this.lines, 20., |ui| {
                    ui.stack()
                        .bind_opacity(|_, line| line.fade.get())
                        .show(|ui| {
                            ui.text(|_, line, out| out.write_str(&line.text.get()));
                        });
                })
                .height(50.);
                ui.scaled([100., 50.])
                    .width(&this.width)
                    .height(30.)
                    .show(|ui| {
                        ui.canvas(|this, canvas| {
                            canvas.fill_rect([1., 1., this.gap.get(), 9.], 0., Color::theme(2));
                        });
                        ui.label(&this.text).opacity(&this.fade);
                        ui.video(&VideoId(1)).width(9.).height(9.);
                        this.show_inner(ui, 3);
                    });
                ui.popup(&this.popup, |this, ui| {
                    ui.text_input(&this.text).width(50.);
                    ui.label("in front").opacity(&this.fade);
                });
            });
        });
    }
}
/// A window that shows some panels, each in one of two rows.
struct Room {
    number: u32,
    panels: Rc<Vec<(Movable, Value<u32>)>>,
}
impl View for Room {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.scroll().fill_height().show(|ui| {
            for i in 0..self.panels.len() {
                let here = self.number;
                ui.when(
                    move |this| this.panels[i].1.get() == here,
                    move |this, ui| {
                        ui.movable(&this.panels[i].0);
                    },
                );
            }
        });
    }
}

#[test]
fn a_changed_table_is_the_same_as_a_new_one() {
    for seed in 0..60 {
        let r = &mut Random(seed * 53 + 11);
        let mut panels = Vec::new();
        let mut shown = Vec::new();
        for _ in 0..2 {
            // Three panels, one in the other.
            let mut inner = None;
            for _ in 0..3 {
                let panel = Entity::new(Panel::new(r, inner.take()));
                let movable = Movable::new(&panel);
                panels.push(panel);
                inner = Some(movable);
            }
            shown.push((inner.unwrap(), Value::new(r.below(2))));
        }
        let shown = Rc::new(shown);
        let mut desk = Desk::default();
        let ids = [0, 1].map(|number| {
            let panels = shown.clone();
            let room = Entity::new(Room { number, panels });
            // The second window has another scale.
            desk.open(&room, [260., 300.], 1. + number as f32 / 2.)
        });
        desk.frames(false);
        for step in 0..80 {
            for _ in 0..=r.below(3) {
                let id = ids[r.below(2) as usize];
                match r.below(10) {
                    0 => shown[r.below(2) as usize].1.set(r.below(3)),
                    1 | 2 => {
                        let window = desk.on(id);
                        window.pointer_moved([r.below(200) as f32, r.below(300) as f32]);
                        window.wheel([0., r.below(300) as f32 - 130.]);
                    }
                    3 => {
                        let window = desk.on(id);
                        window.key_pressed(Key::Tab);
                        window.text_committed("some text");
                    }
                    4 if r.below(3) == 0 => {
                        let size = [150. + r.below(200) as f32, 200. + r.below(200) as f32];
                        desk.on(id).resize(size, 1. + r.below(3) as f32 / 2.);
                    }
                    _ => panels[r.below(6) as usize].peek(|panel| panel.change(r)),
                }
            }
            desk.frames(r.below(2) == 0);
            if step % 5 == 4 {
                desk.check_screens(&format!("seed {seed}, step {step}"));
            }
        }
        super::logged();
    }
}

/// Nothing writes a far element, until a translation can bring it into the window.
#[test]
fn a_far_element_can_slide_into_the_window() {
    struct Drawer(Value<[f32; 2]>);
    impl View for Drawer {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.row().show(|ui| {
                ui.block().width(1000.);
                ui.column().translate(&self.0).show(|ui| {
                    ui.label("drawer");
                });
            });
        }
    }
    let by = Value::new([0.; 2]);
    let mut t = Test::new(Drawer(by.clone()));
    assert_eq!((t.text(), t.frame().instances), (String::new(), 0));
    by.set([-900., 0.]);
    assert_eq!(t.text(), "drawer");
    by.set([0.; 2]);
    assert_eq!(t.text(), "");
}
/// An input and a scaled canvas keep their size, but what is inside of them moves.
#[test]
fn a_style_can_move_the_content_without_another_size() {
    struct Styled(Value<f32>);
    impl View for Styled {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.text_input_with(|_, out| out.push("ab"))
                .width(90.)
                .height(60.)
                .bind_line_height(|this| this.0.get());
            ui.part(|this, ui| {
                let canvas = [this.0.get() * 5., 100.];
                ui.scaled(canvas).width(100.).height(100.).show(|ui| {
                    ui.label("cd");
                });
            });
        }
    }
    let height = Value::new(20.);
    let mut t = Test::new(Styled(height.clone()));
    let first = t.screen.shown();
    height.set(40.);
    t.frame();
    assert_ne!(first, t.screen.shown());
    t.compare_with_new("another line height and canvas");
}

/// Round corners that cut, alone and in each other.
struct Corners {
    radius: Value<f32>,
    height: Value<f32>,
    shows: Value<bool>,
}
impl View for Corners {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().show(|ui| {
            ui.block().height(16.).radius(9.);
            ui.when(
                |this| this.shows.get(),
                |this, ui| {
                    // It has two spaces of its own.
                    ui.stack()
                        .width(100.)
                        .height(80.)
                        .radii([30., 0., 14., 5.])
                        .border(2.)
                        .clip()
                        .opacity(0.5)
                        .show(|ui| {
                            ui.scroll()
                                .offset([0., 40.])
                                .width(50.)
                                .height(&this.height)
                                .radius(&this.radius)
                                .show(|ui| {
                                    ui.label("inside").opacity(0.5);
                                });
                        });
                },
            );
        });
    }
}
#[test]
fn round_corners_cut_what_is_inside() {
    let view = Entity::new(Corners {
        radius: Value::new(0.),
        height: Value::new(20.),
        shows: Value::new(false),
    });
    let mut t = TestUi::of(&view, [300., 200.]);
    let lists = |t: &mut TestUi<Corners>| -> Option<Vec<Vec<RoundClip>>> {
        let table = &t.window().tree.scene.table;
        let rounds = table.rounds.as_ref()?;
        let mut lists: Vec<_> = (0..rounds.spaces())
            .map(|s| rounds.of(s).to_vec())
            .collect();
        lists.sort_by_key(Vec::len);
        lists.retain(|l| !l.is_empty());
        Some(lists)
    };
    let top = 16.;
    // A block with a radius cuts nothing.
    assert_eq!(lists(&mut t), None);
    view.read(|v| v.shows.set(true));
    t.frame();
    // Inside of the border.
    let outer = RoundClip {
        rect: [2., top + 2., 98., top + 78.],
        radii: [28., 0., 12., 3.],
    };
    // The scroll area ends above the lowest corners, and is below the first one.
    assert_eq!(lists(&mut t), Some(vec![vec![outer]]));
    view.read(|v| v.height.set(60.));
    t.frame();
    // Now it, and the label in it, are in the left one.
    assert_eq!(lists(&mut t), Some(vec![vec![outer]; 3]));
    view.read(|v| v.radius.set(6.));
    t.frame();
    let inner = RoundClip {
        rect: [0., top + 40., 50., top + 100.],
        radii: [6.; 4],
    };
    let both = vec![outer, inner];
    assert_eq!(lists(&mut t), Some(vec![vec![outer], both.clone(), both]));
    view.read(|v| v.shows.set(false));
    t.frame();
    assert_eq!(lists(&mut t), None);
}
