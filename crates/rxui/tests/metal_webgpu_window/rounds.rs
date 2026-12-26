//! Clips and scroll areas that cut at round corners.
use super::{SIZE, below, check_cpu_frames, engine, save, screens, show};
use crate::{assert_close, pixel};
use rxui::{Color, Entity, ListValue, Ui, Value, View, embed::Window, video::VideoId};

const DARK: Color = Color::rgb(41, 51, 66);
const BLUE: Color = Color::rgb(64, 140, 242);

/// A round scroll area with round cards that cut a video, and a round clip that moves.
struct Rounds {
    radius: Value<f32>,
    border: Value<f32>,
    by: Value<[f32; 2]>,
    fade: Value<f32>,
    shows: Value<bool>,
    rows: ListValue<Value<String>>,
}
impl View for Rounds {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(8.).gap(8.).show(|ui| {
            ui.scroll()
                .width(200.)
                .height(150.)
                .radius(&self.radius)
                .bind_border(|this| this.border.get())
                .border_color(BLUE)
                .show(|ui| {
                    ui.each(&self.rows, |ui| {
                        ui.stack()
                            .height(44.)
                            .fill_width()
                            .background(DARK)
                            .show(|ui| {
                                ui.stack()
                                    .offset([6., 4.])
                                    .radius(12.)
                                    .clip()
                                    .width(70.)
                                    .height(35.)
                                    .show(|ui| {
                                        ui.video(&VideoId(1));
                                        ui.text(|_, row, out| out.push(&row.get()));
                                    });
                            });
                    });
                });
            ui.when(
                |this| this.shows.get(),
                |this, ui| {
                    ui.stack()
                        .width(120.)
                        .height(60.)
                        .radii([30., 0., 14., 5.])
                        .clip()
                        .translate(&this.by)
                        .opacity(&this.fade)
                        .show(|ui| {
                            ui.block().fill_width().fill_height().background(BLUE);
                            ui.label("a text in the corner of an area").wrap();
                        });
                },
            );
        });
    }
}
fn random(r: &mut u32) -> Entity<Rounds> {
    Entity::new(Rounds {
        radius: Value::new(20.),
        border: Value::new(0.),
        by: Value::new([0.; 2]),
        fade: Value::new(1.),
        shows: Value::new(true),
        rows: ListValue::from_iter(
            (0..20).map(|i| Value::new(format!("row {i} {}", below(r, 99)))),
        ),
    })
}
fn window(view: &Entity<Rounds>, scale: f32) -> Window {
    let mut window = Window::new(view, SIZE, scale);
    window.set_background(Color::rgb(235, 240, 245));
    window.pointer_moved([60., 60.]);
    window
}
fn change(view: &Entity<Rounds>, window: &mut Window, r: &mut u32) {
    match below(r, 10) {
        0 => view.read(|v| v.radius.set(below(r, 80) as f32 / 1.5)),
        1 => view.read(|v| v.border.set(below(r, 4) as f32)),
        2 => view.read(|v| {
            v.by.set([below(r, 90) as f32 / 1.7, below(r, 60) as f32 - 40.])
        }),
        3 => view.read(|v| v.fade.set(below(r, 100) as f32 / 100.)),
        4 => view.read(|v| v.shows.update(|on| *on = !*on)),
        5 => {
            let text = format!("other {}", below(r, 99));
            view.read(|v| v.rows.get(below(r, 20) as usize).unwrap().set(text));
        }
        _ => {
            window.wheel([0., below(r, 80) as f32 - 35.]);
        }
    }
}

#[test]
fn a_frame_of_the_cpu_draws_all_that_changed() {
    for (scale, targets, seed) in [(1., 1, 3), (1.5, 2, 5), (2., 3, 7), (1., 3, 11)] {
        let mut state = 4321 + seed;
        let r = &mut state;
        let view = random(r);
        check_cpu_frames(window(&view, scale), scale, targets, |window, _| {
            change(&view, window, r);
        });
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn all_backends_cut_at_the_same_pixels() {
    for scale in [1., 1.5, 2.] {
        let size = SIZE.map(|v| (v * scale) as u32);
        let mut state = 99 + scale.to_bits();
        let r = &mut state;
        let view = random(r);
        let (mut old, mut text, mut all) = (window(&view, scale), engine(), screens(size));
        for step in 0..40 {
            show(&mut old, &mut text, &mut all);
            if step % 4 == 0 {
                let pictures: Vec<_> = all.iter_mut().map(|(_, s)| s.read()).collect();
                for ((name, _), picture) in all.iter().zip(&pictures) {
                    save(&format!("rounds-{scale}-{step}-{name}"), picture, size);
                    assert_close(name, picture, "wgpu", &pictures[0], 2);
                    if step == 0 {
                        // Outside of a corner, and inside of the block.
                        let at = |x: f32, y: f32| [x, y].map(|v| (v * scale) as u32);
                        assert_eq!(pixel(picture, size[0], at(9., 9.)), [235, 240, 245, 255]);
                        assert_eq!(pixel(picture, size[0], at(9., 167.)), [235, 240, 245, 255]);
                        assert_eq!(pixel(picture, size[0], at(100., 215.)), [64, 140, 242, 255]);
                    }
                }
                (text, all) = (engine(), screens(size));
                old.invalidate_scene();
                show(&mut old, &mut text, &mut all);
                for ((name, screen), changed) in all.iter_mut().zip(&pictures) {
                    assert_close("the changed window", changed, name, &screen.read(), 0);
                }
            }
            change(&view, &mut old, r);
        }
    }
}
