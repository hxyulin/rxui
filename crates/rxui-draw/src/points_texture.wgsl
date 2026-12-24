@group(0) @binding(0) var points: texture_2d<u32>;
fn point_bits(i: u32) -> vec2<u32> {
    let width=textureDimensions(points).x;
    return textureLoad(points,vec2(i%width,i/width),0).xy;
}
