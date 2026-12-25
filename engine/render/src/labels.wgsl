const HALO: f32 = 0.85;
const CLOSE_SCALE: f32 = 22.9037655;

struct Instance {
    @location(0) direction: vec3<f32>,
    @location(1) offset_px: vec2<f32>,
    @location(2) size_px: vec2<f32>,
    @location(3) atlas_px: vec2<f32>,
    @location(4) ink_linear: vec3<f32>,
    @location(5) alpha: f32,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) atlas_px: vec2<f32>,
    @location(1) @interpolate(flat) ink_linear: vec3<f32>,
    @location(2) @interpolate(flat) alpha: f32,
}

@group(1) @binding(0) var atlas: texture_2d<f32>;
@group(1) @binding(1) var atlas_sampler: sampler;

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    let anchor = project(instance.direction);
    let half_viewport_px = view.viewport_px * 0.5;
    let flip_y = vec2<f32>(1.0, -1.0);
    let exact_px = (anchor.xy * flip_y + 1.0) * half_viewport_px + instance.offset_px;
    let is_close = max(view.projection_scale.x, view.projection_scale.y) > CLOSE_SCALE;
    let top_left_px = select(floor(exact_px + 0.5), exact_px, is_close);
    let corner_px = top_left_px + corner * instance.size_px;
    out.position = vec4<f32>((corner_px / half_viewport_px - 1.0) * flip_y, anchor.zw);
    out.atlas_px = instance.atlas_px + corner * instance.size_px;
    out.ink_linear = instance.ink_linear;
    out.alpha = instance.alpha;
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let texel = textureSample(atlas, atlas_sampler, in.atlas_px / vec2<f32>(textureDimensions(atlas)));
    let halo = HALO * texel.g * max(in.ink_linear.r, max(in.ink_linear.g, in.ink_linear.b)) * (1.0 - texel.r);
    return vec4<f32>(in.ink_linear * texel.r, texel.r + halo) * in.alpha;
}
