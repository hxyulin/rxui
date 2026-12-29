// The shaders of the wgpu backend, which is the reference for pixels. `metal.metal` has the
// same maths; a test compares the pixels.
//
// Derivatives are used in branches that depend only on flat values. All pixels of a block of
// four then take the same branch, which the uniformity analysis does not see.
diagnostic(off, derivative_uniformity);

struct Uniforms {
    size: vec2f,       // Of the target, in physical pixels.
    scale: f32,        // Physical pixels per logical pixel.
    texture: f32,      // Side length of the glyph textures.
    spaces: u32,
    colors: u32,
    padding: vec2u,
};
struct Space {
    offset: vec2f,
    scale: f32,
    opacity: f32,
    clip: vec4f,
};
const BOX = 1u;
const SHADOW = 2u;
const GLYPH = 3u;
const COLOR_GLYPH = 4u;
const LINE = 5u;
const ARC = 6u;
const PATH = 7u;
const SERIES = 8u;
const GRADIENT = 9u;
const IMAGE = 10u;
const TRIANGLE = 11u;
const TEXTURED = 12u;
// Numbers of an instance, and those that belong to the shape before it.
const WORDS = 12u;
const DATA = 11u;
const GAP = 1e30;

@group(0) @binding(0) var<uniform> frame: Uniforms;
// Bindings 1 and 2 are the tables, which `space_at` and `color_at` read. They are in
// `webgpu_buffers.wgsl`, or in `webgpu_textures.wgsl` for WebGL2, which has no storage buffers.
@group(0) @binding(3) var linear_sampler: sampler;
// Binding 4 has the instances again, for the points of a path or series. `number_at` reads it.
// Coverage and color glyphs, or brightness and color of a video.
@group(1) @binding(0) var first: texture_2d<f32>;
@group(1) @binding(1) var second: texture_2d<f32>;

fn linear_from_srgb(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}
// Straight linear color of a paint.
fn paint_color(paint: u32) -> vec4f {
    // A color that the table lacks is easy to see.
    var color = vec4f(1.0, 0.0, 1.0, 1.0);
    if (paint >> 31u) != 0u {
        let index = paint & 0xffffffu;
        if index < frame.colors { color = color_at(index); }
        color.a *= 1.0 - f32((paint >> 24u) & 127u) / 127.0;
    } else {
        let bytes = vec3u(paint, paint >> 8u, paint >> 16u) & vec3u(255u);
        color = vec4f(vec3f(bytes) / 255.0, f32(paint >> 24u) / 127.0);
    }
    return vec4f(linear_from_srgb(color.rgb), color.a);
}
// Moves a point into the visible area. As the scissor of 0.2, it holds whole pixels.
fn clipped(point: vec2f, clip: vec4f) -> vec2f {
    let low = floor(clip.xy * frame.scale + 1.0 / 256.0);
    let high = ceil(clip.zw * frame.scale - 1.0 / 256.0);
    return min(max(point, low), high);
}
fn clip_position(point: vec2f) -> vec4f {
    return vec4f(point / frame.size * vec2f(2.0, -2.0) + vec2f(-1.0, 1.0), 0.0, 1.0);
}
// Shrinks radii so that neighbors fit their side, then to half the shorter side.
fn fitted(r: vec4f, size: vec2f) -> vec4f {
    let sums = vec4f(r.x + r.y, r.w + r.z, r.x + r.w, r.y + r.z);
    let room = size.xxyy / max(sums, vec4f(1e-6));
    let factor = min(1.0, min(min(room.x, room.y), min(room.z, room.w)));
    return min(r * factor, vec4f(min(size.x, size.y) * 0.5));
}

struct Fragment {
    @builtin(position) position: vec4f,
    // From the center of a box or arc, from the left top of another shape, or in a glyph
    // texture. That is in texels if `border` is 1, and then no filter is needed.
    @location(0) local: vec2f,
    // For the shapes of a canvas, the pixels per unit, and the radius or the index.
    @location(1) @interpolate(flat) half_size: vec2f,
    @location(2) @interpolate(flat) radii: vec4f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) border_color: vec4f,
    @location(5) @interpolate(flat) border: f32,
    @location(6) @interpolate(flat) kind: u32,
};

