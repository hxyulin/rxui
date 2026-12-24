//! Draws the parts of single elements.
use super::{placement::*, *};

/// What elements draw with, borrowed from the painter while its drawing session is open.
pub(super) struct PaintResources<'a> {
    pub(super) texts: &'a IdMap<ElementId, TextResource>,
    pub(super) placeholders: &'a IdMap<ElementId, PlaceholderResource>,
    pub(super) gradients: &'a IdMap<ElementId, GradientResource>,
    pub(super) image_bindings: &'a HashMap<ImageKey, rxui_draw::TextureBinding>,
    pub(super) customs: &'a IdMap<ElementId, Box<dyn std::any::Any>>,
}
impl PaintResources<'_> {
    /// Paints a box and its text, straight from the retained node.
    pub(super) fn paint_still(
        &self,
        paint: &mut PaintSession<'_, '_>,
        id: ElementId,
        element: &crate::ui::StillElement<'_>,
        area: &PassArea,
    ) -> Result<(), UiError> {
        let gradient = match element.gradient {
            true => {
                let resource = self.gradients.get(&id).ok_or(UiError::InvalidGeometry)?;
                Some(&resource.brush)
            }
            false => None,
        };
        let boxed = box_ink_visible(element.paint, element.bounds, element.clip, area)
            || (gradient.is_some()
                && (area.clip(area.fringed(element.bounds).intersection(element.clip))).is_some());
        let mut text = None;
        if let Some(origin) = element.text {
            let shadow =
                (element.text_shadow).map(|(shadow, color)| (shadow.origin(origin), color));
            let resource = self.texts.get(&id).ok_or(UiError::InvalidGeometry)?;
            let visible = resource.ink_visible(origin, shadow.map(|(o, _)| o), element.clip, area);
            text = visible.then_some((resource, origin, shadow));
        }
        if !boxed && text.is_none() {
            return Ok(());
        }
        let Some(clip) = area.clip(element.clip) else {
            return Ok(());
        };
        set_scissor(paint, clip)?;
        let paint = &mut clipped_session(paint, element.rounded_clips)?;
        if boxed {
            draw_box(
                paint,
                element.bounds,
                element.border,
                element.paint,
                gradient,
            )?;
        }
        if let Some((resource, origin, shadow)) = text {
            draw_text(
                paint,
                element.clip,
                element.paint.color,
                resource,
                origin,
                shadow,
            )?;
        }
        Ok(())
    }
    /// Paints one element's own content, from its box up to its focus ring.
    pub(super) fn paint_element(
        &self,
        paint: &mut PaintSession<'_, '_>,
        ui: &Ui,
        element: &crate::ElementInfo<'_>,
        area: &PassArea,
    ) -> Result<(), UiError> {
        // Prepared text, culling and drawing share one origin.
        let text_origin = ui
            .text_origin(element.id, false)
            .ok_or(UiError::InvalidGeometry)?;
        let text_shadow = ui
            .text_shadow(element.id)
            .map(|(shadow, color)| (shadow.origin(text_origin), color));
        // The early cull already checked the gradient's box and fringe.
        let gradient = ui
            .background_gradient(element.id)
            .map(|_| &self.gradients[&element.id].brush);
        let shadow_origin = text_shadow.map(|(origin, _)| origin);
        if gradient.is_none()
            && !has_visible_ink(self.texts, element, text_origin, shadow_origin, area)
        {
            return Ok(());
        }
        // Actual draws keep the original clip, without the fringe.
        let Some(clip) = area.clip(element.clip_bounds) else {
            return Ok(());
        };
        set_scissor(paint, clip)?;
        // A rounded ancestor clip narrows this element's own painting; the
        // child session restores the rectangular scissor state when dropped.
        let paint = &mut clipped_session(paint, element.rounded_clips)?;
        draw_box(
            paint,
            element.bounds,
            element.border,
            &element.paint,
            gradient,
        )?;
        if let Some(range) = &element.range {
            draw_range(paint, element, range, area.scale)?;
        }
        if let Some(image) = &element.image
            && image.source.pixel_size().is_some()
            && image.destination.width > 0.
            && image.destination.height > 0.
            && let Some(image_clip) =
                area.clip(element.clip_bounds.intersection(element.content_bounds))
        {
            set_scissor(paint, image_clip)?;
            draw_image(paint, image, &self.image_bindings[&image_key(image)])?;
            set_scissor(paint, clip)?;
        }
        // An editor's text and decorations are clipped to its content.
        let mut editor = None;
        if let Some(editing) = &element.editing {
            let Some(content_clip) =
                area.clip(element.clip_bounds.intersection(element.content_bounds))
            else {
                return Ok(());
            };
            set_scissor(paint, content_clip)?;
            let text = PlacedText {
                element,
                resource: &self.texts[&element.id],
                origin: [
                    element.content_bounds.x - editing.scroll_x,
                    element.content_bounds.y,
                ],
            };
            draw_selection(paint, &text, editing)?;
            editor = Some((editing, text, content_clip));
        }
        if let Some(custom) = ui.custom_element(element.id) {
            let state = self
                .customs
                .get(&element.id)
                .ok_or(UiError::InvalidGeometry)?;
            custom.paint(state.as_ref(), element, paint)?;
        }
        if element.text.is_some() {
            let resource = self
                .texts
                .get(&element.id)
                .ok_or(UiError::InvalidGeometry)?;
            draw_text(
                paint,
                element.clip_bounds,
                element.paint.color,
                resource,
                text_origin,
                text_shadow,
            )?;
            self.draw_placeholder(paint, element)?;
        }
        if let Some(links) = &element.links
            && let Some(resource) = self.texts.get(&element.id)
            && draw_active_link(paint, element, links, resource, area)?
        {
            set_scissor(paint, clip)?;
        }
        if let Some((editing, text, content_clip)) = &editor {
            // Selection foreground reuses the same prepared text. Clip an
            // additional draw per visual selection rectangle; no reshaping/upload.
            if element.paint.selection_text_color != element.paint.color {
                let color = element.paint.selection_text_color;
                text.recolor(paint, selected_range(editing), color, area)?;
                set_scissor(paint, *content_clip)?;
            }
            draw_preedit_and_caret(paint, text, editing)?;
            set_scissor(paint, clip)?;
        }
        if element.focus_visible {
            self.draw_focus_ring(paint, element)?;
        }
        Ok(())
    }
    /// An empty input's placeholder, inside the same content clip as its text.
    fn draw_placeholder(
        &self,
        paint: &mut PaintSession<'_, '_>,
        element: &crate::ElementInfo<'_>,
    ) -> Result<(), UiError> {
        if element.placeholder.is_some()
            && let Some(editing) = &element.editing
            && let Some(placeholder) = self
                .placeholders
                .get(&element.id)
                .and_then(|p| p.resource.prepared.as_ref())
        {
            paint.draw_text(
                placeholder,
                TextDraw::new([element.content_bounds.x, element.content_bounds.y])
                    .color(editing.placeholder_color),
            )?;
        }
        Ok(())
    }
    /// Draws the ring of an element with visible focus, around its focused link if it
    /// has one.
    fn draw_focus_ring(
        &self,
        paint: &mut PaintSession<'_, '_>,
        element: &crate::ElementInfo<'_>,
    ) -> Result<(), UiError> {
        let appearance = &element.paint;
        let bounds = element.bounds;
        let focused_link = element
            .links
            .and_then(|links| Some(links.ranges[links.focused?].clone()));
        if appearance.focus_width > 0.
            && let Some(range) = focused_link
        {
            // A focused link's ring surrounds each line fragment of its text,
            // outset by the ring width so it does not cover the glyphs.
            let Some(resource) = self.texts.get(&element.id) else {
                return Ok(());
            };
            let width = appearance.focus_width;
            for (rect, _) in resource.selection_rects(range)? {
                paint.draw_shape(
                    ShapeDraw::rounded_rect(
                        Rect::new(
                            element.content_bounds.x + rect.x - width,
                            element.content_bounds.y + rect.y - width,
                            rect.width + 2. * width,
                            rect.height + 2. * width,
                        ),
                        2.,
                        appearance.focus_color,
                    )
                    .stroke(Stroke::new(width).inside()),
                )?;
            }
        } else if appearance.focus_extent(bounds).is_some() {
            // The ring surrounds the box at the offset, following its corners;
            // a negative offset moves it inside, as for list rows.
            let gap = appearance.focus_offset;
            let ring = Rect::new(
                bounds.x - gap,
                bounds.y - gap,
                bounds.width + 2. * gap,
                bounds.height + 2. * gap,
            );
            if ring.width > 0. && ring.height > 0. {
                let radii = corner_radii(
                    appearance
                        .radii
                        .map(|r| if r > 0. { (r + gap).max(0.) } else { 0. }),
                );
                paint.draw_shape(
                    ShapeDraw::rounded_rect_corners(ring, radii, appearance.focus_color)
                        .stroke(Stroke::new(appearance.focus_width).outside()),
                )?;
            }
        }
        Ok(())
    }
}
/// Shadow, background and borders.
fn draw_box(
    paint: &mut PaintSession<'_, '_>,
    bounds: Bounds,
    border: [f32; 4],
    appearance: &crate::ResolvedPaint,
    gradient: Option<&rxui_draw::Brush>,
) -> Result<(), UiError> {
    if bounds.width <= 0. || bounds.height <= 0. {
        return Ok(());
    }
    let rect = Rect::new(bounds.x, bounds.y, bounds.width, bounds.height);
    let radii = corner_radii(appearance.radii);
    if let Some(shadow) = appearance.shadow {
        paint.draw_box_shadow(
            rect,
            radii,
            rxui_draw::BoxShadow::new(shadow.color)
                .offset(shadow.offset[0], shadow.offset[1])
                .blur(shadow.blur)
                .spread(shadow.spread),
        )?;
    }
    if let Some(brush) = gradient {
        paint.draw_shape_with_relative_brush(
            brush,
            ShapeDraw::rounded_rect_corners(rect, radii, [1.; 4]),
        )?;
    } else if let Some(color) = appearance.background {
        paint.draw_shape(ShapeDraw::rounded_rect_corners(rect, radii, color))?;
    }
    let colors = appearance
        .border_colors
        .map(|c| c.or(appearance.border_color));
    if colors.iter().all(Option::is_none) {
        return Ok(());
    }
    let [left, right, top, bottom] = border;
    let uniform =
        left == right && left == top && left == bottom && colors.iter().all(|c| *c == colors[0]);
    if !uniform {
        draw_border_strips(paint, bounds, border, radii, colors)?;
    } else if left > 0.
        && let Some(color) = colors[0]
    {
        paint.draw_shape(
            ShapeDraw::rounded_rect_corners(rect, radii, color).stroke(Stroke::new(left).inside()),
        )?;
    }
    Ok(())
}
/// Unequal sides paint as edge strips. Rounded corners clip the strips to the outer
/// contour; the inner contour is square. `colors` are top, right, bottom, left.
fn draw_border_strips(
    paint: &mut PaintSession<'_, '_>,
    bounds: Bounds,
    [left, right, top, bottom]: [f32; 4],
    radii: CornerRadii,
    colors: [Option<crate::Color>; 4],
) -> Result<(), UiError> {
    let mut paint = if radii != CornerRadii::ZERO {
        let rect = Rect::new(bounds.x, bounds.y, bounds.width, bounds.height);
        paint.clipped_rounded(rect, radii)?
    } else {
        paint.transformed(Transform2D::IDENTITY)?
    };
    for (edge, color) in [
        Rect::new(bounds.x, bounds.y, left.min(bounds.width), bounds.height),
        Rect::new(
            bounds.x + (bounds.width - right).max(0.),
            bounds.y,
            right.min(bounds.width),
            bounds.height,
        ),
        Rect::new(bounds.x, bounds.y, bounds.width, top.min(bounds.height)),
        Rect::new(
            bounds.x,
            bounds.y + (bounds.height - bottom).max(0.),
            bounds.width,
            bottom.min(bounds.height),
        ),
    ]
    .into_iter()
    .zip([colors[3], colors[1], colors[0], colors[2]])
    {
        if edge.width > 0.
            && edge.height > 0.
            && let Some(color) = color
        {
            paint.fill_rect(edge, color)?;
        }
    }
    Ok(())
}
/// A scrollbar's thumb or a divider's line.
fn draw_range(
    paint: &mut PaintSession<'_, '_>,
    element: &crate::ElementInfo<'_>,
    range: &crate::RangeInfo,
    scale: f32,
) -> Result<(), UiError> {
    if let Some(thumb) = range.thumb_bounds {
        // Nothing to scroll: a thumb as long as the track would only add noise.
        if range.max <= range.min {
            return Ok(());
        }
        // A slim translucent pill centered across the bar, stronger
        // while hovered or dragged.
        let vertical = range.axis == crate::Axis::Vertical;
        let cross = if vertical { thumb.width } else { thumb.height };
        let slim = (cross * 0.5).max(4.).min(cross);
        let inset = (cross - slim) / 2.;
        let pill = if vertical {
            Rect::new(thumb.x + inset, thumb.y, slim, thumb.height)
        } else {
            Rect::new(thumb.x, thumb.y + inset, thumb.width, slim)
        };
        let mut color = element.paint.color;
        color[3] *= if element.hovered || element.pressed {
            0.75
        } else {
            0.45
        };
        paint.fill_rounded_rect(pill, slim / 2., color)?;
    } else {
        // A one-unit line on whole device pixels stays crisp.
        let snap = |v: f32| (v * scale).round() / scale;
        let bounds = element.bounds;
        let line = if range.axis == crate::Axis::Horizontal {
            Rect::new(
                snap(bounds.x + (bounds.width - 1.) / 2.),
                bounds.y,
                1.,
                bounds.height,
            )
        } else {
            Rect::new(
                bounds.x,
                snap(bounds.y + (bounds.height - 1.) / 2.),
                bounds.width,
                1.,
            )
        };
        paint.fill_rect(line, element.paint.color)?;
    }
    Ok(())
}
fn draw_image(
    paint: &mut PaintSession<'_, '_>,
    image: &crate::ImageInfo<'_>,
    binding: &rxui_draw::TextureBinding,
) -> Result<(), UiError> {
    let d = image.destination;
    let [left, top, right, bottom] = image.uv;
    paint.draw_image(
        binding,
        rxui_draw::TextureDraw::new(Rect::new(d.x, d.y, d.width, d.height))
            .uv(rxui_draw::UvRect::new(left, top, right, bottom))
            .tint(image.tint),
    )?;
    Ok(())
}
/// Draws the element's text over its shadow. `shadow` is the shadow's origin and color.
fn draw_text(
    paint: &mut PaintSession<'_, '_>,
    clip: Bounds,
    color: crate::Color,
    resource: &TextResource,
    origin: [f32; 2],
    shadow: Option<([f32; 2], crate::Color)>,
) -> Result<(), UiError> {
    if let Some(prepared) = &resource.prepared {
        if let Some((origin, color)) = shadow {
            paint.draw_text_mask(prepared, TextDraw::new(origin).color(color))?;
        }
        paint.draw_text(prepared, TextDraw::new(origin).color(color))?;
    } else if !resource.deferred {
        // Only chunks overlapping the clip record draws.
        let chunks = resource.chunks.as_ref().ok_or(UiError::InvalidGeometry)?;
        if let Some(([x, y], color)) = shadow {
            let top = clip.y - y;
            for (prepared, offset) in chunks.visible_ink(top, top + clip.height) {
                paint.draw_text_mask(prepared, TextDraw::new([x, y + offset]).color(color))?;
            }
        }
        let top = clip.y - origin[1];
        for (prepared, offset) in chunks.visible(top, top + clip.height) {
            paint.draw_text(
                prepared,
                TextDraw::new([origin[0], origin[1] + offset]).color(color),
            )?;
        }
    }
    Ok(())
}
/// An element's shaped text and the position its rectangles are relative to.
struct PlacedText<'a> {
    element: &'a crate::ElementInfo<'a>,
    resource: &'a TextResource,
    origin: [f32; 2],
}
impl PlacedText<'_> {
    /// Draws the prepared text again in one color, including rich spans, clipped to the
    /// rectangles of `range`. Leaves the scissor at the last rectangle drawn.
    fn recolor(
        &self,
        paint: &mut PaintSession<'_, '_>,
        range: std::ops::Range<usize>,
        color: crate::Color,
        area: &PassArea,
    ) -> Result<(), UiError> {
        let origin = self.origin;
        for (rect, part) in self.resource.selection_rects(range)? {
            let bounds = Bounds {
                x: origin[0] + rect.x,
                y: origin[1] + rect.y,
                width: rect.width,
                height: rect.height,
            };
            let clip = area.clip(
                bounds
                    .intersection(self.element.clip_bounds)
                    .intersection(self.element.content_bounds),
            );
            if let Some(clip) = clip
                && let Some((prepared, offset)) = self.resource.part(part)
            {
                set_scissor(paint, clip)?;
                paint.draw_text(
                    prepared,
                    TextDraw::new([origin[0], origin[1] + offset])
                        .color(color)
                        .span_colors(false),
                )?;
            }
        }
        Ok(())
    }
}
/// The pressed or hovered link redraws its glyphs and decorations in the accent
/// interaction color, clipped to its shaped rectangles: paint only, without reshaping,
/// like the selection foreground. Returns whether there is one, which moves the scissor.
fn draw_active_link(
    paint: &mut PaintSession<'_, '_>,
    element: &crate::ElementInfo<'_>,
    links: &crate::LinkInfo<'_>,
    resource: &TextResource,
    area: &PassArea,
) -> Result<bool, UiError> {
    let Some(color) = links.active_color else {
        return Ok(false);
    };
    let Some(index) = links.pressed.or(links.hovered) else {
        return Ok(false);
    };
    let text = PlacedText {
        element,
        resource,
        origin: [element.content_bounds.x, element.content_bounds.y],
    };
    text.recolor(paint, links.ranges[index].clone(), color, area)?;
    Ok(true)
}
/// Displayed text to paint as selected: the composition's own selection while composing.
fn selected_range(editing: &crate::TextInputInfo) -> std::ops::Range<usize> {
    if let Some(cursor) = &editing.preedit_cursor {
        cursor.clone()
    } else if editing.preedit_range.is_some() {
        0..0
    } else {
        editing.display_selection.range()
    }
}
/// Selection background, below the text.
fn draw_selection(
    paint: &mut PaintSession<'_, '_>,
    text: &PlacedText<'_>,
    editing: &crate::TextInputInfo,
) -> Result<(), UiError> {
    for (rect, _) in text.resource.selection_rects(selected_range(editing))? {
        paint.fill_rect(
            Rect::new(
                text.origin[0] + rect.x,
                text.origin[1] + rect.y,
                rect.width,
                rect.height,
            ),
            text.element.paint.selection_color,
        )?;
    }
    Ok(())
}
/// Composition underline and caret, above the text.
fn draw_preedit_and_caret(
    paint: &mut PaintSession<'_, '_>,
    text: &PlacedText<'_>,
    editing: &crate::TextInputInfo,
) -> Result<(), UiError> {
    let PlacedText {
        element,
        resource,
        origin,
    } = text;
    if let Some(range) = &editing.preedit_range {
        for (rect, _) in resource.selection_rects(range.clone())? {
            paint.fill_rect(
                Rect::new(
                    origin[0] + rect.x,
                    origin[1] + rect.y + rect.height - 1.,
                    rect.width,
                    1.,
                ),
                element.paint.preedit_color,
            )?;
        }
    }
    let cursor = editing
        .preedit_cursor
        .as_ref()
        .map(|r| crate::TextPosition::new(r.end))
        .or_else(|| {
            editing
                .preedit_range
                .is_none()
                .then_some(editing.display_selection.focus)
        });
    if editing.caret_visible
        && (editing.preedit_range.is_some() || editing.display_selection.is_collapsed())
        && let Some(caret) = cursor.and_then(|p| resource.caret(ast_position(p)))
    {
        paint.fill_rect(
            Rect::new(
                origin[0] + caret.origin[0],
                origin[1] + caret.origin[1],
                1.,
                caret.height,
            ),
            element.paint.caret_color,
        )?;
    }
    Ok(())
}
/// Drag feedback is a destination overlay, recorded once after all
/// ordinary/isolated content. It does not participate in hit testing.
pub(super) fn draw_dock_preview(
    paint: &mut PaintSession<'_, '_>,
    ui: &Ui,
    area: &PassArea,
) -> Result<(), UiError> {
    let Some((preview, bounds, color)) = ui.dock_preview_paint() else {
        return Ok(());
    };
    let Some(clip) = area.clip(bounds) else {
        return Ok(());
    };
    set_scissor(paint, clip)?;
    let b = preview.bounds;
    let rect = Rect::new(b.x, b.y, b.width, b.height);
    if preview.insertion {
        paint.fill_rect(rect, color)?;
    } else {
        let mut fill = color;
        fill[3] *= 0.16;
        paint.fill_rect(rect, fill)?;
        paint.stroke_rounded_rect(rect, 0., Stroke::new(2.).inside(), color)?;
    }
    Ok(())
}
/// A child session for one element's own painting, clipped to its rounded ancestor
/// clip when it has one. Dropping it restores the parent's scissor and rounded clip.
pub(super) fn clipped_session<'a, 'frame>(
    paint: &'a mut PaintSession<'_, 'frame>,
    clips: &[crate::RoundedClip],
) -> Result<PaintSession<'a, 'frame>, UiError> {
    let Some((first, remaining)) = clips.split_first() else {
        return Ok(paint.transformed(Transform2D::IDENTITY)?);
    };
    let mut child = paint.clipped_rounded(
        Rect::new(
            first.bounds.x,
            first.bounds.y,
            first.bounds.width,
            first.bounds.height,
        ),
        corner_radii(first.radii),
    )?;
    if !remaining.is_empty() {
        let transform = child.transform();
        let mut clips = child.pass().rounded_clips().to_vec();
        clips.extend(remaining.iter().map(|c| {
            rxui_draw::RoundedClip::new(
                Rect::new(c.bounds.x, c.bounds.y, c.bounds.width, c.bounds.height),
                corner_radii(c.radii),
            )
            .transform(transform)
        }));
        child.pass().set_rounded_clips(&clips)?;
    }
    Ok(child)
}
fn corner_radii([top_left, top_right, bottom_right, bottom_left]: [f32; 4]) -> CornerRadii {
    CornerRadii::new(top_left, top_right, bottom_right, bottom_left)
}
