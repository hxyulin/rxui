//! Scroll bars and chosen rows look the same on each backend.
use super::{assert_close, engine, save, screens, show};
use rxui_slice::{
    Entity, Key, KeyEvent, ListValue, Modifiers, MultiSelection, PointerButton, RowHeight,
    ScrollAxes, ScrollBars, Ui, View, Window, scene::Paint,
};

const SIZE: [f32; 2] = [420., 260.];
const TEXT: Paint = Paint::rgba(226, 228, 235, 255);
const PANEL: Paint = Paint::rgba(36, 39, 47, 255);

struct Areas {
    lines: ListValue<String>,
    chosen: MultiSelection,
}
impl View for Areas {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.row().gap(12.).padding(12.).show(|ui| {
            ui.list(&self.lines, RowHeight::measured(20.), |ui| {
                ui.column().padding(4.).show(|ui| {
                    ui.text(|_, line, out| out.push(line))
                        .fill_width()
                        .wrap()
                        .color(TEXT);
                });
            })
            .selection(&self.chosen)
            .background(PANEL)
            .radius(6.)
            .width(120.);
            for (axes, bars) in [
                (ScrollAxes::Both, ScrollBars::Overlay),
                (ScrollAxes::Both, ScrollBars::Always),
            ] {
                ui.scroll()
                    .axes(axes)
                    .bars(bars)
                    .background(PANEL)
                    .radius(6.)
                    .width(120.)
                    .show(|ui| {
                        for line in 0..20 {
                            let text = format!("{line} a line that is too long for its area");
                            ui.label(text).color(TEXT);
                        }
                    });
            }
        });
    }
}

#[test]
#[ignore = "requires a native GPU; run with -- --ignored"]
fn bars_and_chosen_rows_look_the_same() {
    for scale in [1., 2.] {
        let words = ["one line", "a line that needs more than one line", "short"];
        let view = Entity::new(Areas {
            lines: ListValue::new((0..40).map(|i| format!("{i} {}", words[i % 3]))),
            chosen: MultiSelection::new(),
        });
        let size = SIZE.map(|v| (v * scale) as u32);
        let (mut window, mut text, mut screens) =
            (Window::new(&view, SIZE, scale), engine(), screens(size));
        let press = PointerButton::Primary;
        let mut draw = |window: &mut Window, name: &str| {
            show(window, &mut text, &mut screens);
            let pictures: Vec<_> = screens.iter_mut().map(|(_, s)| s.read()).collect();
            for ((backend, _), picture) in screens.iter().zip(&pictures) {
                save(&format!("bars-{scale}-{name}-{backend}"), picture, size);
                assert_close(backend, picture, "the first backend", &pictures[0], 1);
            }
            pictures[0].clone()
        };
        let start = draw(&mut window, "start");
        // Two rows and the active one, with the bar of the list.
        window.pointer_moved([60., 60.]);
        window.pointer_pressed(press);
        window.pointer_released(press);
        let down = |shift| KeyEvent {
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
            ..Key::Down.into()
        };
        window.key_pressed(down(true));
        window.wheel([0., 30.]);
        let list = draw(&mut window, "list");
        assert!(list != start);
        // The bars of both axes, and a thumb that is dragged.
        window.pointer_moved([200., 60.]);
        window.wheel([0., 50.]);
        window.end_wheel();
        let both = draw(&mut window, "both");
        window.pointer_moved([390., 40.]);
        window.pointer_pressed(press);
        window.pointer_moved([390., 90.]);
        let dragged = draw(&mut window, "dragged");
        window.pointer_released(press);
        assert!(both != list && dragged != both);
    }
}
