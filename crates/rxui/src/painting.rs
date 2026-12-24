use crate::{
    Bounds, ElementId, TextMeasure, TextRequest, TextWidth, Ui, UiError,
    id::IdMap,
    ui::{VisibleContent, VisibleText},
};
use rxui_draw::{
    CornerRadii, FontFamily, FontSlant, GraphicsContext, PaintSession, Painter, PreparedText, Rect,
    RenderFormat, RenderPass, ShapeDraw, Stroke, TextAlign, TextBuffer, TextDraw, TextLayout,
    TextPreparation, TextRasterOptions, TextStyle, TextSystem, TextWrap, Transform2D,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

impl From<rxui_draw::Error> for UiError {
    /// Text failures that the drawing backend wrapped into its graphics error keep their text variant,
    /// so one failure maps to one `UiError` variant however it reached rxui.
    fn from(error: rxui_draw::Error) -> Self {
        match error {
            rxui_draw::Error::Text(error) => Self::Text(error),
            rxui_draw::Error::TextRender(error) => Self::TextRender(*error),
            other => Self::Graphics(other),
        }
    }
}
impl From<rxui_draw::TextError> for UiError {
    fn from(error: rxui_draw::TextError) -> Self {
        Self::Text(error)
    }
}
impl From<rxui_draw::TextRenderError> for UiError {
    fn from(error: rxui_draw::TextRenderError) -> Self {
        Self::TextRender(error)
    }
}

#[derive(Default)]
struct TextResource {
    buffer: TextBuffer,
    prepared: Option<PreparedText>,
    prepared_layout: Option<Arc<TextLayout>>,
    /// Source text hidden by the prepared layout.
    prepared_cut: Option<ellipsis::Cut>,
    /// Source text hidden by the latest layout.
    cut: Option<ellipsis::Cut>,
    /// Glyph geometry is withheld while the laid-out text cannot reach its clip.
    deferred: bool,
    /// Height of the text whose geometry is withheld; infinite if not measured.
    deferred_height: f32,
    raster_scale: f32,
    raster_phase: Option<[f32; 2]>,
    prepared_width: f32,
    prepared_revision: u64,
    font_generation: u64,
    /// Long wrapped text in separately prepared paragraph chunks; when present, the
    /// buffer and prepared fields above are unused.
    chunks: Option<Box<chunks::Chunks>>,
    /// Text revision the chunking decision was made for.
    chunked_revision: Option<u64>,
    /// First baseline of the last measurement.
    baseline: f32,
}
/// Families resolved to other loaded families before shaping; see
/// [`UiPainter::map_family`] and [`UiPainter::set_sans_serif_family`].
#[derive(Default)]
pub(crate) struct FamilyMap {
    mapped: HashMap<crate::FontFamily, Arc<str>>,
    /// Family used for an unmapped generic sans-serif default, such as the system UI font.
    sans_serif: Option<Arc<str>>,
}
impl FamilyMap {
    fn new() -> Self {
        Self::default()
    }
    /// Loaded family that `family` shapes with; explicit mappings win over the
    /// sans-serif substitute.
    fn get(&self, family: &crate::FontFamily) -> Option<&Arc<str>> {
        self.mapped.get(family).or(match family {
            crate::FontFamily::SansSerif => self.sans_serif.as_ref(),
            _ => None,
        })
    }
}
fn family(family: &crate::FontFamily, families: &FamilyMap) -> FontFamily {
    match families.get(family) {
        Some(name) => FontFamily::Named(name.to_string()),
        None => match family {
            crate::FontFamily::Named(name) => FontFamily::Named(name.to_string()),
            crate::FontFamily::SansSerif => FontFamily::SansSerif,
            crate::FontFamily::Serif => FontFamily::Serif,
            crate::FontFamily::Monospace => FontFamily::Monospace,
        },
    }
}
/// Drawing style of text in `style`.
pub(crate) fn drawing_style(
    font_size: f32,
    style: &crate::TextStyle,
    families: &FamilyMap,
) -> TextStyle {
    let mut font = TextStyle::new()
        .family(family(&style.family, families))
        .font_size(font_size)
        .line_height(font_size * style.line_height)
        .weight(style.weight.0)
        .slant(slant(style.style));
    font.features.clone_from(&style.features);
    font
}
/// Lays text out as a label does, without retaining anything.
pub(crate) fn layout_once(
    fonts: &mut TextSystem,
    families: &FamilyMap,
    request: TextRequest<'_>,
) -> Result<Arc<TextLayout>, UiError> {
    TextResource::default().layout(fonts, families, request)
}
fn slant(style: crate::FontStyle) -> FontSlant {
    match style {
        crate::FontStyle::Normal => FontSlant::Normal,
        crate::FontStyle::Italic => FontSlant::Italic,
        crate::FontStyle::Oblique => FontSlant::Oblique,
    }
}
/// Rich text spans clipped to `window`, a byte range of the span coordinates
/// that the configured text covers, translated to the text's own offsets.
fn spans(
    spans: &[crate::ResolvedSpan],
    window: std::ops::Range<usize>,
    families: &FamilyMap,
) -> Vec<rxui_draw::TextSpan> {
    spans
        .iter()
        .filter(|s| s.range.start < window.end && s.range.end > window.start)
        .map(|s| {
            let range = s.range.start.max(window.start) - window.start
                ..s.range.end.min(window.end) - window.start;
            let mut span = rxui_draw::TextSpan::new(range);
            span.family = s.family.as_ref().map(|f| family(f, families));
            span.weight = s.weight.map(|w| w.0);
            span.slant = s.style.map(slant);
            span.font_size = s.font_size;
            span.features.clone_from(&s.features);
            span.color = s.color;
            span.underline = s.underline.then_some(true);
            span.strikethrough = s.strikethrough.then_some(true);
            span
        })
        .collect()
}
impl TextResource {
    /// Applies text, style and wrapping; the configured width is left unchanged.
    /// `offset` is where the text starts in the request's span coordinates.
    fn configure(
        &mut self,
        request: TextRequest<'_>,
        families: &FamilyMap,
        offset: usize,
    ) -> Result<(), UiError> {
        let style = request.style;
        self.buffer.set_rich_text(
            request.text,
            drawing_style(request.font_size, style, families),
            spans(request.spans, offset..offset + request.text.len(), families),
        )?;
        // Editors scroll horizontally from the start edge, so they ignore alignment.
        self.buffer.set_align(match style.align {
            _ if request.single_line => TextAlign::Start,
            crate::TextAlign::Start => TextAlign::Start,
            crate::TextAlign::End => TextAlign::End,
            crate::TextAlign::Left => TextAlign::Left,
            crate::TextAlign::Right => TextAlign::Right,
            crate::TextAlign::Center => TextAlign::Center,
            crate::TextAlign::Justified => TextAlign::Justified,
        });
        self.buffer.set_wrap(match style.overflow {
            _ if request.single_line => TextWrap::None,
            crate::TextOverflow::Wrap => TextWrap::Word,
            crate::TextOverflow::Lines(_) => TextWrap::WordOrGlyph,
            _ => TextWrap::None,
        });
        Ok(())
    }
    fn layout(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<Arc<TextLayout>, UiError> {
        self.layout_at(fonts, families, request, 0)
    }
    /// Lays out text starting at `offset` in the request's span coordinates.
    fn layout_at(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
        offset: usize,
    ) -> Result<Arc<TextLayout>, UiError> {
        let request = self.minimum_width(fonts, families, request)?;
        let shown = self.shorten(fonts, families, request)?;
        self.cut = shown.as_ref().map(|s| s.cut);
        let request = shown.as_ref().map_or(request, |s| s.request(request));
        self.configure(request, families, offset)?;
        self.buffer.set_width(text_width(request.width))?;
        Ok(self.buffer.layout(fonts)?)
    }
    /// Whether this text uses paragraph chunks, deciding again when its revision
    /// changes. Single-line and shortened text never does.
    fn chunked(&mut self, request: &TextRequest<'_>) -> bool {
        if request.single_line || request.style.overflow != crate::TextOverflow::Wrap {
            self.chunks = None;
            return false;
        }
        if self.chunked_revision != Some(request.revision) {
            self.chunked_revision = Some(request.revision);
            let wanted = chunks::wanted(request.text, self.chunks.is_some());
            if wanted && self.chunks.is_none() {
                self.chunks = Some(Box::default());
                self.buffer = TextBuffer::new();
                self.prepared = None;
                self.prepared_layout = None;
            } else if !wanted {
                self.chunks = None;
            }
        }
        self.chunks.is_some()
    }
    /// Prepared glyph ink in text-local units.
    fn ink_bounds(&self) -> Option<Rect> {
        match &self.prepared {
            Some(prepared) => prepared.ink_bounds(),
            None => self.chunks.as_ref()?.ink,
        }
    }
    /// Whether glyphs at `origin`, or their shadow, can show inside `clip`.
    fn ink_visible(
        &self,
        origin: [f32; 2],
        shadow_origin: Option<[f32; 2]>,
        clip: Bounds,
        area: &PassArea,
    ) -> bool {
        let visible = |ink: Rect, origin: [f32; 2]| {
            area.clip(text_ink_at(ink, origin).intersection(clip))
                .is_some()
        };
        self.ink_bounds().is_some_and(|ink| {
            visible(ink, origin) || shadow_origin.is_some_and(|origin| visible(ink, origin))
        })
    }
    /// Physical pixels that prepared glyphs at `origin`, or their shadow, touch without a
    /// clip.
    fn ink(&self, origin: [f32; 2], shadow_origin: Option<[f32; 2]>, area: &PassArea) -> [u32; 4] {
        let Some(ink) = self.ink_bounds() else {
            return [0; 4];
        };
        let pixels = |origin| area.clip(text_ink_at(ink, origin)).unwrap_or_default();
        covering(
            pixels(origin),
            shadow_origin.map(pixels).unwrap_or_default(),
        )
    }
    /// Whether the current layout has drawable geometry, or needs none off screen.
    fn ready(&self) -> bool {
        self.prepared.is_some()
            || self.deferred
            || self.chunks.as_ref().is_some_and(|c| c.prepared())
    }
    fn atlas_full(&self) -> bool {
        self.prepared.as_ref().is_some_and(|p| p.atlas_full())
            || self.chunks.as_ref().is_some_and(|c| c.atlas_full())
    }
    /// Drops glyph geometry until the text can reach its clip. A given layout is
    /// kept for interaction.
    fn defer(&mut self, height: f32, layout: Option<Arc<TextLayout>>) {
        self.prepared = None;
        self.deferred_height = height;
        self.prepared_layout = layout;
        self.raster_phase = None;
        self.deferred = true;
    }
    /// Selection rectangles with the index of the drawable part each lies in.
    fn selection_rects(
        &self,
        range: std::ops::Range<usize>,
    ) -> Result<Vec<(Rect, usize)>, UiError> {
        match &self.chunks {
            Some(chunks) => chunks.selection_rects(range),
            None if self.deferred && self.prepared_layout.is_none() => Ok(Vec::new()),
            None => Ok(self
                .prepared_layout
                .as_ref()
                .ok_or(UiError::InvalidGeometry)?
                .selection_rects(self.prepared_cut.map_or(range.clone(), |c| c.shown(range)))?
                .map(|r| (r, 0))
                .collect()),
        }
    }
    fn caret(&self, position: rxui_draw::TextPosition) -> Option<rxui_draw::TextCaret> {
        match &self.chunks {
            Some(chunks) => chunks.caret(position),
            None => self.prepared_layout.as_ref()?.caret(position),
        }
    }
    /// One drawable part and its vertical offset: a chunk, or the whole text.
    fn part(&self, index: usize) -> Option<(&PreparedText, f32)> {
        match &self.chunks {
            Some(chunks) => chunks.chunk(index),
            None => self.prepared.as_ref().map(|p| (p, 0.)),
        }
    }
    /// Size at the requested width. Probe widths reuse the configured snapshot's
    /// shaped runs without building glyph snapshots or changing its width.
    fn measure(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
    ) -> Result<[f32; 2], UiError> {
        self.measure_at(fonts, families, request, 0)
    }
    fn measure_at(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
        offset: usize,
    ) -> Result<[f32; 2], UiError> {
        let request = self.minimum_width(fonts, families, request)?;
        let shown = self.shorten(fonts, families, request)?;
        let request = shown.as_ref().map_or(request, |s| s.request(request));
        self.configure(request, families, offset)?;
        let width = text_width(request.width);
        let size = self.buffer.measure(fonts, width)?;
        self.baseline = self.buffer.first_baseline(fonts, width)?;
        Ok(size)
    }
    /// Size of whole or chunked text at the requested width.
    fn measure_text(
        &mut self,
        fonts: &mut TextSystem,
        families: &FamilyMap,
        request: TextRequest<'_>,
        generation: u64,
    ) -> Result<[f32; 2], UiError> {
        if self.chunked(&request) {
            let chunks = self.chunks.as_mut().unwrap();
            let (size, baseline) = chunks.measure(fonts, families, request, generation)?;
            self.baseline = baseline;
            return Ok(size);
        }
        self.measure(fonts, families, request)
    }
}
/// Prepared placeholder of an empty input, retained separately from its value text.
#[derive(Default)]
struct PlaceholderResource {
    text: String,
    resource: TextResource,
}
impl PlaceholderResource {
    fn current(&self, request: &TextRequest<'_>, generation: u64, raster_scale: f32) -> bool {
        self.resource.prepared.is_some()
            && self.text == request.text
            && self.resource.prepared_revision == request.revision
            && Some(self.resource.prepared_width) == text_width(request.width)
            && self.resource.font_generation == generation
            && self.resource.raster_scale == raster_scale
    }
}
/// Cache only fractional physical placement: whole pixel translations keep
/// prepared texels aligned, including integer shifts into cropped opacity layers.
fn raster_phase(origin: [f32; 2], scale: f32) -> [f32; 2] {
    origin.map(|v| (v * scale).rem_euclid(1.))
}
/// Phase-only movement must not upload every retained offscreen row. Keep its
/// old prepared phase until its ink can reach the clip; allow a pixel of fringe
/// for phase quantization and the coverage filter. Layout changes still prepare.
fn text_ink_visible(
    ui: &Ui,
    id: ElementId,
    resource: &TextResource,
    origin: [f32; 2],
    scale: f32,
) -> bool {
    let Some(ink) = resource.ink_bounds() else {
        return false;
    };
    let Some(extent) = ui.ink_extent(id) else {
        return false;
    };
    ink_intersects(ink, origin, extent.clip, scale)
        || ui.text_shadow(id).is_some_and(|(shadow, _)| {
            ink_intersects(ink, shadow.origin(origin), extent.clip, scale)
        })
}
/// Whether text laid out at `origin` is too far above or below its clip to paint.
/// Two ems cover glyph overhang, which is unknown before geometry is prepared.
#[inline]
fn text_out_of_reach(
    height: f32,
    request: &TextRequest<'_>,
    origin: [f32; 2],
    clip: Bounds,
    shadow: Option<crate::TextShadow>,
) -> bool {
    let em = request
        .spans
        .iter()
        .filter_map(|span| span.font_size)
        .fold(request.font_size, f32::max);
    let misses = |origin: [f32; 2]| {
        origin[1] - 2. * em >= clip.y + clip.height || origin[1] + height + 2. * em <= clip.y
    };
    clip.width <= 0.
        || clip.height <= 0.
        || (misses(origin) && shadow.is_none_or(|shadow| misses(shadow.origin(origin))))
}
fn text_ink_at(ink: Rect, origin: [f32; 2]) -> Bounds {
    Bounds {
        x: origin[0] + ink.x,
        y: origin[1] + ink.y,
        width: ink.width,
        height: ink.height,
    }
}
fn ink_intersects(ink: Rect, origin: [f32; 2], clip: Bounds, scale: f32) -> bool {
    let fringe = 1. / scale;
    let bounds = Bounds {
        x: origin[0] + ink.x - fringe,
        y: origin[1] + ink.y - fringe,
        width: ink.width + 2. * fringe,
        height: ink.height + 2. * fringe,
    }
    .intersection(clip);
    bounds.width > 0. && bounds.height > 0.
}
fn raster_options(origin: [f32; 2], scale: f32) -> TextRasterOptions {
    TextRasterOptions::new()
        .raster_scale(scale)
        .physical_origin(origin.map(|v| v * scale))
}
fn text_width(width: TextWidth) -> Option<f32> {
    match width {
        TextWidth::MinContent => Some(0.),
        TextWidth::MaxContent => None,
        TextWidth::Available(width) => Some(width),
    }
}

/// Texts of one custom element that keep their shaping. Later ones share the last slot.
const CUSTOM_TEXTS: usize = 64;

/// Cumulative image preparation work.
///
/// Placements share uploaded pixels and bindings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ImageStats {
    /// CPU images uploaded to this painter's device.
    pub uploads: u64,
    /// Uploaded CPU RGBA byte count.
    pub uploaded_bytes: u64,
    /// Created source/sampler bindings, including storage replacement.
    pub bindings: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ImageKey {
    id: crate::ImageId,
    filter: crate::ImageFilter,
    alpha: crate::ImageAlpha,
}
struct ImageResource {
    texture: Option<rxui_draw::Texture>,
    view: Option<rxui_draw::wgpu::TextureView>,
}
struct GradientResource {
    description: crate::LinearGradient,
    brush: rxui_draw::Brush,
}
fn image_key(image: &crate::ImageInfo<'_>) -> ImageKey {
    ImageKey {
        id: image.source.id(),
        filter: image.filter,
        alpha: image.alpha,
    }
}
/// Measures text for a [`Ui`] and paints it with `rxui-draw`.
///
/// It owns fonts and caches, but no window. In a custom host, pass it to [`Ui::prepare`] as
/// the text measurer, call [`Self::prepare`] before acquiring the frame, and then
/// [`Self::paint`] or [`Self::compose`].
///
/// It loads no system fonts by itself: call [`Self::register_font`], or find installed ones
/// through [`Self::fonts_mut`]. See
/// [Family matching and fallback](https://github.com/hxyulin/rxui/blob/main/docs/fonts.md#family-matching-and-fallback).
pub struct UiPainter {
    fonts: TextSystem,
    families: FamilyMap,
    generation: u64,
    pub(crate) painter: Painter,
    /// The format whose pipelines other threads create, or created.
    background: Option<RenderFormat>,
    texts: IdMap<ElementId, TextResource>,
    /// Texts that custom elements measure, in the order of their calls.
    custom_texts: IdMap<ElementId, Vec<TextResource>>,
    /// Measures a letter for the baseline of an empty line.
    letter: TextResource,
    gradients: IdMap<ElementId, GradientResource>,
    graphics: GraphicsContext,
    images: HashMap<crate::ImageId, ImageResource>,
    image_bindings: HashMap<ImageKey, rxui_draw::TextureBinding>,
    image_placements: IdMap<ElementId, ImageKey>,
    image_stats: ImageStats,
    layers: IdMap<ElementId, composition::LayerResource>,
    compositions: HashMap<u64, Arc<composition::CompositionPlan>>,
    layer_stats: LayerStats,
    customs: IdMap<ElementId, Box<dyn std::any::Any>>,
    placeholders: IdMap<ElementId, PlaceholderResource>,
    /// Last text pass per placement, by tree, including atlas pressure.
    passes: HashMap<u64, TextPass>,
    /// Texts of the running pass from the first that needs new glyphs on, in order.
    waiting: Vec<(WaitingText, (Arc<TextLayout>, TextPreparation))>,
    /// How often painting changed from drawing boxes to drawing texts.
    #[cfg(test)]
    text_runs: usize,
    /// Draws every text right after its box, for comparison.
    #[cfg(test)]
    in_order: bool,
    /// Prepares every text at once, for comparison.
    #[cfg(test)]
    one_by_one: bool,
}
/// Owner of a laid out text that waits until the new glyphs of the frame are generated
/// together.
struct WaitingText {
    id: ElementId,
    placeholder: bool,
    /// Glyphs of later elements, which keep their space in the atlas until this text has
    /// taken its own.
    later: Vec<PreparedText>,
}
/// Texts that wait at most. The glyphs of a waiting text are looked up twice, so a single new
/// glyph should not make a thousand texts after it wait. Tests reach the limit with few texts.
const MAX_WAITING: usize = if cfg!(test) { 4 } else { 64 };
/// Replaces the glyphs of `resource`, or lets the text wait if one is missing. Later texts
/// then wait too, so that all take their space in the atlas in the order of the tree.
fn prepare_or_wait(
    painter: &mut Painter,
    waiting: &mut Vec<(WaitingText, (Arc<TextLayout>, TextPreparation))>,
    resource: &mut TextResource,
    (id, placeholder): (ElementId, bool),
    layout: &Arc<TextLayout>,
    options: TextRasterOptions,
) -> Result<(), UiError> {
    resource.prepared = None;
    if waiting.is_empty() {
        resource.prepared = painter.text().prepare_cached_text(layout, options)?;
    }
    if resource.prepared.is_none() {
        let owner = WaitingText {
            id,
            placeholder,
            later: Vec::new(),
        };
        waiting.push((owner, (layout.clone(), options.into())));
    }
    Ok(())
}
/// What a text pass over one placement saw. While the placement's composition key
/// and the raster scale are unchanged, its visible text is unchanged too, and the
/// pass is skipped; image and custom elements are still prepared every time.
#[derive(Default)]
struct TextPass {
    key: [u64; 4],
    raster_scale: f32,
    images: Vec<ElementId>,
    customs: Vec<ElementId>,
    has_gradients: bool,
    atlas_full: bool,
}
impl UiPainter {
    /// Creates a renderer on an application-owned wgpu device and queue.
    pub fn new(device: &rxui_draw::wgpu::Device, queue: &rxui_draw::wgpu::Queue) -> Self {
        Self::from_wgpu(device, queue)
    }

    /// Creates a renderer on an application-owned device and queue.
    /// Does not create a surface, select an adapter, or install device callbacks.
    pub fn from_wgpu(device: &rxui_draw::wgpu::Device, queue: &rxui_draw::wgpu::Queue) -> Self {
        Self::with_graphics(&GraphicsContext::from_device_queue(device, queue))
    }

    /// Creates empty fonts and renderer caches for this graphics device.
    pub fn with_graphics(graphics: &GraphicsContext) -> Self {
        Self {
            fonts: TextSystem::new(),
            families: FamilyMap::new(),
            generation: 0,
            painter: Painter::new(graphics),
            background: None,
            texts: IdMap::default(),
            custom_texts: IdMap::default(),
            letter: TextResource::default(),
            gradients: IdMap::default(),
            graphics: graphics.clone(),
            images: HashMap::new(),
            image_bindings: HashMap::new(),
            image_placements: IdMap::default(),
            image_stats: ImageStats::default(),
            layers: IdMap::default(),
            compositions: HashMap::new(),
            layer_stats: LayerStats::default(),
            customs: IdMap::default(),
            placeholders: IdMap::default(),
            passes: HashMap::new(),
            waiting: Vec::new(),
            #[cfg(test)]
            text_runs: 0,
            #[cfg(test)]
            in_order: false,
            #[cfg(test)]
            one_by_one: false,
        }
    }
    /// Cumulative image upload/binding counters.
    pub fn image_stats(&self) -> ImageStats {
        self.image_stats
    }
    /// Font loading/configuration access. Each call advances measurement generation,
    /// invalidating text measurements on the next prepare. Load/discover once at startup.
    pub fn fonts_mut(&mut self) -> &mut TextSystem {
        self.invalidate_fonts();
        &mut self.fonts
    }
    /// Replaces every font, for a host that loaded them on another thread.
    #[cfg(feature = "native")]
    pub(crate) fn set_fonts(&mut self, fonts: TextSystem) {
        self.fonts = fonts;
        self.invalidate_fonts();
    }
    fn invalidate_fonts(&mut self) {
        self.generation = self
            .generation
            .checked_add(1)
            .expect("RXUI font generation exhausted");
    }
    /// Adds the faces of a TrueType or OpenType file or collection, and returns them.
    ///
    /// Select one with `FontFamily::Named` and a family name that it reports, or use it for a
    /// generic family with [`Self::map_family`]. The bytes are kept, not copied. Register a font
    /// once, not per frame: every UI that uses this painter measures its text again.
    ///
    /// # Errors
    ///
    /// Returns `UiError::Text` for invalid data and changes nothing.
    pub fn register_font(
        &mut self,
        bytes: impl Into<Arc<[u8]>>,
    ) -> Result<Vec<crate::FontFace>, UiError> {
        let faces = self.fonts.load_font_shared(bytes.into())?;
        self.invalidate_fonts();
        Ok(faces.into_iter().map(font_face).collect())
    }
    /// Resolves `family` to the loaded family `target` before shaping: map
    /// `FontFamily::SansSerif` to choose the default UI face, or a named alias
    /// such as "Brand" to a concrete family. Mapping is one step, not recursive.
    /// Missing glyphs still fall back to other loaded faces. A changed mapping
    /// re-measures text on the next prepare.
    pub fn map_family(
        &mut self,
        family: impl Into<crate::FontFamily>,
        target: impl Into<Arc<str>>,
    ) {
        let target = target.into();
        let family = family.into();
        if self.families.mapped.get(&family) != Some(&target) {
            self.families.mapped.insert(family, target);
            self.invalidate_fonts();
        }
    }
    /// Removes a mapping from [`Self::map_family`], restoring the family's own
    /// matching. Returns whether a mapping existed.
    pub fn unmap_family(&mut self, family: &crate::FontFamily) -> bool {
        let removed = self.families.mapped.remove(family).is_some();
        if removed {
            self.invalidate_fonts();
        }
        removed
    }
    /// Loaded family `family` currently resolves to, if mapped.
    pub fn family_mapping(&self, family: &crate::FontFamily) -> Option<&str> {
        self.families.mapped.get(family).map(|name| &**name)
    }
    /// Read-only font information.
    pub fn fonts(&self) -> &TextSystem {
        &self.fonts
    }
    /// Shapes text whose family is the generic sans-serif default with this loaded
    /// family instead; None restores the generic family. The native host sets the
    /// platform interface font here. Advances the measurement generation on change.
    pub fn set_sans_serif_family(&mut self, family: Option<Arc<str>>) {
        if self.families.sans_serif != family {
            self.families.sans_serif = family;
            self.fonts_mut();
        }
    }
    /// Family substituted for the generic sans-serif default, if any.
    pub fn sans_serif_family(&self) -> Option<&str> {
        self.families.sans_serif.as_deref()
    }
    /// RXUI drawing renderer access for cache statistics and explicit customization.
    pub fn painter(&mut self) -> &mut Painter {
        &mut self.painter
    }
    /// Starts creating the pipelines for `format` on other threads. A frame then waits for
    /// only those that it draws with; see [`Painter::prepare_in_background`].
    #[cfg(feature = "native")]
    pub(crate) fn prepare_in_background(&mut self, format: &RenderFormat) -> Result<(), UiError> {
        if self.background.as_ref() != Some(format) {
            if let Some(early) = &self.background {
                log::debug!("early pipelines are for {early:?}, but the window has {format:?}");
            }
            self.painter.prepare_in_background(format)?;
            self.background = Some(format.clone());
        }
        Ok(())
    }
    /// Whether the placement's last preparation omitted glyphs under atlas pressure.
    /// Partial text remains drawable. Custom hosts should pace another preparation
    /// and redraw while this is true, allowing obsolete texts/GPU leases to retire.
    pub fn text_atlas_full(&self, ui: &Ui) -> bool {
        self.passes.get(&ui.tree_id()).is_some_and(|p| p.atlas_full)
    }
    /// Prepares pipelines and changed text resources for this layout/device/DPI.
    /// Whole physical-pixel placement, color, hover and focus changes retain text.
    /// A changed layout, raster density or fractional pixel origin prepares a replacement.
    /// Also prepares cropped opacity layers for this destination format/scale.
    /// Layer storage is reused; contents are recorded by [`Self::compose`].
    pub fn prepare(
        &mut self,
        ui: &Ui,
        format: &RenderFormat,
        raster_scale: f32,
    ) -> Result<(), UiError> {
        #[cfg(feature = "devtools")]
        let started = ui.inspector.clock();
        self.prepare_placement(ui, format, raster_scale)?;
        #[cfg(feature = "devtools")]
        {
            use crate::ui::inspection::Phase;
            ui.inspector.record(Phase::Preparation, started);
            if let Some(closed) = ui.inspector.take_closed() {
                self.forget(&closed.ui);
            }
            if let Some(panel) = ui.inspector.panel() {
                self.prepare_placement(panel, format, raster_scale)?;
            }
        }
        Ok(())
    }
    fn prepare_placement(
        &mut self,
        ui: &Ui,
        format: &RenderFormat,
        raster_scale: f32,
    ) -> Result<(), UiError> {
        profiling::scope!("rxui::UiPainter::prepare");
        if !ui.is_prepared()
            || ui.measurement_generation() != self.generation
            || !raster_scale.is_finite()
            || raster_scale <= 0.
        {
            return Err(UiError::InvalidGeometry);
        }
        {
            profiling::scope!("rxui::prepare_pipelines");
            if self.background.as_ref() != Some(format) {
                self.painter.prepare(format)?;
            }
        }
        let key = ui.composition_key();
        let previous = (self.passes.remove(&ui.tree_id()))
            .filter(|p| p.raster_scale == raster_scale && !p.atlas_full)
            .and_then(|p| Some((ui.changed_since(p.key)?, p)));
        let pass = match previous {
            // The images and custom elements stay: only a new tree adds or removes them.
            Some((changed, mut pass)) => {
                let mut update = TextPass::default();
                self.prepare_contents(ui, changed, raster_scale, &mut update)?;
                pass.key = key;
                pass.has_gradients |= update.has_gradients;
                pass.atlas_full |= update.atlas_full;
                pass
            }
            None => self.prepare_texts(ui, raster_scale)?,
        };
        self.prepare_images(ui, format, &pass.images)?;
        self.prepare_customs(ui, format, raster_scale, &pass.customs)?;
        if pass.has_gradients {
            self.painter.shapes().prepare_brush(format)?;
        }
        self.prepare_composition(ui, format, raster_scale, pass.has_gradients)?;
        self.passes.insert(ui.tree_id(), pass);
        Ok(())
    }
    fn prepare_texts(&mut self, ui: &Ui, raster_scale: f32) -> Result<TextPass, UiError> {
        profiling::scope!("rxui::prepare_texts");
        self.texts
            .retain(|id, _| !ui.owns_element(*id) || ui.contains_element(*id));
        self.custom_texts
            .retain(|id, _| !ui.owns_element(*id) || ui.contains_element(*id));
        self.placeholders
            .retain(|id, _| !ui.owns_element(*id) || ui.placeholder_request(*id).is_some());
        self.gradients
            .retain(|id, _| !ui.owns_element(*id) || ui.background_gradient(*id).is_some());
        // One pass over visible nodes, without building ElementInfo for each:
        // images and custom elements are rare and prepared from their full info.
        let mut pass = TextPass {
            key: ui.composition_key(),
            raster_scale,
            ..TextPass::default()
        };
        self.prepare_contents(ui, ui.painting_ids(), raster_scale, &mut pass)?;
        Ok(pass)
    }
    fn prepare_contents(
        &mut self,
        ui: &Ui,
        ids: &[ElementId],
        raster_scale: f32,
        pass: &mut TextPass,
    ) -> Result<(), UiError> {
        let result = ids.iter().try_for_each(|&id| {
            self.prepare_content(ui, id, raster_scale, pass)?;
            if self.waiting.len() >= MAX_WAITING {
                self.prepare_waiting(pass)?;
            }
            #[cfg(test)]
            if self.one_by_one {
                self.prepare_waiting(pass)?;
            }
            Ok(())
        });
        // Texts before a failed one are prepared.
        self.prepare_waiting(pass).and(result)
    }
    /// Generates the glyphs of all waiting texts and prepares them.
    fn prepare_waiting(&mut self, pass: &mut TextPass) -> Result<(), UiError> {
        if self.waiting.is_empty() {
            return Ok(());
        }
        let (owners, texts): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.waiting).into_iter().unzip();
        self.painter.text().prepare_together(&texts, |renderer| {
            for (owner, (layout, preparation)) in owners.into_iter().zip(&texts) {
                let prepared = renderer.prepare_text(layout, *preparation)?;
                pass.atlas_full |= prepared.atlas_full();
                let resource = if owner.placeholder {
                    self.placeholders
                        .get_mut(&owner.id)
                        .map(|p| &mut p.resource)
                } else {
                    self.texts.get_mut(&owner.id)
                };
                if let Some(resource) = resource {
                    resource.prepared = Some(prepared);
                }
            }
            Ok(())
        })
    }
    /// Holds the glyphs that preparing this element can release until the waiting texts
    /// have their space. The atlas is then used as if no text waited.
    fn hold_glyphs(
        &mut self,
        id: ElementId,
        placeholder: bool,
        pass: &mut TextPass,
    ) -> Result<(), UiError> {
        let Some((last, _)) = self.waiting.last_mut() else {
            return Ok(());
        };
        let resource = if placeholder {
            self.placeholders.get(&id).map(|p| &p.resource)
        } else {
            self.texts.get(&id)
        };
        if let Some(resource) = resource {
            last.later.extend(resource.prepared.clone());
            // Chunks, which layout has created already, release and generate their own.
            if resource.chunks.is_some() {
                return self.prepare_waiting(pass);
            }
        }
        Ok(())
    }
    /// Prepares one element's gradient and text, and notes in `pass` what else it needs.
    fn prepare_content(
        &mut self,
        ui: &Ui,
        id: ElementId,
        raster_scale: f32,
        pass: &mut TextPass,
    ) -> Result<(), UiError> {
        if let Some(description) = ui.background_gradient(id) {
            pass.has_gradients = true;
            if self
                .gradients
                .get(&id)
                .is_none_or(|r| &r.description != description)
            {
                let brush = description.prepare(&self.graphics)?;
                self.gradients.insert(
                    id,
                    GradientResource {
                        description: description.clone(),
                        brush,
                    },
                );
            }
        } else {
            self.gradients.remove(&id);
        }
        let VisibleText {
            request,
            origin,
            clip,
            shadow,
            editor,
        } = match ui.visible_content(id) {
            None => return Ok(()),
            Some(VisibleContent::Text(text)) => text,
            Some(content) => {
                match content {
                    VisibleContent::Image => pass.images.push(id),
                    VisibleContent::Custom => pass.customs.push(id),
                    _ => {}
                }
                self.hold_glyphs(id, false, pass)?;
                self.texts.remove(&id);
                return Ok(());
            }
        };
        let width = text_width(request.width).unwrap_or_default();
        let phase = raster_phase(origin, raster_scale);
        // Only an empty input shows a placeholder.
        let placeholder = (request.text.is_empty())
            .then(|| ui.placeholder_request(id))
            .flatten();
        self.hold_glyphs(id, true, pass)?;
        if let Some(placeholder) = placeholder {
            let entry = self.placeholders.entry(id).or_default();
            let placeholder_origin = ui.text_origin(id, true).ok_or(UiError::InvalidGeometry)?;
            let placeholder_phase = raster_phase(placeholder_origin, raster_scale);
            if !entry.current(&placeholder, self.generation, raster_scale)
                || entry.resource.atlas_full()
                || (entry.resource.raster_phase != Some(placeholder_phase)
                    && text_ink_visible(ui, id, &entry.resource, placeholder_origin, raster_scale))
            {
                let layout = entry
                    .resource
                    .layout(&mut self.fonts, &self.families, placeholder)?;
                prepare_or_wait(
                    &mut self.painter,
                    &mut self.waiting,
                    &mut entry.resource,
                    (id, true),
                    &layout,
                    raster_options(placeholder_origin, raster_scale),
                )?;
                entry.resource.prepared_layout = Some(layout);
                entry.resource.raster_scale = raster_scale;
                entry.resource.raster_phase = Some(placeholder_phase);
                entry.resource.prepared_width = width;
                entry.resource.prepared_revision = placeholder.revision;
                entry.resource.font_generation = self.generation;
                entry.text.clear();
                entry.text.push_str(placeholder.text);
            }
            pass.atlas_full |= entry.resource.atlas_full();
        } else {
            self.placeholders.remove(&id);
        }
        self.hold_glyphs(id, false, pass)?;
        let resource = self.texts.entry(id).or_default();
        if resource.deferred
            && resource.prepared_revision == request.revision
            && resource.prepared_width == width
            && resource.font_generation == self.generation
            && text_out_of_reach(resource.deferred_height, &request, origin, clip, shadow)
        {
            return Ok(());
        }
        let phase_current = resource.raster_phase == Some(phase)
            || !text_ink_visible(ui, id, resource, origin, raster_scale);
        let current = resource.prepared_revision == request.revision
            && resource.prepared_width == width
            && resource.font_generation == self.generation
            && resource.raster_scale == raster_scale
            && phase_current;
        // The common unchanged case reads only these fields; chunked text never
        // holds whole-text geometry.
        if current && resource.prepared.as_ref().is_some_and(|p| !p.atlas_full()) {
            return Ok(());
        }
        if resource.chunked(&request) {
            resource.deferred = false;
            let chunks = resource.chunks.as_mut().unwrap();
            chunks.layout(&mut self.fonts, &self.families, request, self.generation)?;
            chunks.prepare(
                &mut self.painter,
                raster_scale,
                &request,
                origin,
                clip,
                shadow,
            )?;
            pass.atlas_full |= chunks.atlas_full();
            resource.prepared_revision = request.revision;
            resource.prepared_width = width;
            resource.font_generation = self.generation;
            resource.raster_scale = raster_scale;
            resource.raster_phase = Some(phase);
            return Ok(());
        }
        if !editor {
            // Text that starts below its clip needs no height. Other text has
            // usually been measured at this width already.
            let mut height = f32::INFINITY;
            if origin[1] < clip.y && !text_out_of_reach(height, &request, origin, clip, shadow) {
                height = resource.measure(&mut self.fonts, &self.families, request)?[1];
            }
            if text_out_of_reach(height, &request, origin, clip, shadow) {
                resource.defer(height, None);
                resource.prepared_revision = request.revision;
                resource.prepared_width = width;
                resource.font_generation = self.generation;
                return Ok(());
            }
        }
        let layout = resource.layout(&mut self.fonts, &self.families, request)?;
        if request.single_line {
            layout.prepare_interaction()?;
        }
        if resource
            .prepared_layout
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &layout))
            || resource.raster_scale != raster_scale
            || !phase_current
            || resource.prepared.as_ref().is_none_or(|p| p.atlas_full())
        {
            resource.prepared_layout = None;
            resource.prepared_width = width;
            if text_out_of_reach(layout.size()[1], &request, origin, clip, shadow) {
                resource.defer(layout.size()[1], Some(layout));
                resource.prepared_revision = request.revision;
                resource.font_generation = self.generation;
                return Ok(());
            }
            prepare_or_wait(
                &mut self.painter,
                &mut self.waiting,
                resource,
                (id, false),
                &layout,
                raster_options(origin, raster_scale),
            )?;
            resource.deferred = false;
            resource.prepared_layout = Some(layout);
            resource.raster_scale = raster_scale;
            resource.raster_phase = Some(phase);
        }
        // Hidden text can change while the layout stays the same.
        resource.prepared_cut = resource.cut;
        resource.prepared_revision = request.revision;
        resource.font_generation = self.generation;
        pass.atlas_full |= resource.atlas_full();
        Ok(())
    }
    fn prepare_customs(
        &mut self,
        ui: &Ui,
        format: &RenderFormat,
        raster_scale: f32,
        ids: &[ElementId],
    ) -> Result<(), UiError> {
        profiling::scope!("rxui::prepare_customs");
        self.customs
            .retain(|id, _| !ui.owns_element(*id) || ui.custom_element(*id).is_some());
        for element in ids.iter().filter_map(|id| ui.element(*id)) {
            let Some(custom) = ui.custom_element(element.id) else {
                continue;
            };
            // A custom pipeline must match the attachment it actually paints into.
            // Opacity layers can differ from the window (e.g. RGBA layers for BGRA).
            let mut ancestor = Some(element.id);
            let mut in_layer = false;
            while let Some(id) = ancestor {
                let Some((parent, opacity)) = ui.composition_node(id) else {
                    break;
                };
                if opacity < 1. {
                    in_layer = true;
                    break;
                }
                ancestor = parent;
            }
            let custom_format = if in_layer {
                format.layer()?
            } else {
                format.clone()
            };
            let state = self
                .customs
                .entry(element.id)
                .or_insert_with(|| custom.new_state());
            // A replacement element of another type at the same identity starts fresh.
            if (**state).type_id() != custom.state_type() {
                *state = custom.new_state();
            }
            custom.prepare(
                state.as_mut(),
                &element,
                &mut crate::CustomPrepare {
                    device: self.graphics.device(),
                    queue: self.graphics.queue(),
                    painter: &mut self.painter,
                    fonts: &mut self.fonts,
                    format: &custom_format,
                    raster_scale,
                    families: &self.families,
                },
            )?;
        }
        Ok(())
    }
    fn prepare_images(
        &mut self,
        ui: &Ui,
        format: &RenderFormat,
        ids: &[ElementId],
    ) -> Result<(), UiError> {
        profiling::scope!("rxui::prepare_images");
        self.image_placements
            .retain(|id, _| !ui.owns_element(*id) || ui.contains_element(*id));
        let mut seen = HashSet::new();
        for element in ids.iter().filter_map(|id| ui.element(*id)) {
            let Some(image) = element.image else {
                continue;
            };
            let key = image_key(&image);
            self.image_placements.insert(element.id, key);
            if !seen.insert(key) {
                continue;
            }
            let resource = self.images.entry(key.id).or_insert(ImageResource {
                texture: None,
                view: None,
            });
            let current = match image.source.source() {
                crate::image::Source::Rgba { size, bytes } => {
                    if resource.texture.is_none() {
                        let texture = self
                            .graphics
                            .create_texture(rxui_draw::TextureOptions::new(size[0], size[1]))?;
                        texture.write(bytes)?;
                        self.image_stats.uploads += 1;
                        self.image_stats.uploaded_bytes += bytes.len() as u64;
                        resource.texture = Some(texture);
                    }
                    Some(resource.texture.as_ref().unwrap().view().clone())
                }
                crate::image::Source::View { view, .. } => Some(view.clone()),
                crate::image::Source::External(source) => source.snapshot().map(|(view, _)| view),
                crate::image::Source::Framebuffer(source) => match source.view() {
                    Ok(view) => Some(view),
                    Err(rxui_draw::Error::TargetSuspended) => None,
                    Err(e) => return Err(e.into()),
                },
            };
            if resource.view != current {
                for filter in [crate::ImageFilter::Linear, crate::ImageFilter::Nearest] {
                    for alpha in [
                        crate::ImageAlpha::Straight,
                        crate::ImageAlpha::Premultiplied,
                    ] {
                        self.image_bindings.remove(&ImageKey {
                            id: key.id,
                            filter,
                            alpha,
                        });
                    }
                }
                resource.view = current;
            }
            let Some(view) = &resource.view else {
                continue;
            };
            if !self.image_bindings.contains_key(&key) {
                let options = rxui_draw::TextureBindingOptions::new()
                    .filter(match key.filter {
                        crate::ImageFilter::Nearest => rxui_draw::TextureFilter::Nearest,
                        crate::ImageFilter::Linear => rxui_draw::TextureFilter::Linear,
                    })
                    .alpha(match key.alpha {
                        crate::ImageAlpha::Straight => rxui_draw::TextureAlpha::Straight,
                        crate::ImageAlpha::Premultiplied => rxui_draw::TextureAlpha::Premultiplied,
                    });
                let binding =
                    if let crate::image::Source::Framebuffer(source) = image.source.source() {
                        self.painter
                            .textures()
                            .create_sampled_binding_with_options(source, options)?
                    } else {
                        self.painter.create_image_binding(view, options)?
                    };
                self.image_bindings.insert(key, binding);
                self.image_stats.bindings += 1;
            }
            self.painter
                .prepare_image(&self.image_bindings[&key], format)?;
        }
        self.prune_images();
        Ok(())
    }
    fn prune_images(&mut self) {
        let keys: HashSet<_> = self.image_placements.values().copied().collect();
        let ids: HashSet<_> = keys.iter().map(|key| key.id).collect();
        self.images.retain(|id, _| ids.contains(id));
        self.image_bindings.retain(|key, _| keys.contains(key));
    }
    /// Draws the prepared UI into a render pass.
    ///
    /// `scale` converts logical units to physical pixels. The host sets the clip and submits the
    /// frame. Elements outside the clip record no draws.
    ///
    /// # Errors
    ///
    /// Returns [`UiError::CompositionRequired`] if an element has an opacity between 0 and 1. Use
    /// [`Self::compose`] then.
    pub fn paint(&mut self, ui: &Ui, pass: &mut RenderPass<'_>, scale: f32) -> Result<(), UiError> {
        profiling::scope!("rxui::UiPainter::paint");
        if ui.needs_composition() {
            return Err(UiError::CompositionRequired);
        }
        self.validate_resources(ui, scale)?;
        self.paint_scope(ui, pass, scale, composition::PaintScope::default())
    }
    fn validate_resources(&self, ui: &Ui, scale: f32) -> Result<(), UiError> {
        if !ui.is_prepared() || !scale.is_finite() || scale <= 0. {
            return Err(UiError::InvalidGeometry);
        }
        // `prepare` has just made everything that the rest looks for.
        if self.passes.get(&ui.tree_id()).is_some_and(|pass| {
            pass.key == ui.composition_key()
                && pass.raster_scale == scale
                && ui.measurement_generation() == self.generation
        }) {
            return Ok(());
        }
        for &id in ui.painting_ids() {
            if let Some(description) = ui.background_gradient(id)
                && self
                    .gradients
                    .get(&id)
                    .is_none_or(|r| &r.description != description)
            {
                return Err(UiError::InvalidGeometry);
            }
            match ui.visible_content(id) {
                None | Some(VisibleContent::Other) => {}
                Some(VisibleContent::Text(VisibleText { request, .. })) => {
                    let resource = self.texts.get(&id).ok_or(UiError::InvalidGeometry)?;
                    if !resource.ready()
                        || resource.prepared_revision != request.revision
                        || resource.font_generation != self.generation
                        || Some(resource.prepared_width) != text_width(request.width)
                    {
                        return Err(UiError::InvalidGeometry);
                    }
                    if request.text.is_empty()
                        && let Some(placeholder) = ui.placeholder_request(id)
                        && self.placeholders.get(&id).is_none_or(|p| {
                            !p.current(&placeholder, self.generation, p.resource.raster_scale)
                        })
                    {
                        return Err(UiError::InvalidGeometry);
                    }
                }
                Some(VisibleContent::Image) => {
                    let Some(image) = ui.element(id).and_then(|e| e.image) else {
                        continue;
                    };
                    let key = image_key(&image);
                    if self.image_placements.get(&id) != Some(&key)
                        || !self.images.contains_key(&key.id)
                    {
                        return Err(UiError::InvalidGeometry);
                    }
                    if image.source.pixel_size().is_some()
                        && !self.image_bindings.contains_key(&key)
                    {
                        return Err(UiError::InvalidGeometry);
                    }
                }
                Some(VisibleContent::Custom) => {
                    if let Some(custom) = ui.custom_element(id)
                        && self
                            .customs
                            .get(&id)
                            .is_none_or(|state| (**state).type_id() != custom.state_type())
                    {
                        return Err(UiError::InvalidGeometry);
                    }
                }
            }
        }
        Ok(())
    }
    /// Releases this placement's cached text, images and layers without disturbing other windows using
    /// the same painter. Previously recorded resources retain GPU completion leases.
    pub fn forget(&mut self, ui: &Ui) {
        self.texts.retain(|id, _| !ui.owns_element(*id));
        self.gradients.retain(|id, _| !ui.owns_element(*id));
        self.image_placements.retain(|id, _| !ui.owns_element(*id));
        self.prune_images();
        self.layers.retain(|id, _| !ui.owns_element(*id));
        self.customs.retain(|id, _| !ui.owns_element(*id));
        self.custom_texts.retain(|id, _| !ui.owns_element(*id));
        self.placeholders.retain(|id, _| !ui.owns_element(*id));
        self.compositions.remove(&ui.tree_id());
        self.passes.remove(&ui.tree_id());
        #[cfg(feature = "devtools")]
        if let Some(panel) = ui.inspector.panel() {
            self.forget(panel);
        }
    }
}
pub(crate) fn font_face(info: rxui_draw::FontInfo) -> crate::FontFace {
    crate::FontFace {
        families: info.families,
        postscript_name: info.postscript_name,
        weight: crate::FontWeight(info.weight),
        style: match info.slant {
            FontSlant::Normal => crate::FontStyle::Normal,
            FontSlant::Italic => crate::FontStyle::Italic,
            FontSlant::Oblique => crate::FontStyle::Oblique,
        },
        monospaced: info.monospaced,
    }
}
fn ast_position(p: crate::TextPosition) -> rxui_draw::TextPosition {
    rxui_draw::TextPosition::new(p.byte_offset).affinity(match p.affinity {
        crate::TextAffinity::Upstream => rxui_draw::TextAffinity::Upstream,
        crate::TextAffinity::Downstream => rxui_draw::TextAffinity::Downstream,
    })
}
fn ui_position(p: rxui_draw::TextPosition) -> crate::TextPosition {
    crate::TextPosition {
        byte_offset: p.byte_offset,
        affinity: match p.affinity {
            rxui_draw::TextAffinity::Upstream => crate::TextAffinity::Upstream,
            rxui_draw::TextAffinity::Downstream => crate::TextAffinity::Downstream,
        },
    }
}
/// Geometry for interaction queries: one layout, or stacked paragraph chunks.
/// Offsets are in the source text, also when the layout shows a shortened one.
enum Query<'a> {
    Single(Arc<TextLayout>, Option<ellipsis::Cut>),
    Chunked(&'a chunks::Chunks),
}
fn to_source(
    cut: &Option<ellipsis::Cut>,
    position: rxui_draw::TextPosition,
) -> rxui_draw::TextPosition {
    rxui_draw::TextPosition {
        byte_offset: cut.map_or(position.byte_offset, |c| c.source(position.byte_offset)),
        ..position
    }
}
/// Hidden offsets map to the end of the ellipsis.
fn to_shown(
    cut: &Option<ellipsis::Cut>,
    position: rxui_draw::TextPosition,
) -> rxui_draw::TextPosition {
    let at = position.byte_offset;
    rxui_draw::TextPosition {
        byte_offset: cut.map_or(at, |c| c.shown(at..at).start),
        ..position
    }
}
impl Query<'_> {
    fn hit_test(&self, point: [f32; 2]) -> Option<rxui_draw::TextPosition> {
        match self {
            Self::Single(layout, cut) => layout.hit_test(point).map(|p| to_source(cut, p)),
            Self::Chunked(chunks) => chunks.hit_test(point),
        }
    }
    fn caret(&self, position: rxui_draw::TextPosition) -> Option<rxui_draw::TextCaret> {
        match self {
            Self::Single(layout, cut) => {
                let mut caret = layout.caret(to_shown(cut, position))?;
                caret.position = to_source(cut, caret.position);
                Some(caret)
            }
            Self::Chunked(chunks) => chunks.caret(position),
        }
    }
    fn neighbor(
        &self,
        position: rxui_draw::TextPosition,
        right: bool,
    ) -> Option<rxui_draw::TextPosition> {
        match self {
            Self::Single(layout, cut) => layout
                .visual_neighbor(to_shown(cut, position), right)
                .map(|p| to_source(cut, p)),
            Self::Chunked(chunks) => chunks.neighbor(position, right),
        }
    }
    fn selection_rects(&self, range: std::ops::Range<usize>) -> Result<Vec<Rect>, UiError> {
        Ok(match self {
            Self::Single(layout, cut) => layout
                .selection_rects(cut.map_or(range.clone(), |c| c.shown(range)))?
                .collect(),
            Self::Chunked(chunks) => chunks
                .selection_rects(range)?
                .into_iter()
                .map(|(r, _)| r)
                .collect(),
        })
    }
}
impl UiPainter {
    /// Baseline of a first line without glyphs: where a letter would sit.
    fn empty_line_baseline(&mut self, request: TextRequest<'_>) -> Result<Option<f32>, UiError> {
        if !request.text.is_empty() && !request.text.starts_with('\n') {
            return Ok(None);
        }
        let letter = TextRequest {
            text: "x",
            width: TextWidth::MaxContent,
            spans: &[],
            ..request
        };
        self.letter
            .measure(&mut self.fonts, &self.families, letter)?;
        Ok(Some(self.letter.baseline))
    }
    fn interaction_layout(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
    ) -> Result<Query<'_>, UiError> {
        let resource = self.texts.entry(id).or_default();
        if resource.chunked(&request) {
            let chunks = resource.chunks.as_mut().unwrap();
            chunks.layout(&mut self.fonts, &self.families, request, self.generation)?;
            return Ok(Query::Chunked(chunks));
        }
        if resource.prepared_revision == request.revision
            && resource.font_generation == self.generation
            && request.width == TextWidth::Available(resource.prepared_width)
            && let Some(layout) = &resource.prepared_layout
        {
            return Ok(Query::Single(layout.clone(), resource.prepared_cut));
        }
        let layout = resource.layout(&mut self.fonts, &self.families, request)?;
        Ok(Query::Single(layout, resource.cut))
    }
}
impl TextMeasure for UiPainter {
    fn supports_text_geometry(&self) -> bool {
        true
    }
    fn text_hit_test(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
        point: [f32; 2],
    ) -> Result<Option<crate::TextPosition>, UiError> {
        Ok(self
            .interaction_layout(id, request)?
            .hit_test(point)
            .map(ui_position))
    }
    fn text_caret(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
        position: crate::TextPosition,
    ) -> Result<Option<crate::Bounds>, UiError> {
        Ok(self
            .interaction_layout(id, request)?
            .caret(ast_position(position))
            .map(|c| crate::Bounds {
                x: c.origin[0],
                y: c.origin[1],
                width: 1.,
                height: c.height,
            }))
    }
    fn text_neighbor(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
        position: crate::TextPosition,
        right: bool,
    ) -> Result<Option<crate::TextPosition>, UiError> {
        Ok(self
            .interaction_layout(id, request)?
            .neighbor(ast_position(position), right)
            .map(ui_position))
    }
    fn text_range_rects(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
        range: std::ops::Range<usize>,
    ) -> Result<Option<Vec<crate::Bounds>>, UiError> {
        Ok(Some(
            self.interaction_layout(id, request)?
                .selection_rects(range)?
                .into_iter()
                .map(|r| crate::Bounds {
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                })
                .collect(),
        ))
    }
    fn measure(&mut self, id: ElementId, request: TextRequest<'_>) -> Result<[f32; 2], UiError> {
        self.texts.entry(id).or_default().measure_text(
            &mut self.fonts,
            &self.families,
            request,
            self.generation,
        )
    }
    fn text_baseline(
        &mut self,
        id: ElementId,
        request: TextRequest<'_>,
    ) -> Result<Option<f32>, UiError> {
        if let Some(baseline) = self.empty_line_baseline(request)? {
            return Ok(Some(baseline));
        }
        Ok(self.texts.get(&id).map(|resource| resource.baseline))
    }
    fn measure_custom_text(
        &mut self,
        id: ElementId,
        index: usize,
        request: TextRequest<'_>,
    ) -> Result<crate::TextMetrics, UiError> {
        let texts = self.custom_texts.entry(id).or_default();
        let index = index.min(CUSTOM_TEXTS - 1);
        if texts.len() <= index {
            texts.resize_with(index + 1, TextResource::default);
        }
        let text = &mut texts[index];
        let size = text.measure(&mut self.fonts, &self.families, request)?;
        let baseline = text.baseline;
        let empty = self.empty_line_baseline(request)?;
        Ok(crate::TextMetrics {
            size,
            baseline: Some(empty.unwrap_or(baseline)),
        })
    }
    fn generation(&self) -> u64 {
        self.generation
    }
}

