//! Application-defined leaf elements with their own measurement, painting and hit testing.
use std::any::Any;
#[cfg(feature = "rendering")]
use std::any::TypeId;

/// Leaf measurement input in logical units, excluding padding and border.
#[non_exhaustive]
pub struct CustomMeasure<'a> {
    /// Content-box width and height already fixed by styles or the parent, if
    /// any. Padding and border are already subtracted.
    pub known: [Option<f32>; 2],
    /// Space the parent offers along each axis.
    pub available: [taffy::AvailableSpace; 2],
    /// Inherited font size.
    pub font_size: f32,
    /// Inherited font family, weight, slope, line height, alignment and overflow.
    pub text_style: &'a crate::TextStyle,
    pub(crate) text: MeasureText<'a>,
}
/// What [`CustomMeasure`] needs to measure text.
pub(crate) struct MeasureText<'a> {
    pub id: crate::ElementId,
    pub measurer: &'a mut dyn crate::TextMeasure,
    pub error: &'a mut Option<crate::UiError>,
    pub measurements: &'a mut u64,
    /// Texts measured so far in this call.
    pub count: usize,
}
impl std::fmt::Debug for CustomMeasure<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomMeasure")
            .field("known", &self.known)
            .field("available", &self.available)
            .field("font_size", &self.font_size)
            .field("text_style", &self.text_style)
            .finish_non_exhaustive()
    }
}
/// Size of measured text and where its first line sits, in logical units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextMetrics {
    /// Width and height.
    pub size: [f32; 2],
    /// Baseline of the first line, from the top of the text. `None` if the
    /// [`crate::TextMeasure`] in use has no baselines.
    pub baseline: Option<f32>,
}
impl CustomMeasure<'_> {
    /// The width that a label would wrap at here: the known width, or else the space
    /// the parent offers.
    pub fn text_width(&self) -> crate::TextWidth {
        use crate::TextWidth;
        match (self.known[0], self.available[0]) {
            (Some(width), _) | (None, taffy::AvailableSpace::Definite(width)) => {
                TextWidth::Available(width.max(0.))
            }
            (None, taffy::AvailableSpace::MinContent) => TextWidth::MinContent,
            (None, taffy::AvailableSpace::MaxContent) => TextWidth::MaxContent,
        }
    }
    /// Measures `text` as a label at this place in the tree would be, with the inherited
    /// style and the same fonts. `CustomPrepare::layout_text`
    /// lays the same text out for painting.
    ///
    /// Shaped text is kept for the next measurement, by the order of the calls. Measure
    /// the same texts in the same order each time. If measuring fails, the result is
    /// empty and preparation reports the error.
    pub fn measure_text(&mut self, text: &str, width: crate::TextWidth) -> TextMetrics {
        self.measure_text_with(text, width, self.font_size, self.text_style)
    }
    /// [`Self::measure_text`] with another font size or style than the inherited one.
    pub fn measure_text_with(
        &mut self,
        text: &str,
        width: crate::TextWidth,
        font_size: f32,
        style: &crate::TextStyle,
    ) -> TextMetrics {
        let cx = &mut self.text;
        let index = cx.count;
        cx.count += 1;
        *cx.measurements += 1;
        let request = crate::TextRequest {
            text,
            font_size,
            width,
            single_line: false,
            style,
            spans: &[],
            revision: text_revision(text, font_size, style),
        };
        let metrics = cx.measurer.measure_custom_text(cx.id, index, request);
        let metrics = metrics.and_then(|metrics| {
            let [w, h] = metrics.size;
            if [w, h].iter().all(|v| v.is_finite() && *v >= 0.) {
                Ok(metrics)
            } else {
                Err(crate::UiError::InvalidGeometry)
            }
        });
        metrics.unwrap_or_else(|error| {
            cx.error.get_or_insert(error);
            TextMetrics::default()
        })
    }
}
/// Tells apart the texts that one element measures, for adapters that cache by revision.
fn text_revision(text: &str, font_size: f32, style: &crate::TextStyle) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let crate::TextStyle {
        family,
        weight,
        style,
        line_height,
        align,
        overflow,
        features,
    } = style;
    let mut hasher = DefaultHasher::new();
    (text, font_size.to_bits(), family, weight, style).hash(&mut hasher);
    (line_height.to_bits(), align, overflow, features).hash(&mut hasher);
    hasher.finish()
}

