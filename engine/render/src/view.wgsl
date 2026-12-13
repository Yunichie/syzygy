struct View {
    viewport_px: vec2<f32>,
    pixels_per_dp: f32,
    encode_srgb: f32,
    projection_scale: vec2<f32>,
    world_to_view: mat3x3<f32>,
    zenith_view: vec3<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

fn linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}
