struct Instance {
    @location(0) direction: vec3<f32>,
    @location(1) size_dp: f32,
    @location(2) color_linear: vec3<f32>,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) color_linear: vec3<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 2.0 - 1.0;
    out.corner = corner;
    out.color_linear = instance.color_linear;
    let direction = view.world_to_view * instance.direction;
    if direction.z > 0.99 {
        out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    let centre = direction.xy / (1.0 - direction.z) * view.projection_scale;
    let offset = corner * instance.size_dp * view.pixels_per_dp / view.viewport_px;
    out.position = vec4<f32>(centre + offset, 0.0, 1.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let coverage = 1.0 - smoothstep(0.5, 1.0, length(in.corner));
    var color = in.color_linear * coverage;
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return vec4<f32>(color, 1.0);
}
