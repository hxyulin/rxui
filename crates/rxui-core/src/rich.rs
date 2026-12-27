//! Texts with several styles: what writers of [`Out`] make, how it is drawn, and its links.
use crate::{
    input::{Data, EventState, On},
    paint::Spot,
    scene::{Color, Instance, Kind as Shape},
    text::{FontFamily, FontStyle, Glyph, TextPart},
    theme,
    tree::{Tree, flag},
    window::Window,
    words::Out,
};
use std::fmt::{self, Write};

/// A part of a text with one style, up to a byte of the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    end: u32,
    /// `Color::NONE` is the color of the text.
    color: Color,
    /// The lowest byte has the flags, and the others the number of a link.
    look: u32,
    weight: u16,
    scale_bits: u32,
}
impl Span {
    const BOLD: u32 = 1;
    const ITALIC: u32 = 2;
    const MONOSPACE: u32 = 4;
    const UNDERLINE: u32 = 8;
    const STRIKETHROUGH: u32 = 16;
    const LINK: u32 = 32;
    /// Where the part ends in the text, in bytes.
    pub fn end(&self) -> usize {
        self.end as usize
    }
    /// Whether the letters are bold.
    pub fn is_bold(&self) -> bool {
        self.look & Self::BOLD != 0
    }
    /// Whether the letters are slanted.
    pub fn is_italic(&self) -> bool {
        self.look & Self::ITALIC != 0
    }
    /// Whether all letters have the same width.
    pub fn is_monospace(&self) -> bool {
        self.look & Self::MONOSPACE != 0
    }
    pub(crate) fn color(&self) -> Color {
        self.color
    }
    pub(crate) fn is_underlined(&self) -> bool {
        self.look & (Self::UNDERLINE | Self::LINK) != 0
    }
    pub(crate) fn is_struck(&self) -> bool {
        self.look & Self::STRIKETHROUGH != 0
    }
    pub(crate) fn link(&self) -> Option<u32> {
        (self.look & Self::LINK != 0).then_some(self.look >> 8)
    }
    /// The flags that change glyphs.
    pub(crate) fn font(&self) -> u64 {
        let flags = self.look & (Self::BOLD | Self::ITALIC | Self::MONOSPACE);
        u64::from(flags) | (u64::from(self.weight) << 8) | (u64::from(self.scale_bits) << 32)
    }
    /// Size relative to the surrounding text.
    pub fn font_scale(&self) -> f32 {
        if self.scale_bits == 0 {
            1.
        } else {
            f32::from_bits(self.scale_bits)
        }
    }
    /// The requested numeric weight, before applying bold.
    pub fn font_weight(&self) -> Option<u16> {
        (self.weight != 0).then_some(self.weight)
    }
    /// The style of the letters in a text with this style.
    pub(crate) fn style_in(&self, style: &FontStyle) -> FontStyle {
        /// The weight of bold letters in a text that is lighter.
        const BOLD: u16 = 700;
        let weight = self.font_weight().unwrap_or(style.weight);
        FontStyle {
            size: style.size * self.font_scale(),
            weight: if self.is_bold() {
                weight.max(BOLD)
            } else {
                weight
            },
            family: match self.is_monospace() {
                true => FontFamily::MONOSPACE,
                false => style.family,
            },
            italic: style.italic || self.is_italic(),
            ..*style
        }
    }
    pub(crate) fn with_end(self, end: usize) -> Self {
        Self {
            end: end as u32,
            ..self
        }
    }
}
const _: () = assert!(size_of::<Span>() == 20);

