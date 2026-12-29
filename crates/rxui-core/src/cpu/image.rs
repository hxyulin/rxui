//! Images: pixels in full color, filtered as a GPU does it with two levels.
use super::{
    Format,
    area::Area,
    kernel::{self, Column, Columns, Texel, WEIGHT},
    light::{Light, ONE, share},
    paint::Canvas,
    shape::{Place, Shape, space},
};
use crate::{image::Image, scene::Instance};
use std::{
    iter::repeat,
    ops::Range,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

/// An image of a frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shown {
    /// Its instance.
    pub at: u32,
    pub image: Image,
    pub levels: Range<u32>,
}

/// The first of the two texels next to a pixel along an axis, and the weight of the second one of
/// 256. Without a weight there may be no second one.
#[derive(Clone, Copy, Debug)]
struct Pick {
    first: u32,
    weight: u16,
}
/// The pixels of a row, each from two texels of a level.
#[derive(Debug, Default)]
struct Row {
    /// The row of the level, if it is known.
    y: Option<u32>,
    light: Vec<Texel>,
}
/// One level of an image, for some columns of pixels.
#[derive(Debug, Default)]
struct Sampler {
    /// The first texel that the columns need. They count from there.
    first: usize,
    columns: Columns,
    /// Each column is one texel.
    is_exact: bool,
    /// The texels of a row that the columns need, and one more.
    texels: Vec<Texel>,
    /// Neighbors have a place of their own, so the next row of pixels finds them again.
    rows: [Row; 2],
}
impl Sampler {
    /// The picks go to the right.
    fn start(&mut self, picks: impl Iterator<Item = Pick> + Clone) {
        let first = picks.clone().next().map_or(0, |pick| pick.first);
        self.first = first as usize;
        self.columns.replace(picks.map(|pick| Column {
            at: pick.first - first,
            weights: [256 - pick.weight, pick.weight],
        }));
        let is_exact =
            |(at, column): (usize, &Column)| column.at as usize == at && column.weights[1] == 0;
        self.is_exact = self.columns.all().iter().enumerate().all(is_exact);
        self.rows.iter_mut().for_each(|row| row.y = None);
    }
    /// The two rows next to a row of pixels.
    fn rows(&mut self, light: &Light, texels: &[[u8; 4]], width: u32, pick: Pick) -> [&[Texel]; 2] {
        let last = if pick.weight == 0 { 0 } else { 1 };
        for y in pick.first..=pick.first + last {
            let row = &mut self.rows[(y & 1) as usize];
            if row.y == Some(y) {
                continue;
            }
            row.y = Some(y);
            let texels = &texels[y as usize * width as usize..][..width as usize];
            if self.is_exact {
                let texels = &texels[self.first..][..self.columns.all().len()];
                kernel::decode(light, texels, &mut row.light);
                continue;
            }
            let count = self.columns.texels();
            let end = (self.first + count).min(texels.len());
            kernel::decode(light, &texels[self.first..end], &mut self.texels);
            // The last texel has no neighbor.
            self.texels.resize(count, [0; 4]);
            kernel::narrow(&self.texels, &self.columns, &mut row.light);
        }
        [pick.first, pick.first + last].map(|y| self.rows[(y & 1) as usize].light.as_slice())
    }
}

