//! Shapes that an application draws itself.
use crate::{
    image::Image,
    record::Around,
    scene::{Color, Instance, Kind},
    series::Series,
    style::Align,
    text::{Fit, FontFamily, Glyph, TextEngine},
    text_line::{DocumentLine, TextLine},
    theme::Theme,
    words::Out,
};
use std::{
    f32::consts::PI,
    fmt,
    ops::{Mul, Range},
    rc::Rc,
};

mod path;
mod trace;
pub use path::{CanvasPath, SvgPathError};
pub use trace::Dash;

type Point = [f32; 2];

/// Writes the shapes of a canvas.
pub(crate) type Draw = Rc<dyn Fn(&mut Canvas<'_>)>;

/// Position and paint of one corner of an indexed triangle mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshVertex {
    /// Position in canvas coordinates.
    pub position: [f32; 2],
    /// Straight sRGB or a theme color.
    pub color: Color,
}
impl MeshVertex {
    /// Makes a colored vertex.
    pub const fn new(position: [f32; 2], color: Color) -> Self {
        Self { position, color }
    }
}

/// One corner of a textured mesh, in canvas and normalized image coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureVertex {
    /// Position before the canvas transform.
    pub position: [f32; 2],
    /// Upper left is [0, 0], lower right is [1, 1].
    pub uv: [f32; 2],
}
impl TextureVertex {
    /// Makes a textured vertex.
    pub const fn new(position: [f32; 2], uv: [f32; 2]) -> Self {
        Self { position, uv }
    }
}

/// Oriented double area. Use double precision for consistent shared edges.
pub(crate) fn edge(a: Point, b: Point, p: Point) -> f64 {
    let [ax, ay] = a.map(f64::from);
    let [bx, by] = b.map(f64::from);
    let [x, y] = p.map(f64::from);
    (bx - ax) * (y - ay) - (by - ay) * (x - ax)
}

fn triangles<'a>(
    transform: Transform,
    vertices: &'a [MeshVertex],
    indices: &'a [u32],
) -> impl Iterator<Item = Instance> + 'a {
    indices.as_chunks::<3>().0.iter().filter_map(move |face| {
        let [Some(a), Some(b), Some(c)] = face.map(|i| vertices.get(i as usize)) else {
            return None;
        };
        let [a, mut b, mut c] =
            [a, b, c].map(|v| MeshVertex::new(transform.apply(v.position), v.color));
        let area = edge(a.position, b.position, c.position);
        if !area.is_finite() || area == 0. {
            return None;
        }
        if area < 0. {
            std::mem::swap(&mut b, &mut c);
        }
        let [x, y] = a.position;
        let [u, v] = b.position;
        let [s, t] = c.position;
        Some(Instance {
            rect: [x, y, u, v],
            shape: [s, t, (c.color.0 & 65535) as f32, (c.color.0 >> 16) as f32],
            color: a.color,
            border_color: b.color,
            space_kind: Instance::pack(0, Kind::Triangle),
            ..Instance::default()
        })
    })
}

/// How consecutive segments of a path meet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum StrokeJoin {
    /// A circular arc around the corner.
    #[default]
    Round,
    /// A straight line across the corner.
    Bevel,
    /// Extend the sides to meet. Corners beyond the limit become bevels.
    /// The limit is the miter length divided by the stroke width, at least one.
    Miter(f32),
}

/// How a line looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    width: f32,
    color: Color,
    flat: bool,
    join: StrokeJoin,
    preserve_points: bool,
}
impl Stroke {
    /// A line with round ends. One that is thinner than a pixel gets paler.
    pub const fn new(width: f32, color: Color) -> Self {
        Self {
            width,
            color,
            flat: false,
            join: StrokeJoin::Round,
            preserve_points: false,
        }
    }
    /// Sets the join of a polyline, polygon or stroked path. The default is round.
    #[must_use]
    pub const fn join(self, join: StrokeJoin) -> Self {
        Self { join, ..self }
    }
    /// Keeps every supplied vertex when drawing and picking a dense stroke.
    /// By default, long round strokes can skip detail within 0.15 display
    /// pixels when the remaining points fit the analytic renderer.
    #[must_use]
    pub const fn preserve_points(self) -> Self {
        Self {
            preserve_points: true,
            ..self
        }
    }
    /// Ends a line, arc or open contour at its endpoints. Series always have round ends.
    pub const fn flat(self) -> Self {
        Self { flat: true, ..self }
    }
    // Scale the stored alpha without resolving theme names to fixed colors.
    fn ink(self, coverage: f32) -> Color {
        let alpha = if self.color.theme_index().is_some() {
            self.color.share()
        } else {
            self.color.srgb()[3]
        };
        self.color.with_alpha(alpha * coverage)
    }
    fn is_shown(&self) -> bool {
        self.width > 0. && self.width.is_finite() && self.color != Color::NONE
    }
}

/// How a text on a canvas looks, and where it is next to its point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub(crate) size: f32,
    pub(crate) color: Color,
    pub(crate) weight: u16,
    pub(crate) tabular: bool,
    pub(crate) family: FontFamily,
    pub(crate) italic: bool,
    pub(crate) align: [Align; 2],
}
impl TextStyle {
    /// A text on the right of its point and below it.
    pub const fn new(size: f32, color: Color) -> Self {
        Self {
            size,
            color,
            weight: 400,
            tabular: false,
            family: FontFamily::SANS_SERIF,
            italic: false,
            align: [Align::Start; 2],
        }
    }
    /// Which part of the text is at the point. [`Align::Center`] puts its middle there, and
    /// [`Align::End`] its right or bottom edge.
    pub const fn align(self, x: Align, y: Align) -> Self {
        Self {
            align: [x, y],
            ..self
        }
    }
    /// Weight of the font, such as 400 or 700.
    pub const fn font_weight(self, weight: u16) -> Self {
        Self { weight, ..self }
    }
    /// Another font.
    pub const fn font_family(self, family: FontFamily) -> Self {
        Self { family, ..self }
    }
    /// Slants the text.
    pub const fn italic(self) -> Self {
        Self {
            italic: true,
            ..self
        }
    }
    /// All digits have the same width.
    pub const fn tabular(self) -> Self {
        Self {
            tabular: true,
            ..self
        }
    }
}

/// Moves, turns and scales shapes. All sides keep their proportions.
/// For shear or independent scales on each axis, project the geometry with [`Affine`].
///
/// `a * b` does `b` first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Cosine and sine of the angle, times the scale.
    turn: Point,
    offset: Point,
}
impl Transform {
    /// Changes nothing.
    pub const NONE: Self = Self {
        turn: [1., 0.],
        offset: [0.; 2],
    };
    /// Moves to the right and down.
    pub const fn offset(offset: [f32; 2]) -> Self {
        Self {
            offset,
            ..Self::NONE
        }
    }
    /// Turns clockwise around the origin, by an angle in radians.
    pub fn rotation(angle: f32) -> Self {
        Self {
            turn: [angle.cos(), angle.sin()],
            ..Self::NONE
        }
    }
    /// Scales from the origin, with a positive number.
    pub const fn scale(scale: f32) -> Self {
        Self {
            turn: [scale, 0.],
            ..Self::NONE
        }
    }
    /// Where a point goes.
    pub fn apply(self, [x, y]: Point) -> Point {
        let ([c, s], [dx, dy]) = (self.turn, self.offset);
        [c * x - s * y + dx, s * x + c * y + dy]
    }
    fn size(self) -> f32 {
        match self.turn {
            // A canvas asks for each shape, and few turn anything.
            [scale, 0.] => scale.abs(),
            [cos, sin] => cos.hypot(sin),
        }
    }
    fn angle(self) -> f32 {
        self.turn[1].atan2(self.turn[0])
    }
}
impl Mul for Transform {
    type Output = Self;
    fn mul(self, inner: Self) -> Self {
        let ([a, b], [c, d]) = (self.turn, inner.turn);
        Self {
            turn: [a * c - b * d, a * d + b * c],
            offset: self.apply(inner.offset),
        }
    }
}

