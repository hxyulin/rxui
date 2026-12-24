//! Paints a placement into a pass: which elements, in which order, and what can show.
use super::{elements::*, *};

impl UiPainter {
    pub(super) fn paint_scope(
        &mut self,
        ui: &Ui,
        pass: &mut RenderPass<'_>,
        scale: f32,
        scope: composition::PaintScope<'_>,
    ) -> Result<(), UiError> {
        #[cfg(feature = "devtools")]
        let (started, layer) = (ui.inspector.clock(), scope.group.is_some());
        self.paint_placement(ui, pass, scale, scope)?;
        #[cfg(feature = "devtools")]
        {
            use crate::ui::inspection::Phase;
            ui.inspector.record(Phase::Painting, started);
            if !layer {
                ui.inspector.painted();
                if let Some(panel) = ui.inspector.panel()
                    && self.passes.contains_key(&panel.tree_id())
                {
                    self.paint_placement(panel, pass, scale, Default::default())?;
                }
            }
        }
        Ok(())
    }
    fn paint_placement(
        &mut self,
        ui: &Ui,
        pass: &mut RenderPass<'_>,
        scale: f32,
        scope: composition::PaintScope<'_>,
    ) -> Result<(), UiError> {
        let [x, y, width, height] = pass.scissor_rect();
        let viewport = pass.viewport();
        let area = PassArea {
            scale,
            origin: [viewport[0] + scope.shift[0], viewport[1] + scope.shift[1]],
            scissor: [x, y, width, height],
        };
        let result = self.paint_elements(ui, pass, &area, scope);
        pass.set_scissor_rect(x, y, width, height)?;
        result
    }
    /// Paints a placement's elements in order. Leaves the pass's scissor changed.
    fn paint_elements(
        &mut self,
        ui: &Ui,
        pass: &mut RenderPass<'_>,
        area: &PassArea,
        scope: composition::PaintScope<'_>,
    ) -> Result<(), UiError> {
        let composition::PaintScope { shift, plan, group } = scope;
        let mut paint = self.painter.begin(pass)?;
        let mut paint = paint.transformed(
            Transform2D::scale(area.scale, area.scale)
                .then(Transform2D::translation(shift[0], shift[1])),
        )?;
        let resources = PaintResources {
            texts: &self.texts,
            placeholders: &self.placeholders,
            gradients: &self.gradients,
            image_bindings: &self.image_bindings,
            customs: &self.customs,
        };
        let mut elements = composition::PaintCursor::new(ui, plan, group);
        let mut waiting = WaitingTexts::default();
        #[cfg(test)]
        {
            waiting.in_order = self.in_order;
        }
        while let Some((id, isolated)) = elements.next(ui) {
            if isolated.is_none() {
                if let Some(element) = ui.still_element(id) {
                    resources.paint_still(&mut paint, id, &element, area, &mut waiting)?;
                    continue;
                }
                if culled(ui, id, resources.texts, area) {
                    continue;
                }
            }
            if resources.paint_info(&mut paint, ui, id, isolated, area, &mut waiting)? {
                self.layer_stats.composites += 1;
            }
        }
        waiting.draw(&mut paint)?;
        #[cfg(test)]
        {
            self.text_runs += waiting.runs;
        }
        if group.is_none() {
            draw_dock_preview(&mut paint, ui, area)?;
        }
        Ok(())
    }
}
impl<'a> PaintResources<'a> {
    /// Paints an element that needs its full description, or a finished layer. Returns
    /// whether it drew a layer. Few elements come here, so it stays out of the loop.
    #[inline(never)]
    fn paint_info(
        &self,
        paint: &mut PaintSession<'_, '_>,
        ui: &Ui,
        id: ElementId,
        isolated: Option<&composition::LayerSpec>,
        area: &PassArea,
        waiting: &mut WaitingTexts<'a>,
    ) -> Result<bool, UiError> {
        // Borrowed where it was built: it is large.
        let Some(element) = &ui.element(id) else {
            return Ok(false);
        };
        let plain = plain_element(ui, element).filter(|_| isolated.is_none());
        // The reference for comparison paints controls without this shortcut.
        #[cfg(test)]
        let plain = plain.filter(|_| !waiting.in_order);
        if let Some(plain) = plain {
            self.paint_still(paint, id, &plain, area, waiting)?;
            return Ok(false);
        }
        if isolated.is_none()
            && let Some(ink) = self.custom_ink(ui, element, area)
        {
            // Like a box, but always one GPU draw of its own.
            waiting.make_room(paint, ink)?;
            self.paint_element(paint, ui, element, area)?;
            return Ok(false);
        }
        // Whatever this draws may cover the texts that wait.
        waiting.draw(paint)?;
        if let Some(layer) = isolated {
            return draw_layer(paint, element, layer, area);
        }
        self.paint_element(paint, ui, element, area)?;
        Ok(false)
    }
    /// Physical pixels that a custom element touches, if it states where it paints.
    fn custom_ink(
        &self,
        ui: &Ui,
        element: &crate::ElementInfo<'_>,
        area: &PassArea,
    ) -> Option<[u32; 4]> {
        if element.focus_visible {
            return None;
        }
        let state = self.customs.get(&element.id)?;
        let bounds = (ui.custom_element(element.id)?).paint_bounds(state.as_ref(), element)?;
        let [right, bottom] = [bounds.x + bounds.width, bounds.y + bounds.height];
        if ![bounds.x, bounds.y, right, bottom]
            .iter()
            .all(|v| v.is_finite())
        {
            return None;
        }
        let own = area.clip(area.fringed(bounds)).unwrap_or_default();
        Some(covering(own, box_ink(element.bounds, &element.paint, area)))
    }
}
/// An element that paints only its box and text in its current state, such as a button
/// without a focus ring.
fn plain_element<'a>(
    ui: &Ui,
    element: &'a crate::ElementInfo<'_>,
) -> Option<crate::ui::StillElement<'a>> {
    if element.kind == crate::ElementType::Custom
        || element.focus_visible
        || element.range.is_some()
        || element.image.is_some()
        || element.editing.is_some()
        || element.links.is_some()
    {
        return None;
    }
    Some(crate::ui::StillElement {
        bounds: element.bounds,
        clip: element.clip_bounds,
        rounded_clips: element.rounded_clips,
        border: element.border,
        paint: &element.paint,
        gradient: ui.background_gradient(element.id).is_some(),
        text: match element.text {
            Some(_) => Some(ui.text_origin(element.id, false)?),
            None => None,
        },
        text_shadow: ui.text_shadow(element.id),
    })
}
/// Where one placement lands in a pass: maps logical bounds to physical scissors.
pub(super) struct PassArea {
    pub(super) scale: f32,
    /// Physical position of the logical origin.
    pub(super) origin: [f32; 2],
    /// The caller's scissor, which bounds every draw.
    pub(super) scissor: [u32; 4],
}
impl PassArea {
    /// Scissor covering `bounds`, or None when no pixel of them can show.
    #[inline]
    pub(super) fn clip(&self, bounds: Bounds) -> Option<[u32; 4]> {
        let clip = physical_clip(bounds, self.scale, self.origin, self.scissor);
        (clip[2] > 0 && clip[3] > 0).then_some(clip)
    }
    /// `bounds` with the shape shader's antialiasing fringe. UI shapes use an
    /// axis-aligned scale, so one destination pixel bounds the analytic coverage
    /// fringe at every supported raster density.
    #[inline]
    pub(super) fn fringed(&self, bounds: Bounds) -> Bounds {
        let fringe = 1. / self.scale;
        Bounds {
            x: bounds.x - fringe,
            y: bounds.y - fringe,
            width: bounds.width + 2. * fringe,
            height: bounds.height + 2. * fringe,
        }
    }
}
pub(super) fn set_scissor(
    paint: &mut PaintSession<'_, '_>,
    [x, y, width, height]: [u32; 4],
) -> Result<(), UiError> {
    Ok(paint.pass().set_scissor_rect(x, y, width, height)?)
}
/// A conservative form of [`has_visible_ink`] on retained node data. It skips elements
/// such as rows scrolled out of view before their `ElementInfo` is built: the border
/// box with the shapes' fringe, any box shadow, and prepared text ink.
#[inline]
pub(super) fn culled(
    ui: &Ui,
    id: ElementId,
    texts: &IdMap<ElementId, TextResource>,
    area: &PassArea,
) -> bool {
    let Some(ink) = ui.ink_extent(id) else {
        return false;
    };
    let visible = |bounds: Bounds| area.clip(bounds.intersection(ink.clip)).is_some();
    !(ink.shadow
        || visible(area.fringed(ink.focus.unwrap_or(ink.bounds)))
        || texts
            .get(&id)
            .and_then(|t| t.ink_bounds())
            .is_some_and(|i| {
                let origin = [ink.content.x, ink.content.y];
                visible(text_ink_at(i, origin))
                    || ui
                        .text_shadow(id)
                        .is_some_and(|(shadow, _)| visible(text_ink_at(i, shadow.origin(origin))))
            }))
}
/// Whether this element's own ink can show, never its descendants': visible overflow
/// and absolute children can escape a parent's layout box. Conservatively includes the
/// antialiasing fringe and prepared glyph quads.
pub(super) fn has_visible_ink(
    texts: &IdMap<ElementId, TextResource>,
    element: &crate::ElementInfo<'_>,
    text_origin: [f32; 2],
    shadow_origin: Option<[f32; 2]>,
    area: &PassArea,
) -> bool {
    let visible = |bounds: Bounds| {
        area.clip(bounds.intersection(element.clip_bounds))
            .is_some()
    };
    let b = element.bounds;
    if box_ink_visible(&element.paint, b, element.clip_bounds, area) {
        return true;
    }
    if element.focus_visible
        && let Some(ring) = element.paint.focus_extent(b)
        && visible(area.fringed(ring))
    {
        return true;
    }
    if (element.range.is_some() || element.kind == crate::ElementType::Custom)
        && b.width > 0.
        && b.height > 0.
        && visible(area.fringed(b))
    {
        return true;
    }
    if let Some(image) = &element.image
        && image.source.pixel_size().is_some()
        && visible(image.destination.intersection(element.content_bounds))
    {
        return true;
    }
    if element.editing.is_some() {
        // Selection, preedit and caret are all clipped to the editor's content.
        return visible(element.content_bounds);
    }
    texts
        .get(&element.id)
        .is_some_and(|t| t.ink_visible(text_origin, shadow_origin, element.clip_bounds, area))
}
/// Whether a box's shadow, fill or border can show. Most elements have none of them.
#[inline]
pub(super) fn box_ink_visible(
    paint: &crate::ResolvedPaint,
    bounds: Bounds,
    clip: Bounds,
    area: &PassArea,
) -> bool {
    let filled = paint.background.is_some()
        || paint.border_color.is_some()
        || paint.border_colors.iter().any(Option::is_some);
    let visible = |ink: Bounds| area.clip(ink.intersection(clip)).is_some();
    (filled || paint.shadow.is_some())
        && bounds.width > 0.
        && bounds.height > 0.
        && (paint.shadow.is_some_and(|s| visible(s.extent(bounds)))
            || (filled && visible(area.fringed(bounds))))
}
/// Draws an isolated group's finished layer. Returns whether any of it shows.
pub(super) fn draw_layer(
    paint: &mut PaintSession<'_, '_>,
    element: &crate::ElementInfo<'_>,
    layer: &composition::LayerSpec,
    area: &PassArea,
) -> Result<bool, UiError> {
    let Some(bounds) = layer.bounds else {
        return Ok(false);
    };
    let scale = area.scale;
    let destination = Bounds {
        // Whole physical pixels keep nearest sampling exact.
        x: (bounds[0] as f32 + (layer.offset[0] * scale).round()) / scale,
        y: (bounds[1] as f32 + (layer.offset[1] * scale).round()) / scale,
        width: bounds[2] as f32 / scale,
        height: bounds[3] as f32 / scale,
    };
    let Some(clip) = area.clip(destination) else {
        return Ok(false);
    };
    set_scissor(paint, clip)?;
    clipped_session(paint, element.rounded_clips)?.draw_image(
        layer.binding.as_ref().ok_or(UiError::InvalidGeometry)?,
        rxui_draw::TextureDraw::new(Rect::new(
            destination.x,
            destination.y,
            destination.width,
            destination.height,
        ))
        .tint([1., 1., 1., layer.opacity]),
    )?;
    Ok(true)
}
pub(super) fn physical_clip(
    bounds: crate::Bounds,
    scale: f32,
    origin: [f32; 2],
    parent: [u32; 4],
) -> [u32; 4] {
    if bounds.width <= 0. || bounds.height <= 0. {
        return [parent[0], parent[1], 0, 0];
    }
    let left = ((origin[0] + bounds.x * scale).floor().max(0.) as u32)
        .max(parent[0])
        .min(parent[0] + parent[2]);
    let top = ((origin[1] + bounds.y * scale).floor().max(0.) as u32)
        .max(parent[1])
        .min(parent[1] + parent[3]);
    let right = ((origin[0] + (bounds.x + bounds.width) * scale)
        .ceil()
        .max(0.) as u32)
        .min(parent[0] + parent[2])
        .max(left);
    let bottom = ((origin[1] + (bounds.y + bounds.height) * scale)
        .ceil()
        .max(0.) as u32)
        .min(parent[1] + parent[3])
        .max(top);
    [left, top, right - left, bottom - top]
}
