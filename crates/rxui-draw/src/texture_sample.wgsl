// `filter_premultiplied` of texture_gather.wgsl for shaders that cannot gather. Sampling
// the centre of a texel reads it alone, and still applies the sampler's address mode.
fn premultiplied(texel: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let color = textureSampleLevel(image, image_sampler, (texel + 0.5) / size, 0.0);
    return vec4(color.rgb * color.a, color.a);
}
fn filter_premultiplied(uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(image));
    let texel = uv * size - 0.5;
    let base = floor(texel);
    let f = texel - base;
    let top = mix(premultiplied(base, size), premultiplied(base + vec2(1.0, 0.0), size), f.x);
    let bottom = mix(premultiplied(base + vec2(0.0, 1.0), size),
                     premultiplied(base + vec2(1.0, 1.0), size), f.x);
    return mix(top, bottom, f.y);
}