/// Maps points and [paths](CanvasPath::transformed) between coordinate systems.
/// This can shear, reflect and scale each axis independently. As with [`Transform`],
/// `a * b` applies `b` first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Affine([f32; 6]);
impl Affine {
    /// The two axis vectors followed by the origin, in SVG order.
    /// `[a, b, c, d, e, f]` sends `[x, y]` to `[a*x + c*y + e, b*x + d*y + f]`.
    pub const fn new(coefficients: [f32; 6]) -> Self {
        Self(coefficients)
    }

    /// Maps a point, such as a vertex of a polygon or a mesh.
    pub fn apply(self, [x, y]: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }

    /// Maps back to the original coordinates, for example from a pointer to a model.
    /// Returns `None` for a singular map or nonfinite coefficients in either direction.
    pub fn inverse(self) -> Option<Self> {
        // Compute the determinant in double precision even for very large or tiny axes.
        let inverse = self.matrix().inverse().as_coeffs().map(|v| v as f32);
        (is_finite(&self.0) && is_finite(&inverse)).then_some(Self(inverse))
    }

    fn matrix(self) -> kurbo::Affine {
        kurbo::Affine::new(self.0.map(f64::from))
    }
}
impl From<[f32; 6]> for Affine {
    fn from(coefficients: [f32; 6]) -> Self {
        Self::new(coefficients)
    }
}
impl From<Transform> for Affine {
    fn from(transform: Transform) -> Self {
        let [c, s] = transform.turn;
        let [x, y] = transform.offset;
        Self([c, s, -s, c, x, y])
    }
}
impl Mul for Affine {
    type Output = Self;
    fn mul(self, inner: Self) -> Self {
        Self(
            (self.matrix() * inner.matrix())
                .as_coeffs()
                .map(|v| v as f32),
        )
    }
}

/// Where a series is on a canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    area: [f32; 4],
    values: [f32; 2],
    samples: Option<Range<f64>>,
    jump: u32,
    from_right: bool,
}
impl Plot {
    /// Left, top, width and height, and the values at the bottom and the top. What is outside of
    /// the area is cut.
    ///
    /// The whole size of the series fills the width, with the oldest sample at the left. So new
    /// samples come at the right until the series is full, and then the line scrolls. See also
    /// [`Self::from_right`].
    pub fn new(area: [f32; 4], values: Range<f32>) -> Self {
        Self {
            area,
            values: [values.start, values.end],
            samples: None,
            jump: 1,
            from_right: false,
        }
    }
    /// Shows the newest sample of a series that is not full at the right, too. The line then
    /// scrolls from its first sample on.
    pub fn from_right(self) -> Self {
        Self {
            from_right: true,
            ..self
        }
    }
    /// Shows this range of samples from the left to the right, by the numbers of
    /// [`Series::samples`]. The line then stays where it is while samples are added.
    pub fn samples(self, samples: Range<f64>) -> Self {
        Self {
            samples: Some(samples),
            ..self
        }
    }
    /// Lets a full series scroll by this many samples at once, with room at the right for as
    /// many new ones. Nothing changes with 0 or 1.
    ///
    /// With the CPU backend, a line that moves has to be drawn again as a whole, and a sample
    /// that is added changes only a few columns of pixels. So this saves most of the work.
    pub fn scroll_step(self, samples: u32) -> Self {
        let jump = samples.max(1);
        Self { jump, ..self }
    }
    /// Where a sample is.
    pub fn point(&self, series: &Series, number: u64, value: f32) -> Point {
        let [x, y, ..] = self.area;
        let [left, step, high, unit] = self.scale(series);
        let place = number as f64 - self.start(series);
        [
            x + left + (place * f64::from(step)) as f32,
            y + (high - value) * unit,
        ]
    }
    /// The number of the sample that is nearest to a horizontal place, if the series has it.
    ///
    /// A canvas that calls this does not follow the series, because a new sample would then draw
    /// all of it again. Call [`Series::samples`] too if the canvas should show another sample
    /// after the series moved. Debug builds warn if it would.
    pub fn sample_at(&self, series: &Series, x: f32) -> Option<u64> {
        let [left, step, ..] = self.scale(series);
        let sample = f64::from((x - self.area[0] - left) / step).round();
        #[cfg(debug_assertions)]
        series.read_loosely();
        let known = series.known();
        let number = self.start(series) + sample;
        (step > 0. && number >= 0. && known.contains(&(number as u64))).then_some(number as u64)
    }
    /// The number of the sample at the place 0 of the line.
    fn start(&self, series: &Series) -> f64 {
        if let Some(samples) = &self.samples {
            return samples.start.floor();
        }
        let (origin, known) = (series.origin(), series.known());
        let jump = u64::from(self.jump);
        // Places without a sample at the left.
        let missing = series.capacity() as u64 - (known.end - known.start);
        if self.from_right && missing > 0 {
            return origin as f64 - (missing / jump * jump) as f64;
        }
        (origin + (known.start - origin).next_multiple_of(jump)) as f64
    }
    /// The entry of the scene with the state of the series.
    fn head(&self, series: &Series) -> Instance {
        series.head((series.known().start as f64 - self.start(series)) as f32)
    }
    /// How many samples each point of the line stands for. `raster` is the number of physical pixels
    /// per unit. A column gets at least four points, because the line would look different with
    /// fewer.
    fn every(&self, series: &Series, raster: f32) -> u32 {
        let [_, step, ..] = self.scale(series);
        let samples = 1. / (step * raster);
        match samples.is_finite() {
            true => ((samples / 4.) as u32).max(1),
            false => 1,
        }
    }
    /// Left end of the line, the step, the value at the top and the height of 1.
    fn scale(&self, series: &Series) -> [f32; 4] {
        let [_, _, w, h] = self.area;
        let [low, high] = self.values;
        let (left, step) = match &self.samples {
            Some(samples) => {
                let step = f64::from(w) / (samples.end - samples.start);
                ((samples.start.floor() - samples.start) * step, step)
            }
            None => (0., f64::from(w) / (series.capacity() - 1) as f64),
        };
        [left as f32, step as f32, high, h / (high - low)]
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Shape {
    /// A box, a line or an arc.
    Instance(Instance),
    Image {
        instance: Instance,
        image: Image,
        /// Number of its instance among those of the element.
        slot: u32,
    },
    Path {
        instance: Instance,
        points: Range<u32>,
        // Keep the original contour for pointer hit testing, including stroke slop.
        triangles: Option<Box<[Instance]>>,
    },
    Text {
        at: Point,
        text: Range<u32>,
        style: TextStyle,
    },
    Line {
        at: Point,
        scale: f32,
        line: TextLine,
    },
    // It is large, and few canvases have more than some, but one can have thousands of boxes.
    Series(Box<Curve>),
}
/// A series on a canvas.
#[derive(Clone, Debug, PartialEq)]
struct Curve {
    series: Series,
    plot: Plot,
    stroke: Stroke,
    /// Number of its instance among those of the element, and the samples written so far.
    slot: u32,
    written: Range<u64>,
    /// The space of that instance, and how many samples each point of the line stands for.
    space: u32,
    every: u32,
}
/// The scissor and the contours that further restrict it, in canvas coordinates.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clip {
    pub rect: crate::spaces::Rect,
    pub paths: Vec<Rc<[Point]>>,
}

pub(crate) fn crosses([x, y]: Point, a: Point, b: Point) -> bool {
    (a[1] <= y) != (b[1] <= y) && a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) < x
}

