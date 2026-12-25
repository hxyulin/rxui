//! A line chart and a HUD that are drawn with `ui.canvas`.
#![allow(dead_code, reason = "not every user needs all of it")]
use rxui_slice::{
    Align, Canvas, Color, Plot, Series, Stroke, TextStyle, Transform, Ui, Value, View,
};
use std::f32::consts::PI;

const TEXT: Color = Color::rgba(150, 158, 170, 255);
const LINES: [Color; 4] = [
    Color::rgba(91, 160, 255, 255),
    Color::rgba(255, 159, 67, 255),
    Color::rgba(72, 199, 142, 255),
    // The joins must not show.
    Color::rgba(240, 98, 146, 130),
];

/// Four lines above a grid with numbers.
pub struct Chart {
    pub lines: Vec<Series>,
    pub high: Value<f32>,
    /// How far the lines scroll at once.
    pub jump: u32,
}
impl Chart {
    /// A chart for `size` samples, of which it has `count`.
    pub fn new(size: usize, count: usize) -> Self {
        Self::with_lines(4, size, count)
    }
    fn with_lines(lines: usize, size: usize, count: usize) -> Self {
        let chart = Self {
            lines: (0..lines).map(|_| Series::new(size)).collect(),
            high: Value::new(100.),
            jump: 1,
        };
        (0..count).for_each(|t| chart.push(t));
        chart
    }
    /// Adds a sample to each line.
    pub fn push(&self, t: usize) {
        for (i, line) in self.lines.iter().enumerate() {
            line.push(sample(t, i));
        }
    }
    fn draw(&self, c: &mut Canvas) {
        let [width, height] = c.size();
        let area = [40., 8., width - 60., height - 32.];
        let [left, top, w, h] = area;
        let high = self.high.get();
        for i in 0..=5 {
            let y = (top + h * i as f32 / 5.).round();
            c.fill_rect([left, y, w, 1.], 0., Color::rgba(52, 56, 64, 255));
            let style = TextStyle::new(11., TEXT).align(Align::End, Align::Center);
            let value = high * (1. - i as f32 / 5.);
            c.text([left - 6., y], format_args!("{value:.0}"), style.tabular());
        }
        for i in 0..=8 {
            let x = left + w * i as f32 / 8.;
            let from = [x, top + h];
            c.line(from, [x, from[1] + 4.], Stroke::new(1., TEXT).flat());
            let style = TextStyle::new(11., TEXT).align(Align::Center, Align::Start);
            c.text([x, from[1] + 6.], i * 250, style);
        }
        let plot = Plot::new(area, 0. ..high).scroll_step(self.jump);
        for (line, color) in self.lines.iter().zip(LINES) {
            c.series(line, &plot, Stroke::new(1.5, color));
        }
    }
}
impl View for Chart {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.stack()
            .padding(20.)
            .background(Color::rgba(16, 18, 23, 255))
            .show(|ui| {
                ui.stack()
                    .padding(8.)
                    .radius(8.)
                    .background(Color::rgba(28, 31, 38, 255))
                    .show(|ui| {
                        ui.canvas(Self::draw);
                    });
            });
    }
}
/// A slow wave with noise, and a gap at times.
fn sample(t: usize, line: usize) -> f32 {
    let x = t as f32 * 0.01 + line as f32 * 1.7;
    let noise = ((t * 7919 + line * 104_729) % 1000) as f32 / 1000.;
    match (t + line * 300) % 900 {
        0..30 => f32::NAN,
        _ => 20. + line as f32 * 18. + x.sin() * 12. + noise * 5.,
    }
}

