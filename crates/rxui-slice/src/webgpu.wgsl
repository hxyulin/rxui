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

@group(0) @binding(0) var<uniform> frame: Uniforms;
// Bindings 1 and 2 are the tables, which `space_at` and `color_at` read. They are in
// `webgpu_buffers.wgsl`, or in `webgpu_textures.wgsl` for WebGL2, which has no storage buffers.
@group(0) @binding(3) var linear_sampler: sampler;
// Coverage and color glyphs, or brightness and color of a video.
@group(1) @binding(0) var first: texture_2d<f32>;
@group(1) @binding(1) var second: texture_2d<f32>;

fn linear_from_srgb(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}
// Straight linear color of a paint.
fn paint_color(paint: u32) -> vec4f {
    var color = vec4f(0.0);
    if (paint >> 31u) != 0u {
        let index = paint & 0x7fffffffu;
        if index < frame.colors { color = color_at(index); }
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
    @location(0) local: vec2f,  // From the center of a box, or in a glyph texture.
    @location(1) @interpolate(flat) half_size: vec2f,
    @location(2) @interpolate(flat) radii: vec4f,
    @location(3) @interpolate(flat) color: vec4f,
    @location(4) @interpolate(flat) border_color: vec4f,
    @location(5) @interpolate(flat) border: f32,
    @location(6) @interpolate(flat) kind: u32,
};

@vertex fn instance_vertex(@builtin(vertex_index) vertex_index: u32,
    @location(0) rect: vec4f, @location(1) shape: vec4f, @location(2) paints: vec2u,
    @location(3) border: f32, @location(4) space_kind: u32) -> Fragment {
    var out: Fragment;
    let kind = space_kind >> 24u;
    let space_index = space_kind & 0xffffffu;
    if kind == 0u || kind > COLOR_GLYPH || space_index >= frame.spaces { return out; }
    let space = space_at(space_index);
    let corner = vec2f(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    let pixels = space.scale * frame.scale;
    var low = (space.offset + rect.xy * space.scale) * frame.scale;
    out.kind = kind;
    out.color = paint_color(paints.x);
    out.color.a *= space.opacity;
    if kind >= GLYPH {
        var size = rect.zw * pixels;
        // An image with one texel per pixel belongs on whole pixels. Half a pixel goes down.
        // The small offset keeps all glyphs of a text on the same side.
        if kind == GLYPH && all(abs(size - shape.zw) < vec2f(1.0 / 64.0)) {
            low = floor(low + 0.5 - 1.0 / 128.0);
            size = shape.zw;
        }
        let point = clipped(low + corner * size, space.clip);
        out.position = clip_position(point);
        out.local = (shape.xy + (point - low) / size * shape.zw) / frame.texture;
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
    out.border = border;
    if kind == BOX && border > 0.0 {
        out.border_color = paint_color(paints.y);
        out.border_color.a *= space.opacity;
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
    let edge = max(fwidth(distance), 1e-6);
    let footprint = max(fwidth(p), vec2f(1e-6));
    return min(saturate(0.5 - distance / edge), filtered_box(p, half_size, footprint));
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

@fragment fn instance_fragment(in: Fragment) -> @location(0) vec4f {
    if in.kind == GLYPH {
        return premultiplied(in.color, textureSampleLevel(first, linear_sampler, in.local, 0.0).r);
    }
    if in.kind == COLOR_GLYPH {
        return textureSampleLevel(second, linear_sampler, in.local, 0.0) * in.color.a;
    }
    if in.kind == SHADOW && in.border > 0.0 {
        return premultiplied(in.color,
            shadow_coverage(in.local, in.half_size, in.radii, in.border));
    }
    let outer = box_coverage(in.local, in.half_size, in.radii);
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
    // BT.709 in limited range.
    let y = (textureSampleLevel(first, linear_sampler, in.uv, 0.0).r * 255.0 - 16.0) / 219.0;
    let c = (textureSampleLevel(second, linear_sampler, in.uv, 0.0).rg * 255.0 - 128.0) / 224.0;
    let color = saturate(vec3f(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y,
        y + 1.8556 * c.x));
    return vec4f(linear_from_srgb(color) * in.opacity, in.opacity);
}