@vertex fn instance_vertex(@builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) index: u32,
    @location(0) rect: vec4f, @location(1) shape: vec4f, @location(2) paints: vec2u,
    @location(3) border: f32, @location(4) space_kind: u32) -> Fragment {
    return instance_corner(vertex_index, index, rect, shape, paints, border, space_kind);
}
// The entry points of `webgpu_rounds.wgsl` need the same as those here, so it is in functions.
fn instance_corner(vertex_index: u32, index: u32, rect: vec4f, shape: vec4f, paints: vec2u,
    border: f32, space_kind: u32) -> Fragment {
    var out: Fragment;
    let kind = space_kind >> 24u;
    let space_index = space_kind & 0xffffffu;
    if kind == 0u || kind > TEXTURED || space_index >= frame.spaces { return out; }
    let space = space_at(space_index);
    let corner = vec2f(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    let pixels = space.scale * frame.scale;
    var low = (space.offset + rect.xy * space.scale) * frame.scale;
    out.kind = kind;
    if kind == TRIANGLE || kind == TEXTURED {
        // A, B, C, C gives the four-vertex strip a degenerate second triangle.
        // Clamp in the fragment stage, since moving a corner would distort the mesh.
        let third = u32(shape.z) | (u32(shape.w) << 16u);
        let paint = select(select(paints.x, paints.y, vertex_index == 1u), third, vertex_index >= 2u);
        let p = select(select(rect.xy, rect.zw, vertex_index == 1u), shape.xy, vertex_index >= 2u);
        out.position = clip_position((space.offset + p * space.scale) * frame.scale);
        if kind == TEXTURED {
            out.local = vec2f(f32(paint & 65535u), f32(paint >> 16u)) / 65535.0;
            out.color.a = space.opacity;
        } else {
            out.border_color = premultiplied(paint_color(paint), space.opacity);
        }
        out.radii = vec4f(floor(space.clip.xy * frame.scale + 1.0 / 256.0),
                          ceil(space.clip.zw * frame.scale - 1.0 / 256.0));
        return out;
    }
    out.color = paint_color(paints.x);
    out.color.a *= space.opacity;
    if kind >= LINE && kind < GRADIENT {
        let half_size = rect.zw * 0.5 * pixels;
        if any(half_size <= vec2f(0.0)) { return out; }
        // A series ends at its area.
        let extent = half_size + select(1.0, 0.0, kind == SERIES);
        let center = low + half_size;
        let point = clipped(center + (corner * 2.0 - 1.0) * extent, space.clip);
        out.position = clip_position(point);
        out.local = (point - select(low, center, kind == ARC)) / pixels;
        out.half_size = vec2f(pixels, f32(index));
        out.radii = shape;
        out.border = border;
        if kind == ARC {
            out.half_size.y = (rect.z - abs(border)) * 0.5;
            let end = select(vec2f(cos(shape.y), sin(shape.y)), vec2f(-1.0, 0.0),
                shape.y >= 3.1415925);
            out.radii = vec4f(cos(shape.x), sin(shape.x), end);
        }
        if kind == PATH && border > 0.0 {
            out.border_color = paint_color(paints.y);
            out.border_color.a *= space.opacity;
        }
        return out;
    }
    if kind >= GLYPH && kind < GRADIENT {
        var size = rect.zw * pixels;
        // An image with one texel per pixel belongs on whole pixels. Half a pixel goes down.
        // The small offset keeps all glyphs of a text on the same side.
        if kind == GLYPH && all(abs(size - shape.zw) < vec2f(1.0 / 64.0)) {
            low = floor(low + 0.5 - 1.0 / 128.0);
            size = shape.zw;
            out.border = 1.0;
        }
        let point = clipped(low + corner * size, space.clip);
        out.position = clip_position(point);
        out.local = shape.xy + (point - low) / size * shape.zw;
        if out.border == 0.0 { out.local /= frame.texture; }
        return out;
    }
    let half_size = rect.zw * 0.5;
    if any(half_size <= vec2f(0.0)) { return out; }
    // One pixel for smooth edges. Three standard deviations hold 99.7% of a shadow.
    let extent = half_size + 1.0 / pixels + select(0.0, 3.0 * border, kind == SHADOW);
    let center = low + half_size * pixels;
    let point = clipped(center + (corner * 2.0 - 1.0) * extent * pixels, space.clip);
    out.position = clip_position(point);
    out.local = (point - center) / pixels;
    out.half_size = half_size;
    out.radii = fitted(shape, rect.zw);
    if kind == GRADIENT && shape.y == -1.0 {
        out.radii = vec4f(min(shape.x, min(half_size.x, half_size.y)), shape.yzw);
    }
    out.border = border;
    if kind == GRADIENT || (kind == BOX && border > 0.0) {
        out.border_color = paint_color(paints.y);
        out.border_color.a *= space.opacity;
    }
    if kind == IMAGE {
        out.color = vec4f(bitcast<vec2f>(paints), 0.0, space.opacity);
        out.border_color = vec4f(rect.zw * pixels, 0.0, 0.0);
    }
    return out;
}

fn rounded_box_distance(p: vec2f, half_size: vec2f, radii: vec4f) -> f32 {
    let side = select(radii.xw, radii.yz, p.x > 0.0);
    let radius = select(side.x, side.y, p.y > 0.0);
    let q = abs(p) - half_size + radius;
    return length(max(q, vec2f(0.0))) + min(max(q.x, q.y), 0.0) - radius;
}
// Share of a pixel inside a box. Thin boxes would be too strong with the distance alone.
fn filtered_box(p: vec2f, bounds: vec2f, footprint: vec2f) -> f32 {
    let coverage = saturate((bounds - p) / footprint + 0.5)
        - saturate((-bounds - p) / footprint + 0.5);
    return coverage.x * coverage.y;
}
fn box_coverage(p: vec2f, half_size: vec2f, radii: vec4f) -> f32 {
    let distance = rounded_box_distance(p, half_size, radii);
    // Each pixel has to look at its own neighbors. `fwidth` leaves that to the GPU, and some take
    // one result for all four pixels of a block.
    let edge = max(fwidthFine(distance), 1e-6);
    let footprint = max(fwidth(p), vec2f(1e-6));
    let square = filtered_box(p, half_size, footprint);
    // Without radii, the distance would make some corners paler, and others after a move.
    return select(min(saturate(0.5 - distance / edge), square), square, all(radii == vec4f(0.0)));
}
// Shadow of a rounded box after Evan Wallace's "Fast Rounded Rectangle Shadows": exact in a
// row, and four rows within three standard deviations.
fn erf_approx(x: vec2f) -> vec2f {
    let s = sign(x);
    let a = abs(x);
    var r = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
    r = r * r;
    return s - s / (r * r);
}
fn shadow_row(x: f32, y: f32, sigma: f32, half_size: vec2f, radii: vec4f) -> f32 {
    let radius = select(radii.xy, radii.wz, y > 0.0);
    let d = min(half_size.y - radius - abs(y), vec2f(0.0));
    let reach = half_size.x - radius + sqrt(max(vec2f(0.0), radius * radius - d * d));
    let integral =
        0.5 + 0.5 * erf_approx((x + vec2f(reach.x, -reach.y)) * (0.70710678 / sigma));
    return integral.x - integral.y;
}
fn shadow_coverage(p: vec2f, half_size: vec2f, radii: vec4f, sigma: f32) -> f32 {
    let start = clamp(-3.0 * sigma, p.y - half_size.y, p.y + half_size.y);
    let end = clamp(3.0 * sigma, p.y - half_size.y, p.y + half_size.y);
    let step = (end - start) * 0.25;
    var offset = start + step * 0.5;
    var value = 0.0;
    for (var i = 0; i < 4; i += 1) {
        let weight = exp(-offset * offset / (2.0 * sigma * sigma)) / (2.50662827 * sigma);
        value += shadow_row(p.x, p.y - offset, sigma, half_size, radii) * weight * step;
        offset += step;
    }
    return saturate(value);
}
fn premultiplied(color: vec4f, coverage: f32) -> vec4f {
    let alpha = color.a * coverage;
    return vec4f(color.rgb * alpha, alpha);
}

// The shapes of a canvas. Distances are in units of the canvas until they become a coverage.
fn number(index: u32, n: u32) -> f32 {
    return number_at((index + 1u + n / DATA) * WORDS + n % DATA);
}
// Share of a pixel inside a line, from the distance to its middle. All in pixels.
fn line_coverage(distance: f32, width: f32) -> f32 {
    return saturate(0.5 + width * 0.5 - distance) - saturate(0.5 - width * 0.5 - distance);
}
fn squared_distance(p: vec2f, a: vec2f, b: vec2f) -> f32 {
    let d = b - a;
    let q = p - a;
    let e = q - d * saturate(dot(q, d) / max(dot(d, d), 1e-12));
    return dot(e, e);
}
fn segment_coverage(p: vec2f, a: vec2f, b: vec2f, width: f32, pixels: f32) -> f32 {
    if width >= 0.0 {
        return line_coverage(sqrt(squared_distance(p, a, b)) * pixels, width * pixels);
    }
    let size = length(b - a);
    let u = (b - a) / max(size, 1e-6);
    let q = p - a;
    let along = dot(q, u);
    let inside = saturate((size - along) * pixels + 0.5) - saturate(-along * pixels + 0.5);
    return inside * line_coverage(abs(q.x * u.y - q.y * u.x) * pixels, -width * pixels);
}
// `turn` has the directions of the middle and, seen from there, of the end.
fn arc_coverage(p: vec2f, radius: f32, turn: vec4f, width: f32, pixels: f32) -> f32 {
    let q = vec2f(dot(p, turn.xy), abs(turn.x * p.y - turn.y * p.x));
    let end = turn.zw;
    // Negative before the end.
    let beyond = end.x * q.y - end.y * q.x;
    let ring = abs(length(p) - radius);
    if width >= 0.0 {
        let distance = select(length(q - end * radius), ring, beyond <= 0.0);
        return line_coverage(distance * pixels, width * pixels);
    }
    var inside = select(0.0, 1.0, beyond <= 0.0);
    if dot(end, q) > 0.0 { inside = saturate(0.5 - beyond * pixels); }
    return inside * line_coverage(ring * pixels, -width * pixels);
}
// The cover of the fill and of the line.
fn path_coverage(p: vec2f, index: u32, count: u32, closed: bool, width: f32, pixels: f32)
    -> vec2f {
    var nearest = 1e30;
    // Each edge separates inside and outside, so no edge shows in the middle of a shape.
    var is_inside = false;
    let last = count - 1u;
    var a = vec2f(number(index, last * 2u), number(index, last * 2u + 1u));
    for (var i = 0u; i < count; i += 1u) {
        let b = vec2f(number(index, i * 2u), number(index, i * 2u + 1u));
        if i > 0u || closed {
            nearest = min(nearest, squared_distance(p, a, b));
            if (a.y <= p.y) != (b.y <= p.y)
                && a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) < p.x {
                is_inside = !is_inside;
            }
        }
        a = b;
    }
    let distance = sqrt(nearest) * pixels;
    let inside = select(-distance, distance, is_inside);
    return vec2f(select(0.0, saturate(0.5 + inside), closed),
        line_coverage(distance, width * pixels));
}
// `scale` has the start of the line, the step, the value at the top and the height of 1.
fn series_point(index: u32, i: u32, scale: vec4f) -> vec3f {
    let ring = vec2u(u32(number(index, 0u)), u32(number(index, 1u)));
    let value = number(index, DATA + (ring.y + i) % ring.x);
    let y = clamp((scale.z - value) * scale.w, -1e4, 1e4);
    return vec3f(scale.x + (number(index, 3u) + f32(i)) * scale.y, y, value);
}
fn series_coverage(p: vec2f, index: u32, scale: vec4f, width: f32, pixels: f32) -> f32 {
    let last = number(index, 2u) - 1.0;
    let reach = width * 0.5 + 0.5 / pixels;
    let lead = number(index, 3u);
    let first = clamp(floor((p.x - reach - scale.x) / scale.y) - lead, 0.0, max(last, 0.0));
    let end = clamp(ceil((p.x + reach - scale.x) / scale.y) - lead, 0.0, max(last, 0.0));
    var nearest = 1e30;
    var a = series_point(index, u32(first), scale);
    for (var i = u32(first) + 1u; i <= u32(end); i += 1u) {
        let b = series_point(index, i, scale);
        if a.z < GAP && b.z < GAP {
            nearest = min(nearest, squared_distance(p, a.xy, b.xy));
        }
        a = b;
    }
    return line_coverage(sqrt(nearest) * pixels, width * pixels);
}
fn canvas_color(in: Fragment) -> vec4f {
    let pixels = in.half_size.x;
    let index = u32(in.half_size.y);
    if in.kind == LINE {
        return premultiplied(in.color,
            segment_coverage(in.local, in.radii.xy, in.radii.zw, in.border, pixels));
    }
    if in.kind == ARC {
        return premultiplied(in.color,
            arc_coverage(in.local, in.half_size.y, in.radii, in.border, pixels));
    }
    if in.kind == SERIES {
        return premultiplied(in.color,
            series_coverage(in.local, index, in.radii, in.border, pixels));
    }
    if in.radii.z > 0.0 && pixels >= 1.0 && in.radii.x <= 256.0 {
        let count = u32(in.radii.x);
        let base = index + 1u + (2u * count + DATA - 1u) / DATA;
        let cell = vec2u(clamp(in.local * in.radii.zw, vec2f(0.0), vec2f(7.0)));
        let tile = cell.y * 8u + cell.x;
        let at = (base + tile / 5u) * WORDS + (tile % 5u) * 2u;
        var mask = u32(number_at(at)) | (u32(number_at(at+1u)) << 16u);
        let group = select(8u, 4u, count <= 128u);
        var nearest = 1e30;
        while mask != 0u {
            let i = firstTrailingBit(mask) * group;
            mask &= mask - 1u;
            if i >= count { break; }
            let prev = select(i - 1u, select(0u, count - 1u, in.radii.y > 0.0), i == 0u);
            var a = vec2f(number(index, prev * 2u), number(index, prev * 2u + 1u));
            for (var j = i; j < min(i + group, count); j += 1u) {
                let b = vec2f(number(index, j * 2u), number(index, j * 2u + 1u));
                nearest = min(nearest, squared_distance(in.local, a, b));
                a = b;
            }
        }
        return premultiplied(in.border_color, line_coverage(sqrt(nearest) * pixels, in.border * pixels));
    }
    let cover =
        path_coverage(in.local, index, u32(in.radii.x), in.radii.y > 0.0, in.border, pixels);
    let line = premultiplied(in.border_color, cover.y);
    return line + premultiplied(in.color, cover.x) * (1.0 - line.a);
}
// The middle of an image, whose shares are in `color`. `border_color` has the size in pixels.
fn image_color(in: Fragment) -> vec4f {
    let size = vec2f(textureDimensions(second));
    let shown = size * in.color.xy;
    let per_pixel = shown / in.border_color.xy;
    let level = log2(max(per_pixel.x, per_pixel.y));
    var texel = in.local / in.half_size * 0.5 * shown + size * 0.5;
    // With one texel per pixel, a small error of the place would mix two texels.
    if level <= 1.0 / 256.0 {
        let center = floor(texel) + 0.5;
        texel = select(texel, center, abs(texel - center) < vec2f(1.0 / 64.0));
    }
    return textureSampleLevel(second, linear_sampler, texel / size, max(level, 0.0)) * in.color.a;
}

