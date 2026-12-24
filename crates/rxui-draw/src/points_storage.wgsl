@group(0) @binding(0) var<storage, read> points: array<vec2<u32>>;
fn point_bits(i: u32) -> vec2<u32> { return points[i]; }
