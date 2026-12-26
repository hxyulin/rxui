//! Text of elements, and the buffer that bindings write into.
use crate::{image::Image, rich::Span};
use std::fmt::{self, Write};

const INLINE: usize = 22;

/// Text of an element. Up to 22 bytes are inside, longer text is on the heap.
#[derive(Debug)]
pub enum Words {
    Inline(u8, [u8; INLINE]),
    Heap(Box<str>),
    Rich(Box<Rich>),
}
/// A text with several styles. What is after the last span has the style of the element.
#[derive(Clone, Debug)]
pub struct Rich {
    text: Box<str>,
    spans: Box<[Span]>,
    /// What an element of the kind `Image` shows instead of a text. A variant of [`Words`] would make
    /// each text slower.
    image: Option<Image>,
}
impl Clone for Words {
    // Lists copy short texts often, so that is inlined.
    #[inline]
    fn clone(&self) -> Self {
        #[cold]
        fn from_heap(words: &Words) -> Words {
            match words {
                Words::Rich(rich) => Words::Rich(rich.clone()),
                _ => Words::with_spans(words.as_str(), words.spans()),
            }
        }
        match self {
            Self::Inline(len, bytes) => Self::Inline(*len, *bytes),
            _ => from_heap(self),
        }
    }
}
impl Words {
    pub const EMPTY: Self = Self::Inline(0, [0; INLINE]);
    /// Replaces the text of a place. Most places hold a short one, which has nothing to free, so
    /// only the others pay for a call.
    #[inline(always)]
    pub fn put(place: &mut Self, words: Self) {
        #[cold]
        #[inline(never)]
        fn free(old: Words) {
            drop(old);
        }
        match std::mem::replace(place, words) {
            old @ Self::Inline(..) => std::mem::forget(old),
            old => free(old),
        }
    }
    pub fn new(text: &str) -> Self {
        if text.len() > INLINE {
            return Self::Heap(text.into());
        }
        let mut bytes = [0; INLINE];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Self::Inline(text.len() as u8, bytes)
    }
    /// A text with several styles, or a usual one without spans.
    #[inline]
    pub fn with_spans(text: &str, spans: &[Span]) -> Self {
        #[cold]
        fn rich(text: &str, spans: &[Span]) -> Words {
            let (text, spans) = (text.into(), spans.into());
            Words::Rich(Box::new(Rich {
                text,
                spans,
                image: None,
            }))
        }
        if spans.is_empty() {
            Self::new(text)
        } else {
            rich(text, spans)
        }
    }
    #[inline]
    pub fn spans(&self) -> &[Span] {
        match self {
            Self::Rich(rich) => &rich.spans,
            _ => &[],
        }
    }
    #[inline]
    pub const fn is_rich(&self) -> bool {
        matches!(self, Self::Rich(_))
    }
    pub fn as_bytes(&self) -> &[u8] {
        match self {
            Self::Inline(len, bytes) => &bytes[..*len as usize],
            Self::Heap(text) => text.as_bytes(),
            Self::Rich(rich) => rich.text.as_bytes(),
        }
    }
    pub fn as_str(&self) -> &str {
        match self {
            Self::Inline(..) => {
                std::str::from_utf8(self.as_bytes()).expect("the bytes come from a str")
            }
            Self::Heap(text) => text,
            Self::Rich(rich) => &rich.text,
        }
    }
    pub fn is_same(&self, other: &Self) -> bool {
        self.as_bytes() == other.as_bytes()
            && self.spans() == other.spans()
            && self.image() == other.image()
    }
    pub fn of_image(image: Option<Image>) -> Self {
        let rich = |image| Rich {
            text: "".into(),
            spans: [].into(),
            image: Some(image),
        };
        image.map_or(Self::EMPTY, |image| Self::Rich(Box::new(rich(image))))
    }
    pub fn image(&self) -> Option<&Image> {
        match self {
            Self::Rich(rich) => rich.image.as_ref(),
            _ => None,
        }
    }
    pub fn is_empty(&self) -> bool {
        matches!(self, Self::Inline(0, _))
    }
}

