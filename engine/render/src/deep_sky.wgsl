const SMALLEST_GLOW_DP: f32 = 2.5;
const SMALLEST_SYMBOL_DP: f32 = 7.0;
const DOT_SPACING_DP: f32 = 4.0;
const DOT_RADIUS_DP: f32 = 0.65;
const OPEN_CLUSTER: f32 = 1.0;
const TAU: f32 = 6.2831853;
const SMALLEST_SIZE_BITS: u32 = 0x30800000u;
const MAG: f32 = 32.767;
const REFRACTION_RAD: f32 = 0.012;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) clip: vec2<f32>,
    @location(1) from_centre: vec2<f32>,
    @location(2) @interpolate(flat) color_linear: vec3<f32>,
    @location(3) @interpolate(flat) radius_px: f32,
    @location(4) @interpolate(flat) shape: f32,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, pairs: Pairs) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let object = record(pairs, vertex_index);
    let direction = bitcast<vec3<f32>>(vec3<u32>(object.first, object.second.x));
    let turn_and_mag = unpack2x16snorm(object.third.y);
    let fade = clamp(view.deep_sky_limit_mag - turn_and_mag.y * MAG, 0.0, 1.0);
    let centre = moved(direction, vec3<f32>(0.0));
    let seen = view.view_from_icrs * centre;
    let shape = object.second.y >> 30u;
    let is_symbol = shape > 0u;
    let sizes = object.third.x;
    let long_rad = bitcast<f32>(((sizes & 0x7ffffu) << 9u) + SMALLEST_SIZE_BITS);
    let half_rad = long_rad * vec2<f32>(1.0, f32((sizes >> 19u) & 0x7ffu) / 2047.0);
    let px_per_rad = 0.5 * view.viewport_px.x * view.projection_scale.x / (1.0 - seen.z);
    let smallest_px = select(SMALLEST_GLOW_DP, SMALLEST_SYMBOL_DP, is_symbol) * view.pixels_per_dp;
    let half_px = max(half_rad * px_per_rad, vec2<f32>(smallest_px));
    let margin_px = select(0.0, view.pixels_per_dp + 1.0, is_symbol);
    let from_middle_px = abs(seen.xy) / (1.0 - seen.z) * view.projection_scale * 0.5 * view.viewport_px;
    let reach_px = half_px.x + margin_px + REFRACTION_RAD * px_per_rad;
    let across = length(direction.xy);
    let east = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(-direction.y, direction.x, 0.0) / across, across > 0.0);
    let north = cross(direction, east);
    let half_tan = turn_and_mag.x;
    let turn = vec2<f32>(1.0 - half_tan * half_tan, 2.0 * half_tan) / (1.0 + half_tan * half_tan);
    let major = turn.x * north + turn.y * east;
    let minor = turn.x * east - turn.y * north;
    let at = vertex_index % 3u + (sizes >> 31u);
    let square = vec2<f32>(f32(at & 1u), f32(at >> 1u)) * 2.0 - 1.0;
    let corner = select(object.corner, square, (sizes & (1u << 30u)) != 0u);
    out.from_centre = corner * (1.0 + margin_px / half_px);
    let reach_rad = out.from_centre * half_px / px_per_rad;
    let is_seen = seen.z <= 0.9 && fade > 0.0 && all(from_middle_px <= 0.5 * view.viewport_px + 1.5 * reach_px);
    let position = project(normalize(centre + reach_rad.x * major + reach_rad.y * minor));
    out.clip = position.xy;
    let root = color_of(object.second.y);
    out.color_linear = root * root * fade * view.deep_sky_alpha;
    out.radius_px = half_px.x;
    out.shape = f32(shape);
    out.position = select(out.position, position, is_seen);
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
