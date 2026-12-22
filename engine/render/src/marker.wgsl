const STROKE_DP: f32 = 1.5;

struct Instance {
    @location(0) direction: vec3<f32>,
    @location(1) radius_dp: f32,
    @location(2) color_linear: vec3<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) from_centre_px: vec2<f32>,
    @location(1) @interpolate(flat) radius_px: f32,
    @location(2) @interpolate(flat) color_linear: vec3<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 2.0 - 1.0;
    out.radius_px = instance.radius_dp * view.pixels_per_dp;
    let reach_px = out.radius_px + 0.5 * STROKE_DP * view.pixels_per_dp + 1.0;
    out.from_centre_px = corner * reach_px;
    let offset = out.from_centre_px * 2.0 / view.viewport_px;
    out.position = project(instance.direction) + vec4<f32>(offset, 0.0, 0.0);
    out.color_linear = instance.color_linear;
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let from_stroke_px = abs(length(in.from_centre_px) - in.radius_px) - 0.5 * STROKE_DP * view.pixels_per_dp;
    let alpha = clamp(0.5 - from_stroke_px, 0.0, 1.0);
    var color = in.color_linear * alpha;
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return vec4<f32>(color, alpha);
}
