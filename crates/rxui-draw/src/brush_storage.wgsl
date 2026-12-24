@group(0) @binding(1) var<storage, read> stops: array<GradientStop>;
fn gradient_stop(i: u32) -> GradientStop { return stops[i]; }