/// A crosshair with an arc for the heat, a compass that turns, and a map with units.
pub struct Hud {
    pub heat: Value<f32>,
    pub yaw: Value<f32>,
}
impl Hud {
    pub fn new() -> Self {
        Self {
            heat: Value::new(0.6),
            yaw: Value::new(0.4),
        }
    }
    fn sight(&self, c: &mut Canvas) {
        let [w, h] = c.size();
        let dark = Color::rgba(0, 0, 0, 150);
        let light = Color::rgba(235, 240, 245, 255);
        c.transformed(Transform::offset([w / 2., h / 2.]), |c| {
            for stroke in [Stroke::new(5., dark), Stroke::new(2., light)] {
                for side in 0..4 {
                    c.transformed(Transform::rotation(side as f32 * PI / 2.), |c| {
                        c.line([10., 0.], [24., 0.], stroke);
                    });
                }
            }
            c.fill_circle([0.; 2], 3.5, dark);
            c.fill_circle([0.; 2], 2., light);
            let (start, sweep) = (140f32.to_radians(), 80f32.to_radians());
            let all = start..start + sweep;
            c.arc([0.; 2], 96., all.clone(), Stroke::new(8., dark));
            let gray = Stroke::new(4., Color::rgba(150, 155, 165, 120));
            c.arc([0.; 2], 96., all, gray);
            let hot = start..start + sweep * self.heat.get();
            let amber = Stroke::new(4., Color::rgba(255, 180, 50, 255));
            c.arc([0.; 2], 96., hot, amber);
        });
    }
    fn compass(&self, c: &mut Canvas) {
        let [w, h] = c.size();
        let line = Color::rgba(120, 220, 160, 255);
        c.transformed(Transform::offset([w - 90., h / 2.]), |c| {
            c.circle([0.; 2], 60., Stroke::new(1.5, line));
            c.transformed(Transform::rotation(self.yaw.get()), |c| {
                for tick in 0..36 {
                    let angle = tick as f32 * PI / 18.;
                    let (inner, width) = if tick % 9 == 0 { (44., 2.5) } else { (52., 1.) };
                    let [x, y] = [angle.cos(), angle.sin()];
                    let ends = [inner, 58.].map(|r| [x * r, y * r]);
                    c.line(ends[0], ends[1], Stroke::new(width, line).flat());
                }
                let needle = [[34., 0.], [-14., 12.], [-6., 0.], [-14., -12.]];
                let edge = Stroke::new(1.5, Color::rgba(255, 255, 255, 255));
                c.fill_polygon(&needle, Color::rgba(40, 140, 90, 200));
                c.polygon(&needle, edge);
            });
        });
    }
    fn map(&self, c: &mut Canvas) {
        let [_, h] = c.size();
        c.transformed(
            Transform::offset([20., h - 180.]) * Transform::scale(1.6),
            |c| {
                let edge = Stroke::new(1.5, Color::rgba(200, 210, 220, 180));
                let field = [
                    [0., 10.],
                    [10., 0.],
                    [90., 0.],
                    [100., 10.],
                    [100., 90.],
                    [0., 90.],
                ];
                c.fill_polygon(&field, Color::rgba(30, 40, 52, 170));
                c.polygon(&field, edge);
                let wall = [[20., 70.], [40., 45.], [55., 60.], [80., 30.]];
                c.polyline(&wall, Stroke::new(5., Color::rgba(255, 255, 255, 90)));
                for (i, at) in [[25., 25.], [62., 48.], [80., 72.]].into_iter().enumerate() {
                    let color = [LINES[0], LINES[1], LINES[2]][i];
                    c.target(i as u32, |c| {
                        c.fill_circle(at, 8., Color::rgba(20, 24, 30, 255));
                        c.circle(at, 8., Stroke::new(1.5, color));
                    });
                    let style = TextStyle::new(9., color).align(Align::Center, Align::Center);
                    c.text(at, i + 1, style.font_weight(700));
                    let turn = Transform::rotation(i as f32 * 0.9 + self.yaw.get());
                    c.transformed(Transform::offset([at[0], at[1]]) * turn, |c| {
                        c.fill_rect([9., -3., 5., 6.], 0., color);
                    });
                }
            },
        );
    }
}
impl View for Hud {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.stack().show(|ui| {
            ui.canvas(Self::map);
            ui.canvas(Self::compass);
            ui.canvas(Self::sight);
        });
    }
}

/// Four charts of a dashboard. Each has two lines with five seconds at 1 kHz.
#[allow(dead_code, reason = "only the measurement uses it")]
pub struct Charts(Vec<rxui_slice::Entity<Chart>>);
#[allow(dead_code, reason = "only the measurement uses it")]
impl Charts {
    const SAMPLES: usize = 5000;
    pub fn new() -> Self {
        let chart = |_| rxui_slice::Entity::new(Chart::with_lines(2, Self::SAMPLES, Self::SAMPLES));
        Self((0..4).map(chart).collect())
    }
    /// Adds a sample to each line.
    pub fn push(&self, t: usize) {
        for chart in &self.0 {
            chart.read(|c| c.push(Self::SAMPLES + t));
        }
    }
}
impl View for Charts {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        for pair in self.0.chunks(2) {
            ui.row().height(500.).show(|ui| {
                for chart in pair {
                    ui.stack().width(720.).show(|ui| {
                        ui.view(chart);
                    });
                }
            });
        }
    }
}
/// The size of the window that a view is measured in.
#[allow(dead_code, reason = "only the measurement uses it")]
pub trait Shown {
    fn window(&self) -> [f32; 2] {
        [1100., 520.]
    }
}
impl Shown for Chart {}
impl Shown for Hud {}
impl Shown for Charts {
    fn window(&self) -> [f32; 2] {
        [1440., 1000.]
    }
}
