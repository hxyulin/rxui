use crate::Color;
use std::sync::Arc;

/// A linear background fill with endpoints relative to the element's border box.
///
/// Coordinates run from `[0., 0.]` at the top left to `[1., 1.]` at the bottom
/// right. Colors use linear RGBA. Rendering interpolates premultiplied colors and
/// extends the first and last stop colors past their positions.
#[derive(Clone, Debug, PartialEq)]
pub struct LinearGradient(Arc<LinearGradientData>);

#[derive(Debug, PartialEq)]
struct LinearGradientData {
    start: [f32; 2],
    end: [f32; 2],
    stops: Box<[(f32, Color)]>,
}

impl LinearGradient {
    /// Describes a gradient with at least two stops in nondecreasing position order.
    ///
    /// The distinct endpoints and stop positions must be in `0..=1`. Repeated
    /// stop positions make a hard edge. The UI rejects invalid values during preparation.
    pub fn new(
        start: [f32; 2],
        end: [f32; 2],
        stops: impl IntoIterator<Item = (f32, Color)>,
    ) -> Self {
        Self(Arc::new(LinearGradientData {
            start,
            end,
            stops: stops.into_iter().collect(),
        }))
    }

    pub(crate) fn valid(&self) -> bool {
        let data = &self.0;
        data.start != data.end
            && data.start.into_iter().chain(data.end).all(unit_interval)
            && data.stops.len() >= 2
            && data.stops.iter().all(|&(position, color)| {
                unit_interval(position) && crate::theme::valid_color(color)
            })
            && data.stops.windows(2).all(|stops| stops[0].0 <= stops[1].0)
    }

    #[cfg(feature = "rendering")]
    pub(crate) fn prepare(
        &self,
        graphics: &rxui_draw::GraphicsContext,
    ) -> Result<rxui_draw::Brush, rxui_draw::Error> {
        let data = &self.0;
        let stops: Vec<_> = data
            .stops
            .iter()
            .map(|&(position, color)| rxui_draw::GradientStop::new(position, color))
            .collect();
        graphics.create_brush(rxui_draw::BrushOptions::linear(
            data.start, data.end, &stops,
        ))
    }

    #[cfg(all(test, feature = "rendering"))]
    pub(crate) fn same_storage(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

fn unit_interval(value: f32) -> bool {
    (0. ..=1.).contains(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_validates_endpoints_and_stops_and_allows_hard_edges() {
        let stops = [(0., [0.; 4]), (0.5, [1.; 4]), (0.5, [0.; 4])];
        assert!(LinearGradient::new([0., 0.], [1., 0.], stops).valid());
        assert!(!LinearGradient::new([0., 0.], [0., 0.], stops).valid());
        assert!(!LinearGradient::new([0., 0.], [f32::NAN, 0.], stops).valid());
        assert!(!LinearGradient::new([0., 0.], [1., 0.], [(0.5, [1.; 4]), (0., [0.; 4])]).valid());
        assert!(!LinearGradient::new([0., 0.], [1., 0.], [(0., [1.; 4])]).valid());
    }
}
