//! An offline paint and lifecycle fixture for the direct compiler.
use rxui::*;
#[derive(Default)]
struct Chart {
    field: ElementRef,
    input: Value<String>,
    active: Value<bool>,
    hidden: Value<bool>,
    status: Value<String>,
}
impl View for Chart {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.column().fill().show(|ui| {
            ui.button("Change").on_click(|this, cx| {
                this.active.set(true);
                cx.focus(&this.field.clone());
            });
            ui.when(
                |this| this.active.get(),
                |this, ui| {
                    ui.text_input(&this.input)
                        .accessibility_label("Caption")
                        .reference(&this.field);
                    ui.button("Blur").on_click(|_, cx| cx.blur());
                },
            );
            ui.button("Hide").on_click(|this, _| this.hidden.set(true));
            ui.label(&self.status);
            ui.when(
                |this| !this.hidden.get(),
                |_, ui| {
                    ui.on_mount(|this, _| this.status.set("Mounted".to_owned()));
                    ui.on_unmount(|this, _| this.status.set("Gone".to_owned()));
                    ui.canvas(|this, c| {
                        let [w, h] = c.size();
                        c.fill_rect([0., 0., w, h], 0., Color::hex(0x224466));
                        c.rect(
                            [4., 4., 24., 24.],
                            2.,
                            Stroke::new(2., Color::rgb(0, 255, 0)),
                        );
                        let color = if this.active.get() {
                            Color::rgb(255, 0, 0)
                        } else {
                            Color::rgb(255, 255, 0)
                        };
                        c.fill_circle([w / 2., h / 2.], 14., color);
                        c.circle([w / 2., h / 2.], 14., Stroke::new(1., color));
                        let stroke =
                            Stroke::new(c.scale_factor() * 2., Color::rgba(0, 0, 255, 255)).flat();
                        c.line([0., 40.], [w, 40.], stroke);
                    })
                    .accessibility_label("Traffic");
                },
            );
        });
    }
}