/// A reduction depends on local coordinates and physical scale. Neither
/// the rotation angle nor the color and width affect its error bound.
#[derive(Clone, Debug, PartialEq)]
struct Reduction {
    scale: f32,
    input: Rc<[Point]>,
    output: Rc<[Point]>,
}

/// What a canvas drew last.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Drawing {
    shapes: Vec<Shape>,
    clips: Vec<Clip>,
    /// First shape and active clip at each scope boundary.
    clip_changes: Vec<(usize, Option<usize>)>,
    points: Vec<Point>,
    // A performance hint only. Drawing::same_output compares the rendered points.
    reductions: Vec<Reduction>,
    text: String,
    /// Disjoint runs of numbered shapes in draw order. Each run stores the
    /// first shape, the exclusive end and the innermost target number.
    targets: Vec<(u32, u32, u32)>,
    has_images: bool,
    /// The lines of the document that the user edits here, by their place in the text.
    pub lines: Vec<DocumentLine>,
}

/// Draws shapes in the area of an element. See [`Ui::canvas`](crate::Ui::canvas).
///
/// Places are in logical pixels from the left top of the element, and angles in radians,
/// clockwise from the right. Later shapes are above earlier ones. A shape with a number that is
/// not finite is left out.
///
/// ```
/// use rxui_core::*;
///
/// fn cross<V: 'static>(ui: &mut Ui<'_, V>) {
///     ui.canvas(|_, c| {
///         let [width, height] = c.size();
///         let stroke = Stroke::new(2., theme::DANGER);
///         c.line([0., 0.], [width, height], stroke);
///         c.line([width, 0.], [0., height], stroke);
///     })
///     .width(16.)
///     .height(16.);
/// }
/// ```
pub struct Canvas<'a> {
    engine: &'a mut dyn TextEngine,
    size: [f32; 2],
    around: Around,
    transform: Transform,
    clip: Option<usize>,
    active_target: Option<(u32, u32)>,
    previous: &'a [Reduction],
    remaining: usize,
    pub(crate) drawing: Drawing,
}
impl fmt::Debug for Canvas<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canvas")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}
fn is_finite(numbers: &[f32]) -> bool {
    numbers.iter().all(|v| v.is_finite())
}
/// Left, top, width and height around points, with room at each side.
fn around(points: impl IntoIterator<Item = Point>, more: f32) -> [f32; 4] {
    let mut edges = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for [x, y] in points {
        edges = [
            edges[0].min(x),
            edges[1].min(y),
            edges[2].max(x),
            edges[3].max(y),
        ];
    }
    let [left, top, right, bottom] = edges;
    [
        left - more,
        top - more,
        right - left + more * 2.,
        bottom - top + more * 2.,
    ]
}
impl<'a> Canvas<'a> {
    /// Point threshold for the analytic renderer. Larger contours use tessellation.
    pub const MAX_POINTS: usize = 256;
    /// Has room for as many shapes as the last drawing.
    pub(crate) fn new(
        engine: &'a mut dyn TextEngine,
        size: [f32; 2],
        around: Around,
        last: &'a Drawing,
    ) -> Self {
        Self {
            engine,
            size,
            around,
            transform: Transform::NONE,
            clip: None,
            active_target: None,
            previous: &last.reductions,
            // Limit retained source and reduced coordinates to 1 MiB per canvas.
            remaining: (1024 * 1024) / size_of::<Point>(),
            drawing: Drawing {
                shapes: Vec::with_capacity(last.shapes.len()),
                points: Vec::with_capacity(last.points.len()),
                targets: Vec::with_capacity(last.targets.len()),
                ..Drawing::default()
            },
        }
    }
    /// Width and height of the element. The closure runs again if they change.
    pub fn size(&self) -> [f32; 2] {
        self.size
    }
    /// Physical pixels per logical pixel in the window. A canvas that reads this draws again
    /// when the window moves to a display with a different scale. Multiply [`Self::size`] by it
    /// and round to choose the dimensions of an offscreen render target.
    pub fn scale_factor(&self) -> f32 {
        self.around.scale_factor.get()
    }
    /// The theme of the window, for calculations. A canvas that calls this draws again with another
    /// one. A color by its name, such as [`theme::TEXT`](crate::theme::TEXT), does not need it.
    pub fn theme(&self) -> Theme {
        self.around.theme.get()
    }
    fn add(&mut self, kind: Kind, instance: Instance) {
        let space_kind = Instance::pack(0, kind);
        if is_finite(&instance.rect) && is_finite(&instance.shape) {
            (self.drawing.shapes).push(Shape::Instance(Instance {
                space_kind,
                ..instance
            }));
        }
    }
    /// Width of a line for the scene, where a negative one has flat ends.
    fn width(&self, stroke: Stroke) -> f32 {
        let width = stroke.width * self.transform.size();
        if stroke.flat { -width } else { width }
    }