/// Writes a part of a text with a style of its own; see [`Out::bold`].
///
/// ```
/// # extern crate rxui_core as rxui;
/// # use rxui::{theme, Out};
/// # use std::fmt::Write;
/// # fn text(out: &mut Out) -> std::fmt::Result {
/// out.push("Saved ")?;
/// write!(out.bold().color(theme::SUCCESS), "{} files", 3)
/// # }
/// ```
#[derive(Debug)]
#[must_use = "it writes nothing by itself"]
pub struct Styled<'a> {
    out: &'a mut Out,
    span: Span,
}
macro_rules! styles {
    ($($(#[$doc:meta])+ $name:ident $flag:ident;)*) => {
        impl Out {
            $($(#[$doc])+
            pub fn $name(&mut self) -> Styled<'_> {
                Styled { out: self, span: Span::default() }.$name()
            })*
            /// Writes at a multiple of the surrounding font size. See [`Styled::font_scale`].
            pub fn font_scale(&mut self, scale: f32) -> Styled<'_> {
                Styled { out: self, span: Span::default() }.font_scale(scale)
            }
            /// Writes with a numeric weight. See [`Styled::font_weight`].
            pub fn font_weight(&mut self, weight: u16) -> Styled<'_> {
                Styled { out: self, span: Span::default() }.font_weight(weight)
            }
            /// Writes in a color. The styles can be combined, as in `out.bold().color(..)`.
            pub fn color(&mut self, color: Color) -> Styled<'_> {
                Styled { out: self, span: Span::default() }.color(color)
            }
            /// Writes a link with a number, for [`Element::on_link`](crate::Element::on_link). It
            /// has the color [`theme::FOCUS`] and a line below it.
            ///
            /// Parts with the same number are one link. The user reaches it with Tab, and Enter or
            /// a click opens it. Only a label has links that open.
            ///
            /// # Panics
            /// If the number is 2^24 or larger.
            pub fn link(&mut self, number: u32) -> Styled<'_> {
                Styled { out: self, span: Span::default() }.link(number)
            }
        }
        impl Styled<'_> {
            $($(#[$doc])+
            pub fn $name(mut self) -> Self {
                self.span.look |= Span::$flag;
                self
            })*
        }
    };
}
styles! {
    /// Writes bold letters.
    bold BOLD;
    /// Writes slanted letters.
    italic ITALIC;
    /// Writes letters that all have the same width.
    monospace MONOSPACE;
    /// Writes with a line below.
    underline UNDERLINE;
    /// Writes with a line through the letters.
    strikethrough STRIKETHROUGH;
}
impl Styled<'_> {
    /// Scales the letters relative to the surrounding font. A canvas text line
    /// grows to fit its largest run. Paragraphs keep their specified line height.
    /// Nonpositive or nonfinite factors are ignored.
    pub fn font_scale(mut self, scale: f32) -> Self {
        if scale.is_finite() && scale > 0. {
            self.span.scale_bits = if scale == 1. { 0 } else { scale.to_bits() };
        }
        self
    }
    /// Requests weight 1 through 1000. Zero inherits the surrounding weight.
    /// Bold raises the result to at least 700. Static fonts use an available face.
    pub fn font_weight(mut self, weight: u16) -> Self {
        self.span.weight = weight.min(1000);
        self
    }
    /// Writes in a color.
    pub fn color(mut self, color: Color) -> Self {
        self.span.color = color;
        self
    }
    /// Writes a link with a number, like [`Out::link`].
    ///
    /// # Panics
    /// If the number is 2^24 or larger.
    pub fn link(mut self, number: u32) -> Self {
        assert!(number < 1 << 24, "the number of a link is too large");
        self.span.look = self.span.look & 0xff | Span::LINK | number << 8;
        self
    }
    /// Appends a text.
    ///
    /// # Errors
    /// Never fails, like [`Out::push`].
    pub fn push(&mut self, text: &str) -> fmt::Result {
        self.write(|out| out.push(text))
    }
    /// What `write!(out.bold(), "{}", n)` calls.
    ///
    /// # Errors
    /// Fails if formatting an argument fails.
    pub fn write_fmt(&mut self, text: fmt::Arguments<'_>) -> fmt::Result {
        fmt::write(self, text)
    }
    /// Appends a number, like [`Out::number`].
    ///
    /// # Errors
    /// Never fails, like [`Out::push`].
    pub fn number(&mut self, value: f64, decimals: usize) -> fmt::Result {
        self.write(|out| out.number(value, decimals))
    }
    fn write(&mut self, f: impl FnOnce(&mut Out) -> fmt::Result) -> fmt::Result {
        let start = self.out.as_str().len();
        let result = f(self.out);
        let end = self.out.as_str().len();
        let spans = &mut self.out.spans;
        let last = spans.last().map_or(0, Span::end);
        if start == end || self.span == Span::default() {
            return result;
        }
        if last < start {
            spans.push(Span::default().with_end(start));
        }
        match spans.last_mut() {
            Some(last) if last.with_end(0) == self.span => *last = last.with_end(end),
            _ => spans.push(self.span.with_end(end)),
        }
        result
    }
}
impl Write for Styled<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text)
    }
}

