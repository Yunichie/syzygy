struct View {
    viewport_px: vec2<f32>,
    pixels_per_dp: f32,
    encode_srgb: f32,
    projection_scale: vec2<f32>,
    world_to_view: mat3x3<f32>,
    zenith_view: vec3<f32>,
    star_motion: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;

fn linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn project(world_direction: vec3<f32>) -> vec4<f32> {
    let direction = view.world_to_view * world_direction;
    if direction.z > 0.99 {
        return vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return vec4<f32>(direction.xy / (1.0 - direction.z) * view.projection_scale, 0.0, 1.0);
}
