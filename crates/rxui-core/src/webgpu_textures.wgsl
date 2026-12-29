
// Rows of 512 texels. A space has two and a color has one, as `TABLE_WIDTH` says.
@group(0) @binding(1) var spaces: texture_2d<f32>;
@group(0) @binding(2) var colors: texture_2d<f32>;

fn space_at(index: u32) -> Space {
    let at = vec2u(index % 256u * 2u, index / 256u);
    let first = textureLoad(spaces, at, 0);
    return Space(first.xy, first.z, first.w, textureLoad(spaces, at + vec2u(1u, 0u), 0));
}
fn color_at(index: u32) -> vec4f {
    return textureLoad(colors, vec2u(index % 512u, index / 512u), 0);
}

// Rows of 512 instances with three texels each, as `NUMBERS_WIDTH` says.
@group(0) @binding(4) var numbers: texture_2d<f32>;
fn number_at(index: u32) -> f32 {
    let texel = index / 4u;
    return textureLoad(numbers, vec2u(texel % 1536u, texel / 1536u), 0)[index % 4u];
}

// WebGL2 lacks findLSB. For a nonzero mask the isolated lowest bit is a
// power of two, exactly representable even at bit 31. Read its f32 exponent.
fn first_group(mask: u32) -> u32 {
    let low = mask & (0u - mask);
    return (bitcast<u32>(f32(low)) >> 23u) - 127u;
}
