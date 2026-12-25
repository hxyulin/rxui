//! Positions and sizes far outside of the window, on the CPU backend.
use rxui_slice::{
    Color, Entity, Plot, Series, Shadow, Stroke, Transform, Ui, Value, View,
    embed::Window,
    render::{
        cpu::{Cpu, CpuTarget, Format},
        scene::Backend,
        text::{FixedText, TextEngine},
    },
};

const SIZE: [usize; 2] = [120, 90];
const RED: Color = Color::rgba(200, 30, 30, 255);
const BLUE: Color = Color::rgba(30, 30, 200, 120);

/// One of the numbers is far away, or not a number.
struct Far {
    what: Value<(usize, f32)>,
    series: Series,
}
/// How many cases `Far` has.
const CASES: usize = 13;
impl View for Far {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        let of = |what: usize, usual: f32| {
            let shown = self.what.clone();
            move |_: &Self| match shown.get() {
                (now, far) if now == what => far,
                _ => usual,
            }
        };
        ui.column().gap(2.).show(|ui| {
            // Rounded, with a border.
            ui.block()
                .bind_width(of(0, 30.))
                .height(8.)
                .background(RED)
                .radius(3.)
                .border(1.)
                .border_color(BLUE);
            // Its shadow reaches further than itself.
            let (x, y) = (of(1, 3.), of(2, 0.));
            ui.block()
                .bind_width(of(3, 30.))
                .bind_height(of(4, 8.))
                .background(BLUE)
                .shadow(Shadow::new(RED).blur(8.))
                .bind_translate(move |this| [x(this), y(this)]);
            let (x, y) = (of(5, 3.), of(6, 0.));
            ui.row()
                .bind_translate(move |this| [x(this), y(this)])
                .show(|ui| {
                    ui.block().width(10.).height(8.).background(RED);
                    ui.label("text").color(BLUE);
                });
            ui.label("size").bind_font_size(of(7, 14.)).color(RED);
            ui.canvas(|this, canvas| {
                let (what, far) = this.what.get();
                let of = |n, usual| if n == what { far } else { usual };
                let line = Stroke::new(2., RED);
                canvas.line([0., 2.], [of(8, 50.), 20.], line);
                canvas.polyline([[0., 9.], [10., of(9, 3.)], [20., 9.]].as_slice(), line);
                canvas.circle([30., of(10, 9.)], 6., line);
                canvas.fill_circle([50., 9.], of(11, 6.), BLUE);
                canvas.transformed(Transform::offset([of(12, 0.), 0.]), |canvas| {
                    canvas.fill_rect([60., 2., 9., 9.], 2., BLUE);
                    let plot = Plot::new([70., 2., 40., 16.], -1. ..1.);
                    canvas.series(&this.series, &plot, line);
                });
            })
            .width(120.)
            .height(24.);
        });
    }
}
struct Screen {
    window: Window,
    cpu: Cpu,
    scene: <Cpu as Backend>::Scene,
    pixels: Vec<u8>,
    is_new: bool,
}
impl Screen {
    fn new(view: &Entity<Far>) -> Self {
        Self {
            window: Window::new(view, SIZE.map(|v| v as f32), 1.),
            cpu: Cpu::new(),
            scene: Default::default(),
            pixels: vec![0; SIZE[0] * SIZE[1] * 4],
            is_new: true,
        }
    }
    fn draw(&mut self) -> &[u8] {
        let mut text = FixedText::default();
        self.window.frame(&mut text);
        self.cpu.set_glyphs(text.texture_size(), &[]).unwrap();
        let target = CpuTarget {
            pixels: &mut self.pixels,
            stride: SIZE[0] * 4,
            format: Format::Rgba,
            age: !std::mem::take(&mut self.is_new) as usize,
            newest: None,
            is_layer: false,
        };
        let frame = self.window.scene();
        self.cpu.draw(&mut self.scene, &frame, target).unwrap();
        &self.pixels
    }
}
#[test]
fn far_and_impossible_numbers_draw_the_same_picture() {
    let what = Value::new((usize::MAX, 0.));
    let series = Series::new(100);
    series.extend((0..100).map(|n| (n as f32 / 9.).sin()));
    let view = Entity::new(Far {
        what: what.clone(),
        series,
    });
    let mut kept = Screen::new(&view);
    kept.draw();
    let mut hash = 0u64;
    for case in 0..CASES {
        for far in [
            3e4,
            1e6,
            2_147_483_000.,
            1e10,
            1e30,
            f32::MAX,
            f32::INFINITY,
            f32::NAN,
        ] {
            for far in [far, -far] {
                what.set((case, far));
                let new = Screen::new(&view).draw().to_vec();
                hash = new.iter().fold(hash, |h, v| {
                    (h ^ u64::from(*v)).wrapping_mul(0x100_0000_01b3)
                });
                assert!(kept.draw() == new, "case {case} with {far} after a change");
                // From one far place to another.
                what.set((case, far * -0.5));
                kept.draw();
            }
        }
        what.set((usize::MAX, 0.));
        kept.draw();
    }
    // Compare it between a debug and a release build.
    println!("all pictures: {hash:x}");
}
