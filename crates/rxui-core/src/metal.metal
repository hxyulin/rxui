// The shaders of the Metal backend. `webgpu.wgsl` has the same maths; a test compares the pixels.
//
// A frame with round clips uses a second library, which has `ROUND_CLIPS`. So others pay nothing.
#include <metal_stdlib>
using namespace metal;

struct Uniforms {
    float2 size;       // Of the target, in physical pixels.
    float scale;       // Physical pixels per logical pixel.
    float texture;     // Side length of the glyph textures.
    uint spaces;
    uint colors;
    uint instances;    // That fit into their buffer.
    uint padding;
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
constant uint LINE = 5, ARC = 6, PATH = 7, SERIES = 8, GRADIENT = 9;
constant uint IMAGE = 10, TRIANGLE = 11, TEXTURED = 12;
// Numbers of an instance, and those that belong to the shape before it.
constant uint WORDS = 12, DATA = 11;
constant float GAP = 1e30;

float3 linear_from_srgb(float3 c) {
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}
// Straight linear color of a paint.
float4 paint_color(uint paint, constant Uniforms &frame, constant float4 *colors) {
    // A color that the table lacks is easy to see.
    float4 color = float4(1.0, 0.0, 1.0, 1.0);
    if (paint >> 31 != 0) {
        uint index = paint & 0xffffff;
        if (index < frame.colors) color = colors[index];
        color.a *= 1.0 - float(paint >> 24 & 127) / 127.0;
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

#ifdef ROUND_CLIPS
// The first clip of a space times 16, and their number. `Rounds::table` tells what is where.
uint round_list(uint space, constant float4 *rounds) {
    return uint(rounds[uint(rounds[0].x) + space / 4][space % 4]);
}
// The share of a pixel that the clips leave.
float round_cover(float2 point, uint list, constant float4 *rounds) {
    float cover = 1.0;
    for (uint i = list / 16; i < list / 16 + list % 16; i++) {
        float4 rect = rounds[1 + i * 2], radii = rounds[2 + i * 2];
        if (radii.x < 0.0) {
            if (radii.w > 0.0) {
                if (any(point < rect.xy) || any(point >= rect.zw)) return 0.0;
                uint2 xy = uint2(point - rect.xy);
                uint pixel = uint(radii.w) - 1 + xy.y * uint(rect.z - rect.x) + xy.x;
                uint pair = uint(rounds[uint(rounds[0].z) + pixel / 8][(pixel / 2) % 4]);
                cover *= float((pair >> (8 * (pixel % 2))) & 255) / 255.0;
                continue;
            }
            uint offset = uint(rounds[0].y);
            uint j = offset + uint(radii.y), end = offset + uint(radii.z);
            while (j < end) {
                uint count = uint(rounds[j++].x);
                float nearest = 0.25;
                bool inside = false;
                for (uint k = 0; k < count; ++k) {
                    float4 segment = rounds[j++];
                    float2 a = segment.xy, b = segment.zw;
                    float2 d = b - a, q = point - a;
                    float2 e = q - d * saturate(dot(q,d) / max(dot(d,d), 1e-12f));
                    nearest = min(nearest, dot(e,e));
                    if ((a.y <= point.y) != (b.y <= point.y) && a.x + q.y * d.x / d.y < point.x)
                        inside = !inside;
                }
                cover *= 0.5 + (inside ? sqrt(nearest) : -sqrt(nearest));
                if (cover == 0.0) return 0.0;
            }
            continue;
        }
        float2 p = point - (rect.xy + rect.zw) * 0.5;
        float2 side = p.x > 0.0 ? radii.yz : radii.xw;
        float radius = p.y > 0.0 ? side.y : side.x;
        float2 q = abs(p) - (rect.zw - rect.xy) * 0.5 + radius;
        if (q.x <= 0.0 || q.y <= 0.0) continue;
        float size = length(q);
        cover *= saturate(0.5 - (size - radius) * size / (q.x + q.y));
    }
    return cover;
}
#endif

struct Fragment {
    float4 position [[position]];
    // From the center of a box or arc, from the left top of another shape, or in a glyph
    // texture. That is in texels if `border` is 1, and then no filter is needed.
    float2 local;
    // For the shapes of a canvas, the pixels per unit, and the radius or the index.
    float2 half_size [[flat]];
    float4 radii [[flat]];
    float4 color [[flat]];
    float4 border_color;
    float border [[flat]];
    uint kind [[flat]];
#ifdef ROUND_CLIPS
    uint rounds [[flat]];
#endif
};

// The shapes of a canvas. Distances are in units of the canvas until they become a coverage.
float number(const device float *numbers, uint index, uint n) {
    return numbers[(index + 1 + n / DATA) * WORDS + n % DATA];
}
// Whether the points of a path or series are inside of the buffer.
bool is_complete(const device float *numbers, uint index, uint kind, float4 shape, uint size) {
    if (index + 2 > size) return false;
    float count = shape.x * 2.0;
    if (kind == SERIES) {
        float ring = number(numbers, index, 0);
        if (!(ring >= 1.0 && number(numbers, index, 1) >= 0.0
              && number(numbers, index, 2) <= ring && ring < 16777216.0)) return false;
        count = ring + float(DATA);
    }
    if (!(count >= 2.0 && count < 16777216.0)) return false;
    uint bounds = kind == PATH && shape.z > 0.0 ? 13 : 0;
    return (uint(count) + DATA - 1) / DATA + bounds <= size - index - 1;
}

vertex Fragment instance_vertex(uint vertex_index [[vertex_id]], uint index [[instance_id]],
                                constant Uniforms &frame [[buffer(0)]],
                                const device Instance *instances [[buffer(1)]],
                                constant Space *spaces [[buffer(2)]],
                                constant float4 *colors [[buffer(3)]]
#ifdef ROUND_CLIPS
                                , constant float4 *rounds [[buffer(4)]]
#endif
                                ) {
    Fragment out = {};
    const device Instance &instance = instances[index];
    uint kind = instance.space_kind >> 24;
    uint space_index = instance.space_kind & 0xffffff;
    if (kind == 0 || kind > TEXTURED || space_index >= frame.spaces) return out;
    Space space = spaces[space_index];
    float2 corner = float2(vertex_index & 1, vertex_index >> 1);
    float pixels = space.scale * frame.scale;
    float4 rect = instance.rect;
    float2 low = (space.offset + rect.xy * space.scale) * frame.scale;
    out.kind = kind;
#ifdef ROUND_CLIPS
    out.rounds = round_list(space_index, rounds);
#endif
    if (kind == TRIANGLE || kind == TEXTURED) {
        // The second triangle in the strip is degenerate. Clip after interpolation.
        uint third = uint(instance.shape.z) | (uint(instance.shape.w) << 16);
        uint paint = vertex_index >= 2 ? third : (vertex_index == 1 ? instance.border_color : instance.color);
        float2 p = vertex_index >= 2 ? instance.shape.xy : (vertex_index == 1 ? rect.zw : rect.xy);
        out.position = clip_position((space.offset + p * space.scale) * frame.scale, frame);
        if (kind == TEXTURED) {
            out.local = float2(paint & 65535, paint >> 16) / 65535.0;
            out.color.a = space.opacity;
        } else {
            float4 color = paint_color(paint, frame, colors);
            float alpha = color.a * space.opacity;
            out.border_color = float4(color.rgb * alpha, alpha);
        }
        out.radii = float4(floor(space.clip.xy * frame.scale + 1.0 / 256.0),
                           ceil(space.clip.zw * frame.scale - 1.0 / 256.0));
        return out;
    }
    out.color = paint_color(instance.color, frame, colors);
    out.color.a *= space.opacity;
    if (kind >= LINE && kind < GRADIENT) {
        float4 shape = instance.shape;
        const device float *numbers = (const device float *)instances;
        if (kind >= PATH && !is_complete(numbers, index, kind, shape, frame.instances)) return out;
        float2 half_size = rect.zw * 0.5 * pixels;
        if (any(half_size <= 0.0)) return out;
        // A series ends at its area.
        float2 extent = half_size + (kind == SERIES ? 0.0 : 1.0);
        float2 center = low + half_size;
        float2 point = clipped(center + (corner * 2.0 - 1.0) * extent, space, frame);
        out.position = clip_position(point, frame);
        out.local = (point - (kind == ARC ? center : low)) / pixels;
        out.half_size = float2(pixels, float(index));
        out.radii = shape;
        out.border = instance.border;
        if (kind == ARC) {
            out.half_size.y = (rect.z - abs(instance.border)) * 0.5;
            float2 end = shape.y >= 3.1415925 ? float2(-1.0, 0.0)
                                              : float2(cos(shape.y), sin(shape.y));
            out.radii = float4(cos(shape.x), sin(shape.x), end);
        }
        if (kind == PATH && instance.border > 0.0) {
            out.border_color = paint_color(instance.border_color, frame, colors);
            out.border_color.a *= space.opacity;
        }
        return out;
    }
    if (kind >= GLYPH && kind < GRADIENT) {
        float2 size = rect.zw * pixels;
        // An image with one texel per pixel belongs on whole pixels. Half a pixel goes down.
        // The small offset keeps all glyphs of a text on the same side.
        if (kind == GLYPH && all(abs(size - instance.shape.zw) < 1.0 / 64.0)) {
            low = floor(low + 0.5 - 1.0 / 128.0);
            size = instance.shape.zw;
            out.border = 1.0;
        }
        float2 point = clipped(low + corner * size, space, frame);
        out.position = clip_position(point, frame);
        out.local = instance.shape.xy + (point - low) / size * instance.shape.zw;
        if (out.border == 0.0) out.local /= frame.texture;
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
    if (kind == GRADIENT && instance.shape.y == -1.0) {
        out.radii = instance.shape;
        out.radii.x = min(out.radii.x, min(half_size.x, half_size.y));
    }
    out.border = instance.border;
    if (kind == GRADIENT || (kind == BOX && instance.border > 0.0)) {
        out.border_color = paint_color(instance.border_color, frame, colors);
        out.border_color.a *= space.opacity;
    }
    if (kind == IMAGE) {
        out.color = float4(as_type<float>(instance.color), as_type<float>(instance.border_color),
                           0.0, space.opacity);
        out.border_color = float4(rect.zw * pixels, 0.0, 0.0);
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
    float square = filtered_box(p, half_size, footprint);
    // Without radii, the distance would make some corners paler, and others after a move.
    return all(radii == 0.0) ? square : min(saturate(0.5 - distance / edge), square);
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

// Share of a pixel inside a line, from the distance to its middle. All in pixels.
float line_coverage(float distance, float width) {
    return saturate(0.5 + width * 0.5 - distance) - saturate(0.5 - width * 0.5 - distance);
}
float squared_distance(float2 p, float2 a, float2 b) {
    float2 d = b - a, q = p - a;
    float2 e = q - d * saturate(dot(q, d) / max(dot(d, d), 1e-12));
    return dot(e, e);
}
float segment_coverage(float2 p, float2 a, float2 b, float width, float pixels) {
    if (width >= 0.0) {
        return line_coverage(sqrt(squared_distance(p, a, b)) * pixels, width * pixels);
    }
    float size = length(b - a);
    float2 u = (b - a) / max(size, 1e-6), q = p - a;
    float along = dot(q, u);
    float inside = saturate((size - along) * pixels + 0.5) - saturate(-along * pixels + 0.5);
    return inside * line_coverage(abs(q.x * u.y - q.y * u.x) * pixels, -width * pixels);
}
// `turn` has the directions of the middle and, seen from there, of the end.
float arc_coverage(float2 p, float radius, float4 turn, float width, float pixels) {
    float2 q = float2(dot(p, turn.xy), abs(turn.x * p.y - turn.y * p.x));
    float2 end = turn.zw;
    // Negative before the end.
    float beyond = end.x * q.y - end.y * q.x;
    float ring = abs(length(p) - radius);
    if (width >= 0.0) {
        float distance = beyond <= 0.0 ? ring : length(q - end * radius);
        return line_coverage(distance * pixels, width * pixels);
    }
    float inside = beyond <= 0.0 ? 1.0 : 0.0;
    if (dot(end, q) > 0.0) inside = saturate(0.5 - beyond * pixels);
    return inside * line_coverage(ring * pixels, -width * pixels);
}
// The cover of the fill and of the line.
float2 path_coverage(float2 p, const device float *numbers, uint index, uint count, bool closed,
                     float width, float pixels) {
    float nearest = 1e30;
    // Each edge separates inside and outside, so no edge shows in the middle of a shape.
    bool is_inside = false;
    uint last = count - 1;
    float2 a = float2(number(numbers, index, last * 2), number(numbers, index, last * 2 + 1));
    for (uint i = 0; i < count; i++) {
        float2 b = float2(number(numbers, index, i * 2), number(numbers, index, i * 2 + 1));
        if (i > 0 || closed) {
            nearest = min(nearest, squared_distance(p, a, b));
            if ((a.y <= p.y) != (b.y <= p.y)
                && a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y) < p.x) {
                is_inside = !is_inside;
            }
        }
        a = b;
    }
    float distance = sqrt(nearest) * pixels;
    float inside = is_inside ? distance : -distance;
    return float2(closed ? saturate(0.5 + inside) : 0.0, line_coverage(distance, width * pixels));
}
// `scale` has the start of the line, the step, the value at the top and the height of 1.
float3 series_point(const device float *numbers, uint index, uint i, float4 scale) {
    uint size = uint(number(numbers, index, 0)), start = uint(number(numbers, index, 1));
    float value = number(numbers, index, DATA + (start + i) % size);
    float y = clamp((scale.z - value) * scale.w, -1e4, 1e4);
    return float3(scale.x + (number(numbers, index, 3) + float(i)) * scale.y, y, value);
}
float series_coverage(float2 p, const device float *numbers, uint index, float4 scale,
                      float width, float pixels) {
    float last = max(number(numbers, index, 2) - 1.0, 0.0);
    float reach = width * 0.5 + 0.5 / pixels;
    float lead = number(numbers, index, 3);
    float first = clamp(floor((p.x - reach - scale.x) / scale.y) - lead, 0.0, last);
    float end = clamp(ceil((p.x + reach - scale.x) / scale.y) - lead, 0.0, last);
    float nearest = 1e30;
    float3 a = series_point(numbers, index, uint(first), scale);
    for (uint i = uint(first) + 1; i <= uint(end); i++) {
        float3 b = series_point(numbers, index, i, scale);
        if (a.z < GAP && b.z < GAP) nearest = min(nearest, squared_distance(p, a.xy, b.xy));
        a = b;
    }
    return line_coverage(sqrt(nearest) * pixels, width * pixels);
}
float4 canvas_color(Fragment in, const device float *numbers) {
    float pixels = in.half_size.x;
    uint index = uint(in.half_size.y);
    if (in.kind == LINE) {
        return premultiplied(in.color, segment_coverage(in.local, in.radii.xy, in.radii.zw,
                                                        in.border, pixels));
    }
    if (in.kind == ARC) {
        return premultiplied(in.color, arc_coverage(in.local, in.half_size.y, in.radii,
                                                    in.border, pixels));
    }
    if (in.kind == SERIES) {
        return premultiplied(in.color, series_coverage(in.local, numbers, index, in.radii,
                                                       in.border, pixels));
    }
    // The grid allows half a logical unit for the AA fringe.
    if (in.radii.z > 0.0 && pixels >= 1.0 && in.radii.x <= 256.0) {
        uint count = uint(in.radii.x), base = index + 1 + (2 * count + DATA - 1) / DATA;
        uint2 cell = uint2(clamp(in.local * in.radii.zw, 0.0, 7.0));
        uint tile = cell.y * 8 + cell.x;
        uint at = (base + tile / 5) * WORDS + (tile % 5) * 2;
        uint mask = uint(numbers[at]) | (uint(numbers[at + 1]) << 16);
        uint group = count <= 128 ? 4 : 8;
        float nearest = 1e30;
        while (mask) {
            uint i = ctz(mask) * group;
            mask &= mask - 1;
            if (i >= count) break;
            uint prev = i ? i - 1 : (in.radii.y > 0.0 ? count - 1 : 0);
            float2 a = float2(number(numbers, index, prev * 2), number(numbers, index, prev * 2 + 1));
            // Issue the four independent point loads together. Repeating the
            // last endpoint of a short group leaves minimum distance unchanged.
            for (uint j = i; j < i + group; j += 4) {
                #pragma unroll
                for (uint lane = 0; lane < 4; ++lane) {
                    uint n = min(j + lane, count - 1) * 2;
                    float2 b = float2(number(numbers, index, n), number(numbers, index, n + 1));
                    nearest = min(nearest, squared_distance(in.local, a, b));
                    a = b;
                }
            }
        }
        return premultiplied(in.border_color, line_coverage(sqrt(nearest) * pixels, in.border * pixels));
    }
    float2 cover = path_coverage(in.local, numbers, index, uint(in.radii.x), in.radii.y > 0.0,
                                 in.border, pixels);
    float4 line = premultiplied(in.border_color, cover.y);
    return line + premultiplied(in.color, cover.x) * (1.0 - line.a);
}

// The middle of an image, whose shares are in `color`. `border_color` has the size in pixels.
float4 image_color(Fragment in, texture2d<float> image) {
    constexpr sampler smooth(filter::linear, mip_filter::linear, address::clamp_to_edge);
    float2 size = float2(image.get_width(), image.get_height());
    float2 shown = size * in.color.xy;
    float2 per_pixel = shown / in.border_color.xy;
    float at = log2(max(per_pixel.x, per_pixel.y));
    float2 texel = in.local / in.half_size * 0.5 * shown + size * 0.5;
    // With one texel per pixel, a small error of the place would mix two texels.
    if (at <= 1.0 / 256.0) {
        float2 center = floor(texel) + 0.5;
        texel = select(texel, center, abs(texel - center) < 1.0 / 64.0);
    }
    return image.sample(smooth, texel / size, level(max(at, 0.0))) * in.color.a;
}

float4 instance_color(Fragment in, const device float *numbers, texture2d<float> mask,
                      texture2d<float> color_glyphs) {
    if (in.kind == TRIANGLE || in.kind == TEXTURED) {
        float2 p = in.position.xy;
        if (any(p < in.radii.xy) || any(p >= in.radii.zw)) return float4(0);
        if (in.kind == TEXTURED) {
            constexpr sampler smooth(filter::linear, address::clamp_to_edge);
            return color_glyphs.sample(smooth, in.local, level(0.0)) * in.color.a;
        }
        return in.border_color;
    }
    if (in.kind >= LINE && in.kind < GRADIENT) return canvas_color(in, numbers);
    constexpr sampler linear_sampler(filter::linear, address::clamp_to_edge);
    if (in.kind == GLYPH) {
        // Each pixel is in the middle of a texel, so a filter could only add an error.
        if (in.border == 1.0) return premultiplied(in.color, mask.read(uint2(in.local)).r);
        return premultiplied(in.color, mask.sample(linear_sampler, in.local, level(0)).r);
    }
    if (in.kind == COLOR_GLYPH) {
        return color_glyphs.sample(linear_sampler, in.local, level(0)) * in.color.a;
    }
    if (in.kind == SHADOW && in.border > 0.0) {
        return premultiplied(in.color,
                             shadow_coverage(in.local, in.half_size, in.radii, in.border));
    }
    if (in.kind == IMAGE) return image_color(in, color_glyphs) * box_coverage(in.local, in.half_size, in.radii);
    bool band = in.kind == GRADIENT && in.radii.y == -1.0;
    float outer = box_coverage(in.local, in.half_size, band ? in.radii.xxxx : in.radii);
    if (in.kind == GRADIENT) {
        float2 part = saturate(in.local / in.half_size * 0.5 + 0.5);
        float t = in.border < 0.0 ? saturate(length(in.local / in.half_size)) :
                  (in.border > 0.0 ? part.x : part.y);
        if (band) {
            if (t < in.radii.z || (t >= in.radii.w && in.radii.w < 1.0)) return float4(0);
            t = (t - in.radii.z) / (in.radii.w - in.radii.z);
        }
        return mix(premultiplied(in.color, 1.0), premultiplied(in.border_color, 1.0), t) * outer;
    }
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
fragment float4 instance_fragment(Fragment in [[stage_in]],
                                  const device float *numbers [[buffer(0)]],
#ifdef ROUND_CLIPS
                                  constant float4 *rounds [[buffer(1)]],
#endif
                                  texture2d<float> mask [[texture(0)]],
                                  texture2d<float> color_glyphs [[texture(1)]]) {
    float4 color = instance_color(in, numbers, mask, color_glyphs);
#ifdef ROUND_CLIPS
    color *= round_cover(in.position.xy, in.rounds, rounds);
#endif
    return color;
}

struct VideoFragment {
    float4 position [[position]];
    float2 uv;
    float opacity [[flat]];
#ifdef ROUND_CLIPS
    uint rounds [[flat]];
#endif
};
vertex VideoFragment video_vertex(uint vertex_index [[vertex_id]],
                                  constant Uniforms &frame [[buffer(0)]],
                                  constant Video &video [[buffer(1)]],
                                  constant Space *spaces [[buffer(2)]]
#ifdef ROUND_CLIPS
                                  , constant float4 *rounds [[buffer(4)]]
#endif
                                  ) {
    VideoFragment out = {};
    if (video.space >= frame.spaces) return out;
#ifdef ROUND_CLIPS
    out.rounds = round_list(video.space, rounds);
#endif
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
#ifdef ROUND_CLIPS
                               constant float4 *rounds [[buffer(1)]],
#endif
                               texture2d<float> luma [[texture(0)]],
                               texture2d<float> chroma [[texture(1)]]) {
    constexpr sampler linear_sampler(filter::linear, address::clamp_to_edge);
    // BT.709 in limited range.
    float y = (luma.sample(linear_sampler, in.uv, level(0)).r * 255.0 - 16.0) / 219.0;
    float2 c = (chroma.sample(linear_sampler, in.uv, level(0)).rg * 255.0 - 128.0) / 224.0;
    float3 color = saturate(float3(y + 1.5748 * c.y, y - 0.1873 * c.x - 0.4681 * c.y,
                                   y + 1.8556 * c.x));
    float cover = in.opacity;
#ifdef ROUND_CLIPS
    cover *= round_cover(in.position.xy, in.rounds, rounds);
#endif
    return float4(linear_from_srgb(color) * cover, cover);
}