@fragment fn instance_fragment(in: Fragment) -> @location(0) vec4f {
    return instance_color(in);
}
fn instance_color(in: Fragment) -> vec4f {
    if in.kind == TRIANGLE || in.kind == TEXTURED {
        let p = in.position.xy;
        if any(p < in.radii.xy) || any(p >= in.radii.zw) { return vec4f(0.0); }
        if in.kind == TEXTURED {
            return textureSampleLevel(second, linear_sampler, in.local, 0.0) * in.color.a;
        }
        return in.border_color;
    }
    if in.kind >= LINE && in.kind < GRADIENT { return canvas_color(in); }
    if in.kind == GLYPH {
        // Each pixel is in the middle of a texel, so a filter could only add an error.
        if in.border == 1.0 {
            return premultiplied(in.color, textureLoad(first, vec2i(in.local), 0).r);
        }
        return premultiplied(in.color, textureSampleLevel(first, linear_sampler, in.local, 0.0).r);
    }
    if in.kind == COLOR_GLYPH {
        return textureSampleLevel(second, linear_sampler, in.local, 0.0) * in.color.a;
    }
    if in.kind == SHADOW && in.border > 0.0 {
        return premultiplied(in.color,
            shadow_coverage(in.local, in.half_size, in.radii, in.border));
    }
    if in.kind == IMAGE { return image_color(in) * box_coverage(in.local, in.half_size, in.radii); }
    let band = in.kind == GRADIENT && in.radii.y == -1.0;
    let outer = box_coverage(in.local, in.half_size, select(in.radii, in.radii.xxxx, band));
    if in.kind == GRADIENT {
        let part = saturate(in.local / in.half_size * 0.5 + 0.5);
        var t = select(select(part.y, part.x, in.border > 0.0),
            saturate(length(in.local / in.half_size)), in.border < 0.0);
        if band {
            if t < in.radii.z || (t >= in.radii.w && in.radii.w < 1.0) { return vec4f(0.0); }
            t = (t - in.radii.z) / (in.radii.w - in.radii.z);
        }
        return mix(premultiplied(in.color, 1.0), premultiplied(in.border_color, 1.0), t) * outer;
    }
    let fill = premultiplied(in.color, outer);
    if in.kind == SHADOW || in.border <= 0.0 { return fill; }
    let inner_size = max(in.half_size - in.border, vec2f(0.0));
    var inner = 0.0;
    if all(inner_size > vec2f(0.0)) {
        let limit = vec4f(min(inner_size.x, inner_size.y));
        let radii = min(max(in.radii - in.border, vec4f(0.0)), limit);
        inner = box_coverage(in.local, inner_size, radii);
    }
    // 0.2 draws the border over the fill.
    let border = premultiplied(in.border_color, max(outer - inner, 0.0));
    return border + fill * (1.0 - border.a);
}

