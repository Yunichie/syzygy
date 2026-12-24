struct Instance {
    @location(0) start: vec3<f32>,
    @location(1) start_motion: vec3<f32>,
    @location(2) end: vec3<f32>,
    @location(3) end_motion: vec3<f32>,
    @location(4) constellation: f32,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) across_px: f32,
    @location(1) @interpolate(flat) half_width_px: f32,
    @location(2) @interpolate(flat) strength: f32,
}

const STEPS: u32 = 16u;
const STAR_GAP_DP: f32 = 6.0;
const PANEL_FADE_DP: f32 = 14.0;
const QUIET: f32 = 0.047;
const CHOSEN: f32 = 0.342;
const OTHERS: f32 = 0.0152;

fn along(start: vec3<f32>, end: vec3<f32>, share: f32) -> vec3<f32> {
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
    let half_viewport_px = view.viewport_px * 0.5;
    let length_px = length((project(end).xy - project(start).xy) * half_viewport_px);
    let gap = min(STAR_GAP_DP * view.pixels_per_dp / max(length_px, 1e-6), 0.25);
    let step = vertex_index >> 1u;
    let neighbour = select(step + 1u, step - 1u, step == STEPS);
    let here = project(along(start, end, mix(gap, 1.0 - gap, f32(step) / f32(STEPS))));
    let there = project(along(start, end, mix(gap, 1.0 - gap, f32(neighbour) / f32(STEPS))));
    let offset_px = (there.xy - here.xy) * half_viewport_px * select(1.0, -1.0, step == STEPS);
    let direction = offset_px / max(length(offset_px), 1e-6);
    let side = f32(vertex_index & 1u) * 2.0 - 1.0;
    let is_chosen = view.figure == instance.constellation;
    let strength = select(select(OTHERS, CHOSEN, is_chosen), QUIET, view.figure < 0.0);
    out.strength = strength * view.line_alpha;
    out.half_width_px = select(0.5, 0.65, is_chosen) * view.pixels_per_dp;
    out.across_px = side * (out.half_width_px + 0.5);
    let widened_px = vec2<f32>(-direction.y, direction.x) * out.across_px;
    out.position = here + vec4<f32>(widened_px / half_viewport_px, 0.0, 0.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let inside_px = min(in.position.xy - view.panel_px.xy, view.panel_px.xy + view.panel_px.zw - in.position.xy);
    let depth_dp = min(inside_px.x, inside_px.y) / view.pixels_per_dp;
    let hidden = view.panel_alpha * clamp(depth_dp / PANEL_FADE_DP, 0.0, 1.0);
    let alpha = in.strength * (1.0 - hidden) * clamp(in.half_width_px + 0.5 - abs(in.across_px), 0.0, 1.0);
    return vec4<f32>(alpha);
}
