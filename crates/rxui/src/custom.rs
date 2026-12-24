//! Application-defined leaf elements with their own measurement, painting and hit testing.
use std::any::Any;
#[cfg(feature = "rendering")]
use std::any::TypeId;

/// Leaf measurement input in logical units, excluding padding and border.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CustomMeasure {
    /// Content-box width and height already fixed by styles or the parent, if
    /// any. Padding and border are already subtracted.
    pub known: [Option<f32>; 2],
    /// Space the parent offers along each axis.
    pub available: [taffy::AvailableSpace; 2],
    /// Inherited font size, for text-like content.
    pub font_size: f32,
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
/// Painting needs the `rendering` feature: [`Self::prepare`] runs in
/// `UiPainter::prepare` with the RXUI drawing painter and fonts, outside any pass, and
/// [`Self::paint`] records draws in logical window units on a session that is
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
///     fn measure(&self, request: CustomMeasure) -> [f32; 2] {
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
    fn measure(&self, request: CustomMeasure) -> [f32; 2] {
        let _ = request;
        [0.; 2]
    }
    /// Distance from the top of the content box to the baseline of the first line, for a
    /// content box of `size`. A row with `AlignItems::BASELINE` aligns it with the
    /// baselines of its other children. The default None aligns the bottom edge.
    fn baseline(&self, size: [f32; 2]) -> Option<f32> {
        let _ = size;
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
}

/// Resources lent to [`CustomElement::prepare`].
#[cfg(feature = "rendering")]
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
}

#[cfg(feature = "rendering")]
impl CustomPrepare<'_> {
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
    fn measure(&self, request: CustomMeasure) -> [f32; 2];
    fn baseline(&self, size: [f32; 2]) -> Option<f32>;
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
    fn measure(&self, request: CustomMeasure) -> [f32; 2] {
        CustomElement::measure(self, request)
    }
    fn baseline(&self, size: [f32; 2]) -> Option<f32> {
        CustomElement::baseline(self, size)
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
}