/// How to draw a text. If all of it has one style without lines, it needs no spans, and engines draw
/// it as fast as a plain text. Otherwise `spans` come back, and the style is that of the element.
/// The color is `Color::NONE` if it is that of the element.
pub(crate) fn simplify<'a>(
    text: &str,
    spans: &'a [Span],
    style: FontStyle,
) -> (&'a [Span], FontStyle, Color) {
    match spans {
        [span]
            if span.end() == text.len()
                && span.look & (Span::LINK | Span::UNDERLINE | Span::STRIKETHROUGH) == 0 =>
        {
            (&[], span.style_in(&style), span.color)
        }
        _ => (spans, style, Color::NONE),
    }
}

/// The links of a text, each once.
pub(crate) fn links(spans: &[Span]) -> Vec<u32> {
    let mut all = Vec::new();
    for link in spans.iter().filter_map(Span::link) {
        if !all.contains(&link) {
            all.push(link);
        }
    }
    all
}

impl Tree {
    /// The links of an element that can open them.
    pub fn links_of(&self, e: u32) -> Vec<u32> {
        match self.has_links(e) {
            true => links(self.texts[e as usize].spans()),
            false => Vec::new(),
        }
    }
    pub fn has_links(&self, e: u32) -> bool {
        self.heads[e as usize].kind == crate::tree::Kind::Label
            && (self.texts[e as usize].spans().iter()).any(|s| s.link().is_some())
    }
    /// The link that has the focus if `e` has it. After a change of the text, it can be another one.
    pub fn link_in(&self, e: u32) -> Option<u32> {
        let links = self.links_of(e);
        let known = self.focused_link.filter(|link| links.contains(link));
        known.or(links.first().copied())
    }
    /// The link at a place in an element.
    fn link_at(&self, e: u32, [x, y]: [f32; 2]) -> Option<u32> {
        let inside = |r: &[f32; 4]| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3];
        let places = self.link_places.get(&e)?;
        places.iter().find(|p| inside(&p.1)).map(|p| p.0)
    }
    /// Where a link was drawn, from the top left of its element.
    pub fn link_rect(&self, e: u32, link: u32) -> Option<[f32; 4]> {
        let places = self.link_places.get(&e)?.iter();
        let mut rects = places.filter(|p| p.0 == link).map(|p| p.1);
        let first = rects.next()?;
        Some(rects.fold(first, |a, b| {
            let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
            let end = [0, 1].map(|i| (a[i] + a[i + 2]).max(b[i] + b[i + 2]));
            [x, y, end[0] - x, end[1] - y]
        }))
    }
    /// Appends a text with several styles. `at` is its top left, on a physical pixel.
    pub(crate) fn write_rich(
        &mut self,
        e: u32,
        glyphs: &[Glyph],
        parts: &[TextPart],
        spot: Spot,
        at: [f32; 2],
    ) {
        let focused = match self.has(e, flag::FOCUS) {
            true => self.link_in(e),
            false => None,
        };
        // It is back at the end.
        let words = std::mem::replace(&mut self.texts[e as usize], crate::words::Words::EMPTY);
        let spans = words.spans();
        let style = self.style(e);
        let (color, size) = (self.text_color(e, &style.look), style.layout.font_size);
        let raster = spot.raster;
        let snap = |v: f32| (v * raster).round() / raster;
        let pixel = Instance {
            space_kind: Instance::pack(spot.space, Shape::Box),
            ..Instance::default()
        };
        let mut places = Vec::new();
        // One ring for each line of the link, also if it has several spans.
        let mut rings: Vec<[f32; 4]> = Vec::new();
        for part in parts.iter().filter(|_| focused.is_some()) {
            if spans.get(part.span).and_then(Span::link) != focused {
                continue;
            }
            let [x, y, width, height] = part.rect;
            match rings.last_mut() {
                Some(last) if last[1] == y && (last[0] + last[2] - x).abs() < 1. => {
                    last[2] = x + width - last[0];
                }
                _ => rings.push([x, y, width, height]),
            }
        }
        self.scene
            .data
            .extend(rings.into_iter().map(|[x, y, width, height]| {
                let [left, right] = [x - 2.5, x + width + 2.5].map(|x| snap(at[0] + x));
                Instance {
                    rect: [left, at[1] + y - 1., right - left, height + 2.],
                    shape: [3.; 4],
                    border_color: theme::FOCUS,
                    border: 1.5,
                    ..pixel
                }
            }));
        let mut start = 0;
        for part in parts {
            let span = spans.get(part.span).copied().unwrap_or_default();
            let [x, y, width, height] = part.rect;
            let link = span.link();
            let color = match (span.color, link) {
                (Color::NONE, Some(_)) => theme::FOCUS,
                (Color::NONE, None) => color,
                (own, _) => own,
            };
            if let Some(link) = link {
                let [left, top] = [0, 1].map(|a| at[a] - spot.at[a]);
                places.push((link, [left + x, top + y, width, height]));
            }
            let size = size * span.font_scale();
            let thick = (size * raster / 14.).round().max(1.) / raster;
            let line = |y: f32| {
                let [left, right] = [x, x + width].map(|x| snap(at[0] + x));
                Instance {
                    rect: [left, snap(at[1] + part.baseline + y), right - left, thick],
                    color,
                    ..pixel
                }
            };
            if link.is_some() || span.look & Span::UNDERLINE != 0 {
                self.scene.data.push(line(size * 0.1));
            }
            let own = &glyphs[start..part.glyphs];
            start = part.glyphs;
            self.scene.data.extend(own.iter().map(|g| Instance {
                rect: [at[0] + g.rect[0], at[1] + g.rect[1], g.rect[2], g.rect[3]],
                shape: g.texels,
                color,
                space_kind: Instance::pack(spot.space, g.kind),
                ..Instance::default()
            }));
            if span.look & Span::STRIKETHROUGH != 0 {
                self.scene.data.push(line(-size * 0.28));
            }
        }
        self.texts[e as usize] = words;
        match places.is_empty() {
            true => drop(self.link_places.remove(&e)),
            false => drop(self.link_places.insert(e, places)),
        }
    }
}

