// The shaders of the Metal backend. `webgpu.wgsl` has the same maths; a test compares the pixels.
#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float2 size;       // Of the target, in physical pixels.
    float scale;       // Physical pixels per logical pixel.
    float texture;     // Side length of the glyph textures.
    uint spaces;
    uint colors;
};
struct Instance {
    float4 rect;
    float4 shape;
    uint color;
    uint border_color;
    float border;
    uint space_kind;
};
struct Space {
    float2 offset;
    float scale;
    float opacity;
    float4 clip;
};
struct Video {
    float4 rect;
    float2 size;
    uint space;
};
constant uint BOX = 1, SHADOW = 2, GLYPH = 3, COLOR_GLYPH = 4;

float3 linear_from_srgb(float3 c) {
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}
// Straight linear color of a paint.
float4 paint_color(uint paint, constant Uniforms &frame, constant float4 *colors) {
    float4 color = 0.0;
    if (paint >> 31 != 0) {
        uint index = paint & 0x7fffffff;
        if (index < frame.colors) color = colors[index];
    } else {
        color = float4(paint & 255, paint >> 8 & 255, paint >> 16 & 255, 0.0) / 255.0;
        color.a = float(paint >> 24) / 127.0;
    }
    return float4(linear_from_srgb(color.rgb), color.a);
}
// Moves a point into the visible area. As the scissor of 0.2, it holds whole pixels.
float2 clipped(float2 point, Space space, constant Uniforms &frame) {
    float2 low = floor(space.clip.xy * frame.scale + 1.0 / 256.0);
    float2 high = ceil(space.clip.zw * frame.scale - 1.0 / 256.0);
    return min(max(point, low), high);
}
float4 clip_position(float2 point, constant Uniforms &frame) {
    return float4(point / frame.size * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
}
// Shrinks radii so that neighbors fit their side, then to half the shorter side.
float4 fitted(float4 r, float2 size) {
    float4 sums = float4(r.x + r.y, r.w + r.z, r.x + r.w, r.y + r.z);
    float4 room = size.xxyy / max(sums, 1e-6);
    float factor = min(1.0, min(min(room.x, room.y), min(room.z, room.w)));
    return min(r * factor, min(size.x, size.y) * 0.5);
}

struct Fragment {
    float4 position [[position]];
    float2 local;               // From the center of a box, or in a glyph texture.
    float2 half_size [[flat]];
    float4 radii [[flat]];
    float4 color [[flat]];
    float4 border_color [[flat]];
    float border [[flat]];
    uint kind [[flat]];
};

vertex Fragment instance_vertex(uint vertex_index [[vertex_id]], uint index [[instance_id]],
                                constant Uniforms &frame [[buffer(0)]],
                                const device Instance *instances [[buffer(1)]],
                                constant Space *spaces [[buffer(2)]],
                                constant float4 *colors [[buffer(3)]]) {
    Fragment out = {};
    const device Instance &instance = instances[index];
    uint kind = instance.space_kind >> 24;
    uint space_index = instance.space_kind & 0xffffff;
    if (kind == 0 || kind > COLOR_GLYPH || space_index >= frame.spaces) return out;
    Space space = spaces[space_index];
    float2 corner = float2(vertex_index & 1, vertex_index >> 1);
    float pixels = space.scale * frame.scale;
    float4 rect = instance.rect;
    float2 low = (space.offset + rect.xy * space.scale) * frame.scale;
    out.kind = kind;
    out.color = paint_color(instance.color, frame, colors);
    out.color.a *= space.opacity;
    if (kind >= GLYPH) {
        float2 size = rect.zw * pixels;
        // An image with one texel per pixel belongs on whole pixels. Half a pixel goes down.
        // The small offset keeps all glyphs of a text on the same side.
        if (kind == GLYPH && all(abs(size - instance.shape.zw) < 1.0 / 64.0)) {
            low = floor(low + 0.5 - 1.0 / 128.0);
            size = instance.shape.zw;
        }
        float2 point = clipped(low + corner * size, space, frame);
        out.position = clip_position(point, frame);
        out.local = (instance.shape.xy + (point - low) / size * instance.shape.zw) / frame.texture;
        return out;
    }
    float2 half_size = rect.zw * 0.5;
    if (any(half_size <= 0.0)) return out;
    // One pixel for smooth edges. Three standard deviations hold 99.7% of a shadow.
    float2 extent = half_size + 1.0 / pixels + (kind == SHADOW ? 3.0 * instance.border : 0.0);
    float2 center = low + half_size * pixels;
    float2 point = clipped(center + (corner * 2.0 - 1.0) * extent * pixels, space, frame);
    out.position = clip_position(point, frame);
    out.local = (point - center) / pixels;
    out.half_size = half_size;
    out.radii = fitted(instance.shape, rect.zw);
    out.border = instance.border;
    if (kind == BOX && instance.border > 0.0) {
        out.border_color = paint_color(instance.border_color, frame, colors);
        out.border_color.a *= space.opacity;
    }
    return out;
}

float rounded_box_distance(float2 p, float2 half_size, float4 radii) {
    float2 side = p.x > 0.0 ? radii.yz : radii.xw;
    float radius = p.y > 0.0 ? side.y : side.x;
    float2 q = abs(p) - half_size + radius;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}
// Share of a pixel inside a box. Thin boxes would be too strong with the distance alone.
float filtered_box(float2 p, float2 bounds, float2 footprint) {
    float2 coverage = saturate((bounds - p) / footprint + 0.5)
        - saturate((-bounds - p) / footprint + 0.5);
    return coverage.x * coverage.y;
}
float box_coverage(float2 p, float2 half_size, float4 radii) {
    float distance = rounded_box_distance(p, half_size, radii);
    float edge = max(fwidth(distance), 1e-6);
    float2 footprint = max(fwidth(p), 1e-6);
    return min(saturate(0.5 - distance / edge), filtered_box(p, half_size, footprint));
}
// Shadow of a rounded box after Evan Wallace's "Fast Rounded Rectangle Shadows": exact in a
// row, and four rows within three standard deviations.
float2 erf_approx(float2 x) {
    float2 s = sign(x), a = abs(x);
    float2 r = 1.0 + (0.278393 + (0.230389 + 0.000972 * a + 0.078108 * a * a) * a) * a;
    r = r * r;
    return s - s / (r * r);
}
float shadow_row(float x, float y, float sigma, float2 half_size, float4 radii) {
    float2 radius = y > 0.0 ? radii.wz : radii.xy;
    float2 d = min(half_size.y - radius - abs(y), 0.0);
    float2 reach = half_size.x - radius + sqrt(max(0.0, radius * radius - d * d));
    float2 integral =
        0.5 + 0.5 * erf_approx((x + float2(reach.x, -reach.y)) * (0.70710678 / sigma));
    return integral.x - integral.y;
}
float shadow_coverage(float2 p, float2 half_size, float4 radii, float sigma) {
    float start = clamp(-3.0 * sigma, p.y - half_size.y, p.y + half_size.y);
    float end = clamp(3.0 * sigma, p.y - half_size.y, p.y + half_size.y);
    float step = (end - start) * 0.25;
    float offset = start + step * 0.5;
    float value = 0.0;
    for (int i = 0; i < 4; i++) {
        float weight = exp(-offset * offset / (2.0 * sigma * sigma)) / (2.50662827 * sigma);
        value += shadow_row(p.x, p.y - offset, sigma, half_size, radii) * weight * step;
        offset += step;
    }
    return saturate(value);
}
float4 premultiplied(float4 color, float coverage) {
    float alpha = color.a * coverage;
    return float4(color.rgb * alpha, alpha);
}

fragment float4 instance_fragment(Fragment in [[stage_in]],
                                  texture2d<float> mask [[texture(0)]],
                                  texture2d<float> color_glyphs [[texture(1)]]) {
    constexpr sampler linear_sampler(filter::linear, address::clamp_to_edge);
    if (in.kind == GLYPH) {
        return premultiplied(in.color, mask.sample(linear_sampler, in.local, level(0)).r);
    }
    if (in.kind == COLOR_GLYPH) {
        return color_glyphs.sample(linear_sampler, in.local, level(0)) * in.color.a;
    }
    if (in.kind == SHADOW && in.border > 0.0) {
        return premultiplied(in.color,
                             shadow_coverage(in.local, in.half_size, in.radii, in.border));
    }
    float outer = box_coverage(in.local, in.half_size, in.radii);
    float4 fill = premultiplied(in.color, outer);
    if (in.kind == SHADOW || in.border <= 0.0) return fill;
    float2 inner_size = max(in.half_size - in.border, 0.0);
    float inner = 0.0;
    if (all(inner_size > 0.0)) {
        float4 radii = min(max(in.radii - in.border, 0.0), min(inner_size.x, inner_size.y));
        inner = box_coverage(in.local, inner_size, radii);
    }
    // 0.2 draws the border over the fill.
    float4 border = premultiplied(in.border_color, max(outer - inner, 0.0));
    return border + fill * (1.0 - border.a);
}

struct VideoFragment {
    float4 position [[position]];
    float2 uv;
    float opacity [[flat]];
};
vertex VideoFragment video_vertex(uint vertex_index [[vertex_id]],
                                  constant Uniforms &frame [[buffer(0)]],
                                  constant Video &video [[buffer(1)]],
                                  constant Space *spaces [[buffer(2)]]) {
    VideoFragment out = {};
    if (video.space >= frame.spaces) return out;
    Space space = spaces[video.space];
    float2 corner = float2(vertex_index & 1, vertex_index >> 1);
    float fit = min(video.rect.z / video.size.x, video.rect.w / video.size.y);
    float2 size = video.size * fit;
    float2 low = video.rect.xy + (video.rect.zw - size) * 0.5;
    low = (space.offset + low * space.scale) * frame.scale;
    size *= space.scale * frame.scale;
    if (any(size <= 0.0)) return out;
    float2 point = clipped(low + corner * size, space, frame);
    out.position = clip_position(point, frame);
    out.uv = (point - low) / size;
    out.opacity = space.opacity;
    return out;
}
fragment float4 video_fragment(VideoFragment in [[stage_in]],
                               texture2d<float> luma [[texture(0)]],
                               texture2d<float> chroma [[texture(1)]]) {
    constexpr sampler linear_sampler(filter::linear, address::clamp_to_edge);
    // BT.709 in limited range.
    float y = (luma.sample(linear_sampler, in.uv, level(0)).r * 255.0 - 16.0) / 219.0;
    float2 c = (chroma.sample(linear_sampler, in.uv, level(0)).rg * 255.0 - 128.0) / 224.0;
    float3 color = saturate(float3(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y,
                                   y + 1.8556 * c.x));
    return float4(linear_from_srgb(color) * in.opacity, in.opacity);
}
