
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

// The instances are only a vertex buffer here, so paths and series are not drawn.
const HAS_NUMBERS = false;
fn number_at(index: u32) -> f32 { return 0.0; }
