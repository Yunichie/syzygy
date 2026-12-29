
const BEND: f32 = 1.1;
const MARGIN_DP: f32 = 1.0;
const DIAGONAL: f32 = 0.70710678;
const REFRACTION: vec3<f32> = vec3<f32>(1.0 / 1.47, 1.0 / 1.505, 1.0 / 1.54);
const UNSEEN_SPREAD_PX: f32 = 0.03;
const EDGE_REACH_DP: f32 = 32.0;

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

fn sky_at(at: vec2<f32>, level: f32) -> vec3<f32> {
    return textureSampleLevel(sky, sky_sampler, at, level).rgb;
}

fn blurred(at: vec2<f32>, level: f32, spread_px: f32) -> vec3<f32> {
    let middle = sky_at(at, level);
    if spread_px <= 0.0 {
        return middle;
    }
    let along = spread_px / glass.sky_px;
    let across = DIAGONAL * along;
    let softer = fract(level);
    let sharp = level - softer;
    let beside_level = sharp + 2.0 * softer / (1.0 + softer);
    let beside = sky_at(at + vec2<f32>(along.x, 0.0), beside_level)
        + sky_at(at - vec2<f32>(along.x, 0.0), beside_level)
        + sky_at(at + vec2<f32>(0.0, along.y), beside_level)
        + sky_at(at - vec2<f32>(0.0, along.y), beside_level);
    let diagonal = sky_at(at + across, sharp)
        + sky_at(at - across, sharp)
        + sky_at(at + vec2<f32>(across.x, -across.y), sharp)
        + sky_at(at - vec2<f32>(across.x, -across.y), sharp);
    return (2.0 * middle + (1.0 + softer) * beside + (1.0 - softer) * diagonal) / 10.0;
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
    let is_ring = in.is_ring > 0.5;
    let is_flat = outside < -EDGE_REACH_DP;
    if coverage <= 0.0 || (is_ring && is_flat) {
        discard;
    }

    var bend_px = vec3<f32>(0.0);
    var outward = vec2<f32>(0.0);
    var glow = 0.0;
    if !is_flat {
        outward = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), corner.x > corner.y);
        if from_corner > 0.0 {
            outward = beyond / from_corner;
        }
        outward *= select(vec2<f32>(-1.0), vec2<f32>(1.0), in.from_centre >= vec2<f32>(0.0));
        let rim = clamp(1.0 + outside / in.edge, 0.0, 1.0);
        let rim_squared = rim * rim;
        let fall_root = sqrt(max(1.0 - rim_squared * rim_squared, 1e-4));
        let fall_quarter = sqrt(fall_root);
        let height_px = in.edge * (fall_quarter + 0.9) * BEND * in.alpha * glass.pixels_per_dp;
        let slope = rim_squared * rim / (fall_root * fall_quarter);
        let cosine = inverseSqrt(1.0 + slope * slope);
        let sine = slope * cosine;
        let along_normal = REFRACTION * cosine - sqrt(1.0 - REFRACTION * REFRACTION * sine * sine);
        bend_px = height_px * sine * along_normal / (REFRACTION - along_normal * cosine);
        let facing = dot(outward, normalize(vec2<f32>(-0.5, -0.86)));
        let glint = 0.62 * facing * facing * sqrt(abs(facing)) + select(0.1, 0.3, is_ring);
        glow = glint * exp(outside / 1.1) + 0.07 * (0.5 * facing + 0.5) * exp(outside / 7.0);
    }

    var color = vec3<f32>(0.085, 0.082, 0.08);
    if is_ring || glass.solid < 0.5 {
        let spread_px = select(0.8 * exp2(in.level), 0.0, is_ring);
        let sky_at_px = in.position.xy - vec2<f32>(0.0, in.lift_px);
        color = blurred((sky_at_px + bend_px.g * outward) / glass.sky_px, in.level, spread_px);
        if is_ring || bend_px.r - bend_px.b > UNSEEN_SPREAD_PX {
            let red_at = (sky_at_px + bend_px.r * outward) / glass.sky_px;
            let blue_at = (sky_at_px + bend_px.b * outward) / glass.sky_px;
            for (var i = 0; i < 2; i++) {
                let read = blurred(select(red_at, blue_at, i == 1), in.level, spread_px);
                if i == 0 {
                    color.r = read.r;
                } else {
                    color.b = read.b;
                }
            }
        }
        if is_ring {
            color = linear_to_srgb(color);
        } else {
            color = mix(color, vec3<f32>(0.055, 0.053, 0.05), glass.shade) + 0.028;
        }
    }
    let lit = shown(srgb_to_linear(clamp(color + glow, vec3<f32>(0.0), vec3<f32>(1.0))));
    return vec4<f32>(lit * coverage, coverage);
}