    /// Draws a filled rectangle: left, top, width and height. A radius makes round corners.
    ///
    /// Without a transform, it is as sharp as a block if its edges are on whole pixels. After a
    /// rotation, its corners are square.
    pub fn fill_rect(&mut self, [x, y, w, h]: [f32; 4], radius: f32, color: Color) {
        if self.transform.turn[1] != 0. {
            let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
            return self.fill_polygon(&corners, color);
        }
        let scale = self.transform.size();
        let [left, top] = self.transform.apply([x, y]);
        self.add(
            Kind::Box,
            Instance {
                rect: [left, top, w * scale, h * scale],
                shape: [radius * scale; 4],
                color,
                ..Instance::default()
            },
        );
    }
    /// Draws indexed triangles in order. Each triple of indices can use either winding.
    /// Colors interpolate in premultiplied linear light. Edges use pixel centers so adjacent
    /// triangles can share a translucent edge. Invalid or incomplete triangles are skipped.
    pub fn mesh(&mut self, vertices: &[MeshVertex], indices: &[u32]) {
        self.drawing
            .shapes
            .extend(triangles(self.transform, vertices, indices).map(Shape::Instance));
    }
    /// Maps an image onto indexed triangles, using bilinear filtering. UVs are
    /// clamped to the image at each vertex and stored at 16 bits per axis.
    /// Consecutive triangles sharing the image and mip levels use one draw.
    pub fn textured_mesh(&mut self, image: &Image, vertices: &[TextureVertex], indices: &[u32]) {
        let packed: Vec<_> = vertices
            .iter()
            .map(|v| {
                let position = if is_finite(&v.uv) {
                    v.position
                } else {
                    [f32::NAN; 2]
                };
                let [u, v] = v.uv.map(|x| (x.clamp(0., 1.) * 65535.).round() as u32);
                MeshVertex::new(position, Color(u | v << 16))
            })
            .collect();
        for mut instance in triangles(self.transform, &packed, indices) {
            self.drawing.has_images = true;
            instance.space_kind = Instance::pack(0, Kind::TexturedTriangle);
            self.drawing.shapes.push(Shape::Image {
                instance,
                image: image.clone(),
                slot: 0,
            });
        }
    }
    /// Fills a rounded rectangle with a linear or radial gradient in linear light.
    /// As with an image, a rotation moves the center but the sides stay axis aligned.
    pub fn fill_gradient(&mut self, rect: [f32; 4], radius: f32, gradient: crate::Gradient) {
        let [color, border_color] = gradient.colors;
        if [color, border_color] == [Color::NONE; 2] {
            return;
        }
        let rect = self.aligned_rect(rect);
        if rect[2] > 0. && rect[3] > 0. {
            self.add(
                Kind::Gradient,
                Instance {
                    rect,
                    shape: [radius.max(0.) * self.transform.size(); 4],
                    color,
                    border_color,
                    border: crate::Gradient::code(gradient.direction),
                    ..Instance::default()
                },
            );
        }
    }
    /// Fills a rounded rectangle with additional stops between the two endpoint
    /// colors of a gradient. Positions must increase strictly between zero and
    /// one. An invalid sequence skips the whole fill. Colors may be theme colors.
    pub fn fill_gradient_stops(
        &mut self,
        rect: [f32; 4],
        radius: f32,
        gradient: crate::Gradient,
        stops: &[(f32, Color)],
    ) {
        if stops.is_empty() {
            return self.fill_gradient(rect, radius, gradient);
        }
        let mut previous = 0.;
        for &(position, _) in stops {
            if !(position > previous && position < 1.) {
                return;
            }
            previous = position;
        }
        let rect = self.aligned_rect(rect);
        if !(rect[2] > 0. && rect[3] > 0.) {
            return;
        }
        // Adjacent bands share the original bounds and use disjoint intervals.
        // Every color still goes through the regular theme and opacity tables.
        let [first, last] = gradient.colors;
        let mut start = (0., first);
        for (end, color) in stops.iter().copied().chain([(1., last)]) {
            self.add(
                Kind::Gradient,
                Instance {
                    rect,
                    shape: [radius.max(0.) * self.transform.size(), -1., start.0, end],
                    color: start.1,
                    border_color: color,
                    border: crate::Gradient::code(gradient.direction),
                    ..Instance::default()
                },
            );
            start = (end, color);
        }
    }
    fn aligned_rect(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let scale = self.transform.size();
        let [left, top] = if self.transform.turn[1] == 0. && self.transform.turn[0] >= 0. {
            self.transform.apply([x, y])
        } else {
            let [mx, my] = self.transform.apply([x + w / 2., y + h / 2.]);
            [mx - w * scale / 2., my - h * scale / 2.]
        };
        [left, top, w * scale, h * scale]
    }
    /// Draws all of an image into a rectangle: left, top, width and height. A radius makes round
    /// corners. So an image can be an icon in full color.
    ///
    /// The rectangle decides the proportions; see [`Image::size`]. A transform moves and scales
    /// it, but a rotation does not turn the image, as with a text.
    pub fn image(&mut self, image: &Image, [x, y, w, h]: [f32; 4], radius: f32) {
        let scale = self.transform.size();
        let rect = self.aligned_rect([x, y, w, h]);
        if is_finite(&rect) && radius.is_finite() && rect[2] > 0. && rect[3] > 0. {
            self.drawing.has_images = true;
            self.drawing.shapes.push(Shape::Image {
                instance: image_instance(rect, [radius * scale; 4], [1.; 2], 0),
                image: image.clone(),
                slot: 0,
            });
        }
    }
    /// Draws the outline of a rectangle: left, top, width and height. Its line is half inside and half
    /// outside. A radius makes round corners. After a rotation, they are round only by the line.
    pub fn rect(&mut self, [x, y, w, h]: [f32; 4], radius: f32, stroke: Stroke) {
        if !stroke.is_shown() {
            return;
        }
        if self.transform.turn[1] != 0. {
            let corners = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
            return self.polygon(&corners, stroke);
        }
        let scale = self.transform.size();
        let more = stroke.width / 2.;
        let [left, top] = self.transform.apply([x - more, y - more]);
        let radius = if radius > 0. { radius + more } else { 0. };
        self.add(
            Kind::Box,
            Instance {
                rect: [
                    left,
                    top,
                    (w + stroke.width) * scale,
                    (h + stroke.width) * scale,
                ],
                shape: [radius * scale; 4],
                border_color: stroke.color,
                border: stroke.width * scale,
                ..Instance::default()
            },
        );
    }
    /// Draws a filled circle.
    pub fn fill_circle(&mut self, center: Point, radius: f32, color: Color) {
        self.round(center, radius, color, Stroke::new(0., Color::NONE));
    }
    /// Draws a circle. Its line is half inside and half outside of the radius.
    pub fn circle(&mut self, center: Point, radius: f32, stroke: Stroke) {
        if stroke.is_shown() {
            self.round(center, radius + stroke.width / 2., Color::NONE, stroke);
        }
    }
    fn round(&mut self, center: Point, radius: f32, color: Color, stroke: Stroke) {
        let scale = self.transform.size();
        let ([x, y], radius) = (self.transform.apply(center), radius * scale);
        self.add(
            Kind::Box,
            Instance {
                rect: [x - radius, y - radius, radius * 2., radius * 2.],
                shape: [radius; 4],
                color,
                border_color: stroke.color,
                border: stroke.width * scale,
                ..Instance::default()
            },
        );
    }
    /// Draws a part of a circle, from one angle to another. An end before the start draws the
    /// same part. A full turn or more is a circle.
    pub fn arc(&mut self, center: Point, radius: f32, angles: Range<f32>, stroke: Stroke) {
        let sweep = (angles.end - angles.start).abs();
        if !stroke.is_shown() || !(sweep > 0. && radius > 0.) {
            return;
        }
        if sweep >= 2. * PI {
            return self.circle(center, radius, stroke);
        }
        let scale = self.transform.size();
        let [x, y] = self.transform.apply(center);
        let outer = (radius + stroke.width / 2.) * scale;
        let middle = (angles.start + angles.end) / 2. + self.transform.angle();
        self.add(
            Kind::Arc,
            Instance {
                rect: [x - outer, y - outer, outer * 2., outer * 2.],
                shape: [middle, sweep / 2., 0., 0.],
                color: stroke.color,
                border: self.width(stroke),
                ..Instance::default()
            },
        );
    }
    /// Draws a straight line.
    pub fn line(&mut self, from: Point, to: Point, stroke: Stroke) {
        if !stroke.is_shown() {
            return;
        }
        let [a, b] = [from, to].map(|p| self.transform.apply(p));
        self.line_instance(a, b, self.width(stroke), stroke.color);
    }
    fn line_instance(&mut self, a: Point, b: Point, width: f32, color: Color) {
        let rect = around([a, b], width.abs() / 2.);
        self.add(
            Kind::Line,
            Instance {
                rect,
                shape: [
                    a[0] - rect[0],
                    a[1] - rect[1],
                    b[0] - rect[0],
                    b[1] - rect[1],
                ],
                color,
                border: width,
                ..Instance::default()
            },
        );
    }
    /// Draws a line through points. Use [`Stroke::join`] to change how the segments meet.
    ///
    /// Long contours use triangles unless subpixel reduction brings them within
    /// [`Self::MAX_POINTS`]. See [`Stroke::preserve_points`]. Prefer [`Series`] for live samples.
    pub fn polyline(&mut self, points: &[Point], stroke: Stroke) {
        if points.len() > 1 && stroke.is_shown() {
            self.path(points, Color::NONE, stroke, false);
        }
    }
    /// Draws a line around an area. The last point joins the first.
    pub fn polygon(&mut self, points: &[Point], stroke: Stroke) {
        if points.len() > 2 && stroke.is_shown() {
            self.path(points, Color::NONE, stroke, true);
        }
    }
    /// Fills the area inside of points. The last point joins the first. Where edges cross, a part that
    /// they go around twice is outside.
    pub fn fill_polygon(&mut self, points: &[Point], color: Color) {
        if points.len() > 2 && color != Color::NONE {
            self.path(points, color, Stroke::new(0., Color::NONE), true);
        }
    }
    fn reduce(&mut self, points: &[Point]) -> Option<Rc<[Point]>> {
        let scale = self.scale_factor() * self.transform.size();
        let saved = &mut self.drawing.reductions;
        // Match by order to avoid hashing or searching other paths. A changed
        // order is a miss. Compare the contents even if the address is stable.
        if let Some(old) = self.previous.get(saved.len())
            && points.len() + old.output.len() <= self.remaining
            && old.scale == scale
            && bytemuck::cast_slice::<_, u8>(&old.input) == bytemuck::cast_slice::<_, u8>(points)
        {
            self.remaining -= points.len() + old.output.len();
            saved.push(old.clone());
            return Some(old.output.clone());
        }
        let output: Rc<[Point]> = path::simplify(points, scale)?.into();
        if points.len() + output.len() <= self.remaining {
            self.remaining -= points.len() + output.len();
            saved.push(Reduction {
                scale,
                input: points.into(),
                output: output.clone(),
            });
        }
        Some(output)
    }