impl Window {
    /// The enabled element under the pointer, and the link there.
    pub(crate) fn link_below(&self) -> Option<(u32, u32)> {
        let e = self.pointer.hovered.first()?.0;
        if !self.tree.has_links(e) || self.tree.is_disabled(e) {
            return None;
        }
        let position = self.pointer.position?;
        let (at, scale) = self.tree.window_place(e);
        let place = [0, 1].map(|a| (position[a] - at[a]) / scale);
        Some((e, self.tree.link_at(e, place)?))
    }
    /// Gives the focus to a link of the element that has the focus.
    pub(crate) fn focus_link(&mut self, e: u32, link: Option<u32>) {
        if self.tree.focused_link == link {
            return;
        }
        self.tree.focused_link = link;
        self.tree.mark_paint(e);
        self.tree.note(e);
    }
    /// Moves the focus to the next link of the same text. Returns whether there is one.
    pub(crate) fn move_to_link(&mut self, back: bool) -> bool {
        let Some(e) = self.focused() else {
            return false;
        };
        let links = self.tree.links_of(e);
        // After a click, no link shows the focus.
        let at = links.iter().position(|l| Some(*l) == self.tree.link_in(e));
        let next = match (at, back) {
            (Some(at), true) => at.checked_sub(1),
            (Some(at), false) => Some(at + 1),
            (None, _) => None,
        };
        let Some(&link) = next.and_then(|at| links.get(at)) else {
            return false;
        };
        let named = self.focus[0];
        self.focus_link(e, Some(link));
        self.tree.set_flag(named, flag::FOCUS, true);
        self.reveals.push((named, None));
        true
    }
    pub(crate) fn open_link(&mut self, e: u32, link: u32) {
        if self.tree.is_disabled(e) {
            return;
        }
        let named = (e, self.tree.heads[e as usize].birth);
        self.dispatch_to(named, On::Link, &EventState::new(Data::Link(link)));
        self.run_requests();
    }
}