#[cfg(test)]
#[path = "painting_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "image_gpu_tests.rs"]
mod image_gpu_tests;

#[cfg(test)]
#[path = "layout_gpu_tests.rs"]
mod layout_gpu_tests;

#[path = "paint_elements.rs"]
mod elements;
#[path = "paint_placement.rs"]
mod placement;
use elements::covering;
use placement::*;

#[path = "compositing.rs"]
mod composition;

#[path = "text_chunks.rs"]
mod chunks;
#[path = "text_ellipsis.rs"]
mod ellipsis;
pub use composition::{ComposedUi, LayerStats};

#[cfg(test)]
#[path = "compositing_gpu_tests.rs"]
mod compositing_gpu_tests;

#[cfg(test)]
#[path = "controls_gpu_tests.rs"]
mod controls_gpu_tests;

#[cfg(test)]
#[path = "culling_gpu_tests.rs"]
mod culling_gpu_tests;

#[cfg(test)]
#[path = "style_gpu_tests.rs"]
mod style_gpu_tests;

#[cfg(test)]
#[path = "animation_gpu_tests.rs"]
mod animation_gpu_tests;

#[cfg(test)]
#[path = "coverage_gpu_tests.rs"]
mod coverage_gpu_tests;

#[cfg(test)]
#[path = "retained_text_gpu_tests.rs"]
mod retained_text_gpu_tests;

#[cfg(all(test, feature = "native"))]
#[path = "background_pipelines_tests.rs"]
mod background_pipelines_tests;

#[cfg(test)]
#[path = "paint_order_tests.rs"]
mod paint_order_tests;
