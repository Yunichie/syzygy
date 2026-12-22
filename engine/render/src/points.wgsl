struct Instance {
    @location(0) direction: vec3<f32>,
    @location(1) size_dp: f32,
    @location(2) color_linear: vec3<f32>,
    @location(3) motion: vec3<f32>,
    @location(4) moves: f32,
    @location(5) v_mag: f32,
}

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) color_linear: vec3<f32>,
}

fn aberrate(direction: vec3<f32>, beta: vec3<f32>) -> vec3<f32> {
    let inverse_gamma = sqrt(1.0 - dot(beta, beta));
    let p_dot_beta = dot(direction, beta);
    let beta_scale = 1.0 + p_dot_beta / (1.0 + inverse_gamma);
    return (inverse_gamma * direction + beta_scale * beta) / (1.0 + p_dot_beta);
}

fn airmass(apparent_altitude: f32) -> f32 {
    let z = 90.0 - max(degrees(apparent_altitude), 0.0);
    return 1.0 / (cos(radians(z)) + 0.50572 * pow(96.07995 - z, -1.6364));
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Varyings {
    var out: Varyings;
    let corner = vec2<f32>(f32(vertex_index & 1u), f32(vertex_index >> 1u)) * 2.0 - 1.0;
    out.corner = corner;
    let offset = corner * instance.size_dp * view.pixels_per_dp / view.viewport_px;
    var direction = instance.direction;
    if instance.moves > 0.5 {
        direction = aberrate(
            normalize(direction + view.star_motion.w * instance.motion),
            view.star_motion.xyz,
        );
    }
    let sin_altitude = dot(refract_view(view.view_from_icrs * direction), view.zenith_view);
    let altitude = abs(asin(clamp(sin_altitude, -1.0, 1.0)));
    let extinction = view.atmosphere * 0.25 * (airmass(altitude) - 1.0);
    let visible = clamp(view.daylight.w - (instance.v_mag + extinction), 0.0, 1.0);
    let dimming = max(instance.v_mag + extinction - max(instance.v_mag, 6.0), 0.0);
    out.color_linear = instance.color_linear * visible * pow(10.0, -0.4 * dimming);
    out.position = project(direction) + vec4<f32>(offset, 0.0, 0.0);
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
