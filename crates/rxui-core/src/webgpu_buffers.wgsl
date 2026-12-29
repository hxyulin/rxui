
@group(0) @binding(1) var<storage, read> spaces: array<Space>;
@group(0) @binding(2) var<storage, read> colors: array<vec4f>;

fn space_at(index: u32) -> Space { return spaces[index]; }
fn color_at(index: u32) -> vec4f { return colors[index]; }

@group(0) @binding(4) var<storage, read> numbers: array<f32>;
fn number_at(index: u32) -> f32 { return numbers[index]; }

fn first_group(mask: u32) -> u32 { return firstTrailingBit(mask); }