/// The text that a binding writes.
///
/// [`Out::bold`] and the other styles give a writer for a part of the text.
#[derive(Debug, Default)]
pub struct Out {
    text: String,
    pub(crate) spans: Vec<Span>,
    /// What [`Setting::Image`](crate::record::Setting::Image) sets.
    pub(crate) image: Option<Image>,
}
impl Out {
    /// Appends a text.
    ///
    /// # Errors
    /// Never fails. The result has the type of `write!`, so that both can end a binding.
    pub fn push(&mut self, text: &str) -> fmt::Result {
        self.text.push_str(text);
        Ok(())
    }
    /// Appends a number with up to three decimals, faster than `write!` and with the same text.
    ///
    /// # Errors
    /// Never fails, like [`Self::push`].
    pub fn number(&mut self, value: f64, decimals: usize) -> fmt::Result {
        let power = match decimals {
            0 => 1.,
            1 => 10.,
            2 => 100.,
            3 => 1000.,
            _ => return write!(self.text, "{value:.decimals$}"),
        };
        let scaled = value.abs() * power;
        let rounded = (scaled + 0.5).floor();
        // Close to a tie the exact digits of the number decide, which only the full
        // algorithm knows. It also handles large numbers, NaN and negative zero.
        let simple = scaled < 1e9
            && (scaled - scaled.floor() - 0.5).abs() >= 1e-6
            && !(value.is_sign_negative() && rounded == 0.);
        if !simple {
            return write!(self.text, "{value:.decimals$}");
        }
        let mut rest = rounded as u32;
        let mut digits = [b'0'; 12];
        let mut at = digits.len();
        let mut left = decimals;
        loop {
            at -= 1;
            digits[at] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if left > 0 {
                left -= 1;
                if left == 0 {
                    at -= 1;
                    digits[at] = b'.';
                    continue;
                }
            }
            if rest == 0 && left == 0 {
                break;
            }
        }
        if value < 0. {
            self.text.push('-');
        }
        for digit in &digits[at..] {
            self.text.push(*digit as char);
        }
        Ok(())
    }
    /// What `write!(out, "{} files", n)` calls, so that it needs no import.
    ///
    /// # Errors
    /// Fails if formatting an argument fails.
    #[inline]
    pub fn write_fmt(&mut self, text: fmt::Arguments<'_>) -> fmt::Result {
        // That of the trait knows fixed texts while it compiles. `fmt::write` costs 45 instructions more.
        fmt::Write::write_fmt(self, text)
    }
    pub(crate) fn clear(&mut self) {
        self.text.clear();
        self.spans.clear();
    }
    pub(crate) fn as_str(&self) -> &str {
        &self.text
    }
    pub(crate) fn words(&self) -> Words {
        Words::with_spans(&self.text, &self.spans)
    }
}
impl Write for Out {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text)
    }
}

const _: () = assert!(size_of::<Words>() == 24);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_the_text_of_the_standard_library() {
        let mut out = Out::default();
        let mut x = 1u64;
        for i in 0..200_000 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let value = (x >> 40) as f64 / 1000. - 8000.;
            let value = if i % 3 == 0 { value / 1e4 } else { value };
            for decimals in 0..4 {
                out.clear();
                out.number(value, decimals).unwrap();
                assert_eq!(out.as_str(), format!("{value:.decimals$}"));
            }
        }
        for value in [
            0.,
            -0.,
            0.5,
            1.5,
            2.5,
            0.05,
            1e12,
            f64::NAN,
            f64::INFINITY,
            -0.04,
        ] {
            out.clear();
            out.number(value, 1).unwrap();
            assert_eq!(out.as_str(), format!("{value:.1}"));
        }
    }
    #[test]
    fn long_text_goes_to_the_heap() {
        for text in ["", "ü", "1234567890123456789012", "12345678901234567890123"] {
            assert_eq!(Words::new(text).as_str(), text);
        }
        assert!(matches!(
            Words::new("12345678901234567890123"),
            Words::Heap(_)
        ));
    }
}
