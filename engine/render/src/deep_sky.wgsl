const SMALLEST_GLOW_DP: f32 = 2.5;
const SMALLEST_SYMBOL_DP: f32 = 7.0;
const DOT_SPACING_DP: f32 = 4.0;
const DOT_RADIUS_DP: f32 = 0.65;
const OPEN_CLUSTER: f32 = 1.0;
const TAU: f32 = 6.2831853;

struct Instance {
    @location(0) direction: vec3<f32>,
    @location(1) major: vec3<f32>,
    @location(2) minor: vec3<f32>,
    @location(3) color_linear: vec3<f32>,
    @location(4) display_mag: f32,
    @location(5) shape: f32,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) clip: vec2<f32>,
    @location(1) from_centre: vec2<f32>,
    @location(2) @interpolate(flat) color_linear: vec3<f32>,
    @location(3) @interpolate(flat) radius_px: f32,
    @location(4) @interpolate(flat) shape: f32,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let centre = moved(instance.direction, vec3<f32>(0.0));
    let behind = (view.view_from_icrs * centre).z;
    let fade = clamp(view.deep_sky_limit_mag - instance.display_mag, 0.0, 1.0);
    if behind > 0.9 || fade <= 0.0 {
        out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    let is_symbol = instance.shape > 0.5;
    let px_per_rad = 0.5 * view.viewport_px.x * view.projection_scale.x / (1.0 - behind);
    let smallest_px = select(SMALLEST_GLOW_DP, SMALLEST_SYMBOL_DP, is_symbol) * view.pixels_per_dp;
    let half_px = max(
        vec2<f32>(length(instance.major), length(instance.minor)) * px_per_rad,
        vec2<f32>(smallest_px),
    );
    let margin_px = select(0.0, view.pixels_per_dp + 1.0, is_symbol);
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 2.0 - 1.0;
    out.from_centre = corner * (1.0 + margin_px / half_px);
    let reach_rad = out.from_centre * half_px / px_per_rad;
    let edge = centre + reach_rad.x * normalize(instance.major) + reach_rad.y * normalize(instance.minor);
    out.position = project(normalize(edge));
    out.clip = out.position.xy;
    out.color_linear = instance.color_linear * fade * view.deep_sky_alpha;
    out.radius_px = half_px.x;
    out.shape = instance.shape;
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let r = length(in.from_centre);
    var coverage = pow(max(1.0 - r * r, 0.0), 2.0);
    if in.shape > 0.5 {
        var half_line_px = 0.5 * view.pixels_per_dp;
        var from_line_px = abs(r - 1.0) * in.radius_px;
        if in.shape > OPEN_CLUSTER + 0.5 {
            let from_axis = min(abs(in.from_centre.x), abs(in.from_centre.y)) * in.radius_px;
            from_line_px = min(from_line_px, select(from_axis, in.radius_px, r > 1.0));
        } else {
            let around_px = TAU * in.radius_px;
            let dots = exp2(floor(log2(around_px / (DOT_SPACING_DP * view.pixels_per_dp))));
            let turn = atan2(in.from_centre.y, in.from_centre.x) / TAU + 0.5;
            let from_dot_px = (fract(turn * dots) - 0.5) * around_px / dots;
            from_line_px = length(vec2<f32>(from_line_px, from_dot_px));
            half_line_px = DOT_RADIUS_DP * view.pixels_per_dp;
        }
        coverage = clamp(0.5 + half_line_px - from_line_px, 0.0, 1.0);
    }
    return vec4<f32>(in.color_linear * coverage * haze(view_ray(in.clip)), 1.0);
}