    fn path(&mut self, points: &[Point], color: Color, stroke: Stroke, closed: bool) {
        let reduced = if points.len() > Self::MAX_POINTS
            && stroke.is_shown()
            && !stroke.preserve_points
            && stroke.join == StrokeJoin::Round
            && !stroke.flat
        {
            self.reduce(points)
        } else {
            None
        };
        let points = reduced.as_deref().unwrap_or(points);
        let triangles = if points.len() > Self::MAX_POINTS
            || stroke.join != StrokeJoin::Round
            || stroke.flat && !closed
        {
            let Some(mesh) = self.tessellate(points, color, stroke, closed) else {
                return;
            };
            Some(mesh)
        } else {
            None
        };
        let width = stroke.width * self.transform.size();
        let start = self.drawing.points.len();
        let all = &mut self.drawing.points;
        all.extend(points.iter().map(|p| self.transform.apply(*p)));
        let rect = around(all[start..].iter().copied(), width / 2.);
        if !all[start..].iter().all(|p| is_finite(p)) || !is_finite(&rect) {
            all.truncate(start);
            return;
        }
        let end = all.len() as u32;
        for [x, y] in &mut all[start..] {
            *x -= rect[0];
            *y -= rect[1];
        }
        self.drawing.shapes.push(Shape::Path {
            triangles,
            instance: Instance {
                rect,
                shape: [points.len() as f32, f32::from(u8::from(closed)), 0., 0.],
                color,
                border_color: stroke.color,
                border: width,
                space_kind: Instance::pack(0, Kind::Path),
            },
            points: start as u32..end,
        });
    }
    /// Draws a text of one line next to a point. A transform moves the point and scales the
    /// text, but a rotation does not turn the letters.
    pub fn text(&mut self, at: Point, text: impl fmt::Display, style: TextStyle) {
        use std::fmt::Write as _;
        let all = &mut self.drawing.text;
        let start = all.len();
        if write!(all, "{text}").is_err() {
            log::warn!("a text of a canvas reported an error");
        }
        let at = self.transform.apply(at);
        let size = style.size * self.transform.size();
        if !is_finite(&at) || !(size > 0. && size.is_finite()) || all.len() == start {
            all.truncate(start);
            return;
        }
        let text = start as u32..all.len() as u32;
        let style = TextStyle { size, ..style };
        self.drawing.shapes.push(Shape::Text { at, text, style });
    }
    /// Lays out a text of one line, which can have several styles as in
    /// [`Ui::label`](crate::Ui::label). It draws nothing. [`Self::text_line`] does, after shapes
    /// that need to know where the characters are, such as a selection.
    ///
    /// Places are those without a transform. Line breaks in the text become spaces.
    ///
    /// ```
    /// use rxui_core::*;
    ///
    /// fn line(c: &mut Canvas<'_>, caret: usize) {
    ///     let style = TextStyle::new(13., theme::TEXT).font_family(FontFamily::MONOSPACE);
    ///     let line = c.lay_out(style, |out| {
    ///         out.color(theme::ACCENT).push("let")?;
    ///         out.push(" answer = 42;")
    ///     });
    ///     for [left, right] in line.bars(4..10) {
    ///         c.fill_rect([left, 0., right - left, line.height()], 0., theme::SELECTION);
    ///     }
    ///     c.text_line([0., 0.], &line);
    ///     c.fill_rect([line.x(caret), 0., 1.5, line.height()], 0., theme::TEXT);
    /// }
    /// ```
    pub fn lay_out(
        &mut self,
        style: TextStyle,
        text: impl FnOnce(&mut Out) -> fmt::Result,
    ) -> TextLine {
        TextLine::lay_out(self.engine, style, text)
    }
    /// Distance from the top of a laid-out line to its baseline. Use this
    /// to align fragments of one row even when their largest letters differ.
    pub fn line_baseline(&mut self, line: &TextLine) -> f32 {
        line.baseline(self.engine)
    }
    /// Draws a line of [`Self::lay_out`] next to a point, as [`Self::text`] does.
    pub fn text_line(&mut self, at: Point, line: &TextLine) {
        let (at, scale) = (self.transform.apply(at), self.transform.size());
        if is_finite(&at) && scale > 0. && scale.is_finite() && line.has_glyphs() {
            let line = line.clone();
            self.drawing.shapes.push(Shape::Line { at, scale, line });
        }
    }
    /// Draws a line of the document that the user edits in this element, see
    /// [`Element::on_text`](crate::Element::on_text). `start` is the byte of the document that the
    /// line starts with. `at` is the left top of the line, whatever its style says.
    ///
    /// The system, input methods and screen readers find the text by these lines, and pointer
    /// events have the [position](crate::PointerEvent::text) in the document. Draw the visible
    /// lines from the top to the bottom, also the empty ones. A line that wraps is several lines.
    ///
    /// While an input method composes, the line with the caret has the unfinished text in it, at
    /// the place of the range that it replaces. All `start` stay those of the document without it.
    pub fn document_line(&mut self, at: Point, line: &TextLine, start: usize) {
        let mut line = line.clone();
        line.align_to_start();
        self.text_line(at, &line);
        self.record_line(at, line, start);
    }
    /// Supplies an offscreen line of an editor to screen readers and text input
    /// without drawing glyphs. Interleave these with [`Self::document_line`] in
    /// document order. Use the actual position relative to the canvas, including
    /// negative coordinates above the viewport. The same composition rules apply.
    pub fn offscreen_line(&mut self, at: Point, line: &TextLine, start: usize) {
        let mut line = line.clone();
        line.align_to_start();
        self.record_line(at, line, start);
    }
    fn record_line(&mut self, at: Point, line: TextLine, start: usize) {
        let (at, scale) = (self.transform.apply(at), self.transform.size());
        if is_finite(&at) && scale > 0. && scale.is_finite() {
            self.drawing.lines.push(DocumentLine {
                line,
                start,
                at,
                scale,
            });
        }
    }
    /// Draws a line through the samples of a series. New samples appear without running the
    /// closure again.
    ///
    /// A transform moves and scales the area. It cannot turn it.
    pub fn series(&mut self, series: &Series, plot: &Plot, stroke: Stroke) {
        let scale = self.transform.size();
        let [x, y, w, h] = plot.area;
        let [x, y] = self.transform.apply([x, y]);
        let area = [x, y, w * scale, h * scale];
        let plot = Plot {
            area,
            ..plot.clone()
        };
        let stroke = Stroke {
            width: stroke.width * scale,
            ..stroke
        };
        let [_, step, high, unit] = plot.scale(series);
        let is_shown = area[2] > 0. && area[3] > 0. && step > 0.;
        if is_finite(&area) && is_finite(&[step, high, unit]) && is_shown && stroke.is_shown() {
            self.drawing.shapes.push(Shape::Series(Box::new(Curve {
                series: series.clone(),
                plot,
                stroke,
                slot: 0,
                written: 0..0,
                space: 0,
                every: 1,
            })));
        }
    }
    /// Restricts drawing and pointer targets to a rectangle (left, top, width, height).
    /// Nested clips intersect. Rotation uses the axis-aligned bounds of the four corners.
    /// An empty clip skips the closure.
    pub fn clipped(&mut self, [x, y, w, h]: [f32; 4], f: impl FnOnce(&mut Self)) {
        if w <= 0. || h <= 0. || !is_finite(&[x, y, w, h]) {
            return;
        }
        let corners =
            [[x, y], [x + w, y], [x + w, y + h], [x, y + h]].map(|p| self.transform.apply(p));
        self.with_clip(&corners, false, f);
    }

