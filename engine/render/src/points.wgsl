const MOTION_RAD_PER_YEAR: f32 = 5.1e-5;
const MAG: f32 = 32.767;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) color_linear: vec3<f32>,
}

fn airmass(apparent_altitude: f32) -> f32 {
    let z = 90.0 - max(degrees(apparent_altitude), 0.0);
    return 1.0 / (cos(radians(z)) + 0.50572 * pow(96.07995 - z, -1.6364));
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32, pairs: Pairs) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let point = record(pairs, vertex_index);
    var direction = bitcast<vec3<f32>>(vec3<u32>(point.first, point.second.x));
    let motion_z_and_mag = unpack2x16snorm(point.third.y);
    let motion = vec3<f32>(unpack2x16snorm(point.third.x), motion_z_and_mag.x);
    direction = select(direction, moved(direction, motion * MOTION_RAD_PER_YEAR), point.second.y >> 30u != 0u);
    let v_mag = motion_z_and_mag.y * MAG;
    let apparent = refract_view(view.view_from_icrs * direction);
    let altitude = abs(asin(clamp(dot(apparent, view.zenith_view), -1.0, 1.0)));
    let extinction = view.atmosphere * 0.25 * (airmass(altitude) - 1.0);
    let visible = clamp(view.daylight.w - (v_mag + extinction), 0.0, 1.0);
    let dimming = max(v_mag + extinction - view.full_brightness_mag, 0.0);
    let size_dp = clamp(pow(10.0, 0.1 * (view.full_brightness_mag - v_mag)), 1.0, 6.0);
    let offset = point.corner * size_dp * view.pixels_per_dp / view.viewport_px;
    out.corner = point.corner;
    out.color_linear = color_of(point.second.y) * visible * pow(10.0, -0.4 * dimming);
    let position = project_view(apparent) + vec4<f32>(offset, 0.0, 0.0);
    out.position = select(out.position, position, visible > 0.0);
    return out;
}

@fragment
fn fragment_main(in: Varyings) -> @location(0) vec4<f32> {
    let coverage = 1.0 - smoothstep(0.5, 1.0, length(in.corner));
    let color = in.color_linear * coverage;
    return vec4<f32>(color, 1.0);
}
