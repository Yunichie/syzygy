
const MARGIN_PX: f32 = 32.0;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) at: vec2<f32>,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, lens: Lens) -> Varyings {
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    var size_px = lens.rect_px.zw + 2.0 * MARGIN_PX;
    if lens.kind == RING || lens.alpha <= 0.0 {
        size_px = vec2<f32>(0.0);
    }
    var out: Varyings;
    out.at = (lens.rect_px.xy - MARGIN_PX + corner * size_px) / glass.size_px;
    out.position = vec4<f32>(out.at.x * 2.0 - 1.0, 1.0 - out.at.y * 2.0, 0.0, 1.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let color = textureSampleLevel(sky, sky_sampler, in.at, 0.0).rgb;
    let is_encoded = f32(textureDimensions(sky).x) < glass.size_px.x;
    return vec4<f32>(select(linear_to_srgb(color), color, is_encoded), 1.0);
}
