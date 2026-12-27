
struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, lens: Lens) -> Varyings {
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    var size_px = lens.rect_px.zw + 2.0 * lens.reach_px;
    if lens.kind == RING || lens.alpha <= 0.0 {
        size_px = vec2<f32>(0.0);
    }
    var out: Varyings;
    out.at = (lens.rect_px.xy - lens.reach_px + corner * size_px - vec2<f32>(0.0, lens.lift_px)) / glass.sky_px;
    out.position = vec4<f32>(out.at.x * 2.0 - 1.0, 1.0 - out.at.y * 2.0, 0.0, 1.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(sky, sky_sampler, in.at, 0.0).rgb;
    if f32(textureDimensions(sky).x) < glass.sky_px.x {
        return vec4<f32>(color, 1.0);
    }
    return vec4<f32>(linear_to_srgb(color), 1.0);
}
