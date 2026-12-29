//! Images in the layout, on the screen, in rows and for assistive technology.
use super::{IMAGE, Shown, Test};
use crate::{
    Color, Derived, Entity, Image, ImageError, ImageFit, ListValue, Role, TestUi, Ui, Value, View,
    scene::Draw, theme,
};

fn image(width: u32, height: u32) -> Image {
    Image::from_rgba([width, height], vec![255; (width * height * 4) as usize]).unwrap()
}
type Build = fn(&mut Ui<'_, Page>, &Page);
struct Page {
    image: Value<Option<Image>>,
    side: Value<f32>,
    rows: ListValue<u32>,
    pictures: Vec<Image>,
    build: Build,
}
impl View for Page {
    fn build(&self, ui: &mut Ui<'_, Self>) {
        (self.build)(ui, self);
    }
}
fn page(build: Build) -> Entity<Page> {
    Entity::new(Page {
        image: Value::new(Some(image(60, 30))),
        side: Value::new(20.),
        rows: ListValue::from_iter(0..50),
        pictures: (0..5).map(|i| image(16, 8 + i)).collect(),
        build,
    })
}
/// All images on the screen.
fn shown(t: &Test<Page>) -> Vec<Shown> {
    let mut all = t.screen.shown();
    all.retain(|s| s.kind >= IMAGE);
    all
}
fn rects(t: &Test<Page>) -> Vec<[f32; 4]> {
    shown(t).iter().map(|s| s.rect).collect()
}

#[test]
fn the_natural_size_takes_part_in_the_layout() {
    let t = Test::of(
        &page(|ui, this| {
            ui.row().show(|ui| {
                ui.column().show(|ui| {
                    ui.image(&this.image);
                    ui.image(&this.image).width(120.);
                    ui.image(&this.image).height(10.);
                    ui.image(&this.image).max_width(30.);
                    ui.image(&this.image).padding(4.).border(1.);
                });
                ui.block().width(5.).height(5.).background(Color::hex(1));
            });
        }),
        [400., 300.],
    );
    let expected = [
        [0., 0., 60., 30.],
        [0., 30., 120., 60.],
        [0., 90., 20., 10.],
        [0., 100., 30., 15.],
        [5., 120., 60., 30.],
    ];
    assert_eq!(rects(&t), expected);
    // The block is right of the widest one.
    let mut boxes = t.screen.shown().into_iter().filter(|s| s.rect[2] == 5.);
    assert_eq!(boxes.next().unwrap().rect[0], 120.);
}
#[test]
fn an_image_fits_in_three_ways() {
    let t = Test::of(
        &page(|ui, this| {
            ui.column().show(|ui| {
                for fit in [ImageFit::Contain, ImageFit::Cover, ImageFit::Fill] {
                    ui.image(&this.image).width(40.).height(40.).fit(fit);
                }
            });
        }),
        [400., 300.],
    );
    let shown = shown(&t);
    let shares = |s: &Shown| f32::from_bits(s.color.0);
    let all: Vec<_> = shown.iter().map(|s| (s.rect, shares(s))).collect();
    let expected = [
        ([0., 10., 40., 20.], 1.),
        ([0., 40., 40., 40.], 0.5),
        ([0., 80., 40., 40.], 1.),
    ];
    assert_eq!(all, expected);
}
#[test]
fn another_image_lays_out_only_if_its_size_differs() {
    let mut t = Test::of(
        &page(|ui, this| {
            ui.column().show(|ui| {
                ui.image(&this.image);
                ui.label("below");
            });
        }),
        [400., 300.],
    );
    let set = |t: &Test<Page>, image| t.view.peek(|p| p.image.set(image));
    let first = shown(&t)[0].kind;
    set(&t, Some(image(60, 30)));
    let counts = t.frame();
    assert_eq!((counts.laid_out, counts.bindings), (0, 1));
    assert_ne!(shown(&t)[0].kind, first);
    t.compare_with_new("another image");
    set(&t, Some(image(50, 40)));
    assert!(t.frame().laid_out > 0);
    assert_eq!(t.rect(t.find("below"))[1], 40.);
    set(&t, None);
    t.frame();
    assert_eq!((rects(&t), t.rect(t.find("below"))[1]), (vec![], 0.));
    assert_eq!(t.window.tree.scene.cuts_in_use(), 0);
    set(&t, Some(image(60, 30)));
    t.frame();
    t.compare_with_new("the first one again");
}
#[test]
fn rows_have_images_of_their_own() {
    let mut t = Test::of(
        &page(|ui, _| {
            ui.list(&this_rows(ui), 20., |ui| {
                ui.row().show(|ui| {
                    ui.image(None)
                        .bind_image(|this, n| {
                            let at = **n as usize % 6;
                            this.pictures.get(at).cloned()
                        })
                        .width(16.)
                        .height(16.);
                    ui.text(|_, n, out| out.number(f64::from(**n), 0));
                });
            });
        }),
        [100., 100.],
    );
    assert_eq!(shown(&t).len(), 5);
    let kinds = |t: &Test<Page>| shown(t).iter().map(|s| s.kind).collect::<Vec<_>>();
    let first = kinds(&t);
    t.window.pointer_moved([50., 50.]);
    t.window.wheel([0., 20. * 6.]);
    t.frame();
    assert_eq!(kinds(&t), first, "every sixth row has the same one");
    t.view.peek(|p| p.rows.remove_at(8));
    t.frame();
    assert_ne!(kinds(&t), first);
    t.view.peek(|p| p.rows.insert(8, 8));
    t.frame();
    assert_eq!(kinds(&t), first);
}
fn this_rows(ui: &Ui<'_, Page>) -> ListValue<u32> {
    ui.entity().peek(|this| this.rows.clone())
}
#[test]
fn a_level_follows_the_size_on_the_screen() {
    let view = page(|ui, this| {
        ui.image(&this.pictures[0])
            .width(&this.side)
            .height(8.)
            .fit(ImageFit::Fill);
    });
    let mut t = Test::of(&view, [400., 300.]);
    let mut levels = |side: f32, factor: f32| {
        view.peek(|p| p.side.set(side));
        t.window.resize([400., 300.], factor);
        t.frame();
        let mut draws = t.screen.draws.iter();
        let levels = draws.find_map(|draw| match draw {
            Draw::Image { levels, .. } => Some(levels.clone()),
            _ => None,
        });
        levels.expect("there is an image")
    };
    assert_eq!(levels(16., 1.), 0..1);
    assert_eq!(levels(40., 1.), 0..1);
    assert_eq!(levels(12., 1.), 0..2);
    assert_eq!(levels(8., 1.), 1..2);
    assert_eq!(levels(8., 2.), 0..1);
    assert_eq!(levels(3., 1.), 2..4);
    assert_eq!(levels(0.1, 1.), 4..5);
}
#[test]
fn canvas_levels_follow_the_scaled_space_on_resize() {
    let view = page(|ui, _| {
        ui.scaled([16., 16.]).fill().show(|ui| {
            ui.canvas(|this, canvas| {
                canvas.image(&this.pictures[0], [0., 0., 4., 2.], 0.);
                let points = [[0., 4.], [16., 4.], [0., 12.]];
                let vertices = points.map(|p| crate::TextureVertex::new(p, [0., 0.]));
                canvas.textured_mesh(&this.pictures[1], &vertices, &[0, 1, 2]);
            })
            .fill();
        });
    });
    let mut t = Test::of(&view, [64., 64.]);
    for (side, expected) in [(64., [0..1, 0..1]), (8., [3..4, 1..2]), (16., [2..3, 0..1])] {
        t.window.resize([side; 2], 1.);
        t.frame();
        let levels: Vec<_> = t
            .screen
            .draws
            .iter()
            .filter_map(|draw| match draw {
                Draw::Image { levels, .. } => Some(levels.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(levels, expected, "side {side}");
    }
}

#[test]
fn all_that_gives_an_image_works() {
    let given = image(4, 4);
    let value = Value::new(given.clone());
    let derived: Derived<Image> = value.derive(Image::clone);
    let picture = Some(given.clone());
    struct Many(Image, Value<Image>, Derived<Image>, Option<Image>);
    impl View for Many {
        fn build(&self, ui: &mut Ui<'_, Self>) {
            ui.column().show(|ui| {
                ui.image(&self.0);
                ui.image(self.0.clone());
                ui.image(&self.1);
                ui.image(&self.2);
                ui.image(&self.3);
                ui.image(None).bind_image(|this| this.3.clone());
                ui.canvas(|this, canvas| canvas.image(&this.0, [1., 1., 8., 8.], 2.))
                    .width(10.)
                    .height(10.);
            });
        }
    }
    let t = Test::new(Many(given, value, derived, picture));
    let shown = t.screen.shown();
    assert_eq!(shown.len(), 7);
    assert!(shown.iter().all(|s| s.kind == shown[0].kind));
    assert_eq!(shown[6].rect, [1., 25., 8., 8.]);
}
#[test]
fn cropping_preserves_alpha_and_checks_each_edge() {
    let image = Image::from_rgba(
        [2, 2],
        [0, 0, 0, 0, 200, 100, 50, 128, 1, 2, 3, 255, 4, 5, 6, 255],
    )
    .unwrap();
    assert_eq!(image.crop([0, 0, 2, 2]).unwrap(), image);
    let right = image.crop([1, 0, 1, 2]).unwrap();
    assert_eq!(right.size(), [1, 2]);
    assert!(!right.is_opaque());
    let source = image.level(0).1;
    assert_eq!(&right.level(0).1[..4], &source[4..8]);
    assert_eq!(&right.level(0).1[4..], &source[12..16]);
    assert!(image.crop([0, 1, 2, 1]).unwrap().is_opaque());
    for rect in [
        [0, 0, 0, 1],
        [0, 2, 1, 1],
        [1, 0, 2, 1],
        [u32::MAX, 0, 1, 1],
        [0, 1, 1, u32::MAX],
    ] {
        assert!(matches!(image.crop(rect), Err(ImageError::InvalidSize)));
    }
}
#[test]
fn a_wrong_size_is_an_error() {
    for (width, height, bytes) in [(0, 4, 0), (2, 2, 15), (2, 2, 17), (u32::MAX, u32::MAX, 4)] {
        let error = Image::from_rgba([width, height], vec![0; bytes]).unwrap_err();
        assert!(matches!(error, ImageError::InvalidSize));
    }
}
#[test]
fn only_named_images_are_for_screen_readers() {
    let view = page(|ui, this| {
        ui.column().show(|ui| {
            ui.image(&this.image);
            ui.image(&this.image)
                .background(theme::SURFACE)
                .accessibility_label("Map");
        });
    });
    let t = TestUi::of(&view, [400., 300.]);
    assert_eq!(t.unnamed(), []);
    assert!(t.has((Role::Image, "Map")));
}
#[cfg(feature = "image-decoding")]
#[test]
fn files_become_images() {
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[255, 0, 0, 255, 0, 255, 0, 0])
        .unwrap();
    writer.finish().unwrap();
    let decoded = std::thread::spawn(move || Image::decode(&png))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(decoded.size(), [2, 1]);
    // What nothing shows of has no color.
    assert_eq!(decoded.level(0).1, [255, 0, 0, 255, 0, 0, 0, 0]);
    let error = Image::decode(b"no image").unwrap_err();
    assert!(
        error.to_string().starts_with("cannot read an image: "),
        "{error}"
    );
}
/// A PNG file of one color. It takes few bytes for each row.
#[cfg(feature = "image-decoding")]
fn gray_png(width: u32, height: u32, texts: &[usize]) -> Vec<u8> {
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, width, height);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::One);
    for length in texts {
        encoder
            .add_ztxt_chunk("Comment".into(), " ".repeat(*length))
            .unwrap();
    }
    let mut writer = encoder.write_header().unwrap();
    let row = (width as usize).div_ceil(8);
    writer
        .write_image_data(&vec![0; row * height as usize])
        .unwrap();
    writer.finish().unwrap();
    file
}
#[cfg(feature = "image-decoding")]
#[test]
fn a_file_with_too_many_pixels_is_refused_before_it_is_read() {
    // The rows of this file would take 8 MB, and the image 268 MB.
    let bomb = gray_png(8192, 8193, &[]);
    assert!(bomb.len() < 100_000, "{}", bomb.len());
    let error = Image::decode(&bomb).unwrap_err();
    assert!(
        matches!(error, ImageError::TooLarge { size: [8192, 8193] }),
        "{error}"
    );
    assert!(std::error::Error::source(&error).is_none());
    // The largest sizes that the header can state, with nothing behind it.
    let mut header = gray_png(1, 1, &[]);
    header.truncate(8 + 25);
    header[16..24].copy_from_slice(&[0x7f, 0xff, 0xff, 0xff, 0x7f, 0xff, 0xff, 0xff]);
    let crc = crc32(&header[12..29]);
    header[29..33].copy_from_slice(&crc.to_be_bytes());
    header.extend([0, 0, 0, 0]);
    header.extend(b"IDAT");
    header.extend(crc32(b"IDAT").to_be_bytes());
    // The library itself refuses it, because one row is above what it may take beside the pixels.
    let error = Image::decode(&header).unwrap_err();
    assert!(matches!(error, ImageError::Decode(_)), "{error}");
    // A JPEG file states up to 65,535 on each side. This is its header with one gray component.
    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xc0, 0, 11, 8, 0xff, 0xff, 0xff, 0xff];
    jpeg.extend([1, 1, 0x11, 0]);
    jpeg.extend([0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0]);
    let error = Image::decode(&jpeg).unwrap_err();
    assert!(
        matches!(
            error,
            ImageError::TooLarge {
                size: [65535, 65535]
            }
        ),
        "{error}"
    );
}
#[cfg(feature = "image-decoding")]
fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg())
        })
    })
}
#[cfg(feature = "image-decoding")]
#[test]
fn long_images_and_texts_beside_the_pixels_are_no_error() {
    // Longer than a texture of any GPU, but with few pixels.
    let long = Image::decode(&gray_png(40_000, 2, &[1000])).unwrap();
    assert_eq!(long.size(), [40_000, 2]);
    assert_eq!(long.level(0).1[..4], [0, 0, 0, 255]);
}
#[cfg(feature = "image-decoding")]
#[test]
fn texts_in_a_file_have_a_limit() {
    // 65 MB of spaces in a small file. The decoder skips the text or refuses the file.
    let file = gray_png(8, 8, &[65 << 20]);
    assert!(file.len() < 1 << 20, "{}", file.len());
    match Image::decode(&file) {
        Ok(image) => assert_eq!(image.size(), [8, 8]),
        Err(error) => assert!(matches!(error, ImageError::Decode(_)), "{error}"),
    }
}
#[cfg(feature = "image-decoding")]
#[test]
fn a_file_that_ends_early_is_an_error() {
    let whole = gray_png(64, 64, &[]);
    for length in 0..whole.len() - 16 {
        assert!(
            matches!(Image::decode(&whole[..length]), Err(ImageError::Decode(_))),
            "{length}"
        );
    }
}
