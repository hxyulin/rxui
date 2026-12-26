//! Blending in linear light, as a GPU does with a target that has an sRGB format.
//!
//! Linear light has 16 bits and coverage has 17, so all of it is whole numbers and gives the
//! same pixels on each processor.
use super::Format;
use crate::scene::Color;

/// Full coverage or alpha.
pub(super) const ONE: u32 = 1 << 16;

/// Coverage or alpha from 0 to 1.
pub(super) fn share(v: f32) -> u32 {
    // The conversion limits what is out of range.
    ((v * ONE as f32 + 0.5) as u32).min(ONE)
}
pub(super) fn part(a: u32, b: u32) -> u32 {
    ((u64::from(a) * u64::from(b) + u64::from(ONE / 2)) >> 16) as u32
}

/// Linear light of an sRGB value, both from 0 to 1. `powf` differs between systems.
pub(super) fn linear(s: f64) -> f64 {
    if s <= 0.04045 {
        return s / 12.92;
    }
    let x = (s + 0.055) / 1.055;
    // The fifth root after Newton. From this side it needs few steps.
    let mut root = x.max(1.);
    for _ in 0..12 {
        let fourth = root * root * root * root;
        root -= (root * fourth - x) / (5. * fourth);
    }
    x * x * root * root
}

/// A straight color: linear light, and its alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ink {
    /// In the order of the target. The fourth one is full, for the alpha of the target.
    pub light: [u32; 4],
    pub alpha: u32,
}

/// The low and the high bytes of [`Light::decode`], for 64 values each. NEON looks up bytes.
#[cfg(target_arch = "aarch64")]
pub(super) type Planes = [[[u8; 64]; 2]; 4];