struct VideoFragment {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) opacity: f32,
};
@vertex fn video_vertex(@builtin(vertex_index) vertex_index: u32,
    @location(0) rect: vec4f, @location(1) picture: vec2f,
    @location(2) space_index: u32) -> VideoFragment {
    return video_corner(vertex_index, rect, picture, space_index);
}
fn video_corner(vertex_index: u32, rect: vec4f, picture: vec2f,
    space_index: u32) -> VideoFragment {
    var out: VideoFragment;
    if space_index >= frame.spaces { return out; }
    let space = space_at(space_index);
    let corner = vec2f(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    let fit = min(rect.z / picture.x, rect.w / picture.y);
    var size = picture * fit;
    var low = rect.xy + (rect.zw - size) * 0.5;
    low = (space.offset + low * space.scale) * frame.scale;
    size *= space.scale * frame.scale;
    if any(size <= vec2f(0.0)) { return out; }
    let point = clipped(low + corner * size, space.clip);
    out.position = clip_position(point);
    out.uv = (point - low) / size;
    out.opacity = space.opacity;
    return out;
}
@fragment fn video_fragment(in: VideoFragment) -> @location(0) vec4f {
    return video_color(in.uv, in.opacity);
}
fn video_color(uv: vec2f, opacity: f32) -> vec4f {
    // BT.709 in limited range.
    let y = (textureSampleLevel(first, linear_sampler, uv, 0.0).r * 255.0 - 16.0) / 219.0;
    let c = (textureSampleLevel(second, linear_sampler, uv, 0.0).rg * 255.0 - 128.0) / 224.0;
    let color = saturate(vec3f(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y,
        y + 1.8556 * c.x));
    return vec4f(linear_from_srgb(color) * opacity, opacity);
}
