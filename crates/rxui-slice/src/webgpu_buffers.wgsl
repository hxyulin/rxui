
@group(0) @binding(1) var<storage, read> spaces: array<Space>;
@group(0) @binding(2) var<storage, read> colors: array<vec4f>;

fn space_at(index: u32) -> Space { return spaces[index]; }
fn color_at(index: u32) -> vec4f { return colors[index]; }
