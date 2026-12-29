const PANEL_FADE_DP: f32 = 14.0;
const WARM: vec3<f32> = vec3<f32>(1.912, 0.803, 0.268);

struct View {
    viewport_px: vec2<f32>,
    pixels_per_dp: f32,
    grid: f32,
    projection_scale: vec2<f32>,
    atmosphere: f32,
    line_alpha: f32,
    view_from_icrs: mat3x3<f32>,
    zenith_view: vec3<f32>,
    milky_way_alpha: f32,
    star_motion: vec4<f32>,
    daylight: vec4<f32>,
    deep_sky_alpha: f32,
    deep_sky_limit_mag: f32,
    figure: f32,
    panel_alpha: f32,
    panel_px: vec4<f32>,
    sky: vec4<f32>,
    sun_view: vec3<f32>,
    line_reach: f32,
    ground_level: f32,
    full_brightness_mag: f32,
}

@group(0) @binding(0) var<uniform> view: View;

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
    let cos_alt = sqrt(1.0 - sin_alt * sin_alt);
    let h = max(degrees(asin(sin_alt)), -1.0);
    let arcmin = 1.02 / tan(radians(h + 10.3 / (h + 5.11))) + 0.0019279;
    let r = radians(arcmin / 60.0);
    let refracted = direction * cos(r) + (view.zenith_view - sin_alt * direction) / cos_alt * sin(r);
    return select(refracted, direction, 1.0 - abs(sin_alt) < 1e-6);
}

fn view_ray(clip: vec2<f32>) -> vec3<f32> {
    return ray_through(clip / view.projection_scale);
}

fn ray_through(q: vec2<f32>) -> vec3<f32> {
    let r2 = dot(q, q);
    return vec3<f32>(2.0 * q, r2 - 1.0) / (r2 + 1.0);
}

fn haze(ray: vec3<f32>) -> f32 {
    if view.atmosphere <= 0.0 {
        return 1.0;
    }
    let sin_altitude = abs(dot(ray, view.zenith_view));
    let airmass = 1.0 / (sin_altitude + 0.025 * exp(-11.0 * sin_altitude));
    return exp(-0.2303 * view.atmosphere * (airmass - 1.0));
}

fn sky_color(ray: vec3<f32>) -> vec3<f32> {
    let base = view.sky.rgb;
    let low = view.sky.a;
    let grey = dot(base, vec3<f32>(0.2126, 0.7152, 0.0722));
    let horizon = exp(-5.0 * max(dot(ray, view.zenith_view), 0.0));
    let to_sun = acos(clamp(dot(ray, view.sun_view), -1.0, 1.0));
    let glow = exp(-0.5 * to_sun);
    let glow_3 = glow * glow * glow;
    let glow_6 = glow_3 * glow_3;
    let brightness = 0.65 + 0.45 * horizon + glow_6;
    let white = min(0.45 * horizon + 0.7 * glow_6 * glow_3 * glow, 0.85);
    let warm = low * horizon * glow_3;
    let pale = mix(base, vec3<f32>(grey), white);
    let color = min(mix(pale, grey * WARM, warm) * brightness, vec3<f32>(1.0));
    return select(color, base, low < 0.0);
}

fn beside_panel(position_px: vec2<f32>) -> f32 {
    let inside_px = min(position_px - view.panel_px.xy, view.panel_px.xy + view.panel_px.zw - position_px);
    let depth_dp = min(inside_px.x, inside_px.y) / view.pixels_per_dp;
    return 1.0 - view.panel_alpha * clamp(depth_dp / PANEL_FADE_DP, 0.0, 1.0);
}

fn project(icrs_direction: vec3<f32>) -> vec4<f32> {
    return project_view(refract_view(view.view_from_icrs * icrs_direction));
}

fn project_view(direction: vec3<f32>) -> vec4<f32> {
    let position = vec4<f32>(direction.xy / (1.0 - direction.z) * view.projection_scale, 0.0, 1.0);
    return select(position, vec4<f32>(2.0, 2.0, 2.0, 1.0), direction.z > 0.99);
}
