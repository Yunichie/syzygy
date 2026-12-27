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

fn turns_around(at: vec2<f32>) -> f32 {
    let size = abs(at);
    let ratio = min(size.x, size.y) / max(max(size.x, size.y), 1e-9);
    let square = ratio * ratio;
    let angle = ratio * ((((0.0208351 * square - 0.085133) * square + 0.180141) * square - 0.3302995) * square + 0.999866);
    let eighth = angle / radians(360.0);
    let quarter = select(eighth, 0.25 - eighth, size.y > size.x);
    let half_turn = select(quarter, 0.5 - quarter, at.x < 0.0);
    return select(half_turn, -half_turn, at.y < 0.0);
}

fn turns_from_north(z: f32) -> f32 {
    let height = min(abs(z), 1.0);
    let angle = sqrt(1.0 - height) * (((-0.0187293 * height + 0.0742610) * height - 0.2121144) * height + 1.5707288);
    let from_pole = angle / radians(360.0);
    return select(from_pole, 0.5 - from_pole, z < 0.0);
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let ray = view_ray(in.clip);
    let icrs = ray * view.view_from_icrs;
    let at = vec2<f32>(0.5 + turns_around(icrs.xy), 2.0 * turns_from_north(icrs.z));
    let strength = view.milky_way_alpha * haze(ray);
    let color = textureSampleLevel(map, map_sampler, at, 0.0).rgb * strength;
    return vec4<f32>(color, 1.0);
}