/// How the pixels of an image follow from its texels. It does not change if the image moves by whole
/// pixels.
#[derive(Clone, Debug, PartialEq)]
struct Scaling {
    image: Image,
    levels: Range<u32>,
    /// The size of the first level.
    side: [u32; 2],
    /// The share of the image that shows on each axis.
    part: [f32; 2],
    /// The size in pixels, and where the image starts in its first pixel.
    size: [f32; 2],
    start: [f32; 2],
    /// One texel per pixel or less.
    is_near: bool,
    /// One texel per pixel.
    is_even: bool,
    /// The weight of the second level.
    mix: u16,
}
impl Scaling {
    /// Also gives the first pixel.
    fn new(shown: &Shown, instance: &Instance, shape: &Shape) -> (Self, [i32; 2]) {
        let levels = shown.levels.clone();
        let (side, _) = shown.image.level(levels.start);
        let part = [instance.color, instance.border_color].map(|v| f32::from_bits(v.0));
        let [low, size] = shape.bounds();
        // The numbers of `image_color` in the shader.
        let per_pixel = [0, 1].map(|i| side[i] as f32 * part[i] / size[i]);
        let level = per_pixel[0].max(per_pixel[1]).log2();
        // The second level is only there if the size is between both.
        let mix = match levels.end - levels.start {
            // `Image::levels_for` leaves out sizes that are nearer to one level.
            2 => (level.clamp(0., 1.) * 256.).round().min(255.) as u16,
            _ => 0,
        };
        let scaling = Self {
            image: shown.image.clone(),
            levels,
            side,
            part,
            size,
            start: low.map(|v| v - v.floor()),
            is_near: level <= 1. / 256.,
            is_even: mix == 0 && level.abs() <= 1. / 256.,
            mix,
        };
        (scaling, low.map(|v| v.floor() as i32))
    }
    /// The texels of a level with `side` texels, for a pixel that counts from the first one.
    fn pick(&self, pixel: i32, axis: usize, side: u32) -> Pick {
        let at = (pixel as f32 + 0.5 - self.start[axis]) / self.size[axis];
        let side_f = side as f32;
        let texel = (at - 0.5) * self.part[axis] * side_f + side_f * 0.5 - 0.5;
        let whole = texel.round();
        // With one texel per pixel, a small error of the place would mix two texels.
        let texel = match self.is_near && (texel - whole).abs() < 1. / 64. {
            true => whole,
            false => texel,
        };
        // A GPU has 256 steps between two texels.
        let steps = (texel * 256.).round() as i32;
        let (first, last) = (steps >> 8, side as i32 - 1);
        Pick {
            first: first.clamp(0, last) as u32,
            // Outside of the image, both texels are the one at the edge.
            weight: match (0..last).contains(&first) {
                true => (steps & 255) as u16,
                false => 0,
            },
        }
    }
    fn level(&self, level: u32) -> ([u32; 2], &[[u8; 4]]) {
        let (size, pixels) = self.image.level(level);
        (size, pixels.as_chunks().0)
    }
    fn second(&self) -> Option<([u32; 2], &[[u8; 4]])> {
        (self.mix > 0).then(|| self.level(self.levels.start + 1))
    }
}

/// The scaled pixels of an opaque image that was drawn in the same way before, without its round
/// corners and edges between two pixels.
#[derive(Debug)]
pub(super) struct Copy {
    scaling: Scaling,
    /// The part of the image that it has, from the first pixel on.
    area: Area,
    was_drawn: AtomicBool,
    /// Made when they are drawn. Empty before the image was drawn once.
    rows: Vec<OnceLock<Box<[u32]>>>,
}
/// The copies of a scene, by their instances. Only the images of the last frame have one.
///
/// All together have at most as many pixels as the window.
#[derive(Clone, Debug, Default)]
pub(super) struct Copies(Vec<(u32, Arc<Copy>)>);
/// The most images with a copy. Most windows with more show small ones.
const MOST_COPIES: usize = 64;
impl Copies {
    /// Finds the images of a frame that have a copy, or get one when they are drawn again.
    pub fn follow(
        &mut self,
        images: &[Shown],
        instances: &[Instance],
        places: &[Place],
        [width, height]: [u32; 2],
    ) {
        if images.is_empty() {
            self.0.clear();
            return;
        }
        let old = std::mem::take(&mut self.0);
        let mut room = width as usize * height as usize;
        for shown in images.iter().filter(|shown| shown.image.is_opaque()) {
            let instance = instances.get(shown.at as usize);
            let place = instance.and_then(|i| places.get(space(i)));
            let (Some(instance), Some(place)) = (instance, place) else {
                continue;
            };
            if super::shape::kind(instance) != crate::scene::Kind::Image {
                continue;
            }
            let Some(shape) = Shape::new(instance, place) else {
                continue;
            };
            let flat = shape.flat();
            let (scaling, [x, y]) = Scaling::new(shown, instance, &shape);
            let is_plain = share(place.opacity) == ONE && !scaling.is_even;
            if !is_plain || flat.is_empty() || flat.pixels() > room {
                continue;
            }
            room -= flat.pixels();
            let area = flat.moved([-x, -y]);
            let is_same = |copy: &Copy| copy.area == area && copy.scaling == scaling;
            // Mostly nothing has changed.
            let same = (old.get(self.0.len()).into_iter().chain(&old))
                .map(|(_, copy)| copy)
                .find(|copy| is_same(copy));
            let copy = match same {
                Some(copy) if copy.rows.is_empty() && copy.was_drawn.load(Relaxed) => {
                    let count = area.0[3] - area.0[1];
                    Arc::new(Copy {
                        scaling,
                        area,
                        was_drawn: true.into(),
                        rows: (0..count).map(|_| OnceLock::new()).collect(),
                    })
                }
                Some(copy) => copy.clone(),
                None => Arc::new(Copy {
                    scaling,
                    area,
                    was_drawn: false.into(),
                    rows: Vec::new(),
                }),
            };
            self.0.push((shown.at, copy));
            if self.0.len() == MOST_COPIES {
                return;
            }
        }
    }
    /// The copy of an instance.
    pub fn get(&self, index: usize) -> Option<&Copy> {
        let at = (self.0).binary_search_by_key(&(index as u32), |(at, _)| *at);
        at.ok().map(|at| &*self.0[at].1)
    }
    #[cfg(test)]
    pub fn pixels(&self) -> usize {
        let rows = self.0.iter().flat_map(|(_, copy)| &copy.rows);
        rows.filter_map(|row| row.get()).map(|row| row.len()).sum()
    }
}