/// An application-defined leaf element.
///
/// A custom element is an owned description, rebuilt by its view like any builder.
/// Reconciliation keeps the retained node while the type stays the same; a value
/// whose measurement differs from the previous one is measured again (see
/// [`Self::measure_eq`]). Wrap it with
/// [`custom`] and style, position, listen to and describe it with the ordinary
/// [`crate::Element`] builders, for example `.accessibility_role(...)`.
///
/// Painting needs the `rendering` feature: `CustomElement::prepare` runs in
/// `UiPainter::prepare` with the RXUI drawing painter and fonts, outside any pass, and
/// `CustomElement::paint` records draws in logical window units on a session that is
/// already scaled, offset and clipped for this element. `State` is retained per
/// placement by the painter and dropped with the element.
///
/// ```
/// # #[cfg(feature = "rendering")]
/// # {
/// use rxui::{CustomElement, CustomMeasure, ElementInfo, NumericValue, UiError, custom, prelude::*};
/// use rxui::drawing::{PaintSession, Rect};
///
/// #[derive(PartialEq)]
/// struct Meter { fraction: f32 }
/// impl CustomElement for Meter {
///     type State = ();
///     fn measure(&self, request: CustomMeasure<'_>) -> [f32; 2] {
///         [request.known[0].unwrap_or(120.), 8.]
///     }
///     fn paint(&self, _: &(), element: &ElementInfo<'_>, paint: &mut PaintSession<'_, '_>)
///         -> Result<(), UiError> {
///         let b = element.content_bounds;
///         paint.fill_rect(Rect::new(b.x, b.y, b.width * self.fraction, b.height), element.color)?;
///         Ok(())
///     }
/// }
/// let meter = custom(Meter { fraction: 0.4 })
///     .accessibility_role(SemanticRole::ProgressIndicator)
///     .accessibility_label("Upload")
///     .accessibility_numeric_value(NumericValue { value: 0.4, min: 0., max: 1., step: None });
/// # }
/// ```
pub trait CustomElement: PartialEq + 'static {
    /// Painter-retained per-placement state, such as prepared text or paths.
    /// Use `()` when painting needs no retained resources.
    type State: Default + 'static;
    /// Content size for layout. The default is empty, for elements sized by styles.
    fn measure(&self, request: CustomMeasure<'_>) -> [f32; 2] {
        let _ = request;
        [0.; 2]
    }
    /// Distance from the top of the content box to the baseline of the first line, for a
    /// content box of `size`. A row with `AlignItems::BASELINE` aligns it with the
    /// baselines of its other children. The default None aligns the bottom edge.
    ///
    /// `request` has that size as its known size, and measures text as in
    /// [`Self::measure`].
    fn baseline(&self, size: [f32; 2], request: CustomMeasure<'_>) -> Option<f32> {
        let _ = (size, request);
        None
    }
    /// Whether this description has identical measurement behavior to `previous`.
    /// Returning true promises identical `measure` and `baseline` output for every
    /// identical input. The default compares the entire description.
    /// Override to ignore paint-only fields, such as color or animation phase.
    /// Styles, constraints and font changes still invalidate layout independently;
    /// painting, hit testing and semantics always use the latest description.
    fn measure_eq(&self, previous: &Self) -> bool {
        self == previous
    }
    /// Whether this description paints the same as `previous`. RXUI draws no frame when
    /// nothing in the window changed, so returning true for a different picture leaves
    /// the old one on the screen. The default compares the entire description.
    ///
    /// Override it if `prepare` or `paint` reads content that `==` does not compare,
    /// such as shared samples behind a pointer. Return false if in doubt: the frame is
    /// then drawn whenever the view is evaluated.
    fn paint_eq(&self, previous: &Self) -> bool {
        self == previous
    }
    /// Whether `point`, relative to the border box of `size`, hits this element.
    /// Consulted only where the element already takes pointer input (listeners,
    /// a cursor, focus or `PointerEvents::Block`) and for wheel targeting.
    fn hit_test(&self, point: [f32; 2], size: [f32; 2]) -> bool {
        let _ = (point, size);
        true
    }
    /// Prepares GPU or text resources before the frame, outside painting.
    #[cfg(feature = "rendering")]
    fn prepare(
        &self,
        state: &mut Self::State,
        element: &crate::ElementInfo<'_>,
        cx: &mut CustomPrepare<'_>,
    ) -> Result<(), crate::UiError> {
        let _ = (state, element, cx);
        Ok(())
    }
    /// Records this element's draws after its background and border.
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        state: &Self::State,
        element: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError> {
        let _ = (state, element, paint);
        Ok(())
    }
    /// The area that [`Self::paint`] draws in, in the coordinates of `element`, without
    /// the antialiased edge of up to one physical pixel. The background and border of the
    /// element do not count.
    ///
    /// RXUI may then paint this element before earlier text that lies outside the area,
    /// which saves GPU draws. If `paint` draws outside it, such text can cover the drawing.
    /// The default None makes no promise, so everything earlier is drawn first. The same
    /// holds if an edge of the area, such as `x + width`, is not finite.
    ///
    /// The antialiased edge of a filled path, or of a stroke with sharp corners, reaches
    /// farther at such corners: up to four physical pixels beyond
    /// [`rxui_draw::PreparedPath::bounds`]. Include them, `4. / raster_scale` in logical
    /// units with the scale from [`CustomPrepare`].
    #[cfg(feature = "rendering")]
    fn paint_bounds(
        &self,
        state: &Self::State,
        element: &crate::ElementInfo<'_>,
    ) -> Option<crate::Bounds> {
        let _ = (state, element);
        None
    }
}

