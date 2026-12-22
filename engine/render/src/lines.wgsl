struct Instance {
    @location(0) start: vec3<f32>,
    @location(1) start_motion: vec3<f32>,
    @location(2) end: vec3<f32>,
    @location(3) end_motion: vec3<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) across_px: f32,
}

const STEPS: u32 = 16u;
const WIDTH_DP: f32 = 1.0;
const COLOR_LINEAR: vec3<f32> = vec3<f32>(0.16, 0.30, 0.20);

fn along(start: vec3<f32>, end: vec3<f32>, step: u32) -> vec3<f32> {
    let share = f32(step) / f32(STEPS);
    let angle = 2.0 * asin(clamp(length(end - start) * 0.5, 0.0, 1.0));
    if angle < 1e-3 {
        return normalize(mix(start, end, share));
    }
    return (sin((1.0 - share) * angle) * start + sin(share * angle) * end) / sin(angle);
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let start = moved(instance.start, instance.start_motion);
    let end = moved(instance.end, instance.end_motion);
    let step = vertex_index >> 1u;
    let neighbour = select(step + 1u, step - 1u, step == STEPS);
    let here = project(along(start, end, step));
    let there = project(along(start, end, neighbour));
    let half_viewport_px = view.viewport_px * 0.5;
    let offset_px = (there.xy - here.xy) * half_viewport_px * select(1.0, -1.0, step == STEPS);
    let direction = offset_px / max(length(offset_px), 1e-6);
    let side = f32(vertex_index & 1u) * 2.0 - 1.0;
    let reach_px = WIDTH_DP * view.pixels_per_dp * 0.5 + 0.5;
    out.across_px = side * reach_px;
    let widened_px = vec2<f32>(-direction.y, direction.x) * out.across_px;
    out.position = here + vec4<f32>(widened_px / half_viewport_px, 0.0, 0.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let reach_px = WIDTH_DP * view.pixels_per_dp * 0.5 + 0.5;
    let alpha = view.line_alpha * clamp(reach_px - abs(in.across_px), 0.0, 1.0);
    var color = COLOR_LINEAR * alpha;
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return vec4<f32>(color, alpha);
}
