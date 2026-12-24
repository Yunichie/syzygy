
const BEND: f32 = 1.1;
const BAR_BLUR: f32 = 0.85;
const PANEL_BLUR: f32 = 1.9;
const TAPS: u32 = 8u;
const MARGIN_DP: f32 = 48.0;
const PANEL: f32 = 1.0;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) from_centre: vec2<f32>,
    @location(1) @interpolate(flat) half_size: vec2<f32>,
    @location(2) @interpolate(flat) radius: f32,
    @location(3) @interpolate(flat) edge: f32,
    @location(4) @interpolate(flat) alpha: f32,
    @location(5) @interpolate(flat) kind: f32,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, lens: Lens) -> Varyings {
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 2.0 - 1.0;
    let half_px = lens.rect_px.zw / 2.0;
    let from_centre_px = corner * (half_px + MARGIN_DP * glass.pixels_per_dp);
    let clip = (lens.rect_px.xy + half_px + from_centre_px) / glass.size_px * 2.0 - 1.0;
    var out: Varyings;
    out.position = vec4<f32>(clip.x, -clip.y, 0.0, 1.0);
    out.from_centre = from_centre_px / glass.pixels_per_dp;
    out.half_size = half_px / glass.pixels_per_dp;
    out.radius = min(lens.radius_px / glass.pixels_per_dp, min(out.half_size.x, out.half_size.y));
    out.edge = min(lens.edge_dp, out.radius);
    out.alpha = lens.alpha;
    out.kind = lens.kind;
    return out;
}

fn blurred(at_px: vec2<f32>, blur: f32) -> vec3<f32> {
    let at = at_px / glass.size_px;
    if blur <= 0.0 {
        return textureSampleLevel(sky, sky_sampler, at, 0.0).rgb;
    }
    let level = max(blur + log2(glass.pixels_per_dp / 2.4), 0.0);
    let reach = 0.8 * exp2(level) / glass.size_px;
    var sum = 2.0 * textureSampleLevel(sky, sky_sampler, at, level).rgb;
    for (var tap = 0u; tap < TAPS; tap++) {
        let turn = radians(360.0) * f32(tap) / f32(TAPS);
        sum += textureSampleLevel(sky, sky_sampler, at + reach * vec2<f32>(cos(turn), sin(turn)), level).rgb;
    }
    return sum / f32(TAPS + 2u);
}

fn srgb_to_linear(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = pow((encoded + 0.055) / 1.055, vec3<f32>(2.4));
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let corner = abs(in.from_centre) - in.half_size + in.radius;
    let outside = length(max(corner, vec2<f32>(0.0))) + min(max(corner.x, corner.y), 0.0) - in.radius;
    let is_body = in.kind < RING;
    let coverage = clamp(0.5 - outside * glass.pixels_per_dp, 0.0, 1.0) * in.alpha;
    var shadow = 0.0;
    if is_body {
        let left = 1.0 - 0.3 * in.alpha * exp(-max(outside, 0.0) / 12.0);
        shadow = 1.0 - pow(left, select(2.2, 1.0, glass.encode_srgb > 0.5));
    }
    if coverage <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, shadow);
    }

    var outward = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), corner.x > corner.y);
    if min(corner.x, corner.y) > 0.0 {
        outward = normalize(corner);
    }
    outward *= select(vec2<f32>(-1.0), vec2<f32>(1.0), in.from_centre >= vec2<f32>(0.0));

    var color = vec3<f32>(0.085, 0.082, 0.08);
    if !is_body || glass.solid < 0.5 {
        let rim = 1.0 - clamp(-outside / in.edge, 0.0, 1.0);
        let fall = 1.0 - pow(rim, 4.0);
        let height = in.edge * (pow(fall, 0.25) + 0.9);
        let slope = pow(rim, 3.0) * pow(max(fall, 1e-4), -0.75);
        let normal = normalize(vec3<f32>(outward * slope, 1.0));
        let blur = select(select(BAR_BLUR, PANEL_BLUR, in.kind == PANEL), 0.0, !is_body) * in.alpha;
        for (var channel = 0u; channel < 3u; channel++) {
            let ray = refract(vec3<f32>(0.0, 0.0, -1.0), normal, 1.0 / (1.47 + 0.035 * f32(channel)));
            let bend = -ray.xy / ray.z * height * BEND * in.alpha * glass.pixels_per_dp;
            color[channel] = blurred(in.position.xy + bend, blur)[channel];
        }
        color = linear_to_srgb(color);
        if is_body {
            color = mix(color, vec3<f32>(0.055, 0.053, 0.05), glass.shade) + 0.028;
        }
    }
    let facing = dot(outward, normalize(vec2<f32>(-0.5, -0.86)));
    let glint = 0.62 * pow(abs(facing), 2.5) + select(0.3, 0.1, is_body);
    color += glint * exp(outside / 1.1) + 0.07 * (0.5 * facing + 0.5) * exp(outside / 7.0);
    let lit = shown(srgb_to_linear(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0))));
    return vec4<f32>(lit * coverage, coverage + shadow * (1.0 - coverage));
}
