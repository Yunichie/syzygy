@group(1) @binding(0) var map: texture_2d<f32>;
@group(1) @binding(1) var map_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) q: vec2<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32) -> Varyings {
    var out: Varyings;
    let clip = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 4.0 - 1.0;
    out.q = clip / view.projection_scale;
    out.position = vec4<f32>(clip, 0.0, 1.0);
    return out;
}

fn turns_around(at: vec2<f32>) -> f32 {
    let is_steep = abs(at.y) > abs(at.x);
    let ratio = select(at.yx, at.xy, is_steep);
    let slope = ratio.x / ratio.y;
    let square = slope * slope;
    let turns = slope * ((((0.0033160086 * square - 0.0135493377) * square + 0.0286703311) * square - 0.0525687966) * square + 0.159133617);
    let ahead = select(0.5, 0.0, at.x < 0.0);
    return select(ahead + turns, select(0.75, 0.25, at.y < 0.0) - turns, is_steep);
}

fn half_turns_from_north(z: f32) -> f32 {
    let height = min(abs(z), 1.0);
    let from_pole = sqrt(1.0 - height) * (((-0.00596172176 * height + 0.0236379848) * height - 0.0675181095) * height + 0.499978435);
    return select(from_pole, 1.0 - from_pole, z < 0.0);
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let ray = ray_through(in.q);
    let icrs = ray * view.view_from_icrs;
    let at = vec2<f32>(turns_around(icrs.xy), half_turns_from_north(icrs.z));
    let strength = view.milky_way_alpha * haze(ray);
    let color = textureSampleLevel(map, map_sampler, at, 0.0).rgb * strength;
    return vec4<f32>(color, 1.0);
}