/// Resources lent to [`CustomElement::prepare`].
#[cfg(feature = "rendering")]
#[non_exhaustive]
pub struct CustomPrepare<'a> {
    /// Application-shared wgpu device for custom pipelines and resources.
    pub device: &'a crate::wgpu::Device,
    /// Application-shared queue for custom resource uploads.
    pub queue: &'a crate::wgpu::Queue,
    /// Painter for text, path and image preparation.
    pub painter: &'a mut rxui_draw::Painter,
    /// Loaded fonts for shaping. Load new fonts through `UiPainter::fonts_mut` so
    /// measurement is invalidated.
    pub fonts: &'a mut rxui_draw::TextSystem,
    /// Actual attachment format used to paint this element, including opacity layers.
    pub format: &'a rxui_draw::RenderFormat,
    /// Physical pixels per logical unit.
    pub raster_scale: f32,
    pub(crate) families: &'a crate::painting::FamilyMap,
}

#[cfg(feature = "rendering")]
impl CustomPrepare<'_> {
    /// The drawing style that matches an element's font size and style, with families
    /// resolved as for labels: `cx.text_style(element.font_size, element.text_style)`.
    /// Alignment and overflow belong to a [`rxui_draw::TextBuffer`]; [`Self::layout_text`]
    /// applies them too.
    pub fn text_style(&self, font_size: f32, style: &crate::TextStyle) -> rxui_draw::TextStyle {
        crate::painting::drawing_style(font_size, style, self.families)
    }
    /// Lays `text` out for painting, with the size that [`CustomMeasure::measure_text`]
    /// returned for the same width and style. That includes alignment, wrapping and an
    /// ellipsis. Pass `element.font_size` and `element.text_style` for the inherited
    /// style. Shaping takes time, so keep the layout in the element's state while the
    /// text, width and style are the same.
    pub fn layout_text(
        &mut self,
        text: &str,
        width: crate::TextWidth,
        font_size: f32,
        style: &crate::TextStyle,
    ) -> Result<std::sync::Arc<rxui_draw::TextLayout>, crate::UiError> {
        let request = crate::TextRequest {
            text,
            font_size,
            width,
            single_line: false,
            style,
            spans: &[],
            revision: 0,
        };
        crate::painting::layout_once(self.fonts, self.families, request)
    }
    /// Coverage options for text drawn at `origin` in logical window units.
    /// Includes display density; integer physical shifts into RXUI opacity layers
    /// preserve the phase. Include custom scrolling/line/overlay offsets in the
    /// origin, and reprepare when its fractional physical phase or density changes.
    /// This assumes RXUI's uniform scale. If `paint` adds another transform, use
    /// explicit RXUI drawing raster options appropriate to that final transform instead.
    pub fn text_raster_options(&self, origin: [f32; 2]) -> rxui_draw::TextRasterOptions {
        rxui_draw::TextRasterOptions::new()
            .raster_scale(self.raster_scale)
            .physical_origin(origin.map(|v| v * self.raster_scale))
    }
}

