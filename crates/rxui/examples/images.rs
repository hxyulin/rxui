//! Pictures that a thread makes, as small ones in a list of lines and one of them large.
use rxui::{controls::*, *};

const COUNT: usize = 24;

/// The content of the window.
pub(crate) struct Pictures {
    pictures: ListValue<Image>,
    chosen: Value<Option<Image>>,
    fit: Value<ImageFit>,
}

impl Pictures {
    /// Starts without pictures. They arrive while a window shows it.
    pub fn new() -> Self {
        Self {
            pictures: ListValue::new(),
            chosen: Value::new(None),
            fit: Value::new(ImageFit::Contain),
        }
    }
    /// An application would call `Image::decode` with the bytes of a file here.
    fn load(&mut self, cx: &mut Cx<'_, Self>) {
        for number in 0..COUNT {
            cx.spawn_blocking(
                move || paint(number),
                |this, image, _| {
                    if let Ok(image) = image {
                        if this.chosen.with(Option::is_none) {
                            this.chosen.set(Some(image.clone()));
                        }
                        this.pictures.push(image);
                    }
                },
            )
            .detach();
        }
    }
}

/// Waves in two colors.
fn paint(number: usize) -> Image {
    const SIZE: [u32; 2] = [480, 320];
    let turn = number as f32 / COUNT as f32 * std::f32::consts::TAU;
    let color = |shift: f32| 0.5 + 0.5 * (turn + shift).cos();
    let mut pixels = Vec::with_capacity((SIZE[0] * SIZE[1] * 4) as usize);
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let [x, y] = [x as f32 / 60., y as f32 / 60.];
            let wave = 0.5 + 0.5 * (x + (y + turn).sin() * 1.5 + (x * 0.6 + y).cos()).sin();
            for shift in [0., 2.1, 4.2] {
                let light = color(shift) * wave + color(shift + 1.5) * (1. - wave) * 0.5;
                pixels.push((light * 255.) as u8);
            }
            pixels.push(255);
        }
    }
    Image::from_rgba8(SIZE[0], SIZE[1], pixels).expect("each pixel has four bytes")
}

impl View for Pictures {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        ui.on_mount(Self::load);
        ui.row().fill_width().fill_height().show(|ui| {
            ui.scroll().width(232.).fill_height().show(|ui| {
                ui.wrap().padding(12.).gap(8.).show(|ui| {
                    ui.each(&self.pictures, |ui| {
                        ui.stack()
                            .radius(theme::RADIUS)
                            .padding(2.)
                            .border(2.)
                            .bind_border_color(|this, image| {
                                let is_chosen = this.chosen.with(|chosen| {
                                    chosen.as_ref().is_some_and(|chosen| *chosen == **image)
                                });
                                match is_chosen {
                                    true => theme::ACCENT,
                                    false => Color::NONE,
                                }
                            })
                            .pressable()
                            .accessibility_role(Role::Button)
                            .accessibility_label("Picture")
                            .on_click(|this, image, _| {
                                this.chosen.set(Some(Image::clone(image)));
                            })
                            .show(|ui| {
                                ui.part(|_, image, ui| {
                                    ui.image(Image::clone(image))
                                        .width(92.)
                                        .height(62.)
                                        .radius(theme::RADIUS);
                                });
                            });
                    });
                });
            });
            let column = ui.column().fill_width().fill_height();
            column.padding(12.).gap(12.).show(|ui| {
                ui.row().show(|ui| {
                    let fit = segmented(&self.fit)
                        .option(ImageFit::Contain, "Contain")
                        .option(ImageFit::Cover, "Cover")
                        .option(ImageFit::Fill, "Fill");
                    ui.add(fit).accessibility_label("Fit");
                });
                ui.switch(&self.fit, |this, fit, ui| {
                    ui.image(&this.chosen)
                        .fit(*fit)
                        .fill_width()
                        .fill_height()
                        .background(theme::SURFACE)
                        .accessibility_label("The chosen picture");
                })
                .fill_width()
                .fill_height();
            });
        });
    }
}

fn main() -> Result<(), AppError> {
    App::new("org.example.images").run(|cx| {
        let options = WindowOptions::new("Images").size([840., 560.]);
        cx.open_window(options, &Entity::new(Pictures::new()));
    })
}

#[test]
fn a_click_shows_the_picture_large() {
    let mut t = TestUi::new(Pictures::new(), [840., 560.]);
    t.finish_tasks();
    assert_eq!(t.read(|this| this.pictures.len()), COUNT);
    t.click(Find::from((Role::Button, "Picture")).nth(3));
    let chosen = t.read(|this| this.chosen.get());
    assert_eq!(
        chosen.as_ref(),
        t.read(|this| this.pictures.get(3)).as_deref()
    );
    assert_eq!(t.warnings(), []);
}
