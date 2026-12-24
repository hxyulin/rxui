@group(0) @binding(1) var stops: texture_2d<f32>;
fn stop_texel(i: u32) -> vec4<f32> {
    let width=textureDimensions(stops).x;
    return textureLoad(stops,vec2(i%width,i/width),0);
}
fn gradient_stop(i: u32) -> GradientStop {
    return GradientStop(stop_texel(2u*i),stop_texel(2u*i+1u));
}
