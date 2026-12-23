@group(1) @binding(0) var map: texture_2d<f32>;
@group(1) @binding(1) var map_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) clip: vec2<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32) -> Varyings {
    var out: Varyings;
    out.clip = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 4.0 - 1.0;
    out.position = vec4<f32>(out.clip, 0.0, 1.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let ray = view_ray(in.clip);
    let icrs = ray * view.view_from_icrs;
    let at = vec2<f32>(
        atan2(icrs.y, icrs.x) / radians(360.0) + 0.5,
        0.5 - asin(clamp(icrs.z, -1.0, 1.0)) / radians(180.0),
    );
    let sin_altitude = abs(dot(ray, view.zenith_view));
    let airmass = 1.0 / (sin_altitude + 0.025 * exp(-11.0 * sin_altitude));
    let strength = view.milky_way_alpha * exp(-0.2303 * view.atmosphere * (airmass - 1.0));
    var color = textureSampleLevel(map, map_sampler, at, 0.0).rgb * strength;
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return vec4<f32>(color, 1.0);
}
