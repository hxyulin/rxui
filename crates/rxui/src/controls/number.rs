//! Numbers that [`slider`](super::slider) and [`number_field`](super::number_field) change.
use std::fmt::Display;

/// A number of the application: `f32`, `f64` or an integer. The controls calculate with `f64`, so
/// integers above 2⁵³ are not exact.
pub trait Number: Copy + PartialEq + Display + 'static {
    /// The number for calculations.
    fn to_f64(self) -> f64;
    /// The closest number of this type.
    fn from_f64(number: f64) -> Self;
    /// Whether the type has decimals.
    const HAS_DECIMALS: bool;
}
macro_rules! numbers {
    ($has_decimals:literal: $($t:ty)*) => {$(
        impl Number for $t {
            fn to_f64(self) -> f64 {
                self as f64
            }
            fn from_f64(number: f64) -> Self {
                number as Self
            }
            const HAS_DECIMALS: bool = $has_decimals;
        }
    )*};
}
numbers!(true: f32 f64);
numbers!(false: i8 i16 i32 i64 isize u8 u16 u32 u64 usize);

/// How many digits a number has after the point.
fn decimals(number: impl Number) -> usize {
    let text = number.to_string();
    text.split_once('.').map_or(0, |(_, digits)| digits.len())
}
/// Which numbers a control can have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rule {
    pub least: f64,
    pub most: f64,
    pub step: Option<f64>,
    /// What the application asked for.
    pub decimals: Option<usize>,
    /// Those of the step and of the limits.
    found: usize,
}
impl Rule {
    pub fn new(least: f64, most: f64) -> Self {
        Self {
            least,
            most,
            step: None,
            decimals: None,
            found: 0,
        }
    }
    pub fn set_range<T: Number>(&mut self, least: T, most: T) {
        (self.least, self.most) = (least.to_f64(), most.to_f64());
        self.found = self.found.max(decimals(least)).max(decimals(most));
    }
    /// A step that is not positive counts as none.
    pub fn set_step<T: Number>(&mut self, step: T) {
        self.step = Some(step.to_f64()).filter(|step| *step > 0.);
        self.found = self.found.max(decimals(step));
    }
    /// How many decimals the numbers have. A step of 0.25 needs two.
    pub fn decimals<T: Number>(&self) -> Option<usize> {
        if !T::HAS_DECIMALS {
            return Some(0);
        }
        self.decimals
            .or(self.step.map(|_| self.found))
            .map(|n| n.min(9))
    }
    pub fn limit(&self, number: f64) -> f64 {
        // `clamp` panics if the limits are in the wrong order.
        number.min(self.most).max(self.least)
    }
    /// The closest number with the right count of decimals.
    pub fn round<T: Number>(&self, number: f64) -> f64 {
        let Some(digits) = self.decimals::<T>() else {
            return self.limit(number) + 0.;
        };
        let power = 10_f64.powi(digits as i32);
        let rounded = (number * power).round() / power;
        // Adding zero removes the sign of a negative one.
        self.limit(if rounded.is_finite() { rounded } else { number }) + 0.
    }
    /// The closest number that is some steps from the least one.
    pub fn snap<T: Number>(&self, number: f64) -> f64 {
        let Some(step) = self.step else {
            return self.limit(number);
        };
        let steps = ((self.limit(number) - self.least) / step).round();
        let snapped = self.least + steps * step;
        // The last step can end before the limit.
        self.round::<T>(if snapped > self.most + step * 1e-6 {
            snapped - step
        } else {
            snapped
        })
    }
}
