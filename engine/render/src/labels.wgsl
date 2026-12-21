struct Instance {
    @location(0) direction: vec3<f32>,
    @location(1) offset_px: vec2<f32>,
    @location(2) size_px: vec2<f32>,
    @location(3) atlas_px: vec2<f32>,
    @location(4) color_linear: vec3<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) atlas_px: vec2<f32>,
    @location(1) color_linear: vec3<f32>,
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
    let top_left_px = floor((anchor.xy * flip_y + 1.0) * half_viewport_px + instance.offset_px + 0.5);
    let corner_px = top_left_px + corner * instance.size_px;
    out.position = vec4<f32>((corner_px / half_viewport_px - 1.0) * flip_y, anchor.zw);
    out.atlas_px = instance.atlas_px + corner * instance.size_px;
    out.color_linear = instance.color_linear;
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let alpha = textureSample(atlas, atlas_sampler, in.atlas_px / vec2<f32>(textureDimensions(atlas))).r;
    var color = in.color_linear * alpha;
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return vec4<f32>(color, alpha);
}
