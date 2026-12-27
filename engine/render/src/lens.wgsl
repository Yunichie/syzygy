
const BEND: f32 = 1.1;
const MARGIN_DP: f32 = 1.0;
const DIAGONAL: f32 = 0.70710678;
const REFRACTION: vec3<f32> = vec3<f32>(1.0 / 1.47, 1.0 / 1.505, 1.0 / 1.54);
const UNSEEN_SPREAD_PX: f32 = 0.03;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) from_centre: vec2<f32>,
    @location(1) @interpolate(flat) half_size: vec2<f32>,
    @location(2) @interpolate(flat) radius: f32,
    @location(3) @interpolate(flat) edge: f32,
    @location(4) @interpolate(flat) alpha: f32,
    @location(5) @interpolate(flat) is_ring: f32,
    @location(6) @interpolate(flat) level: f32,
    @location(7) @interpolate(flat) lift_px: f32,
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
    out.is_ring = select(0.0, 1.0, lens.kind == RING);
    out.level = lens.level;
    out.lift_px = lens.lift_px;
    return out;
}

fn blurred(at: vec2<f32>, level: f32) -> vec3<f32> {
    let along = 0.8 * exp2(level) / glass.sky_px;
    let across = DIAGONAL * along;
    let sum = 2.0 * textureSampleLevel(sky, sky_sampler, at, level).rgb
        + textureSampleLevel(sky, sky_sampler, at + vec2<f32>(along.x, 0.0), level).rgb
        + textureSampleLevel(sky, sky_sampler, at - vec2<f32>(along.x, 0.0), level).rgb
        + textureSampleLevel(sky, sky_sampler, at + vec2<f32>(0.0, along.y), level).rgb
        + textureSampleLevel(sky, sky_sampler, at - vec2<f32>(0.0, along.y), level).rgb
        + textureSampleLevel(sky, sky_sampler, at + across, level).rgb
        + textureSampleLevel(sky, sky_sampler, at - across, level).rgb
        + textureSampleLevel(sky, sky_sampler, at + vec2<f32>(across.x, -across.y), level).rgb
        + textureSampleLevel(sky, sky_sampler, at - vec2<f32>(across.x, -across.y), level).rgb;
    return sum / 10.0;
}

fn srgb_to_linear(encoded: vec3<f32>) -> vec3<f32> {
    let low = encoded / 12.92;
    let high = (((-0.116803786 * encoded + 0.526531049) * encoded + 0.560362796) * encoded + 0.0284055687) * encoded
        + 0.00104624199;
    return select(high, low, encoded <= vec3<f32>(0.04045));
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let corner = abs(in.from_centre) - in.half_size + in.radius;
    let beyond = max(corner, vec2<f32>(0.0));
    let from_corner = length(beyond);
    let outside = from_corner + min(max(corner.x, corner.y), 0.0) - in.radius;
    let coverage = clamp(0.5 - outside * glass.pixels_per_dp, 0.0, 1.0) * in.alpha;
    if coverage <= 0.0 {
        return vec4<f32>(0.0);
    }

    var outward = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), corner.x > corner.y);
    if from_corner > 0.0 {
        outward = beyond / from_corner;
    }
    outward *= select(vec2<f32>(-1.0), vec2<f32>(1.0), in.from_centre >= vec2<f32>(0.0));

    let is_ring = in.is_ring > 0.5;
    var color = vec3<f32>(0.085, 0.082, 0.08);
    if is_ring || glass.solid < 0.5 {
        let rim = clamp(1.0 + outside / in.edge, 0.0, 1.0);
        let rim_squared = rim * rim;
        let fall_root = sqrt(max(1.0 - rim_squared * rim_squared, 1e-4));
        let fall_quarter = sqrt(fall_root);
        let height_px = in.edge * (fall_quarter + 0.9) * BEND * in.alpha * glass.pixels_per_dp;
        let slope = rim_squared * rim / (fall_root * fall_quarter);
        let cosine = inverseSqrt(1.0 + slope * slope);
        let sine = slope * cosine;
        let along_normal = REFRACTION * cosine - sqrt(1.0 - REFRACTION * REFRACTION * sine * sine);
        let bend_px = height_px * sine * along_normal / (REFRACTION - along_normal * cosine);
        let sky_at_px = in.position.xy - vec2<f32>(0.0, in.lift_px);
        let red_at = (sky_at_px + bend_px.r * outward) / glass.sky_px;
        let green_at = (sky_at_px + bend_px.g * outward) / glass.sky_px;
        let blue_at = (sky_at_px + bend_px.b * outward) / glass.sky_px;
        if is_ring {
            color = linear_to_srgb(vec3<f32>(
                textureSampleLevel(sky, sky_sampler, red_at, 0.0).r,
                textureSampleLevel(sky, sky_sampler, green_at, 0.0).g,
                textureSampleLevel(sky, sky_sampler, blue_at, 0.0).b,
            ));
        } else {
            color = blurred(green_at, in.level);
            if bend_px.r - bend_px.b > UNSEEN_SPREAD_PX {
                color.r = blurred(red_at, in.level).r;
                color.b = blurred(blue_at, in.level).b;
            }
            color = mix(color, vec3<f32>(0.055, 0.053, 0.05), glass.shade) + 0.028;
        }
    }
    let facing = dot(outward, normalize(vec2<f32>(-0.5, -0.86)));
    let glint = 0.62 * facing * facing * sqrt(abs(facing)) + select(0.1, 0.3, is_ring);
    color += glint * exp(outside / 1.1) + 0.07 * (0.5 * facing + 0.5) * exp(outside / 7.0);
    let lit = shown(srgb_to_linear(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0))));
    return vec4<f32>(lit * coverage, coverage);
}
