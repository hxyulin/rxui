
// Follows `webgpu.wgsl` in a second module, which only frames with round clips use.
// Rows of 512 texels, as `TABLE_WIDTH` says. `Rounds::table` tells what is where.
@group(2) @binding(0) var rounds: texture_2d<f32>;

fn round_at(index: u32) -> vec4f {
    return textureLoad(rounds, vec2u(index % 512u, index / 512u), 0);
}
// The first clip of a space times 16, and their number.
fn round_list(space: u32) -> u32 {
    if space >= frame.spaces { return 0u; }
    return u32(round_at(u32(round_at(0u).x) + space / 4u)[space % 4u]);
}
// The share of a pixel that the clips leave.
fn round_cover(point: vec2f, list: u32) -> f32 {
    var cover = 1.0;
    for (var i = list / 16u; i < list / 16u + list % 16u; i += 1u) {
        let rect = round_at(1u + i * 2u);
        let radii = round_at(2u + i * 2u);
        if radii.x < 0.0 {
            if radii.w > 0.0 {
                if any(point < rect.xy) || any(point >= rect.zw) { return 0.0; }
                let xy = vec2u(point - rect.xy);
                let pixel = u32(radii.w) - 1u + xy.y * u32(rect.z - rect.x) + xy.x;
                let pair = u32(round_at(u32(round_at(0u).z) + pixel / 8u)[(pixel / 2u) % 4u]);
                cover *= f32((pair >> (8u * (pixel % 2u))) & 255u) / 255.0;
                continue;
            }
            let offset = u32(round_at(0u).y);
            var j = offset + u32(radii.y);
            let end = offset + u32(radii.z);
            while j < end {
                let count = u32(round_at(j).x);
                j += 1u;
                var nearest = 0.25;
                var inside = false;
                for (var k = 0u; k < count; k += 1u) {
                    let segment = round_at(j);
                    j += 1u;
                    let a = segment.xy;
                    let b = segment.zw;
                    nearest = min(nearest, squared_distance(point, a, b));
                    if (a.y <= point.y) != (b.y <= point.y)
                        && a.x + (point.y - a.y) * (b.x - a.x) / (b.y - a.y) < point.x {
                        inside = !inside;
                    }
                }
                cover *= 0.5 + select(-sqrt(nearest), sqrt(nearest), inside);
                if cover == 0.0 { return 0.0; }
            }
            continue;
        }
        let p = point - (rect.xy + rect.zw) * 0.5;
        let side = select(radii.xw, radii.yz, p.x > 0.0);
        let radius = select(side.x, side.y, p.y > 0.0);
        let q = abs(p) - (rect.zw - rect.xy) * 0.5 + radius;
        if q.x <= 0.0 || q.y <= 0.0 { continue; }
        let size = length(q);
        cover *= saturate(0.5 - (size - radius) * size / (q.x + q.y));
    }
    return cover;
}

// The kind has the list above its lowest 8 bits.
@vertex fn round_vertex(@builtin(vertex_index) vertex_index: u32,
    @builtin(instance_index) index: u32,
    @location(0) rect: vec4f, @location(1) shape: vec4f, @location(2) paints: vec2u,
    @location(3) border: f32, @location(4) space_kind: u32) -> Fragment {
    var out = instance_corner(vertex_index, index, rect, shape, paints, border, space_kind);
    out.kind |= round_list(space_kind & 0xffffffu) << 8u;
    return out;
}
@fragment fn round_fragment(in: Fragment) -> @location(0) vec4f {
    var own = in;
    own.kind = in.kind & 255u;
    return instance_color(own) * round_cover(in.position.xy, in.kind >> 8u);
}

struct RoundVideo {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) opacity: f32,
    @location(2) @interpolate(flat) list: u32,
};
@vertex fn round_video_vertex(@builtin(vertex_index) vertex_index: u32,
    @location(0) rect: vec4f, @location(1) picture: vec2f,
    @location(2) space_index: u32) -> RoundVideo {
    let out = video_corner(vertex_index, rect, picture, space_index);
    return RoundVideo(out.position, out.uv, out.opacity, round_list(space_index));
}
@fragment fn round_video_fragment(in: RoundVideo) -> @location(0) vec4f {
    return video_color(in.uv, in.opacity) * round_cover(in.position.xy, in.list);
}
