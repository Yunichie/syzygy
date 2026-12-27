struct Glass {
    size_px: vec2<f32>,
    sky_px: vec2<f32>,
    pixels_per_dp: f32,
    shade: f32,
    solid: f32,
    night: f32,
    encode_srgb: f32,
}

const RING: f32 = 2.0;

struct Lens {
    @location(0) rect_px: vec4<f32>,
    @location(1) radius_px: f32,
    @location(2) edge_dp: f32,
    @location(3) alpha: f32,
    @location(4) kind: f32,
    @location(5) level: f32,
    @location(6) reach_px: f32,
    @location(7) lift_px: f32,
}

@group(0) @binding(0) var<uniform> glass: Glass;
@group(1) @binding(0) var sky: texture_2d<f32>;
@group(1) @binding(1) var sky_sampler: sampler;

fn linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn shown(linear: vec3<f32>) -> vec3<f32> {
    let red = vec3<f32>(dot(linear, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 0.0);
    var color = mix(linear, red, glass.night);
    if glass.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return color;
}