/// Wraps a custom element in an ordinary leaf [`crate::Element`].
///
/// See [`CustomElement`] for an example.
pub fn custom(element: impl CustomElement) -> crate::Element {
    crate::Element::new(crate::element::ElementKind::Custom(std::rc::Rc::new(
        element,
    )))
}

/// Object-safe form of [`CustomElement`] stored in descriptions.
pub(crate) trait AnyCustom {
    fn as_any(&self) -> &dyn Any;
    fn measure_eq(&self, other: &dyn AnyCustom) -> bool;
    fn paint_eq(&self, other: &dyn AnyCustom) -> bool;
    fn measure(&self, request: CustomMeasure<'_>) -> [f32; 2];
    fn baseline(&self, size: [f32; 2], request: CustomMeasure<'_>) -> Option<f32>;
    fn hit_test(&self, point: [f32; 2], size: [f32; 2]) -> bool;
    #[cfg(feature = "rendering")]
    fn state_type(&self) -> TypeId;
    #[cfg(feature = "rendering")]
    fn new_state(&self) -> Box<dyn Any>;
    #[cfg(feature = "rendering")]
    fn prepare(
        &self,
        state: &mut dyn Any,
        element: &crate::ElementInfo<'_>,
        cx: &mut CustomPrepare<'_>,
    ) -> Result<(), crate::UiError>;
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        state: &dyn Any,
        element: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError>;
    #[cfg(feature = "rendering")]
    fn paint_bounds(
        &self,
        state: &dyn Any,
        element: &crate::ElementInfo<'_>,
    ) -> Option<crate::Bounds>;
}
impl<E: CustomElement> AnyCustom for E {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn measure_eq(&self, other: &dyn AnyCustom) -> bool {
        other
            .as_any()
            .downcast_ref::<E>()
            .is_some_and(|previous| CustomElement::measure_eq(self, previous))
    }
    fn paint_eq(&self, other: &dyn AnyCustom) -> bool {
        other
            .as_any()
            .downcast_ref::<E>()
            .is_some_and(|previous| CustomElement::paint_eq(self, previous))
    }
    fn measure(&self, request: CustomMeasure<'_>) -> [f32; 2] {
        CustomElement::measure(self, request)
    }
    fn baseline(&self, size: [f32; 2], request: CustomMeasure<'_>) -> Option<f32> {
        CustomElement::baseline(self, size, request)
    }
    fn hit_test(&self, point: [f32; 2], size: [f32; 2]) -> bool {
        CustomElement::hit_test(self, point, size)
    }
    #[cfg(feature = "rendering")]
    fn state_type(&self) -> TypeId {
        TypeId::of::<E::State>()
    }
    #[cfg(feature = "rendering")]
    fn new_state(&self) -> Box<dyn Any> {
        Box::new(E::State::default())
    }
    #[cfg(feature = "rendering")]
    fn prepare(
        &self,
        state: &mut dyn Any,
        element: &crate::ElementInfo<'_>,
        cx: &mut CustomPrepare<'_>,
    ) -> Result<(), crate::UiError> {
        let state = state
            .downcast_mut()
            .expect("custom state matches its element");
        CustomElement::prepare(self, state, element, cx)
    }
    #[cfg(feature = "rendering")]
    fn paint(
        &self,
        state: &dyn Any,
        element: &crate::ElementInfo<'_>,
        paint: &mut rxui_draw::PaintSession<'_, '_>,
    ) -> Result<(), crate::UiError> {
        let state = state
            .downcast_ref()
            .expect("custom state matches its element");
        CustomElement::paint(self, state, element, paint)
    }
    #[cfg(feature = "rendering")]
    fn paint_bounds(
        &self,
        state: &dyn Any,
        element: &crate::ElementInfo<'_>,
    ) -> Option<crate::Bounds> {
        let state = state
            .downcast_ref()
            .expect("custom state matches its element");
        CustomElement::paint_bounds(self, state, element)
    }
}
