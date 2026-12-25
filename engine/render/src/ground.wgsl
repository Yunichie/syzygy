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
    if dot(view_ray(in.clip), view.zenith_view) >= view.ground_level {
        discard;
    }
    let color = view.daylight.xyz;
    return vec4<f32>(color, 1.0);
}