    /// Clips all enclosed drawing and pointer targets to an even-odd contour.
    /// The last point connects to the first. Nested clips intersect.
    pub fn clipped_path(&mut self, path: &CanvasPath, f: impl FnOnce(&mut Self)) {
        let mut points = path.flatten(self.transform.size() * self.scale_factor());
        for p in &mut points {
            *p = self.transform.apply(*p);
        }
        self.with_clip(&points, true, f);
    }

    fn with_clip(&mut self, points: &[Point], mask: bool, f: impl FnOnce(&mut Self)) {
        if points.len() < 3 || !points.iter().all(|p| is_finite(p)) {
            return;
        }
        let [l, t, w, h] = around(points.iter().copied(), 0.);
        let mut rect = [l, t, l + w, t + h];
        let outer = self.clip;
        if let Some(i) = outer {
            rect = crate::spaces::overlap(rect, self.drawing.clips[i].rect);
        }
        if !is_finite(&rect) || rect[0] >= rect[2] || rect[1] >= rect[3] {
            return;
        }
        self.clip = Some(self.drawing.clips.len());
        let mut paths = outer
            .map(|i| self.drawing.clips[i].paths.clone())
            .unwrap_or_default();
        if mask {
            paths.push(Rc::from(points));
        }
        self.drawing.clips.push(Clip { rect, paths });
        self.drawing
            .clip_changes
            .push((self.drawing.shapes.len(), self.clip));
        f(self);
        self.clip = outer;
        self.drawing
            .clip_changes
            .push((self.drawing.shapes.len(), outer));
    }
    /// Changes the places of all shapes that `f` draws. Transforms inside of others add up.
    pub fn transformed(&mut self, transform: Transform, f: impl FnOnce(&mut Self)) {
        let old = self.transform;
        self.transform = old * transform;
        f(self);
        self.transform = old;
    }
    /// Gives a number to the shapes that `f` draws, except for texts and series. A pointer event
    /// of this element has the number of the topmost shape at the pointer; see
    /// [`PointerEvent::target`](crate::PointerEvent::target).
    pub fn target(&mut self, number: u32, f: impl FnOnce(&mut Self)) {
        let parent = self.switch_target(Some(number));
        f(self);
        self.switch_target(parent);
    }

    fn switch_target(&mut self, next: Option<u32>) -> Option<u32> {
        let end = self.drawing.shapes.len() as u32;
        let current = self.active_target;
        self.active_target = next.map(|id| (end, id));
        let (start, number) = current?;
        if start < end {
            self.drawing.targets.push((start, end, number));
        }
        Some(number)
    }
}

/// Lines are at least this wide for the pointer.
const EASY: f32 = 8.;

/// Each cell stores which groups of segments can touch it. A group has four
/// endpoints up to 128 points and eight thereafter. Retained layers can move
/// the grid with the shape, without rebuilding or uploading it during a pan.
fn write_stroke_grid(path: &Instance, points: &[Point], out: &mut Vec<Instance>) {
    let mut grid = [0u32; 64];
    let reach = path.border * 0.5 + 0.501;
    let cell = |v: f32, factor: f32| ((v * factor) as u32).min(7);
    let [_, closed, sx, sy] = path.shape;
    let group = if points.len() <= 128 { 4 } else { 8 };
    let mut a = if closed > 0. {
        points[points.len() - 1]
    } else {
        points[0]
    };
    // One bit per cell. Union the segments of a group before visiting
    // their cells, so shared endpoints only update each group bit once.
    for (i, endpoints) in points.chunks(group).enumerate() {
        let mut cells = 0u64;
        for &b in endpoints {
            let x0 = cell(a[0].min(b[0]) - reach, sx);
            let x1 = cell(a[0].max(b[0]) + reach, sx);
            let y0 = cell(a[1].min(b[1]) - reach, sy);
            let y1 = cell(a[1].max(b[1]) + reach, sy);
            let columns = (0xffu64 << x0) & (0xff >> (7 - x1));
            let rows = (u64::MAX << (8 * y0)) & (u64::MAX >> (8 * (7 - y1)));
            cells |= rows & (columns * 0x0101_0101_0101_0101);
            a = b;
        }
        while cells != 0 {
            grid[cells.trailing_zeros() as usize] |= 1 << i;
            cells &= cells - 1;
        }
    }
    // WebGL may canonicalize NaNs. Store two exact 16-bit numbers per cell.
    for row in grid.chunks(5) {
        let mut data = [0.; 10];
        for (&mask, pair) in row.iter().zip(data.as_chunks_mut::<2>().0) {
            pair[0] = (mask & 65535) as f32;
            pair[1] = (mask >> 16) as f32;
        }
        out.push(Instance::data(&data));
    }
}

#[test]
fn identical_pixels_refresh_cached_points_and_targets_without_repainting() {
    struct Line(crate::Value<u32>);
    impl crate::View for Line {
        fn build(&self, ui: &mut crate::Ui<'_, Self>) {
            ui.canvas(|s, c| {
                let n = s.0.get();
                let points: Vec<_> = (0..n)
                    .map(|i| [i as f32 * 300. / (n - 1) as f32, 50.])
                    .collect();
                c.target(n.min(300), |c| {
                    c.polyline(&points, Stroke::new(2., Color::rgba(255, 0, 0, 255)));
                });
            })
            .fill();
        }
    }
    let count = crate::Value::new(400);
    let mut t = crate::tests::Test::new(Line(count.clone()));
    let e = t
        .elements()
        .into_iter()
        .find(|&e| t.window.tree.drawing(e).is_some())
        .unwrap();
    assert_eq!(
        t.window.tree.drawing(e).unwrap().reductions[0].input.len(),
        400
    );
    count.set(300);
    assert_eq!(t.frame().instances, 0);
    let retained = t.window.tree.drawing(e).unwrap();
    assert_eq!(retained.reductions[0].input.len(), 300);
    assert_eq!(retained.target_at([10., 50.]), Some(300));
    count.set(2);
    assert_eq!(t.frame().instances, 0);
    let retained = t.window.tree.drawing(e).unwrap();
    assert!(retained.reductions.is_empty());
    assert_eq!(retained.target_at([10., 50.]), Some(2));
}

