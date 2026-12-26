struct Instance {
    @location(0) centre: vec3<f32>,
    @location(1) cosine: vec3<f32>,
    @location(2) sine: vec3<f32>,
    @location(3) half_span_rad: f32,
    @location(4) dashes: vec3<f32>,
    @location(5) alpha: f32,
    @location(6) half_width_dp: f32,
    @location(7) refracted: f32,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) across_px: f32,
    @location(1) along: f32,
    @location(2) hidden: f32,
    @location(3) @interpolate(flat) half_width_px: f32,
    @location(4) @interpolate(flat) alpha: f32,
    @location(5) @interpolate(flat) dash_share: f32,
}

const STEPS: u32 = 96u;

fn angle_at(instance: Instance, step: u32) -> f32 {
    return instance.half_span_rad * (2.0 * f32(step) / f32(STEPS) - 1.0);
}

fn point_on(instance: Instance, step: u32) -> vec4<f32> {
    let half_angle = angle_at(instance, step) * 0.5;
    let half_sine = sin(half_angle);
    var direction = instance.centre + instance.cosine
        + 2.0 * half_sine * (cos(half_angle) * instance.sine - half_sine * instance.cosine);
    if instance.refracted > 0.5 {
        direction = refract_view(direction);
    }
    return project_view(direction);
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let half_viewport_px = view.viewport_px * 0.5;
    let step = vertex_index >> 1u;
    let is_last = step == STEPS;
    let here = point_on(instance, step);
    let there = point_on(instance, select(step + 1u, step - 1u, is_last));
    let offset_px = (there.xy - here.xy) * half_viewport_px * select(1.0, -1.0, is_last);
    let direction = offset_px / max(length(offset_px), 1e-6);
    let side = f32(vertex_index & 1u) * 2.0 - 1.0;
    out.half_width_px = instance.half_width_dp * view.pixels_per_dp;
    out.across_px = side * (out.half_width_px + 0.5);
    out.along = angle_at(instance, step) * instance.dashes.x + instance.dashes.y;
    out.dash_share = instance.dashes.z;
    out.alpha = instance.alpha;
    out.hidden = select(0.0, 1.0, here.z > 1.0);
    let widened_px = vec2<f32>(-direction.y, direction.x) * out.across_px;
    out.position = vec4<f32>(here.xy + widened_px / half_viewport_px, 0.0, 1.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let dashes_per_px = max(fwidth(in.along), 1e-6);
    if in.hidden > 0.0 {
        discard;
    }
    let from_gap_px = (in.dash_share * 0.5 - abs(fract(in.along) - 0.5)) / dashes_per_px;
    let dash = select(clamp(from_gap_px + 0.5, 0.0, 1.0), 1.0, in.dash_share >= 1.0);
    let line = clamp(in.half_width_px + 0.5 - abs(in.across_px), 0.0, 1.0);
    return vec4<f32>(in.alpha * dash * line * beside_panel(in.position.xy));
}