/// Memory that is used again for the next image.
#[derive(Debug, Default)]
pub(super) struct ImageRows {
    levels: [Sampler; 2],
    light: Vec<Texel>,
    shares: Vec<[u32; 2]>,
}
impl ImageRows {
    /// Chooses the columns, which count from the first pixel of the image.
    fn start(&mut self, scaling: &Scaling, columns: Range<i32>) {
        let picks = |side| columns.clone().map(move |x| scaling.pick(x, 0, side));
        self.levels[0].start(picks(scaling.side[0]));
        if let Some(([side, _], _)) = scaling.second() {
            self.levels[1].start(picks(side));
        }
    }
    /// The light in a row of pixels.
    fn row(&mut self, scaling: &Scaling, light: &Light, y: i32) -> &[Texel] {
        let [first, second] = &mut self.levels;
        let ([width, height], texels) = scaling.level(scaling.levels.start);
        let at = scaling.pick(y, 1, height);
        let [a, b] = first.rows(light, texels, width, at);
        // The weights of both rows of a level, which has a part of all.
        let weights = |all: u32, at: Pick| {
            let second = (all * u32::from(at.weight) + 128) >> 8;
            [all - second, second].map(|v| v as u16)
        };
        let all = u32::from(WEIGHT);
        if let Some(([width, height], texels)) = scaling.second() {
            let part = u32::from(scaling.mix) * (all / 256);
            let [e, f] = weights(all - part, at);
            let at = scaling.pick(y, 1, height);
            let [c, d] = second.rows(light, texels, width, at);
            let [g, h] = weights(part, at);
            kernel::blend([a, b, c, d], [e, f, g, h], &mut self.light);
        } else if at.weight > 0 {
            kernel::blend([a, b], weights(all, at), &mut self.light);
        } else {
            return a;
        }
        &self.light
    }
    pub fn paint(
        &mut self,
        (shown, copy): (&Shown, Option<&Copy>),
        instance: &Instance,
        place: &Place,
        light: &Light,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let Some(shape) = Shape::new(instance, place) else {
            return;
        };
        let (scaling, first) = Scaling::new(shown, instance, &shape);
        // All of it has the same share.
        let flat = shape.flat().and(area);
        if !flat.is_empty() {
            match copy {
                Some(copy) if !copy.rows.is_empty() => {
                    self.copied(copy, first, light, flat, canvas);
                }
                _ => {
                    if let Some(copy) = copy {
                        copy.was_drawn.store(true, Relaxed);
                    }
                    self.even(&scaling, first, light, share(place.opacity), flat, canvas);
                }
            }
        }
        let format = canvas.format;
        let mut shares = std::mem::take(&mut self.shares);
        for Area([left, top, right, bottom]) in area.without(flat) {
            self.start(&scaling, left - first[0]..right - first[0]);
            for y in top..bottom {
                shares.clear();
                shape.share_row(y, [left, right], [place.opacity, 0.], &mut shares);
                let own = self.row(&scaling, light, y - first[1]);
                let each = shares.iter().map(|[share, _]| *share);
                kernel::add(light, format, own, each, canvas.row(y, left, right));
            }
        }
        self.shares = shares;
    }
    /// Draws an area in which all pixels have the same share.
    fn even(
        &mut self,
        scaling: &Scaling,
        first: [i32; 2],
        light: &Light,
        share: u32,
        Area([left, top, right, bottom]): Area,
        canvas: &mut Canvas<'_>,
    ) {
        self.start(scaling, left - first[0]..right - first[0]);
        let format = canvas.format;
        let is_opaque = share == ONE && scaling.image.is_opaque();
        let is_exact = is_opaque && scaling.is_even && self.levels[0].is_exact;
        for y in top..bottom {
            let row = canvas.row(y, left, right);
            let at = scaling.pick(y - first[1], 1, scaling.side[1]);
            if is_exact && at.weight == 0 {
                let (_, texels) = scaling.level(scaling.levels.start);
                let start = at.first as usize * scaling.side[0] as usize + self.levels[0].first;
                copy(format, row, &texels[start..]);
                continue;
            }
            let own = self.row(scaling, light, y - first[1]);
            if is_opaque {
                kernel::encode(light, format, own, row);
            } else if share == ONE {
                kernel::add(light, format, own, repeat(ONE), row);
            } else {
                kernel::add(light, format, own, repeat(share), row);
            }
        }
    }
    /// Copies an area, and makes the rows that are missing.
    fn copied(
        &mut self,
        copy: &Copy,
        first: [i32; 2],
        light: &Light,
        area: Area,
        canvas: &mut Canvas<'_>,
    ) {
        let own = copy.area.moved(first);
        let Area([left, top, right, bottom]) = area;
        let mut is_started = false;
        for y in top..bottom {
            let row = copy.rows[(y - own.0[1]) as usize].get_or_init(|| {
                if !is_started {
                    is_started = true;
                    self.start(&copy.scaling, copy.area.0[0]..copy.area.0[2]);
                }
                let texels = self.row(&copy.scaling, light, y - first[1]);
                let mut row = vec![0; texels.len()].into_boxed_slice();
                kernel::encode(light, canvas.format, texels, &mut row);
                row
            });
            let part = (left - own.0[0]) as usize..(right - own.0[0]) as usize;
            canvas.row(y, left, right).copy_from_slice(&row[part]);
        }
    }
}
fn copy(format: Format, row: &mut [u32], texels: &[[u8; 4]]) {
    for (pixel, texel) in row.iter_mut().zip(texels) {
        *pixel = u32::from_ne_bytes(format.ordered(*texel));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cpu::{Cpu, CpuScene, CpuTarget},
        scene::{Backend, Color, Draw, Frame, Kind, Space, Write},
    };

    const SIZE: [u32; 2] = [200, 150];
    const WINDOW: usize = (SIZE[0] * SIZE[1]) as usize;

    fn picture([width, height]: [u32; 2], is_opaque: bool) -> Image {
        let pixels = (0..width * height).flat_map(|i| {
            let [r, g, b, a] = i.wrapping_mul(0x9e37_79b9).rotate_left(9).to_ne_bytes();
            [r, g, b, if is_opaque { 255 } else { a }]
        });
        Image::from_rgba([width, height], pixels.collect::<Vec<_>>()).unwrap()
    }
    /// Images with their left, top, width, height and radius.
    type Page<'a> = [(&'a Image, [f32; 5])];
    /// Draws all of a page, except that a scene which knows its images can use its copies.
    fn draw(cpu: &mut Cpu, scene: &mut CpuScene, page: &Page<'_>) -> Vec<u32> {
        let mut data = Vec::new();
        let mut draws = Vec::new();
        for (at, (image, [x, y, w, h, radius])) in (0..).zip(page) {
            let whole = Color(1f32.to_bits());
            data.push(Instance {
                rect: [*x, *y, *w, *h],
                shape: [*radius; 4],
                color: whole,
                border_color: whole,
                border: 0.,
                space_kind: Instance::pack(0, Kind::Image),
            });
            let [width, height] = image.size().map(|v| v as f32);
            draws.push(Draw::Image {
                image: (*image).clone(),
                instances: at..at + 1,
                levels: image.levels_for((width / w).max(height / h)),
            });
        }
        let count = data.len() as u32;
        let spaces = [Space {
            offset: [0.; 2],
            scale: 1.,
            opacity: 1.,
            clip: [0., 0., SIZE[0] as f32, SIZE[1] as f32],
        }];
        let frame = Frame {
            size: SIZE,
            scale_factor: 1.,
            background: [0.1, 0.2, 0.3, 1.],
            instances: count,
            writes: &[Write {
                at: 0,
                data: 0..count,
            }],
            data: &data,
            spaces: &spaces,
            changed_spaces: &[0..1],
            colors: Some(&[]),
            rounds: None,
            draws: &draws,
        };
        let mut pixels = vec![0; WINDOW];
        let target = CpuTarget {
            pixels: bytemuck::cast_slice_mut(&mut pixels),
            stride: SIZE[0] as usize * 4,
            format: Format::Bgra,
            age: 0,
            newest: None,
            is_layer: false,
        };
        cpu.draw(scene, &frame, target).unwrap();
        pixels
    }

    #[test]
    fn a_copy_has_the_pixels_of_the_image() {
        let mut cpu = Cpu::new();
        let mut scene = CpuScene::default();
        let (large, small, clear) = (
            picture([150, 90], true),
            picture([31, 17], true),
            picture([150, 90], false),
        );
        // Sizes between two levels, larger than the image, and as it is.
        let sizes = [
            [83., 61.],
            [37., 22.],
            [120., 90.],
            [83.4, 60.7],
            [150., 90.],
        ];
        for image in [&large, &small, &clear] {
            for [w, h] in sizes {
                for radius in [0., 9.] {
                    // Twice at the same place, then whole and parts of pixels away, and cut.
                    let places = [[5., 7.], [5., 7.], [48., 30.], [48.3, 30.6], [-20., 100.]];
                    for [x, y] in places.into_iter().chain([[-20., 100.], [5., 7.]]) {
                        let other = (&large, [150., 3., 40., 50., 0.]);
                        let page = [(image, [x, y, w, h, radius]), other];
                        let kept = draw(&mut cpu, &mut scene, &page);
                        let new = draw(&mut cpu, &mut CpuScene::default(), &page);
                        assert!(kept == new, "{image:?} {:?}", page[0].1);
                    }
                }
            }
        }
    }
    #[test]
    fn a_copy_comes_with_the_second_frame_and_goes_with_the_image() {
        let mut cpu = Cpu::new();
        let mut scene = CpuScene::default();
        let image = picture([90, 90], true);
        let mut kept = |page: &Page<'_>| {
            draw(&mut cpu, &mut scene, page);
            scene.copies.pixels()
        };
        let page = [(&image, [10., 10., 50., 40., 0.])];
        assert_eq!([kept(&page), kept(&page)], [0, 50 * 40]);
        // Moved by whole pixels.
        assert_eq!(kept(&[(&image, [30., 12., 50., 40., 0.])]), 50 * 40);
        // An equal picture is another image, and another size needs other pixels.
        assert_eq!(kept(&[(&picture([90, 90], true), page[0].1)]), 0);
        assert_eq!([kept(&page), kept(&page)], [0, 50 * 40]);
        assert_eq!(kept(&[(&image, [10., 10., 51., 40., 0.])]), 0);
        assert_eq!([kept(&page), kept(&page), kept(&[])], [0, 50 * 40, 0]);
        // Only what the window shows is made.
        let below = [(&image, [10., 130., 50., 40., 0.])];
        assert_eq!([kept(&below), kept(&below)], [0, 50 * 20]);
        // An image as it is needs no copy, and one that shows what is below gets none.
        let clear = picture([90, 90], false);
        let others = [
            (&image, [0., 0., 90., 90., 0.]),
            (&clear, [90., 0., 50., 40., 0.]),
        ];
        assert_eq!([kept(&others), kept(&others)], [0, 0]);
    }
    #[test]
    fn copies_have_no_more_pixels_than_the_window() {
        let mut cpu = Cpu::new();
        let mut scene = CpuScene::default();
        let image = picture([300, 300], true);
        let layers = [(&image, [0., 0., 110., 100., 0.]); 5];
        let many = [(&image, [0., 0., 10., 10., 0.]); MOST_COPIES + 9];
        // All layers are the same, so they could share a copy. But each counts.
        for (page, count) in [(&layers[..], 2), (&many[..], MOST_COPIES)] {
            draw(&mut cpu, &mut scene, page);
            draw(&mut cpu, &mut scene, page);
            assert_eq!(scene.copies.0.len(), count);
            assert!(scene.copies.pixels() <= WINDOW);
        }
        let huge = [(&image, [-100., -100., 500., 500., 0.])];
        draw(&mut cpu, &mut scene, &huge);
        draw(&mut cpu, &mut scene, &huge);
        assert_eq!(scene.copies.0.len(), 0);
    }
}