#[test]
fn reuse_checks_source_and_scale_and_obeys_the_point_budget() {
    struct Blank;
    impl crate::View for Blank {
        fn build(&self, _: &mut crate::Ui<'_, Self>) {}
    }
    let mut test = crate::tests::Test::new(Blank);
    let size = [400., 300.];
    let around = test.window.around.clone();
    let mut points: Vec<_> = (0..300).map(|i| [i as f32, 0.]).collect();
    points[100][1] = 0.1;
    let empty = Drawing::default();
    let mut c = Canvas::new(&mut test.engine, size, around.clone(), &empty);
    let first = c.reduce(&points).unwrap();
    assert_eq!(first.len(), 2);
    let last = c.drawing;
    let mut c = Canvas::new(&mut test.engine, size, around.clone(), &last);
    c.transformed(Transform::rotation(0.25), |c| {
        assert!(Rc::ptr_eq(&first, &c.reduce(&points).unwrap()));
    });
    let mut c = Canvas::new(&mut test.engine, size, around.clone(), &last);
    c.transformed(Transform::scale(2.), |c| {
        assert!(c.reduce(&points).unwrap().contains(&points[100]));
    });
    let mut c = Canvas::new(&mut test.engine, size, around.clone(), &last);
    c.remaining = points.len();
    assert_eq!(c.reduce(&points).unwrap(), first);
    assert!(c.drawing.reductions.is_empty());
    let mut c = Canvas::new(&mut test.engine, size, around, &last);
    points[100][1] = 2.;
    assert!(c.reduce(&points).unwrap().contains(&points[100]));
}

#[test]
fn stroke_grid_matches_individual_segment_bounds() {
    for count in [32, 127, 128, 129, 255, 256] {
        let points: Vec<_> = (0..count)
            .map(|i| [(i * 31 % 101) as f32, (i * i % 71) as f32])
            .collect();
        for closed in [false, true] {
            let path = Instance {
                rect: [0., 0., 100., 70.],
                shape: [count as f32, u8::from(closed) as f32, 8. / 100., 8. / 70.],
                border: 1.25,
                ..Instance::default()
            };
            let mut out = Vec::new();
            write_stroke_grid(&path, &points, &mut out);
            assert_eq!(out.len(), 13);
            let mut expected = [0u32; 64];
            let mut a = if closed { points[count - 1] } else { points[0] };
            for (i, &b) in points.iter().enumerate() {
                let span = |axis: usize| {
                    let cell = |n: f32| ((n * path.shape[axis + 2]) as usize).min(7);
                    let reach = path.border * 0.5 + 0.501;
                    cell(a[axis].min(b[axis]) - reach)..=cell(a[axis].max(b[axis]) + reach)
                };
                for y in span(1) {
                    for x in span(0) {
                        expected[8 * y + x] |= 1 << (i / if count <= 128 { 4 } else { 8 });
                    }
                }
                a = b;
            }
            for (i, expected) in expected.into_iter().enumerate() {
                let pair = &out[i / 5].numbers()[i % 5 * 2..];
                assert_eq!(pair[0] as u32 | ((pair[1] as u32) << 16), expected);
            }
        }
    }
}

impl Drawing {
    /// The number of the topmost shape with one at a place.
    pub fn target_at(&self, at: Point) -> Option<u32> {
        for &(start, end, number) in self.targets.iter().rev() {
            for i in (start as usize..end as usize).rev() {
                if self.in_clip(i, at) && self.is_hit(&self.shapes[i], at) {
                    return Some(number);
                }
            }
        }
        None
    }
    fn in_clip(&self, i: usize, [x, y]: Point) -> bool {
        let end = self.clip_changes.partition_point(|&(start, _)| start <= i);
        let Some(&(_, Some(clip))) = self.clip_changes[..end].last() else {
            return true;
        };
        let clip = &self.clips[clip];
        let [l, t, r, b] = clip.rect;
        (l..r).contains(&x)
            && (t..b).contains(&y)
            && clip.paths.iter().all(|path| {
                let mut last = path[path.len() - 1];
                let mut inside = false;
                for &p in path.iter() {
                    inside ^= crosses([x, y], last, p);
                    last = p;
                }
                inside
            })
    }
    fn is_hit(&self, shape: &Shape, at: Point) -> bool {
        let (instance, points) = match shape {
            Shape::Instance(instance) | Shape::Image { instance, .. } => (instance, &[][..]),
            Shape::Path {
                instance,
                triangles: Some(mesh),
                ..
            } if instance.border > 0. => {
                let extra = (EASY - instance.border).max(0.) * 0.5;
                return mesh.iter().any(|t| {
                    let [a, b, c] = t.triangle_positions();
                    [(a, b), (b, c), (c, a)]
                        .into_iter()
                        .all(|(u, v)| edge(u, v, at) >= 0.)
                        || extra > 0.
                            && [(a, b), (b, c), (c, a)]
                                .into_iter()
                                .any(|(u, v)| distance(at, u, v) <= extra)
                });
            }
            Shape::Path {
                instance, points, ..
            } => (
                instance,
                &self.points[points.start as usize..points.end as usize],
            ),
            Shape::Text { .. } | Shape::Line { .. } | Shape::Series(_) => return false,
        };
        let [x, y, w, h] = instance.rect;
        let p = [at[0] - x, at[1] - y];
        let reach = instance.border.abs().max(EASY) / 2.;
        match instance.space_kind >> 24 {
            kind if kind == Kind::Triangle as u32 || kind == Kind::TexturedTriangle as u32 => {
                let [a, b, c] = instance.triangle_positions();
                edge(a, b, at) >= 0. && edge(b, c, at) >= 0. && edge(c, a, at) >= 0.
            }
            kind if kind == Kind::Line as u32 => {
                let [ax, ay, bx, by] = instance.shape;
                if instance.border < 0. {
                    // Widen the pick area across a flat stroke, but leave gaps
                    // between dashes open along its length.
                    let (dx, dy) = (bx - ax, by - ay);
                    let along = (p[0] - ax) * dx + (p[1] - ay) * dy;
                    let length2 = dx * dx + dy * dy;
                    if length2 == 0. || along < 0. || along > length2 {
                        return false;
                    }
                }
                distance(p, [ax, ay], [bx, by]) <= reach
            }
            kind if kind == Kind::Arc as u32 => {
                let [x, y] = [p[0] - w / 2., p[1] - h / 2.];
                let radius = (w - instance.border.abs()) / 2.;
                let [middle, half, ..] = instance.shape;
                let away = (y.atan2(x) - middle + PI).rem_euclid(2. * PI) - PI;
                away.abs() <= half + reach / radius && (x.hypot(y) - radius).abs() <= reach
            }
            kind if kind == Kind::Path as u32 => {
                let closed = instance.shape[1] > 0.;
                let mut is_inside = false;
                for (i, b) in points.iter().enumerate() {
                    let a = match i {
                        0 if !closed => continue,
                        0 => points[points.len() - 1],
                        _ => points[i - 1],
                    };
                    if instance.border > 0. && distance(p, a, *b) <= reach {
                        return true;
                    }
                    is_inside ^= crosses(p, a, *b);
                }
                closed && instance.color != Color::NONE && is_inside
            }
            _ => {
                let radius = instance.shape[0].min(w / 2.).min(h / 2.);
                let q = [(p[0] - w / 2.).abs(), (p[1] - h / 2.).abs()];
                let q = [q[0] - w / 2. + radius, q[1] - h / 2. + radius];
                let outside = q[0].max(0.).hypot(q[1].max(0.)) + q[0].max(q[1]).min(0.) - radius;
                match instance.color == Color::NONE
                    && instance.space_kind >> 24 != Kind::Gradient as u32
                {
                    true => (outside + instance.border / 2.).abs() <= reach,
                    false => outside <= 0.,
                }
            }
        }
    }
    /// Handles to all series.
    pub fn series(&self) -> impl Iterator<Item = &Series> {
        self.shapes.iter().filter_map(|shape| match shape {
            Shape::Series(curve) => Some(&curve.series),
            _ => None,
        })
    }
    /// Debug checks also catch stale pointer targets.
    #[cfg(debug_assertions)]
    pub fn is_same(&self, other: &Self) -> bool {
        self.targets == other.targets && self.same_output(other)
    }

    /// Keep the written series and image slots when the output did not change.
    /// The source of a reduced path can change even when its endpoints stay put.
    pub fn refresh_metadata(&mut self, next: Self) {
        self.targets = next.targets;
        self.reductions = next.reductions;
    }

    /// Whether both draw the same, apart from what is written already.
    pub fn same_output(&self, other: &Self) -> bool {
        let shapes = self.shapes.iter().zip(&other.shapes);
        self.shapes.len() == other.shapes.len()
            && self.clips == other.clips
            && self.clip_changes == other.clip_changes
            && self.points == other.points
            && self.text == other.text
            && self.lines == other.lines
            && shapes.into_iter().all(|(a, b)| match (a, b) {
                (Shape::Series(a), Shape::Series(b)) => {
                    (&a.series, &a.plot, a.stroke) == (&b.series, &b.plot, b.stroke)
                }
                (
                    Shape::Image {
                        instance: a,
                        image: b,
                        ..
                    },
                    Shape::Image {
                        instance: x,
                        image: y,
                        ..
                    },
                ) => (a, b) == (x, y),
                (a, b) => a == b,
            })
    }

    /// Appends all instances. `first` is where those of the element start in `out`. Returns how
    /// often it called the text engine.
    pub fn write(
        &mut self,
        engine: &mut dyn TextEngine,
        (parent, table): (u32, &mut crate::spaces::Table),
        raster: f32,
        first: usize,
        glyphs: &mut Vec<Glyph>,
        out: &mut Vec<Instance>,
    ) -> u32 {
        let mut shaped = 0;
        let mut parts = Vec::new();
        let ids = table.canvas_clips(parent, &self.clips);
        let mut changes = self.clip_changes.iter().peekable();
        let mut space = parent;
        for (i, shape) in self.shapes.iter_mut().enumerate() {
            while let Some(&&(first, clip)) = changes.peek()
                && first == i
            {
                space = clip.map_or(parent, |index| ids[index].0);
                changes.next();
            }
            match shape {
                Shape::Instance(instance) => out.push(Instance {
                    space_kind: instance.space_kind | space,
                    ..*instance
                }),
                Shape::Image { instance, slot, .. } => {
                    *slot = (out.len() - first) as u32;
                    out.push(Instance {
                        space_kind: instance.space_kind | space,
                        ..*instance
                    });
                }
                Shape::Path {
                    instance,
                    points,
                    triangles,
                } => {
                    if let Some(mesh) = triangles {
                        out.extend(mesh.iter().map(|t| Instance {
                            space_kind: t.space_kind | space,
                            ..*t
                        }));
                        continue;
                    }
                    let points = &self.points[points.start as usize..points.end as usize];
                    let mut path = *instance;
                    path.space_kind |= space;
                    let grouped = points.len() >= 32
                        && instance.color == Color::NONE
                        && path.rect[2] > 0.
                        && path.rect[3] > 0.;
                    if grouped {
                        path.shape[2] = 8. / path.rect[2];
                        path.shape[3] = 8. / path.rect[3];
                    }
                    out.push(path);
                    out.extend(
                        points
                            .as_flattened()
                            .chunks(Instance::DATA)
                            .map(Instance::data),
                    );
                    if grouped {
                        write_stroke_grid(&path, points, out);
                    }
                }
                Shape::Text { at, text, style } => {
                    let font = style.font(1.);
                    let text = &self.text[text.start as usize..text.end as usize];
                    glyphs.clear();
                    shaped += 1;
                    let size = engine.glyphs(text, &font, Fit::Line, raster, glyphs);
                    let [x, y] = [0, 1].map(|a| {
                        let v = at[a] - size[a] * Align::share(style.align[a].code());
                        match raster > 0. {
                            true => (v * raster).round() / raster,
                            false => v,
                        }
                    });
                    out.extend(glyphs.iter().map(|g| Instance {
                        rect: [x + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                        shape: g.texels,
                        color: style.color,
                        space_kind: Instance::pack(space, g.kind),
                        ..Instance::default()
                    }));
                }
                Shape::Line { at, scale, line } => {
                    shaped += 1;
                    line.write(engine, *at, *scale, raster, space, glyphs, &mut parts, out);
                }
                Shape::Series(curve) => {
                    curve.slot = (out.len() - first) as u32;
                    curve.written = curve.series.known();
                    curve.space = space;
                    curve.every = curve.plot.every(&curve.series, raster);
                    out.extend(curve.start());
                    match curve.every {
                        1 => curve.series.write(0..curve.series.entries(), out),
                        every => curve.series.write_thin(every, out),
                    }
                }
            }
        }
        shaped
    }
    /// All images with their slot in the instances emitted by `write`.
    pub fn images(&self) -> impl Iterator<Item = (u32, &Image)> {
        let shapes = self.shapes.iter().filter(|_| self.has_images);
        shapes.filter_map(|shape| match shape {
            Shape::Image { image, slot, .. } => Some((*slot, image)),
            _ => None,
        })
    }
    /// Gives the entries that new samples change to `write`, with their places among those of
    /// the element.
    pub fn write_samples(&mut self, mut write: impl FnMut(u32, &[Instance])) {
        for shape in &mut self.shapes {
            let Shape::Series(curve) = shape else {
                continue;
            };
            let known = curve.series.known();
            if curve.written == known {
                continue;
            }
            let (slot, every) = (curve.slot, curve.every);
            if every > 1 {
                write(slot, &curve.start());
                (curve.series).thin_entries_since(every, &curve.written, |entry, entries| {
                    write(slot + 2 + entry as u32, entries);
                });
                curve.written = known;
                continue;
            }
            write(slot + 1, &[curve.plot.head(&curve.series)]);
            let mut entries = Vec::new();
            for part in curve.series.entries_since(curve.written.end) {
                entries.clear();
                curve.series.write(part.clone(), &mut entries);
                write(slot + 2 + part.start as u32, &entries);
            }
            curve.written = known;
        }
    }
}
/// The instance for an image. `shares` is how much of it shows on each axis.
pub(crate) fn image_instance(
    rect: [f32; 4],
    radii: [f32; 4],
    shares: [f32; 2],
    space: u32,
) -> Instance {
    let [width, height] = shares.map(|share| Color(share.to_bits()));
    Instance {
        rect,
        shape: radii,
        color: width,
        border_color: height,
        space_kind: Instance::pack(space, Kind::Image),
        ..Instance::default()
    }
}
impl Curve {
    /// The first two entries of the series.
    fn start(&self) -> [Instance; 2] {
        let (series, plot) = (&self.series, &self.plot);
        let [mut left, mut step, high, unit] = plot.scale(series);
        let mut head = plot.head(series);
        if self.every > 1 {
            // The place 0 of the line is a sample, which can be between two points.
            let (start, every) = (plot.start(series), f64::from(self.every));
            let point = (start / every).floor();
            left += ((point * every - start) * f64::from(step)) as f32;
            step *= every as f32;
            head = series.thin_head(self.every, point);
        }
        let line = Instance {
            rect: plot.area,
            shape: [left, step, high, unit],
            color: self.stroke.color,
            border: self.stroke.width,
            space_kind: Instance::pack(self.space, Kind::Series),
            ..Instance::default()
        };
        [line, head]
    }
}
pub(crate) fn distance(p: Point, a: Point, b: Point) -> f32 {
    let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
    let [qx, qy] = [p[0] - a[0], p[1] - a[1]];
    let t = ((qx * dx + qy * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0., 1.);
    (qx - t * dx).hypot(qy - t * dy)
}
