// Linear filtering must interpolate premultiplied texels. Filtering straight RGB first
// blends the colour of transparent texels into edges as dark fringes, so gather the
// bilinear footprint of the first level, premultiply each texel, then weight it.
// Where the footprint's alpha is uniform (opaque or empty areas, most of a typical
// image) the two orders agree, so one filtered sample replaces the colour gathers.
fn filter_premultiplied(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(image));
    let texel = uv * size - 0.5;
    let base = floor(texel);
    let f = texel - base;
    // Gathering at the footprint centre keeps the footprint consistent with `base`.
    let centre = (base + 1.0) / size;
    let a = textureGather(3, image, image_sampler, centre);
    if all(a == a.xxxx) {
        let sampled = textureSampleLevel(image, image_sampler, uv, 0.0);
        return vec4(sampled.rgb * a.x, a.x);
    }
    let r = textureGather(0, image, image_sampler, centre);
    let g = textureGather(1, image, image_sampler, centre);
    let b = textureGather(2, image, image_sampler, centre);
    // Gathered components are ordered (u0, v1), (u1, v1), (u1, v0), (u0, v0).
    let weights = vec4((1.0 - f.x) * f.y, f.x * f.y, f.x * (1.0 - f.y), (1.0 - f.x) * (1.0 - f.y));
    let coverage = weights * a;
    return vec4(dot(r, coverage), dot(g, coverage), dot(b, coverage), dot(a, weights));
}
