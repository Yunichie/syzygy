struct View {
    viewport_px: vec2<f32>,
    pixels_per_dp: f32,
    encode_srgb: f32,
    projection_scale: vec2<f32>,
    atmosphere: f32,
    line_alpha: f32,
    view_from_icrs: mat3x3<f32>,
    zenith_view: vec3<f32>,
    milky_way_alpha: f32,
    star_motion: vec4<f32>,
    daylight: vec4<f32>,
    night: f32,
    deep_sky_alpha: f32,
    deep_sky_limit_mag: f32,
}

@group(0) @binding(0) var<uniform> view: View;

fn linear_to_srgb(linear: vec3<f32>) -> vec3<f32> {
    let low = linear * 12.92;
    let high = 1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(high, low, linear <= vec3<f32>(0.0031308));
}

fn shown(linear: vec3<f32>) -> vec3<f32> {
    var color = linear;
    if view.night > 0.5 {
        color = vec3<f32>(dot(linear, vec3<f32>(0.2126, 0.7152, 0.0722)), 0.0, 0.0);
    }
    if view.encode_srgb > 0.5 {
        color = linear_to_srgb(color);
    }
    return color;
}

fn moved(direction: vec3<f32>, motion: vec3<f32>) -> vec3<f32> {
    let beta = view.star_motion.xyz;
    let now = normalize(direction + view.star_motion.w * motion);
    let inverse_gamma = sqrt(1.0 - dot(beta, beta));
    let now_dot_beta = dot(now, beta);
    let beta_scale = 1.0 + now_dot_beta / (1.0 + inverse_gamma);
    return (inverse_gamma * now + beta_scale * beta) / (1.0 + now_dot_beta);
}

fn refract_view(direction: vec3<f32>) -> vec3<f32> {
    let sin_alt = dot(direction, view.zenith_view);
    if view.atmosphere < 0.5 || 1.0 - abs(sin_alt) < 1e-6 {
        return direction;
    }
    let cos_alt = sqrt(1.0 - sin_alt * sin_alt);
    let h = max(degrees(asin(sin_alt)), -1.0);
    let arcmin = 1.02 / tan(radians(h + 10.3 / (h + 5.11))) + 0.0019279;
    let r = radians(arcmin / 60.0);
    return direction * cos(r) + (view.zenith_view - sin_alt * direction) / cos_alt * sin(r);
}

fn view_ray(clip: vec2<f32>) -> vec3<f32> {
    let q = clip / view.projection_scale;
    let r2 = dot(q, q);
    return vec3<f32>(2.0 * q, r2 - 1.0) / (r2 + 1.0);
}

fn haze(ray: vec3<f32>) -> f32 {
    let sin_altitude = abs(dot(ray, view.zenith_view));
    let airmass = 1.0 / (sin_altitude + 0.025 * exp(-11.0 * sin_altitude));
    return exp(-0.2303 * view.atmosphere * (airmass - 1.0));
}

fn project(icrs_direction: vec3<f32>) -> vec4<f32> {
    let direction = refract_view(view.view_from_icrs * icrs_direction);
    if direction.z > 0.99 {
        return vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    return vec4<f32>(direction.xy / (1.0 - direction.z) * view.projection_scale, 0.0, 1.0);
}
