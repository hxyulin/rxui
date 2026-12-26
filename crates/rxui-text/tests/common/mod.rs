// SPDX-License-Identifier: MIT OR Apache-2.0
// From cosmic-text 0.19.0, tests/common/mod.rs. Copyright (c) 2022 System76. Changed; see CHANGES.md.

//! Draws text as cosmic-text does, and compares it with its pictures.
#![allow(dead_code, reason = "each test uses a part")]
use rxui_text::{
    Attrs, AttrsList, Ellipsize, FontSystem, LayoutBuffer, LayoutLine, ShapeLine, Wrap,
    fontdb::Database,
};
use std::path::{Path, PathBuf};
use swash::{
    scale::{Render, ScaleContext, Source, StrikeWith, image::Content},
    zeno::Vector,
};

/// Lines in many scripts, written for these tests.
pub const SCRIPTS: &str = include_str!("scripts.txt");

pub fn folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}
/// The fonts of the tests with these names, or all of them.
pub fn database(names: &[&str]) -> Database {
    let mut db = Database::new();
    if names.is_empty() {
        db.load_fonts_dir(folder("fonts"));
    }
    for name in names {
        db.load_font_file(folder("fonts").join(name)).unwrap();
    }
    db
}
pub fn font_system(names: &[&str]) -> FontSystem {
    FontSystem::new_with_locale_and_db("en-US".into(), database(names))
}
pub fn lay_out(
    line: &ShapeLine,
    size: f32,
    width: Option<f32>,
    wrap: Wrap,
    ellipsize: Ellipsize,
) -> Vec<LayoutLine> {
    let mut lines = Vec::new();
    line.layout_to_buffer(
        &mut LayoutBuffer::default(),
        size,
        width,
        wrap,
        ellipsize,
        &mut lines,
    );
    lines
}

/// A text and the picture with its name in `tests/images`.
#[derive(Debug)]
pub struct DrawTestCfg {
    name: &'static str,
    text: &'static str,
    attrs: Attrs<'static>,
    font_size: f32,
    line_height: f32,
    canvas: [u32; 2],
    wrap: Wrap,
    ellipsize: Ellipsize,
    at_right: bool,
}

impl DrawTestCfg {
    pub fn new(name: &'static str) -> Self {
        Self {
            name,
            text: "",
            attrs: Attrs::new(),
            font_size: 16.0,
            line_height: 20.0,
            canvas: [300; 2],
            wrap: Wrap::Word,
            ellipsize: Ellipsize::None,
            at_right: false,
        }
    }
    pub fn text(self, text: &'static str) -> Self {
        Self { text, ..self }
    }
    pub fn font_attrs(self, attrs: Attrs<'static>) -> Self {
        Self { attrs, ..self }
    }
    pub fn font_size(self, font_size: f32, line_height: f32) -> Self {
        Self {
            font_size,
            line_height,
            ..self
        }
    }
    pub fn canvas(self, width: u32, height: u32) -> Self {
        Self {
            canvas: [width, height],
            ..self
        }
    }
    pub fn wrap(self, wrap: Wrap) -> Self {
        Self { wrap, ..self }
    }
    pub fn ellipsize(self, ellipsize: Ellipsize) -> Self {
        Self { ellipsize, ..self }
    }
    pub fn at_right(self) -> Self {
        Self {
            at_right: true,
            ..self
        }
    }

    pub fn validate_text_rendering(self) {
        const MARGIN: f32 = 5.;
        let [width, height] = self.canvas;
        let mut fonts = font_system(&[]);
        let attrs = AttrsList::new(&self.attrs);
        let line =
            ShapeLine::new(&mut fonts, self.text, &attrs, 8).with_ellipsis(&mut fonts, &attrs);
        let room = width as f32 - 2. * MARGIN;
        let lines = lay_out(&line, self.font_size, Some(room), self.wrap, self.ellipsize);

        let mut picture = vec![255u8; (width * height) as usize];
        let mut context = ScaleContext::new();
        for (n, line) in lines.iter().enumerate() {
            let middle = (self.line_height - (line.max_ascent + line.max_descent)) / 2.;
            let baseline = n as f32 * self.line_height + middle + line.max_ascent;
            let start = if self.at_right { room - line.w } else { 0. };
            for glyph in &line.glyphs {
                let font = fonts.get_font(glyph.font_id, glyph.font_weight).unwrap();
                let font = font.as_swash();
                let weight = swash::Tag::from_be_bytes(*b"wght");
                let coords = font
                    .variations()
                    .normalized_coords([(weight, f32::from(glyph.font_weight.0))]);
                let mut scaler = context
                    .builder(font)
                    .size(self.font_size)
                    .hint(true)
                    .normalized_coords(coords)
                    .build();
                // Four images for each glyph from left to right, and whole pixels from top to bottom.
                let x = start + glyph.x + self.font_size * glyph.x_offset;
                let quarters = (x * 4.).round();
                let left = (quarters / 4.).floor();
                let top = (baseline + glyph.y - self.font_size * glyph.y_offset).trunc();
                let image = Render::new(&[
                    Source::ColorOutline(0),
                    Source::ColorBitmap(StrikeWith::BestFit),
                    Source::Outline,
                ])
                .offset(Vector::new(quarters / 4. - left, 0.))
                .render(&mut scaler, glyph.glyph_id);
                let Some(image) = image else { continue };
                assert_eq!(image.content, Content::Mask);
                let place = image.placement;
                for (at, alpha) in image.data.iter().enumerate() {
                    let at = at as u32;
                    let x = (MARGIN + left) as i32 + place.left + (at % place.width) as i32;
                    let y = (MARGIN + top) as i32 - place.top + (at / place.width) as i32;
                    if (0..width as i32).contains(&x) && (0..height as i32).contains(&y) {
                        let pixel = &mut picture[y as usize * width as usize + x as usize];
                        *pixel =
                            (f32::from(*pixel) * (1. - f32::from(*alpha) / 255.)).round() as u8;
                    }
                }
            }
        }

        let file = folder("tests/images").join(format!("{}.png", self.name));
        let mut reader =
            png::Decoder::new(std::io::BufReader::new(std::fs::File::open(file).unwrap()))
                .read_info()
                .unwrap();
        let mut expected = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut expected).unwrap();
        assert_eq!([info.width, info.height], self.canvas);
        // The pictures were blended in other steps, so a level can be rounded in another way.
        for (at, (own, other)) in picture.iter().zip(expected.chunks(4)).enumerate() {
            assert!(
                own.abs_diff(other[0]) <= 2,
                "{} differs at {} {}: {own} instead of {}",
                self.name,
                at as u32 % width,
                at as u32 / width,
                other[0]
            );
        }
    }
}
