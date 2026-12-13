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

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let q = in.clip / view.projection_scale;
    let r2 = dot(q, q);
    let ray = vec3<f32>(2.0 * q, r2 - 1.0) / (r2 + 1.0);
    if dot(ray, view.zenith_view) >= 0.0 {
        discard;
    }
    var color = vec3<f32>(0.012, 0.010, 0.008);
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return vec4<f32>(color, 1.0);
}
