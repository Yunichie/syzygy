struct Glass {
    night: f32,
    encode_srgb: f32,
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
    var color = linear;
    if glass.night > 0.5 {
        color = vec3<f32>(dot(linear, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 0.0);
    }
    if glass.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return color;
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32) -> @builtin(position) vec4<f32> {
    let clip = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 4.0 - 1.0;
    return vec4<f32>(clip, 0.0, 1.0);
}

@fragment
fn fragment_main(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(shown(textureLoad(sky, vec2<i32>(position.xy), 0).rgb), 1.0);
}