/// The tables between sRGB and linear light.
pub(super) struct Light {
    pub decode: [u16; 256],
    #[cfg(target_arch = "aarch64")]
    pub planes: Planes,
    /// For each amount of light, the nearest value. One step in the darkest colors is 20 of
    /// 65536, so a smaller table would not be exact.
    pub encode: Box<[u8; 65536]>,
}
impl std::fmt::Debug for Light {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Light").finish_non_exhaustive()
    }
}
impl Light {
    pub fn new() -> Self {
        let light = |v: f64| linear(v / 255.) * 65535.;
        let mut encode = vec![255; 65536].into_boxed_slice();
        let mut start = 0;
        for v in 0..255u8 {
            let end = light(f64::from(v) + 0.5) as usize + 1;
            encode[start..end].fill(v);
            start = end;
        }
        let decode: [u16; 256] = std::array::from_fn(|v| light(v as f64).round() as u16);
        Self {
            decode,
            #[cfg(target_arch = "aarch64")]
            planes: std::array::from_fn(|part| {
                let byte = |of: usize, i: usize| decode[part * 64 + i].to_le_bytes()[of];
                [0, 1].map(|of| std::array::from_fn(|i| byte(of, i)))
            }),
            encode: encode.try_into().expect("has this length"),
        }
    }
    /// The light of a color of the theme, which is in 0 to 1.
    pub fn of_theme(color: [f32; 4]) -> Ink {
        let light = |v: f32| (linear(f64::from(v)).clamp(0., 1.) * 65535.).round() as u32;
        let [r, g, b, a] = color;
        Ink {
            light: [light(r), light(g), light(b), 65535],
            alpha: share(a),
        }
    }
    /// The color of a paint, in the order red, green, blue.
    pub fn ink(&self, paint: Color, theme: &[Ink]) -> Ink {
        if paint.0 >> 31 != 0 {
            // Easy to see.
            let none = Ink {
                light: [65535, 0, 65535, 65535],
                alpha: ONE,
            };
            let ink = *theme.get((paint.0 & 0xff_ffff) as usize).unwrap_or(&none);
            let missing = paint.0 >> 24 & 127;
            return Ink {
                alpha: (ink.alpha * (127 - missing) + 63) / 127,
                ..ink
            };
        }
        let [r, g, b, a] = paint.0.to_le_bytes();
        let light = |v: u8| u32::from(self.decode[usize::from(v)]);
        Ink {
            light: [light(r), light(g), light(b), 65535],
            alpha: (u32::from(a) * ONE + 63) / 127,
        }
    }
    /// Puts a color with a coverage above a pixel.
    #[inline(always)]
    pub fn mix(&self, under: u32, light: &[u32; 4], share: u32) -> u32 {
        self.layers(under, [(light, share)])
    }
    /// The pixel of light that hides what is below it.
    #[inline(always)]
    pub fn pixel(&self, format: Format, [r, g, b, _]: &[u16; 4]) -> u32 {
        // References, so that a texel is not loaded as a whole and then taken apart.
        let of = |v: &u16| self.encode[usize::from(*v)];
        u32::from_ne_bytes(format.ordered([of(r), of(g), of(b), 255]))
    }
    /// Adds light that is premultiplied with its alpha, which is the fourth number.
    pub fn add(&self, under: u32, light: &[u32; 4]) -> u32 {
        let under = under.to_ne_bytes();
        // 65535 is a full alpha here.
        let rest = ONE - (light[3] + light[3] / 65535);
        let over = |own: u32, under: u32| (own + ((under * rest + ONE / 2) >> 16)).min(65535);
        let color = |i: usize| {
            let light = over(light[i], u32::from(self.decode[usize::from(under[i])]));
            self.encode[light as usize & 0xffff]
        };
        let alpha = (over(light[3], u32::from(under[3]) * 257) + 128) / 257;
        u32::from_ne_bytes([color(0), color(1), color(2), alpha as u8])
    }
    /// Takes a share of a pixel away, also of its alpha.
    pub fn less(&self, pixel: u32, share: u32) -> u32 {
        let [a, b, c, alpha] = pixel.to_ne_bytes();
        let rest = ONE - share;
        let color = |v: u8| {
            let light = u32::from(self.decode[usize::from(v)]);
            self.encode[part(light, rest) as usize & 0xffff]
        };
        let alpha = part(u32::from(alpha), rest) as u8;
        u32::from_ne_bytes([color(a), color(b), color(c), alpha])
    }
    /// A pixel between two others, with a share of the second one.
    pub fn between(&self, first: u32, second: u32, share: u32) -> u32 {
        let (a, b) = (first.to_ne_bytes(), second.to_ne_bytes());
        let mean = |a: u32, b: u32| (a * (ONE - share) + b * share + ONE / 2) >> 16;
        let color = |i: usize| {
            let light = |v: u8| u32::from(self.decode[usize::from(v)]);
            self.encode[mean(light(a[i]), light(b[i])) as usize & 0xffff]
        };
        let alpha = mean(u32::from(a[3]), u32::from(b[3])) as u8;
        u32::from_ne_bytes([color(0), color(1), color(2), alpha])
    }
    /// Changes the alpha of a pixel for a window system that mixes sRGB values. That adds the
    /// pixel to the part of what is below that alpha leaves. The new part is the difference
    /// between the pixel above white and above black, so both look the same as in linear light.
    pub fn layer(&self, pixel: u32) -> u32 {
        let [a, b, c, alpha] = pixel.to_ne_bytes();
        if alpha == 0 || alpha == 255 {
            return pixel;
        }
        let rest = (255 - u32::from(alpha)) * 257;
        let left = |v: u8| {
            let light = (u32::from(self.decode[usize::from(v)]) + rest).min(65535);
            u32::from(self.encode[light as usize & 0xffff] - v)
        };
        // One alpha has to do for three colors.
        let left = (left(a) + left(b) + left(c) + 1) / 3;
        u32::from_ne_bytes([a, b, c, 255 - left as u8])
    }
    /// Puts colors above a pixel, one after the other, and rounds once.
    #[inline(always)]
    pub fn layers<const N: usize>(&self, under: u32, layers: [(&[u32; 4], u32); N]) -> u32 {
        let under = under.to_ne_bytes();
        let over = |i: usize, mut light: u32| {
            for (color, share) in layers {
                light = (color[i] * share + light * (ONE - share) + ONE / 2) >> 16;
            }
            light
        };
        let color = |i: usize| {
            let light = over(i, u32::from(self.decode[usize::from(under[i])]));
            self.encode[light as usize & 0xffff]
        };
        let alpha = match under[3] {
            255 => 255,
            alpha => ((over(3, u32::from(alpha) * 257) + 128) / 257) as u8,
        };
        u32::from_ne_bytes([color(0), color(1), color(2), alpha])
    }
}

