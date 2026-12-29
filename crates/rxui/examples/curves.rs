//! A cubic easing editor. Drag the handles or use the sliders.
//! Run with `cargo run -p rxui --example curves`. No wgpu feature is needed.
use rxui::{controls::slider, *};

const INSET: f32 = 18.;
const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.];

struct Editor {
    coords: [Value<f32>; 4],
    drag: Option<(usize, [f32; 2])>,
    renderer: Value<String>,
}

impl Editor {
    fn new() -> Self {
        Self {
            coords: EASE.map(Value::new),
            drag: None,
            renderer: Value::new("CPU".into()),
        }
    }

    fn set(&self, coords: [f32; 4]) {
        for (value, x) in self.coords.iter().zip(coords) {
            value.set(x);
        }
    }

    fn grid(&self, c: &mut Canvas) {
        let [w, h] = c.size().map(|v| (v - 2. * INSET).max(1.));
        c.fill_gradient(
            [INSET, INSET, w, h],
            0.,
            Gradient::down(theme::ACCENT.with_alpha(0.055), Color::NONE),
        );
        let at = |x: f32, y: f32| [INSET + x * w, INSET + (1. - y) * h];
        for i in 0..=8 {
            let step = i as f32 / 8.;
            let grid = Stroke::new(1., theme::DIVIDER);
            c.line(at(step, 0.), at(step, 1.), grid);
            c.line(at(0., step), at(1., step), grid);
        }
        c.line(at(0., 0.), at(1., 1.), Stroke::new(1., theme::BORDER));
    }

    fn draw(&self, c: &mut Canvas) {
        let [w, h] = c.size().map(|v| (v - 2. * INSET).max(1.));
        let at = |x: f32, y: f32| [INSET + x * w, INSET + (1. - y) * h];
        let [x1, y1, x2, y2] = self.coords.each_ref().map(Value::get);
        let (start, end) = (at(0., 0.), at(1., 1.));
        let (a, b) = (at(x1, y1), at(x2, y2));
        let mut curve = CanvasPath::new(start);
        curve.cubic_to(a, b, end);
        let mut area = curve.clone();
        area.line_to(at(1., 0.));
        c.fill_path(&area, Color::rgba(26, 165, 150, 36));
        for (id, anchor, handle) in [(1, start, a), (2, end, b)] {
            c.line(anchor, handle, Stroke::new(1.5, theme::TEXT_MUTED));
            c.fill_circle(anchor, 4., theme::TEXT);
            c.target(id, |c| {
                c.fill_circle(handle, 9., theme::SURFACE);
                c.circle(handle, 8., Stroke::new(3., theme::ACCENT));
            });
        }
        c.stroke_path(&curve, Stroke::new(3., Color::rgb(22, 164, 145)));
    }
}

impl View for Editor {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().padding(20.).gap(16.).fill().show(|ui| {
            ui.row().gap(8.).align(Align::Center).show(|ui| {
                ui.text(|s, out| {
                    let [a, b, c, d] = s.coords.each_ref().map(Value::get);
                    write!(out, "cubic-bezier({a:.2}, {b:.2}, {c:.2}, {d:.2})")
                })
                .tabular();
                ui.spacer();
                ui.button("Ease").on_click(|s, _| s.set(EASE));
                ui.button("Linear")
                    .on_click(|s, _| s.set([0.25, 0.25, 0.75, 0.75]));
            });
            ui.canvas_layers()
                .fill()
                .layer(Self::grid)
                .layer(Self::draw)
                .key("curve")
                .accessibility_label(
                    "Easing curve. Adjust the control points with the sliders below.",
                )
                .on_pointer_down(|s, e, cx| {
                    if e.button == Some(PointerButton::Primary)
                        && let Some(id) = e.target
                    {
                        let i = if id == 1 { 0 } else { 2 };
                        s.drag = Some((i, [s.coords[i].get(), s.coords[i + 1].get()]));
                        cx.capture_pointer();
                    }
                })
                .on_pointer_move(|s, e, cx| {
                    if let (Some((i, [x, y])), Some([dx, dy]), Some([_, _, w, h])) =
                        (s.drag, e.drag, cx.element_rect())
                    {
                        s.coords[i].set((x + dx / (w - 2. * INSET).max(1.)).clamp(0., 1.));
                        s.coords[i + 1].set((y - dy / (h - 2. * INSET).max(1.)).clamp(0., 1.));
                    }
                })
                .on_pointer_up(|s, _, _| s.drag = None);
            for (i, labels) in [["Start X", "Start Y"], ["End X", "End Y"]]
                .into_iter()
                .enumerate()
            {
                ui.row().gap(12.).align(Align::Center).show(|ui| {
                    for (j, label) in labels.into_iter().enumerate() {
                        ui.label(label).width(56.);
                        ui.add(slider(&self.coords[2 * i + j]).step(0.01))
                            .fill_width()
                            .accessibility_label(label);
                    }
                });
            }
            ui.row().gap(8.).align(Align::Center).show(|ui| {
                ui.text(|s, out| write!(out, "{}", s.renderer.get()));
                ui.spacer();
                for (name, mode) in [("Use CPU", Rendering::Cpu), ("Use GPU", Rendering::Gpu)] {
                    ui.button(name).on_click(move |_, cx| {
                        cx.try_set_rendering(mode, |s, result, _| match result {
                            Ok(Rendering::Cpu) => s.renderer.set("CPU".into()),
                            Ok(Rendering::Gpu) => s.renderer.set("GPU".into()),
                            Ok(_) | Err(RenderingError::Superseded) => {}
                            Err(e) => s.renderer.set(e.to_string()),
                        });
                    });
                }
            });
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.curves")
        .rendering(Rendering::Cpu)
        .run_window(
            WindowOptions::new("Easing curve").size([680., 540.]),
            Editor::new(),
        )
}

#[test]
fn drag_and_reset() {
    let mut t = TestUi::new(Editor::new(), [680., 540.]);
    let [x, y, w, h] = t.find(Find::key("curve")).rect;
    let w = w - 2. * INSET;
    let h = h - 2. * INSET;
    let start = [x + INSET + 0.25 * w, y + INSET + 0.9 * h];
    t.window().pointer_moved(start);
    t.window().pointer_pressed(PointerButton::Primary);
    t.settle();
    t.window()
        .pointer_moved([start[0] + w / 4., start[1] - h / 2.]);
    t.window().pointer_released(PointerButton::Primary);
    t.settle();
    let coords = |s: &Editor| s.coords.each_ref().map(Value::get);
    let [first, second, ..] = t.read(coords);
    assert!((first - 0.5).abs() < 0.001 && (second - 0.6).abs() < 0.001);
    t.click("Linear");
    assert_eq!(t.read(coords), [0.25, 0.25, 0.75, 0.75]);
    t.click("Ease");
    assert_eq!(t.read(coords), EASE);
    assert!(t.warnings().is_empty(), "{:?}", t.warnings());
}
