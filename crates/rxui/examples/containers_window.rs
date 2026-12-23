//! Content chosen from the size of its own container. Drag the divider or resize
//! the window: each pane changes layout on its own.
use rxui::{Element, SplitPosition, prelude::*};

const SIGNALS: [(&str, f32, &str); 6] = [
    ("motor.speed", 1480., "rpm"),
    ("motor.current", 3.2, "A"),
    ("motor.temperature", 41.5, "°C"),
    ("battery.voltage", 24.1, "V"),
    ("chassis.pitch", 0.4, "°"),
    ("chassis.yaw", 87.9, "°"),
];
struct Dashboard {
    position: SplitPosition,
}
/// One signal: a line in a wide container, two short lines in a narrow one.
fn signal(cx: &ViewContext<'_, Dashboard>, index: usize) -> Element {
    cx.container_width(
        |width| width < 260.,
        move |_, compact, _| {
            let (name, value, unit) = SIGNALS[index];
            let name = label(name).color(ThemeColor::TextMuted);
            let value = label(format!("{value} {unit}"));
            if *compact {
                column()
                    .child(name.text_role(TextRole::Caption))
                    .child(value)
            } else {
                row().child(name.flex_grow(1.)).child(value)
            }
            .padding(8.)
            .background(ThemeColor::Surface)
            .radius(6.)
        },
    )
    .key(index)
}
/// As many columns as fit.
fn grid(cx: &ViewContext<'_, Dashboard>) -> Element {
    cx.container_width(
        |width| ((width / 200.) as usize).clamp(1, 3),
        |_, columns, cx| {
            let rows = (0..SIGNALS.len()).step_by(*columns).map(|start| {
                row().key(start).gap(8.).children(
                    (start..(start + columns).min(SIGNALS.len()))
                        .map(|index| signal(cx, index).flex_grow(1.).flex_basis(0.)),
                )
            });
            column().gap(8.).children(rows)
        },
    )
}
fn pane(cx: &ViewContext<'_, Dashboard>, title: &str) -> Element {
    column()
        .fill_width()
        .fill_height()
        .min_width(0.)
        .padding(12.)
        .gap(12.)
        .child(label(title).text_role(TextRole::Heading))
        .child(grid(cx))
        .child(
            cx.container_size(
                |size| size.map(f32::round),
                |_, [width, height], _| {
                    column()
                        .fill_width()
                        .fill_height()
                        .padding(12.)
                        .border(1., ThemeColor::Divider)
                        .radius(6.)
                        .child(label(format!("{width} × {height}")))
                },
            )
            .flex_grow(1.)
            .flex_basis(0.)
            .min_height(0.),
        )
}
impl View for Dashboard {
    fn view(&self, cx: &mut ViewContext<'_, Self>) -> impl IntoElement {
        let [width, height] = cx.window_size();
        let resize = cx.listener(|s, e: &ResizeEvent, _| s.position = e.position);
        column()
            .fill_width()
            .fill_height()
            .child(
                split_row(pane(cx, "Left"), pane(cx, "Right"))
                    .position(self.position)
                    .min_first(140.)
                    .min_second(140.)
                    .on_resize(resize),
            )
            .child(
                label(format!("Window {width} × {height}"))
                    .text_role(TextRole::Caption)
                    .padding(6.),
            )
    }
}
fn main() -> Result<(), ApplicationError> {
    let application = Application::new();
    #[cfg(feature = "devtools")]
    let application = application.inspector();
    application.run(|cx| {
        let root = cx.new(|_| Dashboard {
            position: SplitPosition::Fraction(0.4),
        });
        let options = WindowOptions::new().title("RXUI — containers");
        cx.open_window(options.size(900., 560.), root)?;
        Ok(())
    })
}