/// A color above one pixel, for many shares. It gives the pixels of [`Light::mix`].
#[derive(Clone, Copy)]
pub(super) struct Over {
    under: u32,
    /// The light below, and what a full share adds to it.
    light: [u32; 3],
    more: [u32; 3],
}
impl Over {
    /// Needs a pixel without alpha.
    pub fn new(light: &Light, ink: &Ink, under: u32) -> Self {
        let [a, b, c, _] = under.to_ne_bytes();
        let own = [a, b, c].map(|v| u32::from(light.decode[usize::from(v)]));
        Self {
            under,
            light: own.map(|v| v * ONE + ONE / 2),
            // Less light wraps around, and does so again in the sum.
            more: std::array::from_fn(|i| ink.light[i].wrapping_sub(own[i])),
        }
    }
    /// The color above a pixel, which is mostly the same one as before.
    #[inline(always)]
    pub fn mix(&mut self, light: &Light, ink: &Ink, under: u32, share: u32) -> u32 {
        if under != self.under {
            if under.to_ne_bytes()[3] != 255 {
                return light.mix(under, &ink.light, share);
            }
            *self = Self::new(light, ink, under);
        }
        let color = |i: usize| {
            let sum = self.light[i].wrapping_add(self.more[i].wrapping_mul(share));
            light.encode[(sum >> 16) as usize]
        };
        u32::from_ne_bytes([color(0), color(1), color(2), 255])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_above_a_pixel_does_not_change_it() {
        let light = Light::new();
        for v in 0..=255 {
            let pixel = u32::from_ne_bytes([v, 255 - v, v / 2, v]);
            assert_eq!(light.mix(pixel, &[9, 99, 999, 65535], 0), pixel);
        }
    }
    #[test]
    fn a_color_above_a_known_pixel_is_the_same() {
        let light = Light::new();
        let ink = Ink {
            light: [0, 65535, 30000, 65535],
            alpha: ONE,
        };
        let mut over = Over::new(&light, &ink, u32::MAX);
        for v in 0..=255 {
            for alpha in [255, 100] {
                let under = u32::from_ne_bytes([v, v / 2, 255 - v, alpha]);
                for share in (0..=ONE).step_by(1111).chain([ONE]) {
                    let wanted = light.mix(under, &ink.light, share);
                    assert_eq!(over.mix(&light, &ink, under, share), wanted);
                }
            }
        }
    }
    #[test]
    fn half_of_white_light_is_188() {
        let light = Light::new();
        let black = u32::from_ne_bytes([0, 0, 0, 255]);
        let half = light.mix(black, &[65535; 4], ONE / 2);
        assert_eq!(half.to_ne_bytes(), [188, 188, 188, 255]);
        let alpha = light.mix(0, &[65535; 4], ONE / 2);
        assert_eq!(alpha.to_ne_bytes(), [188, 188, 188, 128]);
    }
    /// Sources that a window system shows for a gray with an alpha above other grays, without
    /// and with the changed alpha: the most that they differ from linear light, in steps of 255.
    fn differences(gray: u8, alpha: f32) -> [f32; 2] {
        let light = Light::new();
        let ink = u32::from(light.decode[usize::from(gray)]);
        let ink = [ink, ink, ink, 65535];
        let pixel = light.mix(0, &ink, share(alpha));
        let straight = (f32::from(gray) * alpha).round() as u8;
        let straight = u32::from_ne_bytes([straight, straight, straight, pixel.to_ne_bytes()[3]]);
        [straight, light.layer(pixel)].map(|pixel| {
            let [v, .., a] = pixel.to_ne_bytes().map(f32::from);
            let most = (0..=255u8).map(|under| {
                let right = light.mix(
                    u32::from_ne_bytes([under, under, under, 255]),
                    &ink,
                    share(alpha),
                );
                let shown = (v + f32::from(under) * (1. - a / 255.)).min(255.);
                (shown - f32::from(right.to_ne_bytes()[0])).abs()
            });
            most.fold(0., f32::max)
        })
    }
    #[test]
    fn a_layer_looks_as_in_linear_light() {
        for (gray, alpha, most) in [
            (0, 0.5, 5.),
            (22, 0.9, 12.),
            (128, 0.5, 23.),
            (255, 0.5, 19.),
        ] {
            let [without, with] = differences(gray, alpha);
            assert!(with < most && with < without, "{gray} {alpha}");
        }
        let light = Light::new();
        for pixel in [0, u32::from_ne_bytes([1, 2, 3, 255])] {
            assert_eq!(light.layer(pixel), pixel);
        }
    }
    #[test]
    fn linear_light_is_exact() {
        for i in 0..=1000 {
            let s = f64::from(i) / 1000.;
            let exact = match s <= 0.04045 {
                true => s / 12.92,
                false => ((s + 0.055) / 1.055).powf(2.4),
            };
            assert!((linear(s) - exact).abs() < 1e-12, "{s}");
        }
    }
}
